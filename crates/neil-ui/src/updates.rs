//! The Updates drawer (docs/design/updates-panel.md): the newest workflow results and
//! subscription events in one list, an unread count for the top bar, and the workflow results
//! of one session for the inspector. Pure: the GUI maps the rows and runs the outcomes.
//!
//! Every text here came from outside (workflow outputs, subscription payloads). It was
//! redacted when it was loaded and is redacted again here, control characters are dropped,
//! and it is rendered as text. Nothing in it becomes an action: `Enter` goes to a session id
//! the run recorded, or to the Feed.
use crate::keymap::{Action, KeyChord};
use crate::model::{UiState, fmt_age};
use crate::registry::ViewId;
use crate::view::{Tone, clip};
use crate::views::feed;
use neil_core::SessionId;
use neil_runner::Redactor;

/// `ui_kv` key of the workflow read watermark (unix secs of the newest finished run read).
pub const WF_READ_KEY: &str = "updates.wf_read_upto";
/// Most entries the drawer lists (the loader already caps runs at [`MAX_RUNS`]).
pub const MAX_ENTRIES: usize = 100;
/// Runs the loader reads.
pub const MAX_RUNS: usize = 50;
/// Lines and characters of one entry's detail.
pub const DETAIL_LINES: usize = 6;
pub const DETAIL_CHARS: usize = 400;
/// Workflow result cards per session in the inspector.
pub const SESSION_CARDS: usize = 3;
/// Rows the drawer shows at once (it pages around the cursor).
pub const ROWS: usize = 7;

/// One finished or running workflow run, as the app's loader read it from `wf_runs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    pub id: String,
    pub workflow: String,
    /// `palette`, `schedule`, `event`…
    pub trigger: String,
    /// `ok` / `failed` / `running` / `dry-run` / `skipped`.
    pub status: String,
    pub started: i64,
    pub ended: Option<i64>,
    pub error: Option<String>,
    /// The last step's plain outputs as `key: value` lines (redacted by the loader).
    pub summary: String,
    /// Sessions the run's steps started (`session_id` outputs).
    pub sessions: Vec<String>,
    /// The steps of the run, in order, as `wf_steps` recorded them (stage run pane, §6.1).
    pub steps: Vec<RunStep>,
}

/// One step of a run: its id in the workflow file and how it ended (`ok`, `failed`,
/// `running`, `skipped`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunStep {
    pub id: String,
    pub status: String,
}

impl RunResult {
    fn read_at(&self) -> Option<i64> {
        (self.status != "running").then(|| self.ended.unwrap_or(self.started))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Workflows,
    Subscriptions,
    Routines,
    Unread,
}

impl Filter {
    pub fn next(self) -> Self {
        match self {
            Filter::All => Filter::Workflows,
            Filter::Workflows => Filter::Subscriptions,
            Filter::Subscriptions => Filter::Routines,
            Filter::Routines => Filter::Unread,
            Filter::Unread => Filter::All,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "all",
            Filter::Workflows => "workflows",
            Filter::Subscriptions => "subscriptions",
            Filter::Routines => "routines",
            Filter::Unread => "unread",
        }
    }
}

/// Drawer state (process lifetime; the read marks are in `ui_kv`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub open: bool,
    pub choice: usize,
    pub filter: Filter,
    /// Workflow watermark written this run (ahead of the loaded one until the next load).
    pub wf_read: Option<i64>,
    /// Routine watermark written this run (`crate::routines::READ_KEY`).
    pub rt_read: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Workflow,
    Subscription,
    /// A run of a cloud routine (scheduled task), or a routine (`routines` filter).
    Routine,
}

/// One drawer row, ready to render as text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub source: Source,
    /// `wf:<run id>` / `ev:<event id>`: stable key.
    pub key: String,
    pub ts: i64,
    pub ago: String,
    /// `workflow` / the subscription id.
    pub origin: String,
    pub title: String,
    /// `ok`, `failed`, `running`, or the event kind's short name.
    pub verdict: String,
    pub tone: Tone,
    pub detail: String,
    pub unread: bool,
    /// The session `Enter` goes to (a workflow run that started one; a routine run Neil
    /// follows).
    pub session: Option<String>,
    /// A routine run's cloud session id (opened on claude.ai when Neil has no row for it).
    pub cloud: Option<String>,
    /// A routine's trigger id (`o` opens the routine on claude.ai).
    pub trigger: Option<String>,
}

