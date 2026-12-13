//! `[[subscription]]` runtime: one loop per enabled subscription. Each tick reads the
//! stored state (`subscriptions` row), skips a paused one, enforces the daily budget of a
//! `claude` subscription, polls, and records new events under the hidden subscription
//! session (so rules, workflow `event` triggers and the bus see them). See
//! docs/SUBSCRIPTIONS.md.
use crate::wire::Wire;
use async_trait::async_trait;
use neil_core::{NewEvent, SessionId, config::Subscription};
use neil_runner::{Exec, Runner};
use neil_storage::{Db, SubRow};
use neil_subscribe::{
    Emitted,
    connector::{self, ClaudeRun, ConnectorCursor, RunCost},
    excerpt, github,
    plugin::PluginCursor,
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio_util::sync::CancellationToken;

/// `last_error` while a `claude` subscription waits for the next day.
const BUDGET: &str = "daily run limit reached";

/// What one poll produced.
pub struct PollOut {
    pub events: Vec<Emitted>,
    /// The new cursor (JSON), stored as is.
    pub cursor: String,
    pub errors: Vec<String>,
    /// A model run happened (counts toward `max_runs_per_day`).
    pub ran: bool,
    /// What the run cost (kept in the ledger).
    pub cost: Option<RunCost>,
    /// Item states a plugin reported (its `[[activity]]` kinds), every poll.
    pub items: Vec<neil_subscribe::plugin::ItemEvent>,
}

#[async_trait]
pub trait Poller: Send + Sync {
    async fn poll(&self, sub: &Subscription, cursor: &str, now: i64) -> PollOut;
}

/// The real pollers: `gh api` through the runner, `claude -p` as a child process.
pub struct Live<E: Exec> {
    pub runner: Arc<Runner<E>>,
    pub claude_bin: String,
    pub claude: Arc<dyn ClaudeRun>,
}

#[async_trait]
impl<E: Exec> Poller for Live<E> {
    async fn poll(&self, sub: &Subscription, cursor: &str, now: i64) -> PollOut {
        match sub.kind.as_str() {
            "github" => {
                let mut cur: github::GithubCursor =
                    serde_json::from_str(cursor).unwrap_or_default();
                let (events, errors) = github::poll(&self.runner, sub, &mut cur).await;
                PollOut {
                    events,
                    cursor: serde_json::to_string(&cur).unwrap_or_else(|_| "{}".into()),
                    errors,
                    ran: false,
                    cost: None,
                    items: vec![],
                }
            }
            "claude" => {
                let mut cur: ConnectorCursor = serde_json::from_str(cursor).unwrap_or_default();
                let ran = cur.since.is_some();
                let r = connector::poll(self.claude.as_ref(), &self.claude_bin, sub, &mut cur, now)
                    .await;
                let (events, errors, cost) = match r {
                    Ok((e, cost)) => (e, vec![], Some(cost)),
                    Err(e) => (vec![], vec![e], None),
                };
                PollOut {
                    events,
                    cursor: serde_json::to_string(&cur).unwrap_or_else(|_| "{}".into()),
                    errors,
                    ran,
                    cost,
                    items: vec![],
                }
            }
            "plugin" => poll_plugin(sub, cursor).await,
            k => PollOut {
                events: vec![],
                cursor: cursor.into(),
                errors: vec![format!("unknown kind {k:?}")],
                ran: false,
                cost: None,
                items: vec![],
            },
        }
    }
}

#[cfg(feature = "plugins")]
async fn poll_plugin(sub: &Subscription, cursor: &str) -> PollOut {
    let cur = PluginCursor::parse(cursor);
    let r = crate::plugin::poll_wait(&sub.plugin, cur.c.clone()).await;
    plugin_out(sub, cur, cursor, r)
}

#[cfg(not(feature = "plugins"))]
async fn poll_plugin(sub: &Subscription, cursor: &str) -> PollOut {
    let cur = PluginCursor::parse(cursor);
    plugin_out(
        sub,
        cur,
        cursor,
        Err("this build has no plugin support (feature `plugins`)".into()),
    )
}

/// Turns one plugin poll into a [`PollOut`]. On any failure the stored cursor is kept, so
/// nothing is skipped; events carry `sub` and `plugin` and are redacted again on record.
fn plugin_out(
    sub: &Subscription,
    cur: PluginCursor,
    raw: &str,
    r: Result<Option<neil_plugin::PollOut>, String>,
) -> PollOut {
    let keep = |errors: Vec<String>| PollOut {
        events: vec![],
        cursor: raw.into(),
        errors,
        ran: false,
        cost: None,
        items: vec![],
    };
    let out = match r {
        Err(e) => return keep(vec![e]),
        Ok(None) => return keep(vec![]),
        Ok(Some(o)) => o,
    };
    // Item events carry state, not news: they bypass the baseline and the Feed.
    let (items, rest) =
        neil_subscribe::plugin::split_items(&sub.plugin, &item_kinds(), out.events, now());
    let m = neil_subscribe::plugin::map_events(&sub.id, &sub.plugin, cur, out.cursor, rest);
    PollOut {
        events: m.events,
        cursor: serde_json::to_string(&m.next).unwrap_or_else(|_| raw.into()),
        errors: m.errors,
        ran: false,
        cost: None,
        items,
    }
}

/// The bus event after an external row got a new state (the lanes reload on it).
pub const EXT_STATE: &str = "ext.state";

/// `ext.state` events kept per session (the newest; older ones go on write).
pub const EXT_STATE_KEEP: u32 = 200;

/// The item kinds of the running plugins (none without plugin support).
fn item_kinds() -> Vec<neil_subscribe::plugin::ItemKind> {
    #[cfg(all(feature = "plugins", feature = "tui"))]
    return (crate::plugin::items::kinds().into_iter())
        .map(|(k, _)| k)
        .collect();
    #[cfg(not(all(feature = "plugins", feature = "tui")))]
    Vec::new()
}

/// Stores each reported item state on the external rows of that item (`activity_state`),
/// for every instance and the next start. Rows of other kinds are never touched. Returns how
/// many rows got a state that differs from the one they had.
fn apply_items(db: &Db, items: &[neil_subscribe::plugin::ItemEvent]) -> Result<usize, String> {
    use neil_core::kind::ItemState;
    if items.is_empty() {
        return Ok(0);
    }
    let acts = db
        .activities(neil_storage::ActivityScope::All)
        .map_err(|e| e.to_string())?;
    let mut changed = 0;
    for it in items {
        for a in acts
            .iter()
            .filter(|a| a.kind == neil_core::project::ActivityKind::Ext && a.key == it.key)
        {
            let old = db.activity_state(a.id).map_err(|e| e.to_string())?;
            // `read_at` moves on every poll; only a real change counts.
            let same = old.is_some_and(|o| {
                ItemState {
                    read_at: it.state.read_at,
                    ..o
                } == it.state
            });
            if !same {
                changed += 1;
            }
            db.activity_state_put(a.id, &it.state)
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(changed)
}

/// Seconds between polls: the config's `every_secs`, else (for a plugin) the manifest's
/// `[poll] every_secs`, never below the kind's minimum.
fn interval_secs(sub: &Subscription) -> u64 {
    #[cfg(feature = "plugins")]
    if sub.kind == "plugin"
        && sub.every_secs.is_none()
        && let Some(h) = crate::plugin::host()
        && let Some((_, n)) = h.pollers().into_iter().find(|(p, _)| *p == sub.plugin)
    {
        return n.max(neil_core::config::subscription::PLUGIN_MIN_SECS);
    }
    sub.interval_secs()
}

fn status_event(sub: &Subscription, kind: &str, extra: Value) -> Emitted {
    let mut data = json!({"sub": sub.id, "sub_kind": sub.kind});
    if let (Some(m), Value::Object(e)) = (data.as_object_mut(), extra) {
        m.extend(e);
    }
    Emitted {
        kind: kind.into(),
        data,
    }
}

/// One tick: the events to record (already stored state updated). Pure apart from `db`.
pub async fn tick(
    db: &Db,
    host: &SessionId,
    sub: &Subscription,
    p: &dyn Poller,
    now: i64,
) -> Result<Vec<NewEvent>, String> {
    let e = |x: neil_storage::StorageError| x.to_string();
    let mut row: SubRow = db.sub(&sub.id).map_err(e)?;
    if row.paused {
        return Ok(vec![]);
    }
    let mut out = vec![];
    if sub.kind == "claude" {
        let today = connector::utc_day(now);
        if row.day != today {
            row.day = today.clone();
            row.runs_today = 0;
        }
        if !connector::budget_ok(&row.day, row.runs_today, &today, sub.runs_per_day()) {
            if row.last_error != BUDGET {
                row.last_error = BUDGET.into();
                out.push(status_event(
                    sub,
                    "sub.budget_exhausted",
                    json!({"max_runs_per_day": sub.runs_per_day()}),
                ));
            }
            db.put_sub(&row).map_err(e)?;
            return Ok(to_new(host, out));
        }
        // Reserve the run before it starts, so a parallel `neil sub check` sees it.
        row.runs_today += 1;
        db.put_sub(&row).map_err(e)?;
    }
    let cursor = row.cursor.clone();
    let r = p.poll(sub, &cursor, now).await;
    // A poll can take minutes: start from the row as it is now (pause, runs of others).
    let fresh = db.sub(&sub.id).map_err(e)?;
    row.paused = fresh.paused;
    if sub.kind == "claude" && fresh.day == row.day {
        row.runs_today = fresh.runs_today;
        if !r.ran {
            row.runs_today = row.runs_today.saturating_sub(1);
        }
    }
    if let Some(c) = r.cost.filter(|c| c.usd.is_some() || c.tokens.is_some()) {
        record_cost(db, sub, &c, now).map_err(e)?;
    }
    // A failed write only costs this poll's item states (the next poll reports them again).
    match apply_items(db, &r.items) {
        // Like `service.state`: the bus event makes the lane read the rows again. It is not a
        // Feed kind and sends no notification.
        Ok(n) if n > 0 => out.push(status_event(sub, EXT_STATE, json!({"rows": n}))),
        Ok(_) => {}
        Err(e) => tracing::warn!(sub = %sub.id, "item states not stored: {e}"),
    }
    row.cursor = r.cursor;
    row.last_run = Some(now);
    // Error text can quote a message or claude's stderr: masked before it is stored/shown.
    let err = redactor().redact(&r.errors.join("; "));
    if err != row.last_error {
        if !err.is_empty() {
            out.push(status_event(sub, "sub.failed", json!({"error": err})));
        } else if row.last_error != BUDGET {
            out.push(status_event(sub, "sub.recovered", json!({})));
        }
        row.last_error = err;
    }
    row.events_total += r.events.len() as u64;
    out.extend(r.events);
    db.put_sub(&row).map_err(e)?;
    Ok(to_new(host, out))
}

/// Keep what a run cost in the ledger: `usd_actual` always, tokens when the envelope had them.
/// The day is the UTC day of the run.
fn record_cost(
    db: &Db,
    sub: &Subscription,
    c: &RunCost,
    now: i64,
) -> Result<(), neil_storage::StorageError> {
    let t = c.tokens.unwrap_or_default();
    db.add_usage(&neil_storage::UsageDayRow {
        owner_kind: "subscription".into(),
        owner_id: sub.id.clone(),
        day: connector::utc_day(now),
        model: sub.model_or_default().to_string(),
        sidechain: false,
        input: t.input,
        output: t.output,
        cache_read: t.cache_read,
        cache_write_5m: t.cache_write_5m,
        cache_write_1h: t.cache_write_1h,
        messages: 1,
        usd_actual: c.usd,
    })
}

pub(crate) fn redactor() -> &'static neil_runner::Redactor {
    static R: std::sync::LazyLock<neil_runner::Redactor> =
        std::sync::LazyLock::new(neil_runner::Redactor::default);
    &R
}

fn to_new(host: &SessionId, v: Vec<Emitted>) -> Vec<NewEvent> {
    v.into_iter()
        .map(|e| NewEvent {
            session_id: host.clone(),
            kind: e.kind,
            data: e.data,
        })
        .collect()
}

/// One line for a desktop notification.
pub fn summary(kind: &str, d: &Value) -> String {
    let s = |k: &str| d.get(k).and_then(Value::as_str).unwrap_or_default();
    let what = kind.trim_start_matches("gh.").replace('_', " ");
    let text = match kind {
        "claude.message" => format!("{} in {}: {}", s("author"), s("target"), s("text")),
        "sub.failed" => format!("{} failed: {}", s("sub"), s("error")),
        "sub.budget_exhausted" => format!("{}: daily run limit reached", s("sub")),
        k if k.starts_with("gh.") => {
            let n = d.get("number").and_then(Value::as_u64);
            let at = match n {
                Some(n) => format!("{}#{n}", s("repo")),
                None => s("repo").to_string(),
            };
            let label = match s("label") {
                "" => String::new(),
                l => format!(" `{l}`"),
            };
            format!("{at}: {what}{label} by {}", s("actor"))
        }
        _ => kind.to_string(),
    };
    excerpt(&text, 200)
}

/// `<repo root>/.neil/subscriptions.toml` for the git repository containing `from`.
pub fn repo_file(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|d| d.join(".git").exists())
        .map(|d| d.join(".neil").join("subscriptions.toml"))
}

/// Warning when the repository of `cwd` has a `.neil/subscriptions.toml`: Neil does not load
/// it (a repository may not add subscriptions); say where they go instead.
pub fn repo_file_warning(cwd: Option<&Path>, user_config: Option<&Path>) -> Option<String> {
    let path = cwd.and_then(repo_file).filter(|p| p.is_file())?;
    let to = user_config
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "your user config".into());
    Some(format!(
        "ignored {}: repository files may not add subscriptions; put them in {to}",
        path.display()
    ))
}

