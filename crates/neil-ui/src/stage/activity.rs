//! Activity, Checks and Commits of a watched session (stage-spec §7.1, §7.2; PLAN task
//! 8.1): what Neil has seen of a session, as rows that each have one source.
//!
//! Pure and feature-free: no I/O, no clock. Every age is text from a time and the one age
//! clock the caller passes (`UiState::stage_clock`, I22). The rows are built on data
//! change (a board read, a detail load, a check result); the window over them
//! ([`window`], [`activity_vm`]) is a slice and a head text, cheap enough for a key.
//!
//! The rows are made from data Neil already has, and from nothing else:
//!
//! | Source | From |
//! |--------|------|
//! | `cloud` | the session's `session.cloud_status` and `session.cloud_activity` events (written by the cloud sources): state changes and the commit count |
//! | `github` | the session's `pr.*` events (the PR tracker's diff of two snapshots): found, push, checks, review, comments, merge; a push takes its subject from the loaded commit list |
//! | `neil` | `session.discovered` / `session.spawned` (first seen), `session.archived` / `session.unarchived`, the last good cloud check when it saw no change, and the hand-off (§7.4) |
//! | `neil` (terminal, r4) | what Neil read on a session's own terminal: `vt.decision` (it asked), `user.answered` (answered, and from where), `vt.context_high` (context used), `vt.stall` (output stopped). No text of the question or the answer (below). 313: a local session's peek had one line. |
//!
//! Readings (the spec names the block; these are the rules on today's data):
//! - **A session with no claude.ai link** (§7.6) has no `cloud` row: the cloud never saw
//!   it, so a stored cloud event is not shown. Its last cloud look is a `neil` row
//!   ([`NO_LINK_LOOKED`]), and the block head names no cloud age.
//! - **No question, option, command, last-message or recap text.** A status event carries
//!   `detail`, `pending_action` and `recap`; Activity reads only its `state`. An event
//!   kind this file does not name makes no row.
//! - **Free text from GitHub** (commit subject, check name, branch) is redacted and cut.
//! - **A status event that does not change the state word** (only its detail changed, or
//!   `cloud_busy` after `cloud_active`) is no row: nothing a person can read changed.
//! - **"With no events"** (§7.2): no row but "first seen by Neil" and cloud checks that
//!   saw no change. The block then shows the empty text and no rows.
//! - **"Archived on claude.ai"**: an archived watched session with no `session.archived`
//!   event after its last `session.unarchived` (Neil's own archive records one; the cloud
//!   source archives without an event). The board row carries no archive time, so the
//!   age is given by the caller; without it the text has no age (never `0s`).
//! - **Check time and duration** (§7.2: "Checks by name with result and time"): the PR
//!   snapshot carries the name and the result of a check only. [`CheckRow::at`] and
//!   [`CheckRow::duration_s`] are `None` until a source gives them; nothing is made up.
//! - **Equal events that follow each other** are one row ([`ActivityRow::n`]); the window,
//!   the pages and the foot count rows, not events.
//! - **A time** is unix seconds in the view-model; the GUI makes the text with
//!   [`time_text`] and the offset of the config, as the notices do.
use super::{
    age::age_text,
    handoff::Moved,
    pane::PaneSrc,
    reach::{self, RowSource, SourceAsOf},
};
use crate::{UiState, brief::Lists, model::SessionDetail, view::clip};
use neil_board::SessionView;
use neil_core::Event;
use neil_runner::Redactor;

/// The foot of Activity, under its oldest row.
pub const FOOT: &str = "Start of what Neil has seen.";
/// The row of the time Neil first saw the session.
pub const FIRST_SEEN: &str = "first seen by Neil";
/// A cloud check that saw no change: `cloud check: still waiting for you`.
const CHECK_STILL: &str = "cloud check: still ";
/// What Neil says of a session found on GitHub only, at the time of its last cloud look.
pub const NO_LINK_LOOKED: &str = "looked for a claude.ai link: none found";
/// Commits shown: the newest five (§7.2).
pub const COMMITS_ROWS: usize = 5;
/// Commits shown at least when a pull request exists: "the last two" (the pane shows up
/// to [`COMMITS_ROWS`] while the column has the room).
pub const COMMITS_ROWS_WITH_PR: usize = 2;
/// Characters of a commit subject, a check name or a branch in a row.
const FREE_TEXT: usize = 80;

