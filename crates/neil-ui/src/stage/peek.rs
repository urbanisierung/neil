//! The peek of a lens and the compact foot (stage-spec §9.1 "Peek", §9.3 "Peek",
//! "Compact and a lens in a pane", §9.4; PLAN task 10b.8). View-models only: plain data,
//! made after a key or a change of the model with the 10 s clock, never for a frame.
//!
//! **What a peek shows** ([`peek_vm`], [`PeekKind`]), blocks top down:
//! - a hosted session: title, state word and age · verdict · for a needs-you row its
//!   reason with `Enter` · the terminal lines above the open question · Changed · Checks ·
//!   Facts;
//! - an ended session: "Ended ok after 41 min." · next steps · Changed · the last
//!   terminal lines;
//! - a title row: "12 sessions · Add the CSV import · acme/api" · state counts · a table
//!   of its sessions;
//! - a fold, the more line, a group head ([`head_peek`]) or the marked rows
//!   ([`marks_vm`]): a verdict with counts and a table of the sessions;
//! - a watched session (PLAN 11.5): title, boxed `CLOUD`, the state block of the watch pane
//!   ([`StateBlockVm`], made by `watch_pane::state_block`) · verdict · reason · Activity
//!   ([`PeekActivity`], the rows of `activity::session_rows`: at least [`MIN_LINES`] rows,
//!   as many as fit, equal events in a row are one row `× n`, the head has the source
//!   ages) · Changed and Checks with the `github` age · Facts (the cloud pane's:
//!   Branch, PR, Diff, Origin, Last push; what the state block says is not said twice) with
//!   the dim last row "Not reported by claude.ai: model, tokens, context, cost". No
//!   terminal line, no last message (the watched read is not called), no word of how it is
//!   read (I19). Its compact foot has the newest Activity row. Every age is text from the
//!   one 10 s clock; the blocks are made on data change only ([`watched_blocks`]).
//!
//! **I10.** No field here holds the question, an option or a command of a session. The
//! terminal lines are the lines above the open question (`lens::above_lines`); the
//! reason is from the fixed list (`queue::Reason`).
//!
//! **A block without data is not drawn** (§9.1; §21 row 27): `None`, an empty list, an
//! empty text. A block that loads is [`PeekBlock::Loading`] (static skeleton rows); a
//! block that failed to load is [`PeekBlock::Failed`], one warn line in its place:
//! "Could not load checks — {reason}" ([`warn_line`]).
//!
//! **The detail** ([`PeekSrc`]) is loaded off the UI thread by the window, as for the
//! round-3 brief: [`PeekLoader`] says when to load (one load per rest of the selection,
//! [`neil_core::detail::REST_MS`] = the 120 ms of the follow), numbers the loads so a late
//! result is dropped, and keeps the last 32 (`neil_core::detail::Loader`; [`load_target`]
//! is what to read). The window runs the read on its blocking pool and gives the result
//! to [`PeekLoader::finish`]; nothing here does I/O.
//!
//! Readings:
//! - **The verdict follows the state of the row** (the bucket of the rail): a session
//!   that asks has none (its reason is the line); a stuck one has the "CI failed" row or
//!   none (`verdict::of_stuck`: the reason sentence says the stall); "Working." is only
//!   for a row that is moving.
//! - **The verdict with no detail yet** is made from what the rail knows and says no
//!   number it does not have ("Working.", "#479 is ready for review."); a quiet session
//!   has no verdict until its commits are known (never "No commits yet." by default).
//! - **Tokens**: Neil has the tokens of the last 24 h per session, not in and out, so the
//!   fact is `206k in the last 24 h`.
//! - **Group** is the person's own group of the session; a session under its repository
//!   has no Group fact (no placeholder).
//! - **Why kept** (the table of a fold, a group or the marks): `kept · asks`, `kept ·
//!   stuck`, `kept · moving`, `kept · pinned`, `kept · PR open`, `kept · moved today`
//!   (its last event is under 24 h old); a row with none is safe to archive.
//! - **The table** lists the first [`TABLE_ROWS`] sessions; the rest is "+n more".
//! - **The state cell of a title row's table**: the state word and the pull request
//!   (`review · #471`); the commits ahead are not known for a row.
use super::{
    HandledAct, LensId, ObjectRef,
    activity::{self, time_text},
    age::{age_short, age_text, wait_text},
    cloud_pane,
    lens::{self, LensRow, NEEDS_YOU, RowId, STATES},
    line::group_digits,
    pane::PaneSrc,
    queue::{self, Reason},
    reach::{self, RowSource},
    verdict,
    watch_pane::{self, StateBlockVm},
};
use crate::{
    ReduceCtx, UiState,
    brief::{self, DetailTarget, Lists, Load},
    model::SessionDetail,
    rail::{Bucket, Check, Fact, Mark},
};
use neil_board::SessionView;
use neil_core::{SessionId, detail};
use std::collections::BTreeSet;

/// A peek this wide or wider has two inner columns (§9.3 "Peek").
pub const TWO_COLUMNS_FROM: u32 = 880;
/// The width of the right inner column: Changed, Checks, Facts.
pub const RIGHT_COLUMN: u32 = 400;
/// The terminal lines a hosted peek has at least (§9.3).
pub const MIN_LINES: usize = 6;
/// The terminal lines a peek has at most.
pub const MAX_LINES: usize = 32;
/// The sessions a table names before "+n more".
pub const TABLE_ROWS: usize = 12;
/// The commits and the files of Changed at least (§9.3: newest 3 subjects, top 3 files;
/// more in a tall peek, [`changed_rows`]).
pub const CHANGED_ROWS: usize = 3;
/// The commits and the files of Changed in a tall peek.
pub const CHANGED_ROWS_MAX: usize = 7;

/// The commits and the files Changed lists beside `lines` terminal lines
/// ([`lines_that_fit`]): [`CHANGED_ROWS`] in a short peek, one more for each four lines
/// the page has beyond [`MIN_LINES`], at most [`CHANGED_ROWS_MAX`] (§4.4: the room of a
/// 1920 screen is used by the blocks, not left empty).
pub fn changed_rows(lines: usize) -> usize {
    (CHANGED_ROWS + lines.saturating_sub(MIN_LINES) / 4).min(CHANGED_ROWS_MAX)
}

/// The terminal lines of a peek beside a column of `lines` lines: what is left under the
/// title, the verdict and the reason, at least [`MIN_LINES`], at most [`MAX_LINES`].
pub fn lines_that_fit(lines: u32) -> usize {
    (lines as usize)
        .saturating_sub(8)
        .clamp(MIN_LINES, MAX_LINES)
}