fn watch(s: &Subscription) -> String {
    if s.kind == "github" {
        s.repos.join(", ")
    } else if s.kind == "plugin" {
        s.plugin.clone()
    } else {
        format!("{} {}", s.connector, s.target)
    }
}

#[cfg(feature = "app-handle")]
/// Palette lines: enabled subscriptions with their state.
pub fn lines(db: &Db, subs: &[Subscription]) -> Vec<neil_ui::SubLine> {
    subs.iter()
        .filter(|s| s.enabled)
        .map(|s| {
            let r = db.sub(&s.id).unwrap_or_default();
            let mut detail = format!("{} · {} · {} events", s.kind, watch(s), r.events_total);
            if !r.last_error.is_empty() {
                detail.push_str(&format!(" · {}", r.last_error));
            }
            neil_ui::SubLine {
                id: s.id.clone(),
                paused: r.paused,
                detail,
            }
        })
        .collect()
}

#[cfg(feature = "app-handle")]
/// Pause / resume from the window; the running loop sees it at its next tick.
pub fn set_paused(
    db: &Db,
    subs: &[Subscription],
    id: &str,
    paused: bool,
) -> Result<String, String> {
    if !subs.iter().any(|s| s.id == id) {
        return Err("no such subscription".into());
    }
    db.set_sub_paused(id, paused).map_err(|e| e.to_string())?;
    Ok(format!(
        "{id}: {}",
        if paused { "paused" } else { "resumed" }
    ))
}