/// One row of Activity: time · source tag · event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityRow {
    /// Unix seconds of the event.
    pub at: i64,
    pub source: RowSource,
    /// The event in words. Redacted; never question, option, command or message text.
    pub text: String,
    /// The equal events that follow each other this row stands for (§7.2); 1: one event.
    /// `at` is then the time of the newest.
    pub n: usize,
}

impl ActivityRow {
    /// `× 3` after the text of a row of more than one event.
    pub fn times(&self) -> Option<String> {
        super::repeat::times(self.n)
    }

    /// Not a change: "first seen" and a check that saw the same state.
    fn no_change(&self) -> bool {
        self.source == RowSource::Neil
            && (self.text == FIRST_SEEN
                || self.text == NO_LINK_LOOKED
                || self.text.starts_with(CHECK_STILL))
    }
}

/// The hand-off of the session (§7.4), from Neil's own state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandOff {
    /// Opened on claude.ai at `at`; no check saw it move yet.
    Opened { at: i64 },
    /// A check saw it moving.
    Moved(Moved),
}

/// Whether the session is archived on claude.ai.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Archived {
    #[default]
    No,
    /// `at`: unix seconds of the archive, when a source gives it.
    OnCloud { at: Option<i64> },
}

/// What the rows of one session are made from.
#[derive(Clone, Copy, Debug)]
pub struct ActivitySrc<'a> {
    /// The session's events, oldest first (`SessionDetail::events`).
    pub events: &'a [Event],
    /// The loaded commits as [`Lists::commits`] has them: (age, subject, short sha).
    pub commits: &'a [(String, String, String)],
    /// The session's state now (`SessionFacts::state`).
    pub state: &'a str,
    /// Unix seconds of the last good cloud check ([`SourceAsOf::cloud`]).
    pub cloud_checked: Option<i64>,
    pub hand_off: Option<HandOff>,
    /// When Neil first saw the session, if no event says it ([`first_seen`]).
    pub first_seen: Option<i64>,
    /// The age clock (`UiState::stage_clock`): the age of a hand-off row.
    pub now: i64,
    /// The session has a claude.ai link. Without one the cloud has said nothing about it:
    /// no `cloud` row, and the last look says so (module doc).
    pub linked: bool,
}

/// A cloud state in the words of Activity (`working`, `waiting for you`). `None`: not a
/// state of a watched session.
pub fn state_word(state: &str) -> Option<&'static str> {
    Some(match state {
        "cloud_busy" | "cloud_active" | "cloud_running" => "working",
        "cloud_waiting" => "waiting for you",
        "cloud_idle" | "cloud_quiet" => "idle",
        "cloud_stale" => "quiet for long",
        "cloud_failed" => "failed",
        "cloud_done" => "done",
        "cloud_pr" => "pull request ready",
        "in_cloud" | "discovered" => "found",
        s if s.starts_with("cloud_") => "unknown state",
        _ => return None,
    })
}

/// When Neil first saw the session: its `session.discovered` event, else its first event.
pub fn first_seen(events: &[Event]) -> Option<i64> {
    (events.iter())
        .find(|e| e.kind == "session.discovered")
        .or(events.first())
        .map(|e| e.ts.unix_timestamp())
}

pub(super) fn free(red: &Redactor, s: &str) -> String {
    let one_line = s.split_whitespace().collect::<Vec<_>>().join(" ");
    clip(&red.redact(&one_line), FREE_TEXT)
}

