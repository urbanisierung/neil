//! Ledger: the ingestion of Claude transcripts into `usage_day` (plan 3
//! §4.2), the data the view and `neil ledger` read, and the daily budget warning (D11).
//!
//! Only token counters are read from a transcript (the parser has no content field). The
//! pass runs off the UI thread: once at start, every 60 s for running local sessions, and
//! when a session ends.
use neil_core::SessionId;
use neil_core::config::Config;
use neil_core::ledger::{parse::day_string, paths};
use neil_core::sort::Gather;
use neil_runner::Redactor;
use neil_storage::{Db, Ingest, SessionFilter, SessionRow, SessionStatus};
use neil_ui::views::ledger::Data;
use neil_ui::views::ledger::model::{Result as Res, SessionMeta, UsageRow};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// The `ui_kv` key holding the local day the budget warning was last sent.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub const WARNED_KEY: &str = "ledger.warned_day";

/// Seconds east of UTC now (0 when the platform cannot tell).
pub fn local_offset() -> i32 {
    time::OffsetDateTime::now_local()
        .map(|t| t.offset().whole_seconds())
        .unwrap_or(0)
}

pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// The Claude config dir of a profile: its `CLAUDE_CONFIG_DIR`, else `<its HOME>/.claude`.
pub(crate) fn config_dir_of(
    cfg: &Config,
    profile: &str,
    real_home: Option<&std::path::Path>,
) -> Option<PathBuf> {
    let p = neil_core::config::profile(cfg, profile)?;
    let env = p.launch_env(real_home);
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| PathBuf::from(v))
    };
    if let Some(d) = get("CLAUDE_CONFIG_DIR").filter(|d| !d.as_os_str().is_empty()) {
        return Some(d);
    }
    let h = get("HOME").or_else(|| real_home.map(Into::into))?;
    Some(paths::config_dir(None, &h))
}

/// Longest stored first-prompt snippet.
pub const SNIPPET_MAX: usize = 200;

/// The snippet to store from the raw first prompt: secrets, e-mails and URL credentials
/// masked first, then whitespace folded and the text cut. Empty when nothing is left.
pub fn snippet(red: &Redactor, raw: &str) -> String {
    red.redact_private(raw)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(SNIPPET_MAX)
        .collect()
}

/// Store the snippet of a session's first prompt once (a no-op when one exists). `raw` is read
/// lazily, so a session with a snippet costs no file read.
pub fn store_snippet(
    db: &Db,
    red: &Redactor,
    id: &SessionId,
    now: i64,
    raw: impl FnOnce() -> Option<String>,
) {
    if db.session_prompt(id.as_str()).ok().flatten().is_some() {
        return;
    }
    if let Some(t) = raw().map(|r| snippet(red, &r)).filter(|t| !t.is_empty()) {
        let _ = db.put_session_prompt(id.as_str(), &t, now);
    }
}

fn paths_first_prompt(f: std::fs::File) -> Option<String> {
    neil_core::ledger::parse::first_prompt(std::io::BufReader::new(f))
}

/// Read the transcripts of one local Claude session into the ledger.
fn ingest_one(
    db: &Db,
    cfg: &Config,
    s: &SessionRow,
    offset: i32,
    now: i64,
    home: Option<&std::path::Path>,
) -> bool {
    if s.location != "local" || s.agent != "claude" {
        return false;
    }
    let (Some(cwd), Some(dir)) = (s.work_dir.as_deref(), config_dir_of(cfg, &s.profile, home))
    else {
        return false;
    };
    let resume = db
        .resume_info(&s.id)
        .ok()
        .flatten()
        .map(|r| r.claude_session_id)
        .filter(|r| !r.is_empty());
    let files = paths::transcript_files(&dir, cwd, s.id.as_str(), resume.as_deref());
    // The first prompt is kept once, as a short redacted snippet, for naming and grouping.
    store_snippet(db, &Redactor::default(), &s.id, now, || {
        let f = std::fs::File::open(&files.first()?.path).ok()?;
        paths_first_prompt(f)
    });
    match db.ingest_session_usage_for(Some(&s.profile), s.id.as_str(), &files, offset, now) {
        Ok(Ingest::Updated { .. }) => true,
        Ok(_) => false,
        Err(e) => {
            tracing::warn!(error = %e, "ledger: transcript not read");
            false
        }
    }
}

/// Which sessions a pass reads.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub enum Scope<'a> {
    All,
    /// Sessions that are running now.
    Running,
    One(&'a str),
}