/// What the window loaded for the session of the selected row, off the reducer. The
/// caller gives the detail of that session and of no other.
#[derive(Clone, Copy, Default)]
pub struct PeekSrc<'a> {
    /// Its events and pull requests (checks by name).
    pub detail: Option<&'a SessionDetail>,
    /// Its commits and files, or where their load stands ([`PeekLoader::lists`]).
    pub lists: Option<&'a Lists>,
    /// The checks could not be loaded: the reason.
    pub checks_error: Option<&'a str>,
}

/// What the peek is of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PeekKind {
    Hosted,
    Watched,
    Ended,
    /// A title row.
    Title,
    /// A fold, the more line, a group head.
    #[default]
    Set,
    /// The marked rows (§9.4).
    Marks,
}

/// A block of the peek that is loaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PeekBlock<T> {
    /// Under way: static skeleton rows.
    Loading,
    Ready(T),
    /// One warn line in the place of the block: "Could not load checks — {reason}".
    Failed(String),
}

/// The warn line of a block that failed to load (§9.1, §17 row 17).
pub fn warn_line(what: &str, reason: &str) -> String {
    format!("Could not load {what} — {reason}")
}

/// Changed (§9.3 "Peek"): the newest commits, the files with the most change, the total.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangedVm {
    /// A watched peek: `github 41s ago` (§7.1); empty for a hosted one.
    pub age: String,
    /// `4 files · +299 −292`.
    pub head: String,
    /// (short sha, subject), newest first, [`CHANGED_ROWS`] at most.
    pub commits: Vec<(String, String)>,
    /// (path, `+148`, `−0`), largest first, [`CHANGED_ROWS`] at most.
    pub files: Vec<(String, String, String)>,
    /// `+1 more file · 4 commits ahead of main`.
    pub foot: String,
}

/// Checks by name, failed first (§9.3 "Peek"). A result is a word (§15).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChecksVm {
    /// A watched peek: `github 41s ago` (§7.1); empty for a hosted one.
    pub age: String,
    /// `#489 · 3 of 5 passed`.
    pub head: String,
    /// (name, `failed` / `running` / `passed` / …).
    pub rows: Vec<(String, &'static str)>,
}

/// One row of the Activity of a watched peek: its age on the one clock, the event, `× n`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekActivityRow {
    /// `14s`, `1m`, `2h 10m`; empty while the clock has no value.
    pub age: String,
    pub text: String,
    /// `× 3` for equal events that follow each other (§7.2).
    pub times: Option<String>,
}

/// The Activity of a watched peek (§9.3 "Peek"): at least [`MIN_LINES`] rows, as many as
/// fit, newest first. The head has the source ages of its rows. Made from
/// [`activity::activity_vm`], the rows of the watch pane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekActivity {
    /// `cloud 12s ago · github 2m ago`; empty when no row shown is polled.
    pub head: String,
    pub rows: Vec<PeekActivityRow>,
    /// "Start of what Neil has seen." under the oldest row, when it is shown.
    pub foot: String,
    /// No change since Neil first saw the session: the text instead of rows.
    pub empty: String,
}

/// A table of sessions in a peek.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekTable {
    /// The names of the columns; the first, the mark, has none.
    pub columns: Vec<&'static str>,
    pub rows: Vec<PeekTableRow>,
    /// `+7 more`; empty when every session is a row.
    pub more: String,
}

impl PeekTable {
    /// Drops the named columns in which no row has a cell, so the first column left takes
    /// their width ("a column with no data in any row is not drawn", user feedback
    /// round 2). The mark column stays; with no rows nothing is dropped.
    pub fn prune_empty(&mut self) {
        let mut i = 0;
        while !self.rows.is_empty() && i + 1 < self.columns.len() {
            let c = i + 1;
            if self
                .rows
                .iter()
                .all(|r| r.cells.get(c - 1).is_none_or(String::is_empty))
            {
                self.columns.remove(c);
                for r in &mut self.rows {
                    if c - 1 < r.cells.len() {
                        r.cells.remove(c - 1);
                    }
                }
            } else {
                i += 1;
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekTableRow {
    pub id: Option<SessionId>,
    pub mark: Option<Mark>,
    /// The cells after the mark, one for each named column.
    pub cells: Vec<String>,
}

/// The peek of the selected row (§9.1, §9.3). Never the question, an option, a command or
/// the last message (I10); a watched row has no terminal line and no word of how it is
/// read (I19).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekVm {
    pub id: Option<RowId>,
    pub kind: PeekKind,
    pub title: String,
    pub mark: Option<Mark>,
    /// A watched session: the boxed `CLOUD`.
    pub cloud: bool,
    /// The state word and the age: `moving · 55s ago`, `asks · waiting ≥ 2d`.
    pub state: String,
    /// `acme/api · lo · split-router-module · Work`; a title row: `12 sessions · Add the
    /// CSV import · acme/api`.
    pub sub: String,
    /// One sentence, a pure function of the facts ([`verdict::verdict`]); with marks
    /// "18 marked, 10 safe to archive."; an ended session "Ended ok after 41 min.".
    pub verdict: String,
    /// A needs-you row: "Asks a question. `Enter` shows it on the stage."
    pub reason: String,
    /// The words of the reason: `asks a question · on claude.ai`.
    pub reason_words: String,
    /// An ended session: its next steps (key, words).
    pub next_steps: Vec<(String, String)>,
    /// A title row: a count for each state present (mark, count, word).
    pub counts: Vec<(Mark, usize, &'static str)>,
    /// `Terminal lo · last 32 lines`; empty with no lines.
    pub lines_head: String,
    /// Hosted only: the terminal lines above the open question, oldest first. They take
    /// the room that is left: at least [`MIN_LINES`], as many as fit.
    pub lines: Vec<String>,
    pub changed: Option<PeekBlock<ChangedVm>>,
    pub checks: Option<PeekBlock<ChecksVm>>,
    /// Label and value, in the order drawn; only what exists.
    pub facts: Vec<(&'static str, String)>,
    /// A watched peek: the state block (mark · state word · `running for 41m · since …
    /// · last event 38s ago`), the one of the watch pane.
    pub state_block: Option<StateBlockVm>,
    /// A watched peek: Activity in place of the terminal lines (§9.3).
    pub activity: Option<PeekActivity>,
    /// A watched peek: the right side of the head of Facts (`cloud 12s ago · github 41s
    /// ago`, only the sources of its rows).
    pub facts_head: String,
    /// A watched peek: the dim last row of Facts.
    pub not_reported: String,
    pub table: Option<PeekTable>,
    /// Under the table of a title row: "2 more are in Needs you".
    pub note: String,
    /// A session that Neil hosts (the peek has a terminal part).
    pub hosted: bool,
    /// The peek is 880 or wider: title, verdict and the terminal lines on the left;
    /// Changed, Checks and Facts on the right, [`RIGHT_COLUMN`] wide.
    pub two_columns: bool,
}

/// The foot of a list with no side peek (§9.3): four lines of the selected row. An empty
/// line is not drawn.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FootVm {
    pub id: Option<RowId>,
    pub mark: Option<Mark>,
    /// Line 1: title, state and age.
    pub title: String,
    pub state: String,
    /// Line 2: the verdict, or the reason of a needs-you row.
    pub verdict: String,
    /// Line 3: repository, branch, PR and checks in one line.
    pub facts: String,
    /// Line 4: the last terminal line above the question (hosted). A watched row has its
    /// last Activity row here (phase 11.5); never a last message.
    pub last: String,
}

impl FootVm {
    /// The four lines, top down.
    pub fn lines(&self) -> [String; 4] {
        let first = match self.state.is_empty() {
            true => self.title.clone(),
            false => format!("{} · {}", self.title, self.state),
        };
        [
            first,
            self.verdict.clone(),
            self.facts.clone(),
            self.last.clone(),
        ]
    }
}

fn state_word(b: Bucket) -> &'static str {
    STATES.iter().find(|s| s.0 == b).map_or("", |s| s.3)
}

fn place(f: &Fact) -> &'static str {
    if f.local { "lo" } else { "cl" }
}

/// What one session's peek and foot are made from.
struct Sess<'a> {
    id: &'a SessionId,
    f: &'a Fact,
    v: SessionView,
    hosted: bool,
    ended: bool,
    /// `Some`: it is in Needs you.
    reason: Option<Reason>,
    /// The wait of a needs-you row is a lower bound.
    at_least: bool,
    since: i64,
}

fn sess<'a>(st: &'a UiState, ctx: &ReduceCtx, id: &'a SessionId) -> Option<Sess<'a>> {
    let f = st.rail.get(id)?;
    let v = (ctx.view)(id)?;
    let r = reach::reach(&v, st.attach_unavailable.contains(&v.profile));
    let hosted = r.hosted();
    let item = (st.stage.queue.items.iter()).find(|i| i.kind.session() && i.key.id == id.as_str());
    let opened = match item {
        Some(_) => None,
        None => (st.stage.opened.get(id).copied())
            .filter(|_| matches!(f.bucket, Bucket::Needs | Bucket::Stuck)),
    };
    let reason = (item.is_some() || opened.is_some())
        .then(|| queue::reason(f, item.and_then(|i| i.ask), opened));
    Some(Sess {
        id,
        f,
        hosted,
        ended: hosted && crate::next_steps::ended(&v.facts.status),
        reason,
        // Plain age; `≥` only where no start is known (an opened cloud session).
        at_least: item.is_none() && !hosted && opened.is_some(),
        since: item.map_or(f.since, |i| i.since),
        v,
    })
}

impl Sess<'_> {
    /// The state of the row (`lens::state_in`): stuck by Neil's own rule when the queue
    /// lists a session the rail has moving.
    fn bucket(&self) -> Bucket {
        lens::state_in(self.f, self.reason.is_some())
    }