/// The text of a `pr.*` event. `None`: the kind is not Activity.
fn pr_text(e: &Event, commits: &[(String, String, String)], red: &Redactor) -> Option<String> {
    let pr = match e.data["number"].as_u64() {
        Some(n) => format!("#{n}"),
        None => "the pull request".into(),
    };
    Some(match e.kind.as_str() {
        "pr.seen" => {
            let state: String = (e.data["state"].as_str().unwrap_or_default().chars())
                .filter(char::is_ascii_alphabetic)
                .take(12)
                .collect::<String>()
                .to_ascii_lowercase();
            let what = match e.data["number"].as_u64() {
                Some(n) => format!("pull request #{n} found"),
                None => "pull request found".into(),
            };
            if state.is_empty() {
                what
            } else {
                format!("{what} · {state}")
            }
        }
        "pr.pushed" => {
            let sha: String = (e.data["head_sha"].as_str().unwrap_or_default().chars())
                .filter(char::is_ascii_hexdigit)
                .take(7)
                .collect();
            let subject = (commits.iter())
                .find(|c| c.2.len() >= 7 && c.2.starts_with(&sha) && sha.len() == 7)
                .map(|c| free(red, &c.1))
                .filter(|s| !s.is_empty());
            match (sha.is_empty(), subject) {
                (true, _) => format!("push to {pr}"),
                (false, Some(s)) => format!("push {sha} “{s}” to {pr}"),
                (false, None) => format!("push {sha} to {pr}"),
            }
        }
        "pr.checks_failed" => match e.data["check"].as_str().filter(|c| !c.is_empty()) {
            Some(c) => format!("check {} failed on {pr}", free(red, c)),
            None => format!("checks failed on {pr}"),
        },
        "pr.checks_passed" => format!("checks passed on {pr}"),
        "pr.checks_pending" => format!("checks running on {pr}"),
        "pr.checks_none" => format!("no checks on {pr}"),
        "pr.merged" => format!("{pr} merged"),
        "pr.closed" => format!("{pr} closed"),
        "pr.reopened" => format!("{pr} reopened"),
        "pr.ready" => format!("{pr} ready for review"),
        "pr.review_requested" => format!("review requested on {pr}"),
        "pr.approved" => format!("{pr} approved"),
        "pr.changes_requested" => format!("changes requested on {pr}"),
        "pr.auto_merge_enabled" => format!("auto-merge on for {pr}"),
        "pr.auto_merge_disabled" => format!("auto-merge off for {pr}"),
        "pr.commented" => match e.data["new"].as_u64() {
            Some(1) | None => format!("1 new comment on {pr}"),
            Some(n) => format!("{n} new comments on {pr}"),
        },
        _ => return None,
    })
}

/// The rows of one session, newest first (module doc). Built on data change, not per
/// frame.
pub fn rows(src: &ActivitySrc) -> Vec<ActivityRow> {
    use RowSource::{Cloud, Github, Neil};
    let red = Redactor::default();
    let mut out: Vec<ActivityRow> = vec![];
    // The state word and the commit count the rows said last.
    let (mut word, mut commits): (Option<&str>, Option<u64>) = (None, None);
    let mut last_cloud = 0;
    let mut seen_row = false;
    for e in src.events {
        let at = e.ts.unix_timestamp();
        let mut push = |source, text: String| {
            out.push(ActivityRow {
                at,
                source,
                text,
                n: 1,
            })
        };
        match e.kind.as_str() {
            "session.discovered" => {
                seen_row = true;
                push(Neil, FIRST_SEEN.into());
            }
            "session.spawned" => {
                seen_row = true;
                push(Neil, "started from Neil".into());
            }
            "session.archived" => push(Neil, "archived in Neil".into()),
            "session.unarchived" => push(Neil, "back from Neil's archive".into()),
            // A session with no claude.ai link has no cloud rows, whatever is stored.
            "session.cloud_status" | "session.cloud_activity" if !src.linked => {}
            "session.cloud_status" | "session.cloud_activity" => {
                last_cloud = last_cloud.max(at);
                if e.kind == "session.cloud_activity"
                    && let Some(n) = e.data["commits"].as_u64()
                    && commits.replace(n) != Some(n)
                    && n > 0
                {
                    let n_text = if n == 1 {
                        "1 commit".to_string()
                    } else {
                        format!("{n} commits")
                    };
                    match e.data["branch"].as_str().filter(|b| !b.is_empty()) {
                        Some(b) => push(Cloud, format!("{n_text} on {}", free(&red, b))),
                        None => push(Cloud, n_text),
                    }
                }
                let new = e.data["state"].as_str().and_then(state_word);
                match (word, new) {
                    (Some(old), Some(new)) if old != new => {
                        push(Cloud, format!("state changed: {old} → {new}"))
                    }
                    (None, Some(new)) => push(Cloud, format!("state: {new}")),
                    _ => {}
                }
                word = new.or(word);
            }
            k if k.starts_with("pr.") => {
                if let Some(t) = pr_text(e, src.commits, &red) {
                    push(Github, t);
                }
            }
            "vt.decision" => push(Neil, "asked a question in its terminal".into()),
            "user.answered" => {
                // Where from, as one short word; never the answer.
                let via: String = (e.data["via"].as_str().unwrap_or_default().chars())
                    .filter(char::is_ascii_alphabetic)
                    .take(12)
                    .collect::<String>()
                    .to_ascii_lowercase();
                push(
                    Neil,
                    match via.is_empty() {
                        true => "answered".into(),
                        false => format!("answered from {via}"),
                    },
                );
            }
            "vt.context_high" => {
                if let Some(p) = e.data["pct"].as_u64().filter(|p| *p <= 100) {
                    push(Neil, format!("context {p} % used"));
                }
            }
            "vt.stall" => push(Neil, "output stopped".into()),
            _ => {}
        }
    }
    let mut push = |at: i64, text: String| {
        out.push(ActivityRow {
            at,
            source: Neil,
            text,
            n: 1,
        })
    };
    if let (false, Some(at)) = (seen_row, src.first_seen.filter(|t| *t > 0)) {
        push(at, FIRST_SEEN.into());
    }
    match src.hand_off {
        Some(HandOff::Opened { at }) => {
            // §7.4: `you opened it on claude.ai 10m ago · no change since`. The tail is said
            // only when a good cloud check came after the open and saw it still waiting.
            let age = age_text(at, src.now);
            let mut t = "you opened it on claude.ai".to_string();
            if !age.is_empty() {
                t.push_str(&format!(" {age} ago"));
            }
            if src.cloud_checked.is_some_and(|c| c > at) {
                t.push_str(" · no change since");
            }
            push(at, t);
        }
        Some(HandOff::Moved(m)) => push(m.at(), m.activity_text()),
        None => {}
    }
    if let (false, Some(at)) = (src.linked, src.cloud_checked.filter(|t| *t > 0)) {
        push(at, NO_LINK_LOOKED.into());
    } else if let Some(at) = src.cloud_checked.filter(|t| *t > last_cloud)
        && let Some(w) = state_word(src.state)
    {
        push(at, format!("{CHECK_STILL}{w}"));
    }
    // Newest first; of two rows of one second the later event first.
    neil_core::sort::by_key(&mut *out, |r| r.at);
    out.reverse();
    collapse(out)
}