/// Text from outside as the drawer shows it: redacted, no control characters, at most
/// [`DETAIL_LINES`] lines and [`DETAIL_CHARS`] characters.
pub fn plain(red: &Redactor, s: &str) -> String {
    let s = red.redact(s);
    let lines: Vec<String> = s
        .lines()
        .map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>())
        .filter(|l| !l.trim().is_empty())
        .take(DETAIL_LINES)
        .collect();
    clip(&lines.join("\n"), DETAIL_CHARS)
}

fn one_line(red: &Redactor, s: &str, max: usize) -> String {
    clip(&plain(red, s).replace('\n', " "), max)
}

pub fn wf_watermark(st: &UiState) -> i64 {
    st.updates
        .wf_read
        .unwrap_or(0)
        .max(st.hub.data.feed.wf_read_upto)
}

fn run_unread(st: &UiState, r: &RunResult) -> bool {
    r.read_at().is_some_and(|t| t > wf_watermark(st))
}

fn tone(status: &str) -> Tone {
    match status {
        "ok" => Tone::Good,
        "failed" => Tone::Attention,
        "running" => Tone::You,
        _ => Tone::Neutral,
    }
}

fn run_entry(st: &UiState, red: &Redactor, r: &RunResult, now: i64) -> Entry {
    let ts = r.ended.unwrap_or(r.started);
    let detail = match (&r.error, r.summary.is_empty()) {
        (Some(e), _) if !e.is_empty() => plain(red, e),
        (_, false) => plain(red, &r.summary),
        _ if r.status == "running" => "running…".into(),
        _ => String::new(),
    };
    Entry {
        source: Source::Workflow,
        key: format!("wf:{}", r.id),
        ts,
        ago: fmt_age((now - ts).max(0) as u64),
        origin: format!("workflow · {}", one_line(red, &r.trigger, 16)),
        title: one_line(red, &r.workflow, 60),
        verdict: one_line(red, &r.status, 12),
        tone: tone(&r.status),
        detail,
        unread: run_unread(st, r),
        session: r.sessions.first().cloned(),
        cloud: None,
        trigger: None,
    }
}

fn event_entry(st: &UiState, red: &Redactor, e: &feed::Event, now: i64) -> Entry {
    let (verdict, tone) = match e.kind.as_str() {
        "sub.failed" => ("failed".to_string(), Tone::Attention),
        "sub.budget_exhausted" => ("limit".to_string(), Tone::Warn),
        "sub.recovered" => ("recovered".to_string(), Tone::Good),
        k => (
            k.rsplit('.').next().unwrap_or(k).replace('_', " "),
            Tone::Neutral,
        ),
    };
    Entry {
        source: Source::Subscription,
        key: format!("ev:{}", e.id),
        ts: e.ts,
        ago: fmt_age((now - e.ts).max(0) as u64),
        origin: one_line(red, &e.sub, 28),
        title: one_line(red, &e.title, 60),
        verdict: clip(&verdict, 14),
        tone,
        detail: plain(red, &e.detail),
        unread: feed::is_unread(st, e),
        session: None,
        cloud: None,
        trigger: None,
    }
}

/// Every entry, newest first, capped at [`MAX_ENTRIES`], before the filter.
pub fn all(st: &UiState, now: i64) -> Vec<Entry> {
    let red = Redactor::default();
    let d = &st.hub.data.feed;
    let mut v: Vec<Entry> = d
        .runs
        .iter()
        .take(MAX_RUNS)
        .map(|r| run_entry(st, &red, r, now))
        .chain(
            d.events
                .iter()
                .take(MAX_ENTRIES)
                .map(|e| event_entry(st, &red, e, now)),
        )
        .chain(crate::routines::run_entries(st, now))
        .collect();
    v.sort_by(|a, b| b.ts.cmp(&a.ts).then_with(|| b.key.cmp(&a.key)));
    v.truncate(MAX_ENTRIES);
    v
}

pub fn entries(st: &UiState, now: i64) -> Vec<Entry> {
    let f = st.updates.filter;
    if f == Filter::Routines {
        return crate::routines::routine_entries(st, now);
    }
    all(st, now)
        .into_iter()
        .filter(|e| match f {
            Filter::All => true,
            Filter::Workflows => e.source == Source::Workflow,
            Filter::Subscriptions => e.source == Source::Subscription,
            Filter::Routines => e.source == Source::Routine,
            Filter::Unread => e.unread,
        })
        .collect()
}

/// Unread finished runs plus unread subscription events (the top-bar count).
pub fn unread(st: &UiState) -> usize {
    let runs = st
        .hub
        .data
        .feed
        .runs
        .iter()
        .filter(|r| run_unread(st, r))
        .count();
    runs + feed::unread(st) + crate::routines::unread(st)
}