    fn mark(&self) -> Mark {
        match self.bucket() == self.f.bucket {
            true => self.f.mark,
            false => Mark::Stuck,
        }
    }

    /// `moving · 55s ago`; a needs-you row `asks · waiting ≥ 2d`.
    fn state(&self, now: i64) -> String {
        let word = match self.ended {
            true => "ended",
            false => state_word(self.bucket()),
        };
        match self.reason {
            Some(_) => format!(
                "{word} · waiting {}",
                wait_text(self.since, now, self.at_least)
            ),
            None => match age_text(self.f.last_change, now) {
                a if a.is_empty() => word.into(),
                a => format!("{word} · {a} ago"),
            },
        }
    }

    fn repo(&self) -> &str {
        (self.v.facts.repo.as_deref()).unwrap_or(self.f.repo_full.as_str())
    }

    fn branch(&self, src: &PeekSrc) -> String {
        match src.detail {
            Some(d) => brief::branch(&self.v, d),
            None => self.v.branch.clone(),
        }
        .or_else(|| self.f.branch.clone())
        .unwrap_or_default()
    }

    /// The verdict (module doc): from the detail when it is here, else from the rail.
    fn verdict(&self, src: &PeekSrc) -> String {
        if self.ended {
            let Some(d) = src.detail else {
                return String::new();
            };
            let f = brief::verdict_facts(&self.v, d, &Lists::default(), brief::State::Exited);
            let ran = (f.ran_secs)
                .map(|s| format!(" after {}", brief::span(s)))
                .unwrap_or_default();
            return match f.exit_code {
                Some(0) | None => format!("Ended ok{ran}."),
                Some(c) => format!("Ended with exit {c}."),
            };
        }
        let f = self.f;
        let bucket = self.bucket();
        let failed_pr = (f.check == Some(Check::Failed)).then_some(f.pr).flatten();
        let facts = match src.detail {
            Some(d) => {
                let none = Lists::default();
                let lists = src.lists.filter(|l| l.load == Load::Idle);
                // The bucket of the rail is the state of the row: a session that does not
                // move there (a running terminal that stalled or is quiet) is not "Working.".
                let s = match brief::state(&self.v, d, self.hosted) {
                    brief::State::Moving if bucket != Bucket::Moving => brief::State::Quiet,
                    s => s,
                };
                let vf = brief::verdict_facts(&self.v, d, lists.unwrap_or(&none), s);
                match verdict::of_brief(s, &vf) {
                    // The commits are not known: nothing is said of them.
                    Some(verdict::Facts::QuietNoCommits { .. }) if vf.ahead.is_none() => None,
                    v => v,
                }
            }
            None => match (bucket, f.pr) {
                (Bucket::Moving, _) => Some(verdict::Facts::Moving { last_hour: None }),
                (Bucket::Ready, Some(pr)) => Some(verdict::Facts::Review {
                    pr,
                    checks: None,
                    lines: None,
                    files: None,
                }),
                _ => None,
            },
        };
        // What asks has its reason for a line; what is stuck has the "CI failed" row or
        // its reason (`verdict::of_stuck`).
        let facts = match bucket {
            Bucket::Needs => None,
            Bucket::Stuck => verdict::of_stuck(facts, failed_pr),
            _ => facts,
        };
        facts.map(|f| verdict::verdict(&f)).unwrap_or_default()
    }