/// §7.2: equal events that follow each other are one row with the time of the newest.
/// One pass over rows that are newest first.
///
/// Reading: "equal" is the same source and the same text as the row shows it. The one
/// text with an age in it is the hand-off row, and a session has one; no other text
/// depends on the clock, so nothing equal is kept apart by the time it is read. The
/// rows are collapsed as they happened, before a find: rows that a find brings together
/// stay rows.
fn collapse(rows: Vec<ActivityRow>) -> Vec<ActivityRow> {
    // Every input row is one event (`n: 1`); [`repeat::runs`] counts the equal neighbours
    // and keeps the newest, the one implementation of `× n` (§7.2).
    super::repeat::runs(&rows, |r| (r.source, r.text.clone()))
        .into_iter()
        .map(|run| ActivityRow {
            n: run.n,
            ..run.item.clone()
        })
        .collect()
}

/// `/` in Activity: the rows whose text or source tag has `needle`, case ignored. An
/// empty needle is every row.
pub fn find(rows: &[ActivityRow], needle: &str) -> Vec<ActivityRow> {
    let n = needle.trim().to_lowercase();
    (rows.iter())
        .filter(|r| {
            n.is_empty() || r.source.tag().contains(&n) || r.text.to_lowercase().contains(&n)
        })
        .cloned()
        .collect()
}

/// The window: `per` rows from `offset`, as a lens has it. A slice; nothing is built.
pub fn window(rows: &[ActivityRow], offset: usize, per: usize) -> &[ActivityRow] {
    let from = offset.min(rows.len());
    &rows[from..(from + per).min(rows.len())]
}

/// `PgDn`: the offset of the next page; the same offset on the last page.
pub fn page_down(offset: usize, per: usize, total: usize) -> usize {
    if offset + per < total {
        offset + per
    } else {
        offset
    }
}

/// `PgUp`: the offset of the page before.
pub fn page_up(offset: usize, per: usize) -> usize {
    offset.saturating_sub(per)
}