/// Top-bar pill label.
pub fn pill_label(st: &UiState) -> String {
    match unread(st) {
        0 => "updates".into(),
        n => format!("updates {n}"),
    }
}

/// The drawer as drawn: the visible window of rows around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawerView {
    pub rows: Vec<Entry>,
    /// Index of the cursor row within `rows`.
    pub picked: usize,
    pub start: usize,
    pub total: usize,
    pub unread: usize,
    pub filter: &'static str,
    /// Routines freshness or why they are not available (empty: no cloud login asked).
    pub note: String,
}

pub fn drawer(st: &UiState, now: i64) -> Option<DrawerView> {
    if !st.updates.open {
        return None;
    }
    let all = entries(st, now);
    let total = all.len();
    let at = st.updates.choice.min(total.saturating_sub(1));
    let start = at.saturating_sub(ROWS - 1);
    Some(DrawerView {
        rows: all.into_iter().skip(start).take(ROWS).collect(),
        picked: at - start,
        start,
        total,
        unread: unread(st),
        filter: st.updates.filter.label(),
        note: crate::routines::note(st, now),
    })
}

/// What a drawer key asks of the shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing (or a state change only).
    None,
    /// Write these `ui_kv` pairs (the read marks).
    Kv(Vec<(String, String)>),
    /// Close the drawer and run this action.
    Go(Action),
}

/// `Shift+U` / the pill: open or close.
pub fn toggle(st: &mut UiState) {
    st.updates.open = !st.updates.open;
    st.updates.choice = 0;
}

/// Mark everything read: both watermarks move to the newest entry.
pub fn mark_all_read(st: &mut UiState) -> Vec<(String, String)> {
    let mut kv = vec![];
    let d = &st.hub.data.feed;
    let wf = d.runs.iter().filter_map(RunResult::read_at).max();
    let ev = d.events.iter().map(|e| e.id).max();
    if let Some(t) = wf.filter(|t| *t > wf_watermark(st)) {
        st.updates.wf_read = Some(t);
        kv.push((WF_READ_KEY.to_string(), t.to_string()));
    }
    if let Some(t) = crate::routines::newest(st).filter(|t| *t > crate::routines::watermark(st)) {
        st.updates.rt_read = Some(t);
        kv.push((crate::routines::READ_KEY.to_string(), t.to_string()));
    }
    if let Some(id) = ev.filter(|id| *id > feed::watermark(st)) {
        st.hub.feed.read_upto = Some(id);
        kv.push((feed::READ_KEY.to_string(), id.to_string()));
    }
    kv
}

/// A key while the drawer is open. Returns `None` when the key is not the drawer's (it
/// then goes nowhere: the drawer is modal, like the notification trace).
pub fn key(st: &mut UiState, c: &KeyChord, now: i64) -> Outcome {
    let n = entries(st, now).len();
    let plain = !c.ctrl && !c.alt;
    match (c.key.as_str(), c.shift, plain) {
        ("esc", _, _) | ("u", true, true) | ("U", _, true) => {
            st.updates.open = false;
            Outcome::None
        }
        ("j" | "down", false, true) if n > 0 => {
            st.updates.choice = (st.updates.choice.min(n - 1) + 1).min(n - 1);
            Outcome::None
        }
        ("k" | "up", false, true) => {
            st.updates.choice = st.updates.choice.min(n.saturating_sub(1)).saturating_sub(1);
            Outcome::None
        }
        ("f", false, true) => {
            st.updates.filter = st.updates.filter.next();
            st.updates.choice = 0;
            Outcome::None
        }
        ("r", false, true) => Outcome::Kv(mark_all_read(st)),
        ("o", false, true) => {
            let Some(e) = entries(st, now).into_iter().nth(st.updates.choice) else {
                return Outcome::None;
            };
            match e.trigger.as_deref().and_then(crate::ClaudeLink::routine) {
                Some(link) => {
                    st.updates.open = false;
                    Outcome::Go(Action::OpenLink(link))
                }
                None => Outcome::None,
            }
        }
        ("enter", false, true) => {
            let Some(e) = entries(st, now).into_iter().nth(st.updates.choice) else {
                return Outcome::None;
            };
            st.updates.open = false;
            match (e.source, e.session) {
                (Source::Workflow, Some(id))
                    if let Some(sid) = id
                        .parse::<SessionId>()
                        .ok()
                        .filter(|s| st.all.find(s).is_some()) =>
                {
                    Outcome::Go(Action::Select(sid))
                }
                (Source::Workflow, _) => {
                    st.toast = Some(crate::Toast::warn(
                        "This run started no session on the board — its log is in the workflow log",
                    ));
                    Outcome::None
                }
                (Source::Subscription, _) => Outcome::Go(Action::GoView(ViewId::Feed)),
                (Source::Routine, Some(id))
                    if let Some(sid) = id
                        .parse::<SessionId>()
                        .ok()
                        .filter(|s| st.all.find(s).is_some()) =>
                {
                    Outcome::Go(Action::Select(sid))
                }
                (Source::Routine, _) => {
                    match e.cloud.as_deref().and_then(crate::ClaudeLink::session) {
                        Some(link) => Outcome::Go(Action::OpenLink(link)),
                        None => Outcome::None,
                    }
                }
            }
        }
        _ => Outcome::None,
    }
}