    fn pr_fact(&self, src: &PeekSrc) -> String {
        let pr = src.detail.and_then(brief::newest_pr);
        match (pr, self.f.pr) {
            (Some(p), _) if !p.stage.is_empty() => {
                format!("#{} · {}", p.number, p.stage.replace('_', " "))
            }
            (Some(p), _) => format!("#{}", p.number),
            (None, Some(n)) => format!("#{n}"),
            (None, None) => String::new(),
        }
    }

    /// Facts (§9.3): repository, branch, PR, profile, group, parent, started, context,
    /// tokens; only what exists.
    fn facts(&self, st: &UiState, src: &PeekSrc, now: i64) -> Vec<(&'static str, String)> {
        let v = &self.v;
        let parent = (v.parent.as_ref())
            .and_then(|p| st.rail.get(p))
            .map(|f| f.title.clone());
        let started = (src.detail)
            .and_then(|d| d.events.iter().find(|e| e.kind == "session.spawned"))
            .map(|e| format!("{} ago", age_text(e.ts.unix_timestamp(), now)));
        let tokens: u64 = (st.tokens.get(self.id)).map_or(0, |h| h.iter().map(|x| x.1).sum());
        let subagents = match v.subagents.len() {
            0 => String::new(),
            n => format!(
                "{n} · {} running",
                v.subagents.iter().filter(|a| a.running).count()
            ),
        };
        let mut facts = vec![
            ("Repository", self.repo().to_string()),
            ("Branch", self.branch(src)),
            ("PR", self.pr_fact(src)),
            ("Profile", v.profile.clone()),
            ("Group", own_group(st, self.id).unwrap_or_default()),
            ("Parent", parent.unwrap_or_default()),
            ("Subagents", subagents),
            ("Started", started.unwrap_or_default()),
            (
                "Context",
                (v.facts.context).map_or(String::new(), |c| format!("{}%", c.percent)),
            ),
            (
                "Tokens",
                match tokens {
                    0 => String::new(),
                    t => format!("{} in the last 24 h", kilo(t)),
                },
            ),
        ];
        facts.retain(|f| !f.1.is_empty());
        facts
    }
}

/// `182k`, `1.2M`, `940`.
fn kilo(n: u64) -> String {
    match n {
        0..1000 => n.to_string(),
        1000..1_000_000 => format!("{}k", n / 1000),
        _ => format!("{}.{}M", n / 1_000_000, n % 1_000_000 / 100_000),
    }
}

/// The person's own group of a session, by name.
pub(super) fn own_group(st: &UiState, id: &SessionId) -> Option<String> {
    fn has(n: &neil_board::TreeNode, id: &SessionId) -> bool {
        &n.id == id || n.children.iter().any(|c| has(c, id))
    }
    (st.all.groups.iter())
        .filter(|g| g.user.is_some())
        .find(|g| g.roots.iter().any(|r| has(r, id)))
        .map(|g| g.title.clone())
}

/// Changed, from the lists of the loader. `None`: nothing to draw.
fn changed(lists: Option<&Lists>, rows: usize) -> Option<PeekBlock<ChangedVm>> {
    let l = lists?;
    match &l.load {
        Load::Loading => return Some(PeekBlock::Loading),
        Load::Failed(cause) => return Some(PeekBlock::Failed(warn_line("changes", cause))),
        Load::Idle => {}
    }
    if l.commits.is_empty() && l.files.is_empty() {
        return None;
    }
    let files_total = (l.files_total).map_or(l.files.len(), |n| n as usize);
    let (add, del) = l
        .add_del
        .unwrap_or_else(|| (l.files.iter()).fold((0, 0), |(a, d), f| (a + f.1, d + f.2)));
    let files_word = |n: usize| format!("{n} {}", if n == 1 { "file" } else { "files" });
    let mut foot = vec![];
    if files_total > rows.min(l.files.len()) {
        foot.push(format!(
            "+{} more {}",
            files_total - rows.min(l.files.len()),
            if files_total - rows.min(l.files.len()) == 1 {
                "file"
            } else {
                "files"
            }
        ));
    }
    if let Some(n) = l.ahead.filter(|n| *n > 0) {
        foot.push(format!(
            "{n} {} ahead of main",
            if n == 1 { "commit" } else { "commits" }
        ));
    }
    Some(PeekBlock::Ready(ChangedVm {
        age: String::new(),
        head: format!("{} · +{add} −{del}", files_word(files_total)),
        commits: (l.commits.iter().take(rows))
            .map(|c| (c.2.clone(), c.1.clone()))
            .collect(),
        files: (l.files.iter().take(rows))
            .map(|f| {
                // No deletions: no `−0` cell (round 2), the additions say it.
                let del = if f.2 == 0 {
                    String::new()
                } else {
                    format!("−{}", f.2)
                };
                (f.0.clone(), format!("+{}", f.1), del)
            })
            .collect(),
        foot: foot.join(" · "),
    }))
}

/// The word of a check result (§15), and its place in the order: failed first.
fn check_word(bucket: &str) -> (u8, &'static str) {
    match bucket {
        "fail" => (0, "failed"),
        "cancel" => (1, "cancelled"),
        "pending" => (2, "running"),
        "pass" => (3, "passed"),
        "skipping" => (4, "skipped"),
        _ => (2, "queued"),
    }
}

/// Checks of the newest pull request, by name, failed first.
fn checks(src: &PeekSrc) -> Option<PeekBlock<ChecksVm>> {
    if let Some(reason) = src.checks_error {
        return Some(PeekBlock::Failed(warn_line("checks", reason)));
    }
    let p = brief::newest_pr(src.detail?)?;
    if p.check_runs.is_empty() {
        return None;
    }
    let mut rows: Vec<(u8, String, &'static str)> = (p.check_runs.iter())
        .map(|(name, bucket)| {
            let (rank, word) = check_word(bucket);
            (rank, name.clone(), word)
        })
        .collect();
    neil_core::sort::by_key(&mut *rows, |r| r.0);
    let passed = rows.iter().filter(|r| r.2 == "passed").count();
    Some(PeekBlock::Ready(ChecksVm {
        age: String::new(),
        head: format!("#{} · {passed} of {} passed", p.number, rows.len()),
        rows: rows.into_iter().map(|r| (r.1, r.2)).collect(),
    }))
}

/// Why the archive would keep a session (module doc); `None`: safe to archive.
pub fn why_kept(f: &Fact, now: i64) -> Option<&'static str> {
    match f.bucket {
        Bucket::Needs => return Some("kept · asks"),
        Bucket::Stuck => return Some("kept · stuck"),
        Bucket::Moving => return Some("kept · moving"),
        _ => {}
    }
    if f.pinned {
        Some("kept · pinned")
    } else if f.pr.is_some() {
        Some("kept · PR open")
    } else if f.last_change > 0 && now - f.last_change < 86_400 {
        Some("kept · moved today")
    } else {
        None
    }
}