/// The Activity block: one window of the rows with its head and foot.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActivityVm {
    /// The right side of the block head: the polled sources of the rows shown, each with
    /// its age (`cloud 12s ago · github 41s ago`). Empty: no row shown is polled.
    pub head: String,
    /// The rows of the window, newest first. Empty with [`ActivityVm::empty_text`].
    pub rows: Vec<ActivityRow>,
    /// Rows in all (after a find: the rows found). A row of equal events is one row.
    pub total: usize,
    /// The first row of the window.
    pub offset: usize,
    /// Rows per page.
    pub per: usize,
    /// The page of the window, from 0, and the pages in all (`PgDn` pages).
    pub page: usize,
    pub pages: usize,
    /// [`FOOT`] when the window holds the oldest row.
    pub foot: Option<&'static str>,
    /// Nothing changed since Neil first saw the session: no rows, the empty text.
    pub nothing: bool,
    /// Unix seconds Neil first saw the session, for the empty text.
    pub first_seen: Option<i64>,
    /// `Archived on claude.ai 2d ago.` for a session archived there.
    pub archived: Option<String>,
    /// The state word that goes with `archived`: `Done`.
    pub state_word: Option<&'static str>,
}

impl ActivityVm {
    /// "Neil first saw this session at {time}. Nothing has changed since." when there is
    /// no event. `time`: the clock time of a unix second ([`time_text`]).
    pub fn empty_text(&self, time: &dyn Fn(i64) -> String) -> Option<String> {
        if !self.nothing {
            return None;
        }
        Some(match self.first_seen {
            Some(t) => format!(
                "Neil first saw this session at {}. Nothing has changed since.",
                time(t)
            ),
            // Reading: no time is made up when Neil has none.
            None => "Nothing has changed since Neil first saw this session.".into(),
        })
    }
}

/// The block for one window of `all` ([`rows`], or [`find`] over them). `offset` past the
/// end shows the last page. `now`: the one age clock. `first_seen`: for the empty text;
/// `None` takes the time of the "first seen" row.
pub fn activity_vm(
    all: &[ActivityRow],
    offset: usize,
    per: usize,
    as_of: SourceAsOf,
    now: i64,
    archived: Archived,
    first_seen: Option<i64>,
) -> ActivityVm {
    let (archived, state_word) = match archived {
        Archived::No => (None, None),
        Archived::OnCloud { at } => (
            Some(match at.filter(|t| *t > 0 && now > 0) {
                Some(t) => format!("Archived on claude.ai {} ago.", age_text(t, now)),
                None => "Archived on claude.ai.".into(),
            }),
            Some("Done"),
        ),
    };
    let mut vm = ActivityVm {
        per,
        archived,
        state_word,
        ..Default::default()
    };
    if all.iter().all(ActivityRow::no_change) {
        vm.nothing = true;
        vm.first_seen =
            first_seen.or_else(|| (all.iter()).find(|r| r.text == FIRST_SEEN).map(|r| r.at));
        return vm;
    }
    let total = all.len();
    let offset = if per > 0 && offset >= total {
        (total - 1) / per * per
    } else {
        offset.min(total)
    };
    let shown = window(all, offset, per);
    vm.head = reach::head_ages(shown.iter().map(|r| r.source), as_of, now);
    vm.rows = shown.to_vec();
    vm.total = total;
    vm.offset = offset;
    vm.page = offset.checked_div(per).unwrap_or(0);
    vm.pages = if per > 0 { total.div_ceil(per) } else { 0 };
    vm.foot = (offset + per >= total).then_some(FOOT);
    vm
}

/// The clock time of a row: `Tue 14:03`, in the zone `offset_s` seconds east of UTC.
pub fn time_text(at: i64, offset_s: i32) -> String {
    crate::views::ledger::limits::day_clock(at, offset_s)
}

/// The hand-off of a session, from the stage's own maps (§7.4).
pub fn hand_off(st: &UiState, id: &neil_core::SessionId) -> Option<HandOff> {
    let s = &st.stage;
    (s.moved.get(id).copied().map(HandOff::Moved)).or_else(|| {
        (s.opened.get(id).or_else(|| s.returned.get(id))).map(|at| HandOff::Opened { at: *at })
    })
}

/// Whether a session is archived on claude.ai (module doc). `events`: its events, oldest
/// first. The time is not on the board row: `at` is `None`.
pub fn archived_on_cloud(v: &SessionView, events: &[Event]) -> Archived {
    let by_neil = (events.iter().rev())
        .find(|e| matches!(e.kind.as_str(), "session.archived" | "session.unarchived"))
        .is_some_and(|e| e.kind == "session.archived");
    if v.archived && !by_neil && reach::reach(v, false).watched() {
        Archived::OnCloud { at: None }
    } else {
        Archived::No
    }
}