/// One ingestion pass. Returns whether any session's rows changed. Idempotent: files whose
/// `(size, mtime)` did not change are not read again.
pub fn ingest_pass(
    db: &Db,
    cfg: &Config,
    scope: Scope<'_>,
    offset: i32,
    now: i64,
    home: Option<&std::path::Path>,
) -> bool {
    let Ok(sessions) = db.list_sessions(SessionFilter {
        include_archived: true,
        parent: None,
    }) else {
        return false;
    };
    let mut changed = false;
    for s in &sessions {
        let want = match &scope {
            Scope::All => true,
            Scope::Running => matches!(s.status, SessionStatus::Running | SessionStatus::Spawning),
            Scope::One(id) => s.id.as_str() == *id,
        };
        if want {
            changed |= ingest_one(db, cfg, s, offset, now, home);
        }
    }
    changed
}

/// The budget warning. When `[ledger] daily_warn_usd` is set and today's estimate plus the
/// cost runs reported passes it, `send` is called once per local day (`ui_kv`
/// `ledger.warned_day`). The text holds numbers only. `send` returns whether the user was
/// shown the notification; only then is the day marked.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn budget_check(
    db: &Db,
    cfg: &Config,
    offset: i32,
    now: i64,
    send: &dyn Fn(&str, &str) -> bool,
) -> bool {
    let Some(limit) = cfg.ledger.daily_warn_usd else {
        return false;
    };
    let Some(today) = day_string(now, offset) else {
        return false;
    };
    if db.ui_kv_get(WARNED_KEY).ok().flatten().as_deref() == Some(today.as_str()) {
        return false;
    }
    let d = collect(db, cfg, offset, now);
    let r = neil_ui::views::ledger::model::report(
        &d,
        &(today.clone(), today.clone()),
        neil_ui::views::ledger::model::By::Day,
    );
    let spent = r.est + r.actual.unwrap_or(0.0);
    if spent <= limit {
        return false;
    }
    let body = format!("Today: about ${spent:.2} of ${limit:.2}. Estimate plus reported cost.");
    if send("Daily budget passed", &body) {
        let _ = db.ui_kv_set(WARNED_KEY, &today);
        return true;
    }
    false
}

/// Stored usage, session facts and prices, as the view and the CLI read them.
pub fn collect(db: &Db, cfg: &Config, offset: i32, now: i64) -> Data {
    collect_scoped(db, cfg, offset, now, None)
}

/// [`collect`] without the sessions `scope` hides (their metas and their usage rows).
pub fn collect_scoped(
    db: &Db,
    cfg: &Config,
    offset: i32,
    now: i64,
    scope: Option<&neil_core::scope_filter::ScopeFilter>,
) -> Data {
    let rows = db
        .usage_rows("0000-00-00", "9999-99-99")
        .unwrap_or_default()
        .into_iter()
        .map(|r| UsageRow {
            owner_kind: r.owner_kind,
            owner_id: r.owner_id,
            day: r.day,
            model: r.model,
            sidechain: r.sidechain,
            tokens: neil_core::ledger::Tokens {
                input: r.input,
                output: r.output,
                cache_read: r.cache_read,
                cache_write_5m: r.cache_write_5m,
                cache_write_1h: r.cache_write_1h,
            },
            messages: r.messages,
            usd_actual: r.usd_actual,
        })
        .collect();
    let files = db.usage_files().unwrap_or_default();
    let partial: std::collections::BTreeSet<&str> = files
        .iter()
        .filter(|f| f.coverage == "partial")
        .map(|f| f.session_id.as_str())
        .collect();
    let mut sessions = db
        .list_sessions(SessionFilter {
            include_archived: true,
            parent: None,
        })
        .unwrap_or_default();
    let mut rows: Vec<UsageRow> = rows;
    if let Some(scope) = scope.filter(|s| !s.is_noop()) {
        let hidden: std::collections::HashSet<String> = sessions
            .iter()
            .filter(|s| !scope.visible_at(&s.profile, &s.location, s.repo.as_deref()))
            .map(|s| s.id.as_str().to_string())
            .collect();
        sessions.retain(|s| !hidden.contains(s.id.as_str()));
        rows.retain(|r| !(r.owner_kind == "session" && hidden.contains(&r.owner_id)));
    }
    let metas = sessions
        .iter()
        .map(|s| SessionMeta {
            id: s.id.clone(),
            title: s.title.clone(),
            repo: s.repo.clone(),
            profile: s.profile.clone(),
            location: s.location.clone(),
            agent: s.agent.clone(),
            created_day: day_string(s.created_at, offset).unwrap_or_default(),
            partial: partial.contains(s.id.as_str()),
            result: result_of(db, s),
        })
        .collect();
    let subs: BTreeMap<String, String> = cfg
        .subscription
        .iter()
        .map(|s| (s.id.clone(), s.id.clone()))
        .gather();
    let prices = cfg
        .ledger
        .prices
        .iter()
        .map(|(k, p)| {
            (
                k.clone(),
                neil_core::ledger::prices::Price {
                    input: p.input,
                    output: p.output,
                    cache_read: p.cache_read,
                    cache_write_5m: p.cache_write_5m,
                    cache_write_1h: p.cache_write_1h,
                },
            )
        })
        .collect();
    Data {
        rows,
        sessions: metas,
        subs,
        prices,
        show_usd: cfg.ledger.show_usd,
        today: day_string(now, offset).unwrap_or_default(),
        skipped: files.iter().map(|f| f.skipped).sum(),
        unreadable: unreadable(cfg, &sessions),
        limits: Default::default(),
        charts: vec![],
    }
}