/// The table of a fold, a group or the marks: mark · title · branch · PR · why kept · age.
fn set_table(st: &UiState, ids: &[&SessionId], now: i64) -> (PeekTable, usize, usize) {
    let (mut safe, mut open_pr) = (0, 0);
    let mut rows = Vec::with_capacity(ids.len().min(TABLE_ROWS));
    for id in ids {
        let Some(f) = st.rail.get(*id) else { continue };
        let why = why_kept(f, now);
        safe += usize::from(why.is_none());
        open_pr += usize::from(why == Some("kept · PR open"));
        if rows.len() < TABLE_ROWS {
            rows.push(PeekTableRow {
                id: Some((*id).clone()),
                mark: Some(f.mark),
                cells: vec![
                    f.title.clone(),
                    f.branch.clone().unwrap_or_default(),
                    f.pr.map_or(String::new(), |n| format!("#{n}")),
                    why.unwrap_or("").into(),
                    age_text(f.last_change, now),
                ],
            });
        }
    }
    let mut table = PeekTable {
        columns: vec!["", "Title", "Branch", "PR", "Why kept", "Age"],
        more: match ids.len().saturating_sub(rows.len()) {
            0 => String::new(),
            n => format!("+{} more", group_digits(n)),
        },
        rows,
    };
    table.prune_empty();
    (table, safe, open_pr)
}

/// The peek of a set of sessions: a fold, the more line, a group.
fn set_peek(
    st: &UiState,
    id: Option<RowId>,
    title: String,
    ids: &[&SessionId],
    now: i64,
) -> PeekVm {
    set_peek_of(st, id, title, ids, 0, now)
}

/// The sessions of the folded group head at `row` that are listed in Needs you: the head
/// counts them, the fold does not hold them.
fn folded_needs(b: &lens::Built, row: usize, held: usize) -> usize {
    (b.counts(row)).map_or(0, |c| c.iter().sum::<usize>().saturating_sub(held))
}

/// [`set_peek`] of a folded group, `needs` of its sessions in Needs you.
fn set_peek_of(
    st: &UiState,
    id: Option<RowId>,
    title: String,
    ids: &[&SessionId],
    needs: usize,
    now: i64,
) -> PeekVm {
    let (table, safe, open_pr) = set_table(st, ids, now);
    PeekVm {
        id,
        kind: PeekKind::Set,
        title,
        verdict: verdict::verdict(&verdict::Facts::Set {
            sessions: ids.len(),
            safe,
            open_pr,
            needs,
        }),
        table: Some(table),
        ..PeekVm::default()
    }
}

/// The peek while rows are marked (§9.4): the table of the marked sessions, "18 marked,
/// 10 safe to archive." and for each row why it is kept. `id`: the selected row (the
/// follow of the peek goes by it).
pub fn marks_vm(st: &UiState, marks: &BTreeSet<SessionId>, id: Option<RowId>, now: i64) -> PeekVm {
    let ids: Vec<&SessionId> = marks
        .iter()
        .filter(|id| st.rail.contains_key(*id))
        .collect();
    let (table, safe, _) = set_table(st, &ids, now);
    PeekVm {
        id,
        kind: PeekKind::Marks,
        title: format!("{} marked", group_digits(ids.len())),
        verdict: format!(
            "{} marked, {} safe to archive.",
            group_digits(ids.len()),
            group_digits(safe)
        ),
        table: Some(table),
        ..PeekVm::default()
    }
}

/// The peek of the head of Needs you: "312 sessions wait for you. 247 ask, 65 are stuck."
fn needs_peek(st: &UiState, ids: &[&SessionId], now: i64) -> PeekVm {
    let n = |b: Bucket| {
        (ids.iter())
            .filter(|id| st.rail.get(**id).is_some_and(|f| f.bucket == b))
            .count()
    };
    let asks = n(Bucket::Needs);
    let mut vm = set_peek(st, None, NEEDS_YOU.into(), ids, now);
    vm.verdict = verdict::verdict(&verdict::Facts::NeedsYou {
        asks,
        stuck: ids.len() - asks,
    });
    vm
}

/// The peek of a group head, by the name of the group (§9.3 "Peek", last row): a head is
/// never selected, so the list asks for it (a click on the head). `None`: no such head.
pub fn head_peek(st: &UiState, lens: LensId, name: &str, now: i64) -> Option<PeekVm> {
    let b = lens::built(st, lens);
    let at = (b.rows.iter()).position(|r| match r {
        LensRow::Head { name: n } | LensRow::Folded { name: n, .. } => n == name,
        _ => false,
    })?;
    // A folded group: its sessions are behind its count.
    if let LensRow::Folded { ids, .. } = &b.rows[at] {
        let needs = folded_needs(&b, at, ids.len());
        let ids: Vec<&SessionId> = ids.iter().collect();
        return Some(set_peek_of(st, None, name.into(), &ids, needs, now));
    }
    let mut ids: Vec<&SessionId> = vec![];
    for r in &b.rows[at + 1..] {
        match r {
            LensRow::Head { .. } | LensRow::Folded { .. } => break,
            // The stale fold is in no group.
            LensRow::Fold { key, .. } if key == lens::STALE_FOLD => break,
            // The sessions of an open fold or title row follow it as rows.
            LensRow::Fold { ids: i, open, .. } | LensRow::Title { ids: i, open, .. } => {
                if !open {
                    ids.extend(i);
                }
            }
            LensRow::More { ids: i } => ids.extend(i),
            LensRow::Parent {
                id, children, open, ..
            } => {
                ids.push(id);
                if !open {
                    ids.extend(children);
                }
            }
            r => ids.extend(r.session()),
        }
    }
    Some(match name == NEEDS_YOU {
        true => needs_peek(st, &ids, now),
        false => set_peek(st, None, name.into(), &ids, now),
    })
}