/// The Activity rows of the session of a pane, from what the window already loaded for
/// it (`src`), the last cloud check and the stage's hand-off state. Without the detail:
/// Neil's own rows only. First seen falls back to the age of the board row on the age
/// clock.
pub fn session_rows(st: &UiState, v: &SessionView, src: &PaneSrc) -> Vec<ActivityRow> {
    let events = src.detail.map_or(&[][..], |d| &d.events);
    // A session that runs here is no cloud session: no cloud look is said of it (313).
    let local = v.location == neil_core::local::Location::Local;
    rows(&ActivitySrc {
        events,
        commits: src.lists.map_or(&[][..], |l| &l.commits),
        state: &v.facts.state,
        cloud_checked: st.source_as_of.cloud.filter(|_| !local),
        hand_off: hand_off(st, &v.facts.id),
        first_seen: session_first_seen(st, v, events),
        now: st.stage_clock,
        linked: v.cloud_session_id.is_some(),
    })
}

/// When Neil first saw the session: [`first_seen`], else the age of the board row on the
/// age clock (`None` before the first tick).
pub fn session_first_seen(st: &UiState, v: &SessionView, events: &[Event]) -> Option<i64> {
    first_seen(events).or_else(|| {
        (st.stage_clock > 0).then(|| st.stage_clock - v.facts.age_secs.min(i64::MAX as u64) as i64)
    })
}

/// The result of one check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CheckResult {
    Passed,
    Failed,
    /// Running or queued: the snapshot does not tell them apart.
    Running,
    Skipped,
    Cancelled,
    Unknown,
}

impl CheckResult {
    const ORDER: [CheckResult; 6] = [
        CheckResult::Passed,
        CheckResult::Failed,
        CheckResult::Running,
        CheckResult::Skipped,
        CheckResult::Cancelled,
        CheckResult::Unknown,
    ];

    /// From the bucket of a check in the PR snapshot (`gh pr checks`).
    pub fn of_bucket(bucket: &str) -> Self {
        match bucket {
            "pass" => CheckResult::Passed,
            "fail" => CheckResult::Failed,
            "pending" => CheckResult::Running,
            "skipping" => CheckResult::Skipped,
            "cancel" => CheckResult::Cancelled,
            _ => CheckResult::Unknown,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            CheckResult::Passed => "passed",
            CheckResult::Failed => "failed",
            CheckResult::Running => "running",
            CheckResult::Skipped => "skipped",
            CheckResult::Cancelled => "cancelled",
            CheckResult::Unknown => "not reported",
        }
    }
}

/// One row of Checks: result · name · duration · time. Its source is `github`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckRow {
    pub name: String,
    pub result: CheckResult,
    /// Unix seconds the check ended. `None`: not carried by the snapshot (module doc).
    pub at: Option<i64>,
    /// Seconds it ran. `None`: not carried.
    pub duration_s: Option<i64>,
}

/// The Checks block of the newest pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecksVm {
    /// `github 41s ago`.
    pub head: String,
    /// By name, in the order of the snapshot.
    pub rows: Vec<CheckRow>,
    /// One summary row for a compact pane (§4.4): `3 passed · 1 running`.
    pub summary: String,
}

/// Checks by name from the last snapshot of the session's newest pull request. `None`:
/// no pull request, or it has no check.
pub fn checks_vm(d: &SessionDetail, as_of: SourceAsOf, now: i64) -> Option<ChecksVm> {
    let p = d.prs.iter().max_by_key(|p| p.updated_at)?;
    let red = Redactor::default();
    let rows: Vec<CheckRow> = (p.check_runs.iter())
        .map(|(name, bucket)| CheckRow {
            name: free(&red, name),
            result: CheckResult::of_bucket(bucket),
            at: None,
            duration_s: None,
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let summary: Vec<String> = (CheckResult::ORDER.iter())
        .filter_map(|r| {
            let n = rows.iter().filter(|x| x.result == *r).count();
            (n > 0).then(|| format!("{n} {}", r.word()))
        })
        .collect();
    Some(ChecksVm {
        head: reach::checks_head(as_of, now),
        rows,
        summary: summary.join(" · "),
    })
}

/// One row of Commits: sha · subject · time. Its source is `github`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitRow {
    /// The short sha.
    pub sha: String,
    pub subject: String,
    /// Unix seconds of the commit. `None`: unknown.
    pub at: Option<i64>,
}

/// The Commits block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitsVm {
    /// `github 41s ago · newest 5`.
    pub head: String,
    /// Newest first.
    pub rows: Vec<CommitRow>,
}