fn result_of(db: &Db, s: &SessionRow) -> Res {
    let prs = db.prs_for(&s.id).unwrap_or_default();
    if prs.iter().any(|p| p.stage == "merged") {
        Res::Merged
    } else if prs.iter().any(|p| p.stage != "closed") {
        Res::PrOpen
    } else if !prs.is_empty() {
        Res::PrClosed
    } else if matches!(
        s.status,
        SessionStatus::Exited
            | SessionStatus::Failed
            | SessionStatus::Terminated
            | SessionStatus::Archived
    ) {
        Res::NoPr
    } else {
        Res::Active
    }
}

/// Profiles whose transcript folder exists but cannot be read.
fn unreadable(cfg: &Config, sessions: &[SessionRow]) -> Vec<(String, String)> {
    let home = home();
    let mut out: Vec<(String, String)> = vec![];
    for s in sessions
        .iter()
        .filter(|s| s.location == "local" && s.agent == "claude")
    {
        if out.iter().any(|(p, _)| *p == s.profile) {
            continue;
        }
        let Some(dir) = config_dir_of(cfg, &s.profile, home.as_deref()) else {
            continue;
        };
        let projects = dir.join("projects");
        if let Err(e) = std::fs::read_dir(&projects)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            out.push((s.profile.clone(), projects.to_string_lossy().into_owned()));
        }
    }
    out
}

// ---- `neil ledger` ----------------------------------------------------------------------------

use crate::cli::LedgerArgs;
use neil_ui::views::ledger::model::{
    By, Line, Report, Usd, fmt_tokens, report, show_tokens, show_usd,
};
use neil_ui::views::ledger::period::{Period, Size};
use serde_json::{Value, json};

fn r6(v: f64) -> f64 {
    (v * 1e6).round() / 1e6
}

fn tokens_json(t: &neil_core::ledger::Tokens) -> Value {
    json!({
        "input": t.input, "output": t.output, "cache_read": t.cache_read,
        "cache_write_5m": t.cache_write_5m, "cache_write_1h": t.cache_write_1h,
    })
}

fn usd_json(u: Usd) -> Value {
    match u {
        Usd::None => json!({"estimate": null, "priced": "none"}),
        Usd::Known(v) => json!({"estimate": r6(v), "priced": "all"}),
        Usd::Partial(v) => json!({"estimate": r6(v), "priced": "some"}),
        Usd::Unknown => json!({"estimate": null, "priced": "unknown"}),
    }
}

fn line_json(l: &Line) -> Value {
    let mut v = json!({
        "key": l.key,
        "label": l.label,
        "tokens": tokens_json(&l.tokens),
        "messages": l.messages,
        "usd": usd_json(l.usd),
        "usd_actual": l.actual.map(r6),
        "coverage": if l.no_data { "none" } else if l.partial { "partial" } else { "full" },
    });
    let o = v.as_object_mut().expect("object");
    if let Some(s) = &l.session {
        o.insert("session".into(), json!(s.as_str()));
    }
    if !l.result.label().is_empty() {
        o.insert("result".into(), json!(l.result.label()));
    }
    if let Some(s) = &l.sub {
        o.insert(
            "sub_agents".into(),
            json!({"messages": s.messages, "tokens": tokens_json(&s.tokens), "usd": usd_json(s.usd)}),
        );
    }
    if !l.children.is_empty() {
        o.insert(
            "sessions".into(),
            Value::Array(l.children.iter().map(line_json).collect()),
        );
    }
    v
}