/// The peek of a title row: "12 sessions · Add the CSV import · acme/api", the state
/// counts and the table mark · branch · state or reason · where · age.
fn title_peek(
    st: &UiState,
    id: &RowId,
    (group, ids, of, above): (&str, &[SessionId], usize, usize),
    now: i64,
) -> PeekVm {
    let mut counts = [0usize; 5];
    let mut newest: Option<&Fact> = None;
    let mut rows = vec![];
    for sid in ids {
        let Some(f) = st.rail.get(sid) else { continue };
        counts[f.bucket as usize] += 1;
        if newest.is_none_or(|n| f.last_change > n.last_change) {
            newest = Some(f);
        }
        if rows.len() < TABLE_ROWS {
            let state = match (f.bucket, f.pr) {
                (Bucket::Needs | Bucket::Stuck, _) => {
                    queue::reason(f, None, None).words(!f.local, now)
                }
                (b, Some(n)) => format!("{} · #{n}", state_word(b)),
                (b, None) => state_word(b).into(),
            };
            rows.push(PeekTableRow {
                id: Some(sid.clone()),
                mark: Some(f.mark),
                cells: vec![
                    f.branch.clone().unwrap_or_default(),
                    state,
                    place(f).into(),
                    age_text(f.last_change, now),
                ],
            });
        }
    }
    let title = newest.map_or("", |f| super::title_key::without_counters(&f.title));
    let n = match ids.len() == of {
        true => format!("{} sessions", ids.len()),
        false => format!("{} of {of} sessions", ids.len()),
    };
    PeekVm {
        id: Some(id.clone()),
        kind: PeekKind::Title,
        title: title.into(),
        sub: [n.as_str(), title, group]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        counts: (STATES.iter().zip(counts))
            .filter(|s| s.1 > 0)
            .map(|(s, n)| (s.1, n, s.3))
            .collect(),
        table: Some(PeekTable {
            columns: vec!["", "Branch", "State", "Where", "Age"],
            more: match ids.len().saturating_sub(rows.len()) {
                0 => String::new(),
                n => format!("+{n} more"),
            },
            rows,
        })
        .map(|mut t| {
            t.prune_empty();
            t
        }),
        note: match above {
            0 => String::new(),
            1 => "1 more is in Needs you".into(),
            n => format!("{n} more are in Needs you"),
        },
        ..PeekVm::default()
    }
}

/// The peek of row `id` (§9.1, §9.3): `None` for a row that is gone. `lines`: the
/// terminal lines that fit ([`lines_that_fit`]). Made for the row the person selected,
/// shown after [`lens::PEEK_FOLLOW_MS`].
pub fn peek_vm(
    st: &UiState,
    lens: LensId,
    ctx: &ReduceCtx,
    now: i64,
    id: &RowId,
    src: &PeekSrc,
    lines: usize,
) -> Option<PeekVm> {
    let RowId::Object(ObjectRef::Session(sid)) = id else {
        let b = lens::built(st, lens);
        let row = b.rows.iter().find(|r| r.id().as_ref() == Some(id))?;
        fn all(ids: &[SessionId]) -> Vec<&SessionId> {
            ids.iter().collect()
        }
        return Some(match row {
            LensRow::Fold { key, ids, .. } => {
                let title = lens::fold_words(key, ids, st, now);
                set_peek(st, Some(id.clone()), title, &all(ids), now)
            }
            LensRow::More { ids } => {
                let title = lens::more_words(ids, st, now);
                set_peek(st, Some(id.clone()), title, &all(ids), now)
            }
            // A folded group head (§12.4 `c`): the peek of its group.
            LensRow::Folded { name, ids } => {
                let at = (b.rows.iter())
                    .position(|r| std::ptr::eq(r, row))
                    .unwrap_or(0);
                let needs = folded_needs(&b, at, ids.len());
                set_peek_of(st, Some(id.clone()), name.clone(), &all(ids), needs, now)
            }
            LensRow::Title {
                id: t,
                ids,
                of,
                above,
                ..
            } => title_peek(st, id, (&t.group, ids, *of, *above), now),
            // Another object: its name.
            LensRow::Object(_) => PeekVm {
                id: Some(id.clone()),
                title: id.key(),
                ..PeekVm::default()
            },
            // Queue lens (§9.2): a pull request, a run, a config change, a Neil item.
            LensRow::Queued { object, pos } => queued_peek(st, id, object, *pos, now)?,
            // Handled (§6.5 rule 5): the act, its age and what undoes it.
            LensRow::Handled(h) => handled_peek(st, ctx, id, h, now),
            _ => return None,
        });
    };
    let s = sess(st, ctx, sid)?;
    let f = s.f;
    let mut vm = PeekVm {
        id: Some(id.clone()),
        kind: match (s.hosted, s.ended) {
            (true, true) => PeekKind::Ended,
            (true, false) => PeekKind::Hosted,
            (false, _) => PeekKind::Watched,
        },
        title: f.title.clone(),
        mark: Some(s.mark()),
        cloud: !s.hosted,
        state: s.state(now),
        sub: [s.repo(), place(f), &s.branch(src), &s.v.profile]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        verdict: s.verdict(src),
        hosted: s.hosted,
        facts: s.facts(st, src, now),
        changed: changed(src.lists, changed_rows(lines)),
        checks: checks(src),
        ..PeekVm::default()
    };
    // Queue lens (§9.2): the position and why the item is there.
    if lens == LensId::Queue
        && let Some((pos, item)) = (st.stage.queue.items.iter().enumerate())
            .find(|(_, i)| ObjectRef::Session(sid.clone()).is_item(&i.key))
    {
        vm.sub = [vm.sub.clone(), format!("position {}", pos + 1)]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        vm.note = format!("Why here: {}", queue::why_here(item, now));
    }
    if let Some(r) = s.reason {
        let watched = !s.hosted;
        vm.reason_words = r.words(watched, now);
        vm.reason = format!(
            "{} `Enter` shows it on the stage.",
            r.sentence(watched, now)
        );
    }
    if !s.hosted {
        watched_blocks(&mut vm, st, ctx, &s, src, (now, lines));
    }
    if s.hosted {
        vm.lines = lens::above_lines(st, sid, ctx, lines.max(MIN_LINES)).unwrap_or_default();
        if !vm.lines.is_empty() {
            vm.lines_head = format!("Terminal {} · last {} lines", place(f), vm.lines.len());
        } else {
            // B22: no screen to read here (a board row, a terminal not running in this
            // process): what Neil recorded, so the person can judge "stuck" from it.
            let psrc = PaneSrc {
                detail: src.detail,
                lists: src.lists,
                snaps: None,
            };
            vm.activity = Some(peek_activity(st, ctx, &s, &psrc, (now, lines)));
        }
    }
    if s.ended
        && let Some(d) = src.detail
    {
        let km = crate::keymap::Keymap::defaults();
        let steps = crate::next_steps::next_steps(&s.v, &d.prs, &km, ctx.cfg);
        vm.next_steps = (steps.buttons.into_iter())
            .map(|c| (c.keys, c.label))
            .collect();
    }
    Some(vm)
}