/// Fresh Feed data arrived: keep it, and toast a failure that is new since the last load
/// (never on the first load: what was there before the window opened is only counted).
pub fn on_feed_load(st: &mut UiState, new: &feed::Data) {
    let old = &st.hub.data.feed;
    let first = old.now == 0;
    if !first {
        let red = Redactor::default();
        let seen_run = |id: &str| old.runs.iter().any(|r| r.id == id && r.status == "failed");
        let failed_run = new
            .runs
            .iter()
            .find(|r| r.status == "failed" && !seen_run(&r.id));
        let max_ev = old.events.iter().map(|e| e.id).max().unwrap_or(0);
        let failed_sub = new
            .events
            .iter()
            .find(|e| e.id > max_ev && e.kind == "sub.failed");
        let seen_rt = |id: &str| {
            old.routines
                .runs
                .iter()
                .any(|r| r.run.session_id == id && r.run.verdict == "failed")
        };
        let failed_rt = (old.routines.fetched_at.is_some())
            .then(|| {
                new.routines
                    .runs
                    .iter()
                    .find(|r| r.run.verdict == "failed" && !seen_rt(&r.run.session_id))
            })
            .flatten();
        let text = match (failed_run, failed_sub) {
            (None, None) if let Some(r) = failed_rt => Some(format!(
                "Routine {} failed — Shift+U for updates",
                one_line(&red, &r.run.title, 40)
            )),
            (Some(r), _) => Some(format!(
                "Workflow {} failed — Shift+U for updates",
                one_line(&red, &r.workflow, 40)
            )),
            (None, Some(e)) => Some(format!(
                "Subscription {} failed — Shift+U for updates",
                one_line(&red, &e.sub, 40)
            )),
            _ => None,
        };
        if let Some(t) = text {
            st.toast = Some(crate::Toast::warn(t));
        }
    }
}

/// One workflow result card of the selected session (inspector).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResultCard {
    pub run: String,
    pub workflow: String,
    pub verdict: String,
    pub tone: Tone,
    pub detail: String,
    pub ago: String,
}

/// The runs whose steps started session `id`, newest first, at most [`SESSION_CARDS`].
pub fn session_cards(st: &UiState, id: &str, now: i64) -> Vec<ResultCard> {
    let red = Redactor::default();
    st.hub
        .data
        .feed
        .runs
        .iter()
        .filter(|r| r.sessions.iter().any(|s| s == id))
        .take(SESSION_CARDS)
        .map(|r| {
            let e = run_entry(st, &red, r, now);
            ResultCard {
                run: r.id.clone(),
                workflow: e.title,
                verdict: e.verdict,
                tone: e.tone,
                detail: e.detail,
                ago: e.ago,
            }
        })
        .collect()
}