fn now() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// The real poller for the active profile (its `claude` program and login).
pub fn live(w: &Wire) -> Live<neil_runner::ProcessExec> {
    let cfg = w.orchestrator.cfg();
    let name = crate::wire::resolve_profile(&cfg, None).unwrap_or_default();
    let prof = neil_core::config::profile(&cfg, &name);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let (bin, launch) = match &prof {
        Some(p) => (
            p.claude_bin(&cfg).to_string(),
            p.launch_env(home.as_deref()),
        ),
        None => (cfg.global.claude_bin.clone(), vec![]),
    };
    // Allowlist only: the helper reads hostile Slack text and must not see tokens.
    let env = neil_core::config::process_env(std::env::vars(), &launch, &[]);
    Live {
        runner: w.runner.clone(),
        claude_bin: bin,
        claude: Arc::new(connector::ProcessClaude {
            env,
            // Never a repository: its .claude/settings.json, hooks and .mcp.json stay out.
            // A missing folder makes the run fail, not fall back to Neil's own cwd.
            cwd: Some(crate::wire::data_dir(&cfg)),
        }),
    }
}

/// Stores, publishes and (with `notify = true`) announces one tick's events.
pub async fn record(w: &Wire, sub: &Subscription, evs: Vec<NewEvent>) {
    let at = now();
    for e in evs {
        let e = crate::source::redacted(e);
        if sub.notify && !e.kind.starts_with("sub.recovered") && e.kind != EXT_STATE {
            let r = neil_bridge::NotifyRequest::new(
                neil_bridge::NotifyKind::Subscription,
                format!("Neil: {}", sub.id),
                summary(&e.kind, &e.data),
            );
            let _ = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
                neil_bridge::send_notification(&r)
            }))
            .await;
        }
        if let Ok(ev) = w.db.append_event(&e, at) {
            if ev.kind == EXT_STATE {
                let _ = w.db.prune_kind(&ev.session_id, EXT_STATE, EXT_STATE_KEEP);
            }
            w.bus.publish(ev);
        }
    }
}