/// The newest `n` commits of the loaded lists ([`COMMITS_ROWS`], or
/// [`COMMITS_ROWS_WITH_PR`] when a pull request exists). `None`: no commit loaded.
pub fn commits_vm(l: &Lists, n: usize, as_of: SourceAsOf, now: i64) -> Option<CommitsVm> {
    let red = Redactor::default();
    let rows: Vec<CommitRow> = (l.commits.iter().enumerate())
        .take(n)
        .map(|(i, (_, subject, sha))| CommitRow {
            sha: sha.clone(),
            subject: free(&red, subject),
            at: l.commit_at.get(i).copied().filter(|t| *t > 0),
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    Some(CommitsVm {
        head: reach::commits_head(as_of, now, rows.len()),
        rows,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::{Light, Location, SessionId};
    use neil_rules::SessionFacts;

    const NOW: i64 = 2_000_000_000;

    fn view(state: &str, location: Location, archived: bool) -> SessionView {
        SessionView {
            facts: SessionFacts {
                id: "s1".parse().unwrap(),
                repo: Some("acme/api".into()),
                status: "exited".into(),
                state: state.into(),
                light: Light::Red,
                age_secs: 600,
                unread: 0,
                context: None,
                blocked_children: 0,
            },
            parent: None,
            title: "Rotate auth tokens".into(),
            overlay: Default::default(),
            prs: vec![],
            archived,
            attention: vec![],
            profile: "default".into(),
            cloud_session_id: Some("session_01Demo".into()),
            location,
            agent: Default::default(),
            discovered: true,
            subagents: vec![],
            branch: None,
            status_child: false,
            last_change: NOW - 300,
            last_seen: None,
            work_dir: None,
            checkout: None,
            clone_plan: None,
        }
    }

    fn ev(kind: &str, at: i64) -> Event {
        Event {
            id: at,
            session_id: "s1".parse().unwrap(),
            ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
            kind: kind.into(),
            data: serde_json::json!({"state": "cloud_waiting"}),
        }
    }

    #[test]
    fn archived_on_cloud_only_without_neils_own_archive() {
        let cloud = view("cloud_done", Location::Cloud, true);
        assert_eq!(
            archived_on_cloud(&cloud, &[]),
            Archived::OnCloud { at: None }
        );
        let own = [ev("session.archived", NOW - 50)];
        assert_eq!(archived_on_cloud(&cloud, &own), Archived::No);
        let back = [
            ev("session.archived", NOW - 50),
            ev("session.unarchived", NOW - 40),
        ];
        assert_eq!(
            archived_on_cloud(&cloud, &back),
            Archived::OnCloud { at: None }
        );
        let open = view("cloud_done", Location::Cloud, false);
        assert_eq!(archived_on_cloud(&open, &[]), Archived::No);
        let hosted = view("needs_me", Location::Local, true);
        assert_eq!(archived_on_cloud(&hosted, &[]), Archived::No);
    }

    /// 313 (r4): a session that runs here shows what Neil read on its terminal, without
    /// the text of the question or the answer, and no cloud look.
    #[test]
    fn a_local_session_has_its_terminal_rows_and_no_cloud_look() {
        let mut v = view("stalled", Location::Local, false);
        v.cloud_session_id = None;
        let mut st = UiState {
            stage_clock: NOW,
            ..Default::default()
        };
        st.source_as_of.cloud = Some(NOW - 5);
        let e = |kind: &str, at: i64, data: serde_json::Value| Event {
            data,
            ..ev(kind, at)
        };
        let d = SessionDetail {
            events: vec![
                e("session.spawned", NOW - 900, serde_json::json!({})),
                e(
                    "vt.decision",
                    NOW - 800,
                    serde_json::json!({"line": "Secret q? (y/n)"}),
                ),
                e(
                    "user.answered",
                    NOW - 790,
                    serde_json::json!({"via": "Remote", "answer": "Yes"}),
                ),
                e("vt.context_high", NOW - 500, serde_json::json!({"pct": 84})),
                e("vt.stall", NOW - 400, serde_json::json!({"secs": 60})),
            ],
            ..Default::default()
        };
        let src = PaneSrc {
            detail: Some(&d),
            lists: None,
            snaps: None,
        };
        let got: Vec<String> = (session_rows(&st, &v, &src).into_iter())
            .map(|r| r.text)
            .collect();
        assert_eq!(
            got,
            [
                "output stopped",
                "context 84 % used",
                "answered from remote",
                "asked a question in its terminal",
                "started from Neil"
            ]
        );
    }

    #[test]
    fn session_rows_read_the_stage_state_and_the_clock_only() {
        let v = view("cloud_waiting", Location::Cloud, false);
        let id: SessionId = "s1".parse().unwrap();
        let mut st = UiState::default();
        // No detail, no clock, no check: nothing is made up.
        assert_eq!(session_rows(&st, &v, &PaneSrc::default()), vec![]);
        st.stage_clock = NOW;
        st.source_as_of.cloud = Some(NOW - 12);
        let r = session_rows(&st, &v, &PaneSrc::default());
        let got: Vec<(i64, &str)> = r.iter().map(|x| (x.at, x.text.as_str())).collect();
        assert_eq!(
            got,
            [
                (NOW - 12, "cloud check: still waiting for you"),
                (NOW - 600, FIRST_SEEN)
            ]
        );
        assert!(r.iter().all(|x| x.source == RowSource::Neil));
        // The hand-off, from the stage's maps.
        st.stage.opened.insert(id.clone(), NOW - 100);
        assert_eq!(hand_off(&st, &id), Some(HandOff::Opened { at: NOW - 100 }));
        st.stage.opened.clear();
        let m = Moved {
            opened_at: NOW - 100,
            after_s: 40,
        };
        st.stage.moved.insert(id.clone(), m);
        assert_eq!(hand_off(&st, &id), Some(HandOff::Moved(m)));
        let d = SessionDetail {
            events: vec![
                ev("session.discovered", NOW - 900),
                ev("session.cloud_status", NOW - 800),
            ],
            ..Default::default()
        };
        let src = PaneSrc {
            detail: Some(&d),
            lists: None,
            snaps: None,
        };
        let r = session_rows(&st, &v, &src);
        let got: Vec<&str> = r.iter().map(|x| x.text.as_str()).collect();
        assert_eq!(
            got,
            [
                "cloud check: still waiting for you",
                "you opened it on claude.ai · it moved again after 40s",
                "state: waiting for you",
                FIRST_SEEN
            ]
        );
        assert_eq!(
            super::super::handoff::activity(&st, &id).as_deref(),
            Some(r[1].text.as_str()),
            "one wording"
        );
    }

    #[test]
    fn no_row_says_a_word_a_watched_object_never_says() {
        let kinds = [
            "session.discovered",
            "session.spawned",
            "session.archived",
            "session.unarchived",
            "session.cloud_status",
            "session.cloud_activity",
            "session.exited",
            "pr.seen",
            "pr.pushed",
            "pr.checks_failed",
            "pr.checks_passed",
            "pr.checks_pending",
            "pr.checks_none",
            "pr.merged",
            "pr.closed",
            "pr.reopened",
            "pr.ready",
            "pr.review_requested",
            "pr.approved",
            "pr.changes_requested",
            "pr.auto_merge_enabled",
            "pr.auto_merge_disabled",
            "pr.commented",
        ];
        let events: Vec<Event> = (kinds.iter().enumerate())
            .map(|(i, k)| ev(k, NOW - 1000 + i as i64))
            .collect();
        let r = rows(&ActivitySrc {
            events: &events,
            commits: &[],
            state: "cloud_waiting",
            cloud_checked: Some(NOW),
            hand_off: Some(HandOff::Opened { at: NOW - 5 }),
            first_seen: None,
            now: NOW,
            linked: true,
        });
        // No row for `session.exited` (not named) and the activity event that changed
        // nothing; one each for the hand-off and the check.
        assert_eq!(r.len(), kinds.len() - 2 + 2, "{r:#?}");
        for row in &r {
            let t = row.text.to_lowercase();
            for bad in ["terminal", "tail", "live"] {
                assert!(!t.contains(bad), "{t}");
            }
        }
    }
}