/// What the cloud pane's pieces are made from, for the session of a watched row. The pane
/// and the room are not read by the pieces the peek takes (the state block, the facts);
/// they are those of a Focus stage and a compact room.
fn with_cloud_src<R>(
    st: &UiState,
    ctx: &ReduceCtx,
    s: &Sess,
    src: &PaneSrc,
    now: i64,
    f: impl FnOnce(&cloud_pane::Src) -> R,
) -> R {
    let pane = super::Pane::new(ObjectRef::Session(s.id.clone()), super::StageKind::Focus);
    let item =
        (st.stage.queue.items.iter()).find(|i| i.kind.session() && i.key.id == s.id.as_str());
    f(&cloud_pane::Src {
        st,
        ctx,
        pane: &pane,
        src,
        view: &s.v,
        item,
        at: None,
        room: cloud_pane::Room {
            width: 0.0,
            height: 0.0,
            right: None,
        },
        now,
    })
}

/// The facts of a watched row's peek: what the state block and Checks do not say (§7.3
/// "each fact stands once"). The model, tokens, context and cost are not reported: the
/// dim last row says so. Never a placeholder.
const WATCHED_FACTS: [&str; 5] = ["Branch", "PR", "Diff", "Origin", "Last push"];

/// The blocks that a watched peek has and a hosted one has not (§9.3 "Peek", Watched
/// session): the state block, Activity in place of the terminal lines, the source ages of
/// Changed, Checks and Facts, and the facts of the cloud pane with the dim "Not reported"
/// row. No terminal line and no last message (I10, I19). `(now, lines)`: the 10 s clock
/// and the rows that fit.
fn watched_blocks(
    vm: &mut PeekVm,
    st: &UiState,
    ctx: &ReduceCtx,
    s: &Sess,
    src: &PeekSrc,
    (now, lines): (i64, usize),
) {
    let psrc = PaneSrc {
        detail: src.detail,
        lists: src.lists,
        snaps: None,
    };
    let linked = s.v.cloud_session_id.is_some();
    let as_of = st.source_as_of;
    let checks = src.detail.and_then(|d| activity::checks_vm(d, as_of, now));
    let (state_block, facts) = with_cloud_src(st, ctx, s, &psrc, now, |cs| {
        let facts: Vec<(&'static str, String)> = (cloud_pane::fact_rows(cs, checks.as_ref()))
            .into_iter()
            .filter_map(|(k, v)| {
                let k = WATCHED_FACTS.iter().find(|w| **w == k)?;
                (!v.is_empty()).then_some((*k, v))
            })
            .collect();
        (watch_pane::state_block(cs, Some(s.mark())), facts)
    });
    vm.activity = Some(peek_activity(st, ctx, s, &psrc, (now, lines)));
    vm.state_block = Some(state_block);
    vm.facts_head = reach::head_ages(
        facts
            .iter()
            .map(|(k, _)| reach::fact_source_linked(k, true, linked)),
        as_of,
        now,
    );
    vm.facts = facts;
    vm.not_reported = match linked {
        true => cloud_pane::NOT_REPORTED,
        false => cloud_pane::NOT_REPORTED_GITHUB_ONLY,
    }
    .into();
    // The github age of Changed and Checks (§7.1).
    let github = reach::source_age(RowSource::Github, as_of, now);
    if let Some(PeekBlock::Ready(c)) = vm.changed.as_mut() {
        c.age = github.clone();
    }
    if let Some(PeekBlock::Ready(c)) = vm.checks.as_mut() {
        c.age = github;
    }
}

/// The Activity block of a peek (§9.3): at least [`MIN_LINES`] rows, as many as fit.
fn peek_activity(
    st: &UiState,
    ctx: &ReduceCtx,
    s: &Sess,
    psrc: &PaneSrc,
    (now, lines): (i64, usize),
) -> PeekActivity {
    let as_of = st.source_as_of;
    let events = psrc.detail.map_or(&[][..], |d| &d.events[..]);
    let rows = activity::session_rows(st, &s.v, psrc);
    let a = activity::activity_vm(
        &rows,
        0,
        lines.max(MIN_LINES),
        as_of,
        now,
        activity::archived_on_cloud(&s.v, events),
        activity::session_first_seen(st, &s.v, events),
    );
    let time = |t: i64| time_text(t, cloud_pane::offset(ctx));
    PeekActivity {
        head: a.head.clone(),
        rows: (a.rows.iter())
            .map(|r| PeekActivityRow {
                age: age_text(r.at, now),
                text: r.text.clone(),
                times: r.times(),
            })
            .collect(),
        foot: a.foot.map(String::from).unwrap_or_default(),
        empty: a.empty_text(&time).unwrap_or_default(),
    }
}

/// The newest Activity row of a watched session in one line, for the foot: `Edited
/// src/auth/verify.rs × 3 · 14s`. A session with nothing changed since Neil first saw it
/// has none; never a message (I19).
fn last_activity(st: &UiState, s: &Sess, src: &PeekSrc, now: i64) -> String {
    let psrc = PaneSrc {
        detail: src.detail,
        lists: src.lists,
        snaps: None,
    };
    let rows = activity::session_rows(st, &s.v, &psrc);
    let events = src.detail.map_or(&[][..], |d| &d.events[..]);
    let a = activity::activity_vm(
        &rows,
        0,
        1,
        st.source_as_of,
        now,
        activity::archived_on_cloud(&s.v, events),
        None,
    );
    let Some(r) = a.rows.first() else {
        return String::new();
    };
    let mut line = r.text.clone();
    if let Some(t) = r.times() {
        line = format!("{line} {t}");
    }
    match age_text(r.at, now) {
        a if a.is_empty() => line,
        a => format!("{line} · {a}"),
    }
}

/// The peek of a Queue row that is no session (§9.2): what it is, its place in the queue
/// and why it is there. The words are the item's own and fixed words of its kind; nothing
/// is read from outside.
fn queued_peek(
    st: &UiState,
    id: &RowId,
    object: &ObjectRef,
    pos: usize,
    now: i64,
) -> Option<PeekVm> {
    let item =
        (st.stage.queue.items.get(pos.wrapping_sub(1))).filter(|i| object.is_item(&i.key))?;
    Some(PeekVm {
        id: Some(id.clone()),
        title: item.title.clone(),
        mark: None,
        state: queue::why_here(item, now),
        sub: [
            item.kind.word().to_string(),
            item.repo.clone(),
            item.profile.clone(),
            format!("position {pos}"),
        ]
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" · "),
        reason: format!(
            "{}. `Enter` shows it on the stage.",
            queue::needs_words(item, None, now)
        ),
        ..PeekVm::default()
    })
}