/// The report as JSON. `usd_actual` (what runs reported) is never part of `usd.estimate`.
pub fn to_json(d: &Data, p: &Period, by: By, r: &Report) -> Value {
    let (from, to) = p.range(&d.today);
    json!({
        "period": {"size": p.size.name(), "from": if p.size == Size::All { Value::Null } else { json!(from) }, "to": if p.size == Size::All { Value::Null } else { json!(to) }},
        "by": by.name(),
        "estimate_note": format!("API-equivalent estimate, prices as of {}", neil_core::ledger::prices::AS_OF),
        "lines": r.lines.iter().map(line_json).collect::<Vec<_>>(),
        "total": {
            "tokens": tokens_json(&r.tokens),
            "usd_estimate": r6(r.est),
            "usd_estimate_complete": !r.est_incomplete,
            "usd_actual": r.actual.map(r6),
            "coverage": if r.partial { "partial" } else { "full" },
        },
        "sessions_without_cost_data": r.without_cost,
        "transcript_lines_skipped": d.skipped,
    })
}

fn text_line(l: &Line, indent: &str) -> String {
    let mut parts = vec![format!("{indent}{}", l.label)];
    if l.no_data {
        parts.push("no cost data".into());
    } else {
        parts.push(show_tokens(&l.tokens, l.partial));
        let u = show_usd(l.usd);
        if !u.is_empty() {
            parts.push(u);
        }
    }
    if let Some(a) = l.actual {
        parts.push(format!(
            "{} reported",
            neil_ui::views::ledger::model::fmt_usd(a)
        ));
    }
    if !l.result.label().is_empty() {
        parts.push(l.result.label().into());
    }
    parts.join("  ")
}

pub fn to_text(d: &Data, p: &Period, by: By, r: &Report) -> String {
    let mut out = format!(
        "Ledger · {} · by {}  (USD: API-equivalent estimate, prices as of {})\n",
        p.label(&d.today),
        by.name(),
        neil_core::ledger::prices::AS_OF
    );
    if r.lines.is_empty() {
        out.push_str("No usage recorded yet. Usage is read from local Claude transcripts after a session's first turn.\n");
        return out;
    }
    for l in &r.lines {
        out.push_str(&text_line(l, ""));
        out.push('\n');
        for c in &l.children {
            out.push_str(&text_line(c, "  "));
            out.push('\n');
        }
        if let Some(s) = &l.sub {
            out.push_str(&format!(
                "  └ sub-agents ({})  {}\n",
                s.messages,
                show_tokens(&s.tokens, false)
            ));
        }
    }
    let t = &r.tokens;
    out.push_str(&format!(
        "TOTAL  {} in · {} out · {} cache",
        fmt_tokens(t.input),
        fmt_tokens(t.output),
        fmt_tokens(t.cache_read + t.cache_write_5m + t.cache_write_1h)
    ));
    if r.est > 0.0 || r.est_incomplete {
        out.push_str(&format!(
            "  ~{} est.{}",
            neil_ui::views::ledger::model::fmt_usd(r.est),
            if r.est_incomplete {
                " (some models unpriced)"
            } else {
                ""
            }
        ));
    }
    if let Some(a) = r.actual {
        out.push_str(&format!(
            " + {} actual",
            neil_ui::views::ledger::model::fmt_usd(a)
        ));
    }
    if r.without_cost > 0 {
        out.push_str(&format!(
            "  ·  {} sessions without cost data",
            r.without_cost
        ));
    }
    out.push('\n');
    out
}

/// Render for the given arguments from already collected data.
pub fn render(d: &Data, a: &LedgerArgs) -> String {
    let p = Period::new(Size::parse(&a.period).unwrap_or_default());
    let by = By::parse(&a.by).unwrap_or(By::Day);
    let r = report(d, &p.range(&d.today), by);
    if a.json {
        let mut s = serde_json::to_string_pretty(&to_json(d, &p, by, &r)).expect("json");
        s.push('\n');
        s
    } else {
        to_text(d, &p, by, &r)
    }
}