pub fn spawn_all(w: &Arc<Wire>, stop: CancellationToken) {
    let subs: Vec<Subscription> = w
        .cfg
        .subscription
        .iter()
        .filter(|s| s.enabled)
        .cloned()
        .collect();
    if subs.is_empty() {
        return;
    }
    let host = match w.db.sub_host(now()) {
        Ok(h) => h,
        Err(e) => {
            tracing::warn!("subscriptions: {e}");
            return;
        }
    };
    let poller: Arc<dyn Poller> = Arc::new(live(w));
    for sub in subs {
        let (w, stop, host, poller) = (w.clone(), stop.clone(), host.clone(), poller.clone());
        tokio::spawn(neil_core::task::boxed(async move {
            loop {
                let every = Duration::from_secs(interval_secs(&sub));
                // One instance per profile polls (docs/PROFILES.md); the others skip.
                if neil_core::instance::is_leader(None) {
                    match tick(&w.db, &host, &sub, poller.as_ref(), now()).await {
                        Ok(evs) => record(&w, &sub, evs).await,
                        Err(e) => tracing::warn!("subscription {}: {e}", sub.id),
                    }
                }
                tokio::select! { _ = stop.cancelled() => return, _ = tokio::time::sleep(every) => {} }
            }
        }));
    }
}