/// The peek of a Handled row (§6.5 rule 5): the act and what undoes it. The title is
/// read now (the act holds none); no question, option or answer text is in it.
fn handled_peek(st: &UiState, ctx: &ReduceCtx, id: &RowId, h: &HandledAct, now: i64) -> PeekVm {
    let title = match h.key.id.parse::<SessionId>() {
        Ok(sid) if h.key.kind.session() => st.rail.get(&sid).map(|f| f.title.clone()),
        _ => st
            .stage
            .extra
            .iter()
            .find(|e| e.kind == h.key.kind && e.id == h.key.id)
            .map(|e| e.title.clone()),
    };
    let ago = age_short(h.at, now);
    PeekVm {
        id: Some(id.clone()),
        title: title.unwrap_or_else(|| h.key.id.clone()),
        state: queue::handled_word(h.act),
        sub: [
            h.key.kind.word().to_string(),
            match ago.is_empty() {
                true => String::new(),
                false => format!("{ago} ago"),
            },
        ]
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" · "),
        reason: format!(
            "{}.",
            queue::handled_note(st, h, super::cloud_pane::offset(ctx))
        ),
        ..PeekVm::default()
    }
}

/// The foot of row `id` (§9.3 "Compact and a lens in a pane").
pub fn foot_vm(
    st: &UiState,
    lens: LensId,
    ctx: &ReduceCtx,
    now: i64,
    id: &RowId,
    src: &PeekSrc,
) -> Option<FootVm> {
    let RowId::Object(ObjectRef::Session(sid)) = id else {
        let p = peek_vm(st, lens, ctx, now, id, src, 0)?;
        return Some(FootVm {
            id: p.id,
            title: p.title,
            verdict: p.verdict,
            facts: p.sub,
            ..FootVm::default()
        });
    };
    let s = sess(st, ctx, sid)?;
    let f = s.f;
    let watched = !s.hosted;
    let checks = match checks(src) {
        Some(PeekBlock::Ready(c)) => (c.head.split_once(" · ")).map(|h| h.1.to_string()),
        Some(PeekBlock::Failed(line)) => Some(line),
        _ => None,
    }
    .or_else(|| {
        f.pr?;
        Some(
            match f.check? {
                Check::Failed => "checks failed",
                Check::Running => "checks running",
                Check::Ok => "checks passed",
            }
            .into(),
        )
    });
    let pr = f.pr.map(|n| format!("#{n}"));
    Some(FootVm {
        id: Some(id.clone()),
        mark: Some(s.mark()),
        title: f.title.clone(),
        state: s.state(now),
        verdict: match s.reason {
            Some(r) => r.words(watched, now),
            None => s.verdict(src),
        },
        facts: [Some(s.repo().to_string()), Some(s.branch(src)), pr, checks]
            .into_iter()
            .flatten()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
        last: match s.hosted {
            true => lens::last_line(st, sid, ctx).unwrap_or_default(),
            false => last_activity(st, &s, src, now),
        },
    })
}

// ---------------------------------------------------------------------------------------
// The detail loader (§9.1; §21 row 26)
// ---------------------------------------------------------------------------------------

/// What to read for the peek of session `id`: its branch against the default branch on
/// GitHub (a cloud session), or the working tree of an ended local session. `None`:
/// nothing to load (Changed is then not drawn). Read-only either way.
pub fn load_target(
    ctx: &ReduceCtx,
    id: &SessionId,
    detail: &SessionDetail,
) -> Option<DetailTarget> {
    brief::detail_target(&(ctx.view)(id)?, detail)
}

/// The loader of the peek's detail: one load per rest of the selection, a generation
/// number so a late result is dropped, the last 32 kept (module doc). Pure: the window
/// runs the read off the UI thread.
#[derive(Debug, Default)]
pub struct PeekLoader {
    loader: detail::Loader,
}

impl PeekLoader {
    /// The peek is on `row` at `now_ms`. A session with `last_change` starts the rest of
    /// [`detail::REST_MS`]; a row that is no session, or none, drops a rest that runs and
    /// a result that is late.
    pub fn rest(&mut self, row: Option<&RowId>, last_change: i64, now_ms: u64) {
        match row {
            Some(RowId::Object(ObjectRef::Session(id))) => {
                self.loader.select(id.as_str(), last_change, now_ms);
            }
            _ => self.loader.clear(),
        }
    }

    /// The load to start now, once the selection has rested: at most one for a rest, none
    /// for a session whose detail is kept and has not changed.
    pub fn due(&mut self, now_ms: u64) -> Option<detail::Request> {
        self.loader.due(now_ms)
    }

    /// When [`PeekLoader::due`] can next give a load: the one timer of the rest.
    pub fn due_at(&self) -> Option<u64> {
        self.loader.due_at()
    }

    /// A load ended. `false`: it was of an older selection and is dropped.
    pub fn finish(&mut self, req: &detail::Request, out: detail::Outcome, now_ms: u64) -> bool {
        self.loader.finish(req, out, now_ms)
    }

    /// The number of the selection; a load carries the one it was asked with.
    pub fn generation(&self) -> u64 {
        self.loader.generation()
    }

    /// The details kept ([`detail::CACHE_MAX`] at most).
    pub fn kept(&self) -> usize {
        self.loader.cached()
    }

    /// Changed of session `id` for [`PeekSrc::lists`]: the lists, the skeleton while they
    /// load, or the cause of a failed load. `now`: unix seconds, for the commit ages.
    pub fn lists(&mut self, id: &SessionId, now: i64) -> Lists {
        self.loader.touch(id.as_str());
        match self.loader.view(id.as_str()) {
            detail::Block::Ready(l) => Lists::from_detail(&l, now),
            detail::Block::Loading => Lists {
                load: Load::Loading,
                ..Lists::default()
            },
            detail::Block::Failed { cause } => Lists {
                load: Load::Failed(cause),
                ..Lists::default()
            },
        }
    }
}

#[cfg(test)]
mod prune_tests {
    use super::*;

    #[test]
    fn a_column_with_no_cell_in_any_row_is_dropped() {
        let row = |c: &[&str]| PeekTableRow {
            id: None,
            mark: None,
            cells: c.iter().map(|s| s.to_string()).collect(),
        };
        let mut t = PeekTable {
            columns: vec!["", "Title", "Branch", "PR", "Age"],
            rows: vec![row(&["a", "", "#1", "1d"]), row(&["b", "", "", "2d"])],
            more: String::new(),
        };
        t.prune_empty();
        assert_eq!(t.columns, ["", "Title", "PR", "Age"]);
        assert_eq!(t.rows[0].cells, ["a", "#1", "1d"]);
        assert_eq!(t.rows[1].cells, ["b", "", "2d"]);
    }
}