/// `neil ledger`: read what changed in the transcripts, then print.
pub fn run(w: &crate::wire::Wire, a: &LedgerArgs) -> anyhow::Result<std::process::ExitCode> {
    let (offset, now) = (local_offset(), now_unix());
    ingest_pass(&w.db, &w.cfg, Scope::All, offset, now, home().as_deref());
    let d = collect(&w.db, &w.cfg, offset, now);
    print!("{}", render(&d, a));
    Ok(std::process::ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::{Light, SessionId};
    use std::cell::Cell;

    fn s1_profile() -> String {
        session("s1", "/", SessionStatus::Exited).profile
    }

    fn session(id: &str, cwd: &str, status: SessionStatus) -> SessionRow {
        SessionRow {
            id: id.parse().unwrap(),
            parent_id: None,
            env_id: "default".into(),
            repo: None,
            title: "t".into(),
            status,
            state: String::new(),
            light: Light::Green,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: 1_796_256_000,
            updated_at: 1_796_256_000,
            archived_at: None,
            profile: "default".into(),
            location: "local".into(),
            work_dir: Some(cwd.into()),
            agent: "claude".into(),
        }
    }

    fn line(id: &str, ts: &str, model: &str, side: bool, input: u64) -> String {
        format!(
            r#"{{"type":"assistant","timestamp":"{ts}","isSidechain":{side},"message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":{input},"output_tokens":10,"cache_read_input_tokens":0,"cache_creation_input_tokens":0}}}}}}"#
        )
    }

    /// A temp claude dir with a main transcript and a sub-agent file for session `s1`.
    fn fixture(dir: &std::path::Path) {
        let cwd = "/work/api";
        let proj = paths::project_dir(dir, cwd);
        std::fs::create_dir_all(proj.join("s1/subagents")).unwrap();
        std::fs::write(
            proj.join("s1.jsonl"),
            format!(
                "{}\n{}\nnot json\n",
                line("m1", "2026-12-03T10:00:00Z", "claude-opus-5-5", false, 1000),
                line("m2", "2026-12-03T10:05:00Z", "claude-opus-5-5", false, 2000)
            ),
        )
        .unwrap();
        std::fs::write(
            proj.join("s1/subagents/agent-a.jsonl"),
            format!(
                "{}\n",
                line("a1", "2026-12-03T10:06:00Z", "claude-haiku-5-5", true, 500)
            ),
        )
        .unwrap();
    }

    fn cfg_with_dir(dir: &std::path::Path) -> Config {
        let mut c = Config::default();
        c.profiles.insert(
            "default".into(),
            neil_core::config::Profile {
                claude_config_dir: Some(dir.to_string_lossy().into_owned()),
                ..Default::default()
            },
        );
        c
    }

    #[test]
    fn ingestion_writes_rows_once_and_replaces_a_grown_file() {
        let tmp = tempfile::tempdir().unwrap();
        fixture(tmp.path());
        let db = Db::open_in_memory().unwrap();
        db.insert_session(&session("s1", "/work/api", SessionStatus::Exited))
            .unwrap();
        let cfg = cfg_with_dir(tmp.path());
        assert!(ingest_pass(&db, &cfg, Scope::All, 0, 1_796_300_000, None));
        let rows = db.usage_rows("2026-12-03", "2026-12-03").unwrap();
        let main = rows.iter().find(|r| !r.sidechain).unwrap();
        assert_eq!((main.input, main.messages), (3000, 2));
        let side = rows.iter().find(|r| r.sidechain).unwrap();
        assert_eq!((side.model.as_str(), side.input), ("claude-haiku-5-5", 500));
        // Hourly tokens (input + output only matter for forecasts) per profile.
        let hours = db.usage_hours(Some(&s1_profile()), 0, i64::MAX).unwrap();
        assert_eq!(hours.iter().map(|h| h.input).sum::<u64>(), 3500);
        // Unchanged files: nothing is written.
        assert!(!ingest_pass(&db, &cfg, Scope::All, 0, 1_796_300_100, None));
        assert_eq!(db.usage_files().unwrap()[0].parsed_at, 1_796_300_000);
        // A grown file replaces the rows.
        let p = paths::main_path(tmp.path(), "/work/api", "s1");
        let mut f = std::fs::OpenOptions::new().append(true).open(p).unwrap();
        use std::io::Write;
        writeln!(
            f,
            "{}",
            line("m3", "2026-12-03T11:00:00Z", "claude-opus-5-5", false, 4000)
        )
        .unwrap();
        assert!(ingest_pass(&db, &cfg, Scope::All, 0, 1_796_300_200, None));
        let rows = db.usage_rows("2026-12-03", "2026-12-03").unwrap();
        assert_eq!(rows.iter().find(|r| !r.sidechain).unwrap().input, 7000);
        assert_eq!(rows.len(), 2, "replaced, not added");
        let hours = db.usage_hours(Some(&s1_profile()), 0, i64::MAX).unwrap();
        assert_eq!(
            hours.iter().map(|h| h.input).sum::<u64>(),
            7500,
            "rebuilt, not added"
        );
        let _: SessionId = "s1".parse().unwrap();
    }

    #[test]
    fn budget_warns_once_per_local_day_and_never_when_unset() {
        let tmp = tempfile::tempdir().unwrap();
        fixture(tmp.path());
        let db = Db::open_in_memory().unwrap();
        db.insert_session(&session("s1", "/work/api", SessionStatus::Exited))
            .unwrap();
        let mut cfg = cfg_with_dir(tmp.path());
        let now = 1_796_300_000; // 2026-12-03 UTC
        ingest_pass(&db, &cfg, Scope::All, 0, now, None);
        let sent = Cell::new(0);
        let send = |_: &str, body: &str| {
            assert!(
                !body.contains("s1") && !body.contains("/work"),
                "numbers only: {body}"
            );
            sent.set(sent.get() + 1);
            true
        };
        // Unset: never.
        assert!(!budget_check(&db, &cfg, 0, now, &send));
        assert_eq!(sent.get(), 0);
        // Set low: passed once, then not again the same day.
        cfg.ledger.daily_warn_usd = Some(0.0001);
        assert!(budget_check(&db, &cfg, 0, now, &send));
        assert!(!budget_check(&db, &cfg, 0, now + 60, &send));
        assert_eq!(sent.get(), 1);
        // Next day, after new usage that day: warns again.
        assert!(
            !budget_check(&db, &cfg, 0, now + 86_400, &send),
            "no usage that day"
        );
        // A notification the user was not shown does not use up the day.
        let db2 = Db::open_in_memory().unwrap();
        db2.insert_session(&session("s1", "/work/api", SessionStatus::Exited))
            .unwrap();
        ingest_pass(&db2, &cfg, Scope::All, 0, now, None);
        assert!(!budget_check(&db2, &cfg, 0, now, &|_, _| false));
        assert!(budget_check(&db2, &cfg, 0, now, &|_, _| true));
    }

    #[test]
    fn collect_lists_cloud_sessions_without_cost_and_a_reported_cost() {
        let db = Db::open_in_memory().unwrap();
        let mut c = session("c1", "/x", SessionStatus::Running);
        c.location = "cloud".into();
        db.insert_session(&c).unwrap();
        let d = collect(&db, &Config::default(), 0, 1_796_300_000);
        assert_eq!(d.today, "2026-12-03");
        assert!(d.sessions[0].unmeasured());
        assert_eq!(d.sessions[0].created_day, "2026-12-03");
    }

    #[test]
    fn json_by_model_equals_the_golden() {
        let db = Db::open_in_memory().unwrap();
        let row =
            |kind: &str, owner: &str, model: &str, side: bool, input: u64, actual: Option<f64>| {
                neil_storage::UsageDayRow {
                    owner_kind: kind.into(),
                    owner_id: owner.into(),
                    day: "2026-12-03".into(),
                    model: model.into(),
                    sidechain: side,
                    input,
                    output: input / 10,
                    cache_read: input * 2,
                    cache_write_5m: 0,
                    cache_write_1h: 0,
                    messages: 3,
                    usd_actual: actual,
                }
            };
        db.replace_usage(
            "session",
            "s1",
            &[
                row("session", "s1", "claude-opus-5-5", false, 1_000_000, None),
                row("session", "s1", "claude-haiku-5-5", true, 200_000, None),
                row("session", "s1", "mystery-model", false, 5_000, None),
            ],
        )
        .unwrap();
        db.add_usage(&row(
            "subscription",
            "api-prs",
            "claude-haiku-5-5",
            false,
            0,
            Some(0.42),
        ))
        .unwrap();
        let cfg = Config::default();
        let d = collect(&db, &cfg, 0, 1_796_300_000);
        let a = LedgerArgs {
            period: "all".into(),
            by: "model".into(),
            json: true,
        };
        let got = render(&d, &a);
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/golden/ledger_by_model.json"
        );
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(path, &got).unwrap();
        }
        assert_eq!(got, include_str!("../tests/golden/ledger_by_model.json"));
        // By session: the sub-agents show as a sub-row.
        let s = render(
            &d,
            &LedgerArgs {
                by: "session".into(),
                json: false,
                ..a
            },
        );
        assert!(s.contains("sub-agents (3)"), "{s}");
    }
}