/// `neil sub …`.
pub async fn cmd(w: Arc<Wire>, c: crate::cli::SubCmd) -> anyhow::Result<()> {
    use crate::cli::SubCmd;
    let subs = &w.cfg.subscription;
    if let Some(m) = repo_file_warning(
        std::env::current_dir().ok().as_deref(),
        neil_core::config::user_config_path(&|k| std::env::var_os(k)).as_deref(),
    ) {
        eprintln!("warning: {m}");
    }
    let find = |id: &str| {
        subs.iter()
            .find(|s| s.id == id)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("no subscription {id:?} (see `neil sub ls`)"))
    };
    match c {
        SubCmd::Ls { json } => {
            let rows: Vec<Value> = subs
                .iter()
                .map(|s| {
                    let r = w.db.sub(&s.id).unwrap_or_default();
                    let state = if !s.enabled {
                        "disabled"
                    } else if r.paused {
                        "paused"
                    } else {
                        "on"
                    };
                    json!({
                        "id": s.id, "kind": s.kind, "state": state,
                        "every_secs": s.interval_secs(),
                        "watch": watch(s),
                        "last_run": r.last_run, "runs_today": r.runs_today,
                        "max_runs_per_day": (s.kind == "claude").then(|| s.runs_per_day()),
                        "events_total": r.events_total, "last_error": redactor().redact(&r.last_error),
                    })
                })
                .collect();
            if json {
                println!("{}", serde_json::to_string_pretty(&rows)?);
            } else if rows.is_empty() {
                println!(
                    "no subscriptions (add [[subscription]] to your config; see docs/SUBSCRIPTIONS.md)"
                );
            } else {
                for r in rows {
                    let s = |k: &str| r[k].as_str().unwrap_or_default().to_string();
                    let err = match s("last_error") {
                        e if e.is_empty() => String::new(),
                        e => format!("  ! {e}"),
                    };
                    println!(
                        "{:<20} {:<7} {:<8} {:<5} every {:>4}s  {}  events {}{}",
                        s("id"),
                        s("kind"),
                        s("state"),
                        s("origin"),
                        r["every_secs"],
                        s("watch"),
                        r["events_total"],
                        err
                    );
                }
            }
        }
        SubCmd::Pause { id } => {
            find(&id)?;
            w.db.set_sub_paused(&id, true)?;
            println!("{id}: paused (a running app picks it up at its next tick)");
        }
        SubCmd::Resume { id } => {
            find(&id)?;
            w.db.set_sub_paused(&id, false)?;
            println!("{id}: resumed");
        }
        SubCmd::Check { id } => {
            let sub = find(&id)?;
            #[cfg(feature = "plugins")]
            if sub.kind == "plugin" {
                crate::plugin::start_for_check(&w);
            }
            let host = w.db.sub_host(now())?;
            let evs: Vec<NewEvent> = tick(&w.db, &host, &sub, &live(&w), now())
                .await
                .map_err(|e| anyhow::anyhow!(e))?
                .into_iter()
                .map(crate::source::redacted)
                .collect();
            if evs.is_empty() {
                let r = w.db.sub(&id)?;
                println!(
                    "{id}: nothing new{}",
                    if r.last_error.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", r.last_error)
                    }
                );
            }
            for e in &evs {
                println!("{}  {}", e.kind, summary(&e.kind, &e.data));
            }
            record(&w, &sub, evs).await;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        outs: Mutex<Vec<PollOut>>,
        calls: Mutex<u32>,
    }
    impl Fake {
        fn new(outs: Vec<PollOut>) -> Self {
            Self {
                outs: Mutex::new(outs),
                calls: Mutex::new(0),
            }
        }
        fn calls(&self) -> u32 {
            *self.calls.lock().unwrap()
        }
    }
    #[async_trait]
    impl Poller for Fake {
        async fn poll(&self, _: &Subscription, _: &str, _: i64) -> PollOut {
            *self.calls.lock().unwrap() += 1;
            self.outs.lock().unwrap().remove(0)
        }
    }
    fn out(kinds: &[&str], err: &[&str], ran: bool) -> PollOut {
        PollOut {
            events: kinds
                .iter()
                .map(|k| Emitted {
                    kind: k.to_string(),
                    data: json!({"sub": "s"}),
                })
                .collect(),
            cursor: r#"{"c":1}"#.into(),
            errors: err.iter().map(|s| s.to_string()).collect(),
            ran,
            cost: None,
            items: vec![],
        }
    }
    fn sub(toml: &str) -> Subscription {
        toml::from_str(toml).unwrap()
    }
    fn kinds(v: &[NewEvent]) -> Vec<&str> {
        v.iter().map(|e| e.kind.as_str()).collect()
    }
    const DAY: i64 = 1_796_256_000;

    #[tokio::test]
    async fn records_events_cursor_and_error_changes() {
        let db = Db::open_in_memory().unwrap();
        let host = db.sub_host(1).unwrap();
        let s = sub("id='s'\nkind='github'\nrepos=['a/b']");
        let f = Fake::new(vec![
            out(&["gh.label_added"], &[], false),
            out(&[], &["a/b: HTTP 502"], false),
            out(&[], &["a/b: HTTP 502"], false),
            out(&["gh.comment"], &[], false),
        ]);
        let t = |n| tick(&db, &host, &s, &f, n);
        let a = t(10).await.unwrap();
        assert_eq!(kinds(&a), ["gh.label_added"]);
        assert_eq!(a[0].session_id, host);
        assert_eq!(kinds(&t(11).await.unwrap()), ["sub.failed"]);
        assert!(t(12).await.unwrap().is_empty(), "same error: quiet");
        assert_eq!(
            kinds(&t(13).await.unwrap()),
            ["sub.recovered", "gh.comment"]
        );
        let r = db.sub("s").unwrap();
        assert_eq!(
            (r.cursor.as_str(), r.events_total, r.last_run),
            (r#"{"c":1}"#, 2, Some(13))
        );
    }

    #[tokio::test]
    async fn run_cost_is_kept_in_the_ledger() {
        let db = Db::open_in_memory().unwrap();
        let host = db.sub_host(1).unwrap();
        let s = sub("id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'");
        let mut o = out(&[], &[], true);
        o.cost = Some(RunCost {
            usd: Some(0.0012),
            tokens: None,
        });
        let f = Fake::new(vec![o]);
        tick(&db, &host, &s, &f, DAY).await.unwrap();
        let day = connector::utc_day(DAY);
        let a = db
            .usage_agg(neil_storage::UsageGroup::Owner, &day, &day)
            .unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!((a[0].key.as_str(), a[0].usd_actual), ("s", Some(0.0012)));
        assert_eq!(a[0].input, 0);
    }

    #[tokio::test]
    async fn error_text_is_masked_before_it_is_stored() {
        let secret = "sk-subscribe-test-0123456789abcdef";
        neil_runner::register_secret(secret);
        let db = Db::open_in_memory().unwrap();
        let host = db.sub_host(1).unwrap();
        let s = sub("id='s'\nkind='github'\nrepos=['a/b']");
        let msg = format!("boom {secret}");
        let f = Fake::new(vec![out(&[], &[msg.as_str()], false)]);
        let evs = tick(&db, &host, &s, &f, 5).await.unwrap();
        assert!(!evs[0].data.to_string().contains(secret));
        assert!(!db.sub("s").unwrap().last_error.contains(secret));
    }

    #[tokio::test]
    async fn paused_subscription_does_not_poll() {
        let db = Db::open_in_memory().unwrap();
        let host = db.sub_host(1).unwrap();
        db.set_sub_paused("s", true).unwrap();
        let s = sub("id='s'\nkind='github'\nrepos=['a/b']");
        let f = Fake::new(vec![]);
        assert!(tick(&db, &host, &s, &f, 5).await.unwrap().is_empty());
        assert_eq!(f.calls(), 0);
    }

    #[tokio::test]
    async fn claude_budget_stops_runs_until_next_day() {
        let db = Db::open_in_memory().unwrap();
        let host = db.sub_host(1).unwrap();
        let s = sub("id='s'\nkind='claude'\nconnector='slack'\ntarget='#x'\nmax_runs_per_day=2");
        let f = Fake::new((0..4).map(|_| out(&[], &[], true)).collect());
        for i in 0..2 {
            tick(&db, &host, &s, &f, DAY + i).await.unwrap();
        }
        assert_eq!(
            kinds(&tick(&db, &host, &s, &f, DAY + 5).await.unwrap()),
            ["sub.budget_exhausted"]
        );
        assert!(tick(&db, &host, &s, &f, DAY + 6).await.unwrap().is_empty());
        assert_eq!(f.calls(), 2);
        // next UTC day: runs again, and no "recovered" for the budget pause
        assert!(
            tick(&db, &host, &s, &f, DAY + 86_400)
                .await
                .unwrap()
                .is_empty()
        );
        assert_eq!(f.calls(), 3);
        assert_eq!(db.sub("s").unwrap().runs_today, 1);
    }

    fn pout(cursor: Option<&str>, evs: &[(&str, &str)]) -> neil_plugin::PollOut {
        neil_plugin::PollOut {
            cursor: cursor.map(Into::into),
            events: evs
                .iter()
                .map(|(k, d)| (k.to_string(), d.to_string()))
                .collect(),
        }
    }

    #[test]
    fn plugin_first_poll_is_a_baseline_then_events_flow() {
        let s = sub("id='p'\nkind='plugin'\nplugin='fx'");
        let first = plugin_out(
            &s,
            PluginCursor::default(),
            "",
            Ok(Some(pout(Some("7"), &[("fx.issue", r#"{"n":1}"#)]))),
        );
        assert!(first.events.is_empty(), "baseline drops events");
        assert_eq!(first.cursor, r#"{"c":"7","init":true}"#);
        let cur: PluginCursor = serde_json::from_str(&first.cursor).unwrap();
        let next = plugin_out(
            &s,
            cur,
            &first.cursor,
            Ok(Some(pout(
                None,
                &[("fx.issue", r#"{"n":2}"#), ("fx.issue", "nope")],
            ))),
        );
        assert_eq!(next.events.len(), 1, "invalid JSON dropped");
        assert_eq!(next.events[0].data, json!({"n":2,"sub":"p","plugin":"fx"}));
        assert_eq!(
            next.cursor, r#"{"c":"7","init":true}"#,
            "None keeps the cursor"
        );
    }

    #[test]
    fn plugin_failure_or_too_soon_keeps_the_cursor() {
        let s = sub("id='p'\nkind='plugin'\nplugin='fx'");
        let raw = r#"{"c":"7","init":true}"#;
        let cur = || serde_json::from_str::<PluginCursor>(raw).unwrap();
        let f = plugin_out(&s, cur(), raw, Err("boom".into()));
        assert_eq!(
            (f.cursor.as_str(), f.errors.len(), f.events.len()),
            (raw, 1, 0)
        );
        let t = plugin_out(&s, cur(), raw, Ok(None));
        assert_eq!((t.cursor.as_str(), t.errors.len()), (raw, 0));
    }

    #[test]
    fn plugin_event_flood_is_capped() {
        let s = sub("id='p'\nkind='plugin'\nplugin='fx'");
        let many: Vec<(&str, &str)> = (0..150).map(|_| ("fx.issue", "{}")).collect();
        let raw = r#"{"init":true}"#;
        let o = plugin_out(
            &s,
            serde_json::from_str(raw).unwrap(),
            raw,
            Ok(Some(pout(None, &many))),
        );
        assert_eq!(
            (o.events.len(), o.errors.len()),
            (neil_subscribe::plugin::MAX_EVENTS, 1)
        );
    }

    #[test]
    fn repo_subscription_file_is_ignored_and_named() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join(".git")).unwrap();
        assert!(repo_file_warning(Some(t.path()), None).is_none());
        std::fs::create_dir_all(t.path().join(".neil")).unwrap();
        std::fs::write(
            t.path().join(".neil/subscriptions.toml"),
            "[[subscription]]\nid='g'\nkind='github'\nrepos=['r/r']\n",
        )
        .unwrap();
        let w = repo_file_warning(Some(t.path()), Some(Path::new("/h/.config/neil/neil.toml")))
            .unwrap();
        assert!(w.contains("subscriptions.toml"), "{w}");
        assert!(w.contains("may not add subscriptions"), "{w}");
        assert!(w.contains("/h/.config/neil/neil.toml"), "{w}");
    }

    #[test]
    fn summaries_are_one_short_line() {
        let d = json!({"repo": "acme/api", "number": 7, "label": "deploy", "actor": "octo"});
        assert_eq!(
            summary("gh.label_added", &d),
            "acme/api#7: label added `deploy` by octo"
        );
        let m = json!({"author": "Ann", "target": "#deploys", "text": "ship it"});
        assert_eq!(summary("claude.message", &m), "Ann in #deploys: ship it");
    }

    /// A real v2 plugin (fixture), a mock transport and a keychain-free secret store,
    /// driven through `tick`: baseline, then events, redaction, cursor and Feed data.
    #[cfg(feature = "plugin-compile")]
    #[tokio::test]
    async fn plugin_subscription_polls_through_the_host() {
        use neil_plugin::{
            Registry,
            broker::{SecretStore, Transport, TransportError, WireRequest, WireResponse},
            host::{HostConfig, PluginHost},
        };
        struct Net;
        impl Transport for Net {
            fn send(
                &self,
                r: WireRequest,
                _: Duration,
                _: usize,
            ) -> Result<WireResponse, TransportError> {
                let since = r.url.query().unwrap_or_default();
                let body = if since.ends_with("=0") {
                    "7\nalpha\nbeta"
                } else {
                    "9\ngamma"
                };
                Ok(WireResponse {
                    status: 200,
                    headers: vec![],
                    body: body.as_bytes().to_vec(),
                })
            }
        }
        struct Keys;
        impl SecretStore for Keys {
            fn get(&self, _: &str) -> Option<String> {
                Some("tok-0123456789abcdef".into())
            }
        }
        struct Via;
        #[async_trait]
        impl Poller for Via {
            async fn poll(&self, s: &Subscription, c: &str, _: i64) -> PollOut {
                poll_plugin(s, c).await
            }
        }
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(
            src.join("plugin.toml"),
            "name = \"fx2\"\nversion = \"1\"\napi = 2\n\
             capabilities = [\"http\", \"poll\", \"emit-events\", \"kv\"]\n\
             [http]\nhosts = [\"api.example.com\"]\n\
             [[secret]]\nname = \"tracker\"\nheader = \"Authorization\"\nkeychain = \"fx2-token\"\n\
             [poll]\nevery_secs = 60\n\
             [[emits]]\nkind = \"fx2.issue\"\nlabel = \"Issue\"\n",
        )
        .unwrap();
        std::fs::write(
            src.join("plugin.wasm"),
            include_bytes!("../../../crates/neil-plugin/tests/fixtures/test-plugin-v2.wasm"),
        )
        .unwrap();
        let reg = Registry::open(t.path().join("plugins"));
        reg.install(&src).unwrap();
        reg.enable(
            "fx2",
            &neil_plugin::capability::parse_list("http,poll,emit-events,kv").unwrap(),
        )
        .unwrap();
        let cfg = HostConfig {
            transport: Some(Arc::new(Net)),
            secrets: Some(Arc::new(Keys)),
            min_poll_interval: Duration::ZERO,
            ..HostConfig::default()
        };
        let (host, _fx, errs) = PluginHost::start(reg.loadable().0, cfg);
        assert!(errs.is_empty(), "{errs:?}");
        let _host_guard = crate::plugin::set_host_for_test(Arc::new(host));

        let db = Db::open_in_memory().unwrap();
        let hostsess = db.sub_host(1).unwrap();
        let s = sub("id='p'\nkind='plugin'\nplugin='fx2'");
        assert!(tick(&db, &hostsess, &s, &Via, 10).await.unwrap().is_empty());
        assert_eq!(db.sub("p").unwrap().cursor, r#"{"c":"7","init":true}"#);
        let evs = tick(&db, &hostsess, &s, &Via, 20).await.unwrap();
        assert_eq!(kinds(&evs), ["fx2.issue"]);
        assert_eq!(evs[0].data["plugin"], "fx2");
        assert_eq!(db.sub("p").unwrap().cursor, r#"{"c":"9","init":true}"#);
        // An unknown plugin is an error event, once.
        let bad = sub("id='q'\nkind='plugin'\nplugin='nope'");
        let e = tick(&db, &hostsess, &bad, &Via, 30).await.unwrap();
        assert_eq!(kinds(&e), ["sub.failed"]);
    }

    /// The demo plugin `acme-tracker` (no network, no secret): install, enable,
    /// subscribe, and its issues become Feed events. No network.
    #[cfg(feature = "plugin-compile")]
    #[tokio::test]
    async fn demo_plugin_feeds_the_feed() {
        use neil_plugin::{
            Registry,
            host::{HostConfig, PluginHost},
        };
        struct Via;
        #[async_trait]
        impl Poller for Via {
            async fn poll(&self, s: &Subscription, c: &str, _: i64) -> PollOut {
                poll_plugin(s, c).await
            }
        }
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::copy(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../examples/plugins/acme-tracker/plugin.toml"
            ),
            src.join("plugin.toml"),
        )
        .unwrap();
        std::fs::write(
            src.join("plugin.wasm"),
            include_bytes!("../../../crates/neil-plugin/tests/fixtures/acme-tracker.wasm"),
        )
        .unwrap();
        let reg = Registry::open(t.path().join("plugins"));
        reg.install(&src).unwrap();
        reg.enable(
            "acme-tracker",
            &neil_plugin::capability::parse_list("poll,emit-events,kv,activities").unwrap(),
        )
        .unwrap();
        let cfg = HostConfig {
            min_poll_interval: Duration::ZERO,
            ..HostConfig::default()
        };
        let (host, _fx, errs) = PluginHost::start(reg.loadable().0, cfg);
        assert!(errs.is_empty(), "{errs:?}");
        let _host_guard = crate::plugin::set_host_for_test(Arc::new(host));
        let db = Db::open_in_memory().unwrap();
        let hostsess = db.sub_host(1).unwrap();
        // An external row of ticket T-2, added as `a e` does.
        use crate::plan::PlanExecutor;
        let p = db.project_create("widgets", "", None, &[], 1).unwrap();
        let mut x = crate::projects_cmd::DbExecutor::new(&db, vec![]);
        x.project = Some(p);
        x.exec(&neil_core::plan::Step::AddItem {
            item: "ext".into(),
            key: "acme-tracker.ticket#T-2".into(),
            title: "widgets: update docs for v2".into(),
            repo: None,
            spec: Some(
                json!({"plugin": "acme-tracker", "kind": "acme-tracker.ticket", "id": "T-2"}),
            ),
        })
        .unwrap();
        let s = sub("id='a'\nkind='plugin'\nplugin='acme-tracker'");
        // A new item state says so on the bus (the lane reloads on it), and nothing else.
        let first = tick(&db, &hostsess, &s, &Via, 10).await.unwrap();
        assert_eq!(kinds(&first), [EXT_STATE], "baseline");
        // Item states count from the baseline on, stored on the row, never in the Feed.
        let row = (db.activity_by_key(
            neil_core::project::ActivityKind::Ext,
            "acme-tracker.ticket#T-2",
        ))
        .unwrap()
        .unwrap();
        let st = db.activity_state(row.id).unwrap().unwrap();
        assert_eq!(st.state, neil_core::kind::State::Waiting);
        assert!(st.needs);
        assert_eq!(
            st.url.as_deref(),
            Some("https://tracker.example/acme/widgets/2")
        );
        let evs = tick(&db, &hostsess, &s, &Via, 20).await.unwrap();
        // The states did not change since the first poll: no bus event.
        assert_eq!(kinds(&evs), ["acme-tracker.issue", "acme-tracker.issue"]);
        assert_eq!(evs[0].data["title"], "widgets: crash on empty input");
        assert_eq!(evs[1].data["plugin"], "acme-tracker");
        // Third poll: nothing left in the fixture.
        assert!(tick(&db, &hostsess, &s, &Via, 30).await.unwrap().is_empty());
    }

    #[test]
    fn the_suspended_row_names_the_plugin_and_the_way_out() {
        let t = crate::plugin::suspended_text("acme-tracker");
        assert!(
            t.contains("acme-tracker is suspended") && t.contains("restart neil"),
            "{t}"
        );
    }
}