/// Inspector heights of the cards (same rules as the Narro cards).
pub fn blocks(cards: &[ResultCard]) -> Vec<(crate::view::InspBlock, f32)> {
    cards
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let lead = if i == 0 { 34.0 } else { 0.0 };
            let lines = c.detail.lines().count().max(1) as f32;
            (
                crate::view::InspBlock::Results(i),
                (lead + 26.0 + 22.0 + 18.0 * lines) * 1.04,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str, status: &str, ended: i64, sessions: &[&str]) -> RunResult {
        RunResult {
            id: id.into(),
            workflow: format!("wf-{id}"),
            trigger: "schedule".into(),
            status: status.into(),
            started: ended - 10,
            ended: (status != "running").then_some(ended),
            error: (status == "failed").then(|| "step build: exit 1".into()),
            summary: "pages: 3".into(),
            sessions: sessions.iter().map(|s| s.to_string()).collect(),
            steps: vec![],
        }
    }

    fn ev(id: i64, ts: i64, kind: &str) -> feed::Event {
        feed::Event {
            id,
            ts,
            kind: kind.into(),
            sub: "team-prs".into(),
            title: format!("event {id}"),
            detail: "body".into(),
            ..Default::default()
        }
    }

    fn st() -> UiState {
        let mut st = UiState::default();
        st.hub.data.feed = feed::Data {
            runs: vec![
                run("r3", "running", 1_000, &[]),
                run("r2", "failed", 900, &["s-1"]),
                run("r1", "ok", 500, &["s-1"]),
            ],
            events: vec![ev(7, 950, "gh.pr_opened"), ev(6, 400, "sub.failed")],
            now: 1_000,
            ..Default::default()
        };
        st
    }

    #[test]
    fn merges_newest_first_and_counts_unread() {
        let st = st();
        let keys: Vec<_> = all(&st, 1_000).into_iter().map(|e| e.key).collect();
        assert_eq!(keys, ["wf:r3", "ev:7", "wf:r2", "wf:r1", "ev:6"]);
        // running is listed, never unread
        assert_eq!(unread(&st), 4);
        assert_eq!(pill_label(&st), "updates 4");
    }

    #[test]
    fn mark_all_read_moves_both_watermarks() {
        let mut st = st();
        let kv = mark_all_read(&mut st);
        assert_eq!(
            kv,
            vec![
                (WF_READ_KEY.to_string(), "900".to_string()),
                (feed::READ_KEY.to_string(), "7".to_string())
            ]
        );
        assert_eq!(unread(&st), 0);
        assert_eq!(pill_label(&st), "updates");
        assert!(mark_all_read(&mut st).is_empty());
    }

    #[test]
    fn filter_and_keys() {
        let mut st = st();
        toggle(&mut st);
        assert!(st.updates.open);
        key(&mut st, &KeyChord::plain("f"), 1_000);
        assert!(
            entries(&st, 1_000)
                .iter()
                .all(|e| e.source == Source::Workflow)
        );
        key(&mut st, &KeyChord::plain("j"), 1_000);
        key(&mut st, &KeyChord::plain("j"), 1_000);
        key(&mut st, &KeyChord::plain("j"), 1_000);
        assert_eq!(st.updates.choice, 2);
        key(&mut st, &KeyChord::plain("esc"), 1_000);
        assert!(!st.updates.open);
    }

    #[test]
    fn enter_on_subscription_goes_to_feed() {
        let mut st = st();
        toggle(&mut st);
        st.updates.choice = 1;
        assert_eq!(
            key(&mut st, &KeyChord::plain("enter"), 1_000),
            Outcome::Go(Action::GoView(ViewId::Feed))
        );
        assert!(!st.updates.open);
    }

    #[test]
    fn untrusted_text_is_redacted_plain_and_bounded() {
        let red = Redactor::default();
        let s = plain(
            &red,
            "token ghp_aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\x1b[31m<script>x</script>\n2\n3\n4\n5\n6\n7\n8",
        );
        assert!(!s.contains("ghp_aaaa"), "{s}");
        assert!(!s.contains('\x1b'));
        // shown as text: kept literally, the renderer escapes it
        assert!(s.contains("<script>"));
        assert_eq!(s.lines().count(), DETAIL_LINES);
        assert!(plain(&red, &"x".repeat(5_000)).chars().count() <= DETAIL_CHARS);
    }

    #[test]
    fn entries_are_capped() {
        let mut st = st();
        st.hub.data.feed.events = (0..500).map(|i| ev(i, i, "gh.push")).collect();
        st.hub.data.feed.runs = (0..500)
            .map(|i| run(&i.to_string(), "ok", i, &[]))
            .collect();
        assert_eq!(all(&st, 1_000).len(), MAX_ENTRIES);
    }

    #[test]
    fn session_cards_only_for_that_session() {
        let st = st();
        let c = session_cards(&st, "s-1", 1_000);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].verdict, "failed");
        assert!(c[0].detail.contains("exit 1"));
        assert!(session_cards(&st, "s-2", 1_000).is_empty());
    }

    #[test]
    fn toast_only_for_new_failures_after_first_load() {
        let mut st = UiState::default();
        let d = st_data();
        on_feed_load(&mut st, &d);
        assert!(st.toast.is_none(), "first load never toasts");
        st.hub.data.feed = d.clone();
        let mut d2 = d.clone();
        d2.runs.insert(0, run("r9", "failed", 1_100, &[]));
        on_feed_load(&mut st, &d2);
        assert!(st.toast.as_ref().unwrap().text.contains("wf-r9"));
        st.toast = None;
        st.hub.data.feed = d2.clone();
        on_feed_load(&mut st, &d2);
        assert!(st.toast.is_none(), "same failure twice: one toast");
    }

    fn st_data() -> feed::Data {
        st().hub.data.feed
    }
}
