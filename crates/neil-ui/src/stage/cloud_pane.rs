//! The Triage pane of a watched session (stage-spec §4.4, §7, §7.1, §7.2; PLAN task 8.3):
//! what Neil knows of a session that runs on claude.ai, each block with the age of its
//! source, and the away card that is the one way to the place where it can be driven.
//!
//! Feature-free and pure: [`blocks`] makes the blocks of [`super::pane::PaneVm`] from the
//! session's view, what the window loaded for it ([`PaneSrc`]) and the age clock. Every
//! word is made here; the GUI (`gui/stage_watched.rs`) only maps them. Nothing on a watched
//! object says "terminal", "tail" or "live", and none of its keys is an answer key (§7.5).
//!
//! | Width | Blocks |
//! |-------|--------|
//! | compact (< 900) | one column: away card · Activity (at least 3 rows) · facts row · last message · recap |
//! | narrow (900–1099) | main: recap · last message · Activity. Right 340: Facts · Set aside · away card (Up next yields first) |
//! | mid, wide | main column 1: recap · last message · Activity; main column 2: Changed · Checks · Commits; right: Facts · Up next · Set aside · away card |
//!
//! Readings (the spec names the blocks; these are the rules on today's data):
//! - **Main column 2 needs room**: with less than [`COLUMNS_FROM_PX`] of main area the main
//!   area is one column, and Changed, Checks and Commits yield (§4.4: later blocks yield);
//!   Facts already say the checks, the diff and the branch.
//! - **Rows per window** are estimated from the window height and the wrapped prose above
//!   Activity, so the foot says the truth about what is below. `PgDn` pages Activity
//!   (`Pane::evidence_page`); its cap is drawn only with more than one page.
//! - **`/` find** has no reducer act in a pane that is no lens, so its cap is not drawn.
//! - **A time is the clock time of the config's zone** (`time_text`); an age is text from
//!   the one age clock, never `0s`.
//! - **Check time and duration** are not carried by the snapshot (module doc of
//!   [`super::activity`]): a check row has its result and name, and says no more.
use super::line::POLL_SECS;
use super::{
    ObjectRef, Pane,
    activity::{
        self, Archived, CheckResult, ChecksVm, CommitsVm, archived_on_cloud, checks_vm, commits_vm,
        time_text,
    },
    age, handoff,
    keys::{ObjectKind, Scope},
    pane::{Block, CHANGED_ROWS, Chip, Col, PaneSrc, Placed, UpNextRow, object_chips, wrap},
    queue::QueueItem,
    reach,
    reach::RowSource,
    watched::{self, WatchedRead},
};
use crate::views::ledger::limits::clock;
use crate::{ReduceCtx, UiState, brief, inbox, rail, rail::Bucket};
use neil_board::SessionView;

/// Below this main-area width (px) the main area is one column (module doc).
pub const COLUMNS_FROM_PX: f32 = 900.0;
/// Width of main column 2 (px).
pub const COL2_PX: f32 = 400.0;
/// Facts on one page, with the room of a column.
pub const FACTS_ROWS_WATCHED: usize = 8;
/// Facts on one page in a compact pane (§4.4: three facts; `]` pages).
pub const FACTS_ROWS_COMPACT: usize = 3;
/// Activity rows at least, in a compact pane (§4.4).
pub const ACTIVITY_ROWS_MIN: usize = 3;
/// Rows of the right column's Up next block (§7.2).
pub const UP_NEXT_NOTE: &str = "read only · yields first";
/// The last dim row of Facts (§7.2).
pub const NOT_REPORTED: &str = "Not reported by claude.ai: model, tokens, context, cost";
/// The last dim row of Facts of a session found on GitHub only: nothing of it is from
/// claude.ai (§7.6, mockup 48).
pub const NOT_REPORTED_GITHUB_ONLY: &str = "Not reported: state, model, tokens, context, cost";
/// The second paragraph of "What it did" for a session found on GitHub only.
pub const NO_STATE_REPORTED: &str =
    "No state is reported for it: it may work, wait or be finished.";
/// The words of the away card's button.
pub const OPEN_WORDS: &str = "Open on claude.ai and answer there";
/// The words of its second button, and the command it stands for.
pub const ATTACH_WORDS: &str = "Attach here…";
pub const ATTACH_CMD: &str = "claude --cloud";
/// The one dim line when attach is off for the login (§7.2).
pub const ATTACH_OFF: &str = "Attach here is not available for this login.";
/// The head of the card of a session with no claude.ai link.
pub const NO_LINK_HEAD: &str = "NO CLAUDE.AI LINK";
/// The line under its title: what Neil can show.
pub const NO_LINK_NOTE: &str = "Neil can show its pushes and its pull request. Whether it works, waits or has stopped is not known.";
/// Its foot: why there is no key.
pub const NO_LINK_FOOT: &str =
    "Its pushes, checks and pull request are shown here. No page opens for it, so there is no key.";
/// The words of its button.
pub const NO_LINK_PR_WORDS: &str = "Show the pull request beside";
/// The foot of the away card (§7.2).
pub const AWAY_FOOT: &str = "Neil cannot send to this session. Opening sets it aside for 10 min; it comes back if it still waits.";

// Measures (px) the row estimates use; they are those of `neil.css`.
const BLOCK_CHROME: f32 = 38.0;
const FOOT_ROW: f32 = 22.0;
const ROW_H: f32 = 24.0;
const TALL_ROW_H: f32 = 30.0;
/// The notice row (px).
const NOTICE_H: f32 = 36.0;
/// A row of Up next (px).
const UP_ROW_H: f32 = 42.0;
const PROSE_LINE: f32 = 19.5;
const GAP: f32 = 12.0;
/// The Line, the pane head, the action row and the main area's padding.
const FRAME_H: f32 = 32.0 + 44.0 + 36.0 + 28.0;
/// The estimate of the away card in a compact pane.
const AWAY_COMPACT_H: f32 = 250.0;
/// The estimate of the facts row in a compact pane.
const FACTS_ROW_COMPACT_H: f32 = 118.0;
/// Rows of Changed at least, and at most.
const CHANGED_MIN: usize = 3;
const CHANGED_MAX: usize = 12;
/// Files and commits the window loads for a stage pane (the pane shows what fits).
pub const LISTS_LOADED: usize = CHANGED_MAX;

/// Room (px) that Changed keeps in column 2 at least, and the chrome of the commit block.
const COMMITS_CHANGED_MIN: f32 = BLOCK_CHROME * 3.0 + CHANGED_MIN as f32 * TALL_ROW_H + GAP * 2.0;

/// The gap between the rows of a block (px; `neil.css`: `.stage-blk.w`).
const ROW_GAP: f32 = 2.0;

/// The px of the Checks block in column 2.
fn checks_rows_px(c: Option<&ChecksVm>) -> f32 {
    c.map_or(0.0, |c| c.rows.len() as f32 * (TALL_ROW_H + ROW_GAP))
}

/// A paragraph block: What it did, Its last message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SaidVm {
    /// `What it did`, `Its last message`.
    pub title: &'static str,
    /// The right side of the head: `claude.ai · Tue 14:03`.
    pub head: String,
    /// The first paragraph has the full colour; the others are dim.
    pub paras: Vec<String>,
}

/// One row of Activity: time · source tag · event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityLine {
    pub time: String,
    pub source: RowSource,
    pub text: String,
    /// `× 3`: the equal events in a row this line stands for; `None` for one event.
    pub times: Option<String>,
}

/// The Activity block (§7.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActivityBlock {
    /// `cloud 12s ago · github 41s ago`; empty when no row shown is polled.
    pub head: String,
    pub rows: Vec<ActivityLine>,
    /// The foot's words: "Start of what Neil has seen.", or `12 of 16 rows · older rows
    /// with PgDn`. Empty with the empty text.
    pub foot: String,
    /// The caps of the foot that act now: `PgDn page` with more than one page.
    pub keys: Vec<Chip>,
    /// The block takes the room that is left (not in a compact pane, where blocks keep
    /// their height and the later ones yield).
    pub fills: bool,
    /// "Neil first saw this session at {time}. Nothing has changed since."
    pub empty: Option<String>,
    /// `Archived on claude.ai 2d ago.`
    pub archived: Option<String>,
}

/// One row of Checks: result · name · time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckLine {
    pub result: CheckResult,
    pub name: String,
    /// `12s · Tue 13:51`; empty when no source gives it.
    pub meta: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecksBlock {
    pub head: String,
    pub rows: Vec<CheckLine>,
    /// `3 passed · 1 running`, for a compact pane.
    pub summary: String,
}

/// One row of Commits: sha · subject · time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitLine {
    pub sha: String,
    pub subject: String,
    /// `Tue 13:49`; empty when unknown.
    pub time: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitsBlock {
    pub head: String,
    pub rows: Vec<CommitLine>,
}

/// The away card (§7.2): at the place and with the boundary of the decision card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AwayCard {
    /// `ANSWER ON CLAUDE.AI`, `PERMISSION · ON CLAUDE.AI`.
    pub head: &'static str,
    /// `waiting ≥ 2d`; empty when the wait is unknown.
    pub wait: String,
    /// The question (16 semibold), or "It waits for you. Neil could not read what it asks."
    pub title: String,
    /// The line under it: where the question is from, or why it is unknown.
    pub note: String,
    /// `Enter` and its words; its click presses the chord.
    pub open: Chip,
    /// `Shift+D`: only when attach is offered and the key acts.
    pub attach: Option<Chip>,
    /// The one dim line when attach is off for the login.
    pub attach_off: Option<&'static str>,
    pub foot: &'static str,
    /// Compact (§4.4): both buttons share one row, 2 parts and 1 part.
    pub one_row: bool,
}

/// The card of a session with no claude.ai link (§7.6, §17 row 20; mockup 48): where
/// the away card would be. It has no `Enter`: nothing here can open a page for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoLinkCard {
    /// `NO CLAUDE.AI LINK`.
    pub head: &'static str,
    /// `last push 3h ago`; empty when no push is known.
    pub wait: String,
    /// [`watched::NO_LINK`].
    pub title: &'static str,
    pub note: &'static str,
    /// `Shift+O`: only while a pull request exists (the key acts, §2.1).
    pub pr: Option<Chip>,
    pub foot: &'static str,
}

/// A button of a card: the chip (its click presses the chord) and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CardButton {
    pub chip: Chip,
    pub words: &'static str,
}

/// The card of a watched session that is stuck, or whose pull request is ready (§7.6;
/// mockup 49): at the place of the away card, with its boundary. It has no answer key; its
/// buttons are keys of the session that act (`Alt+Enter`, `f`, `Shift+O`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StuckCard {
    /// `FAILED ON CLAUDE.AI`, `NO EVENT BEYOND THE LIMIT`, `CHECKS FAILED ON ITS PR`,
    /// `READY FOR REVIEW`.
    pub head: &'static str,
    /// `stuck ≥ 21h`; empty when the wait is unknown or there is none.
    pub wait: String,
    /// The one line of the card (16 semibold).
    pub title: String,
    /// The line under it: what the reason is, or how Neil knows.
    pub lead: String,
    /// The reason as claude.ai gives it, in a box.
    pub reason: Option<String>,
    /// The first button has the accent boundary.
    pub buttons: Vec<CardButton>,
    /// What Neil cannot do, and where the person can.
    pub foot: String,
    /// The head is warn (stuck); false for a pull request that is ready.
    pub warn: bool,
}

/// The head of a card of a derived stuck session (§7.6: the reason says Neil derived it).
pub const HEAD_DERIVED: &str = "NO EVENT BEYOND THE LIMIT";
/// The head of a card of a session whose pull request has failed checks.
pub const HEAD_CHECKS: &str = "CHECKS FAILED ON ITS PR";
/// The head of a card of a session whose pull request is ready for review.
pub const HEAD_READY: &str = "READY FOR REVIEW";
/// The words of the buttons of a stuck card.
pub const OPEN_PLAIN_WORDS: &str = "Open on claude.ai";
pub const START_PR_WORDS: &str = "Start a session on its PR…";
/// The label of `f` on a watched session: it starts a new session, it sends nothing (§7.5).
pub const START_PR_LABEL: &str = "start a session on its PR…";

/// One row of Set aside (§7.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsideLine {
    pub title: String,
    /// `still waits · checked 12s ago · back at 16:31`, `moving again` (mockup 47).
    pub said: String,
    /// What the last check saw: it moves again (drawn green).
    pub moving: bool,
}

/// The right side of the head of Set aside (§7.4; mockups 45, 47).
pub const ASIDE_HEAD: &str = "opened on claude.ai";

/// The geometry the layout reads (px; logical).
#[derive(Clone, Copy, Debug)]
pub struct Room {
    pub width: f32,
    pub height: f32,
    /// The width of the right column; `None`: compact.
    pub right: Option<u32>,
}

impl Room {
    fn compact(self) -> bool {
        self.right.is_none()
    }

    /// The main area, without its padding.
    fn main(self) -> f32 {
        self.width - self.right.map_or(0.0, |r| r as f32) - 40.0
    }

    fn two_columns(self) -> bool {
        !self.compact() && self.main() + 40.0 >= COLUMNS_FROM_PX
    }

    /// The width of main column 1.
    fn col1(self) -> f32 {
        if self.two_columns() {
            self.main() - COL2_PX - GAP
        } else {
            self.main()
        }
    }
}

/// What the layout is made from.
pub struct Src<'a> {
    pub st: &'a UiState,
    pub ctx: &'a ReduceCtx<'a>,
    pub pane: &'a Pane,
    pub src: &'a PaneSrc<'a>,
    pub view: &'a SessionView,
    pub item: Option<&'a QueueItem>,
    /// The index of the item in the queue.
    pub at: Option<usize>,
    pub room: Room,
    /// The age clock.
    pub now: i64,
}

pub(super) fn offset(ctx: &ReduceCtx) -> i32 {
    ctx.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or_else(String::new, |f| {
        f.to_uppercase().collect::<String>() + c.as_str()
    })
}

/// The lines a paragraph of `text` takes in a column of `col` px (13 px prose).
fn prose_lines(text: &str, col: f32) -> usize {
    let px = (col - 30.0).clamp(80.0, 620.0);
    wrap(text, px, 13.0, None).0.len().max(1)
}

pub(super) fn said_height(paras: &[String], col: f32) -> f32 {
    let lines: usize = paras.iter().map(|p| prose_lines(p, col)).sum();
    BLOCK_CHROME + 6.0 + lines as f32 * PROSE_LINE
}

pub(super) fn said_recap(r: &watched::Recap, time: &dyn Fn(i64) -> String) -> SaidVm {
    let mut paras = vec![r.lines.first().cloned().unwrap_or_default()];
    if r.lines.len() > 1 {
        paras.push(r.lines[1..].join(" "));
    }
    SaidVm {
        title: "What it did",
        head: r.head(time),
        paras,
    }
}

fn said_message(m: &watched::LastMessage, time: &dyn Fn(i64) -> String) -> SaidVm {
    SaidVm {
        title: "Its last message",
        head: m.head(time),
        paras: vec![m.text.clone()],
    }
}

/// The newest pull request of the session, from what the window loaded.
fn newest_pr<'a>(src: &'a PaneSrc) -> Option<&'a crate::model::PrInfo> {
    src.detail
        .and_then(|d| d.prs.iter().max_by_key(|p| p.updated_at))
}

/// Unix seconds of the newest push GitHub reported for the session.
pub(super) fn last_push(src: &PaneSrc) -> Option<i64> {
    src.detail.and_then(|d| {
        (d.events.iter().rev())
            .find(|e| e.kind == "pr.pushed")
            .map(|e| e.ts.unix_timestamp())
    })
}

/// "What it did" of a session found on GitHub only (§7.6, mockup 48): made of its pushes and
/// its pull request, headed `github · {time}`, and it says that no state is reported.
/// `None`: GitHub reported nothing of it yet.
pub(super) fn said_github(s: &Src, time: &dyn Fn(i64) -> String) -> Option<SaidVm> {
    let events = s.src.detail.map(|d| d.events.as_slice())?;
    let pushes = events.iter().filter(|e| e.kind == "pr.pushed").count();
    let newest = (events.iter().rev())
        .find(|e| e.kind.starts_with("pr."))
        .map(|e| e.ts.unix_timestamp())?;
    let at = last_push(s.src).unwrap_or(newest);
    let branch = match pushes {
        0 => "A branch with no push seen".to_string(),
        1 => "A branch with 1 push".to_string(),
        n => format!("A branch with {n} pushes"),
    };
    let pr = match newest_pr(s.src) {
        Some(p) => {
            let draft = if p.draft == Some(true) { "draft " } else { "" };
            match p.stage.as_str() {
                "merged" => "a merged pull request".to_string(),
                "closed" => "a closed pull request".to_string(),
                _ => format!("an open {draft}pull request"),
            }
        }
        None if s.view.prs.is_empty() => "no pull request yet".to_string(),
        None => "a pull request".to_string(),
    };
    let mut first = format!("{branch} and {pr}.");
    let subject = (s.src.lists.and_then(|l| l.commits.first()))
        .map(|c| activity::free(&neil_runner::Redactor::default(), &c.1))
        .filter(|t| !t.is_empty());
    if let Some(t) = subject {
        first.push_str(&format!(" Its last push: “{t}”."));
    }
    Some(SaidVm {
        title: "What it did",
        head: format!("github · {}", time(at)),
        paras: vec![first, NO_STATE_REPORTED.to_string()],
    })
}

/// The facts of a watched session (§7.2): State · Since · Last event · Branch · PR ·
/// Checks · Diff · Origin. A fact that no source gave is left out; none is made up.
pub(super) fn fact_rows(s: &Src, checks: Option<&ChecksVm>) -> Vec<(String, String)> {
    let v = s.view;
    let time = |t: i64| time_text(t, offset(s.ctx));
    let events = s.src.detail.map(|d| d.events.as_slice());
    let mut rows: Vec<(String, String)> = Vec::new();
    let linked = v.cloud_session_id.is_some();
    let archived = events.is_some_and(|e| archived_on_cloud(v, e) != Archived::No);
    let word = if archived {
        Some("Done")
    } else if !linked {
        // §7.6: no state is reported for a session found on GitHub only.
        Some("unknown")
    } else {
        activity::state_word(&v.facts.state)
    };
    if let Some(w) = word {
        rows.push(("State".into(), capital(w)));
    }
    let since = events
        .and_then(|e| inbox::cloud_state_since(e, &v.facts.state))
        .or(s.item.map(|i| i.since))
        .unwrap_or(v.last_change);
    if linked && since > 0 {
        let wait = age::wait_text(since, s.now, true);
        rows.push((
            "Since".into(),
            if wait.is_empty() {
                time(since)
            } else {
                format!("{} · {wait}", time(since))
            },
        ));
    }
    let last = events.and_then(|e| {
        (e.iter().rev())
            .find(|e| {
                matches!(
                    e.kind.as_str(),
                    "session.cloud_status" | "session.cloud_activity"
                )
            })
            .map(|e| e.ts.unix_timestamp())
    });
    if let Some(t) = last.filter(|t| linked && *t > 0) {
        let ago = age::age_text(t, s.now);
        rows.push((
            "Last event".into(),
            if ago.is_empty() {
                time(t)
            } else {
                format!("{} · {ago} ago", time(t))
            },
        ));
    }
    if !linked && let Some(t) = last_push(s.src).filter(|t| *t > 0) {
        let ago = age::age_text(t, s.now);
        rows.push((
            "Last push".into(),
            if ago.is_empty() {
                time(t)
            } else {
                format!("{} · {ago} ago", time(t))
            },
        ));
    }
    let branch = match s.src.detail {
        Some(d) => brief::branch(v, d),
        None => v.branch.clone(),
    };
    if let Some(b) = branch.filter(|b| !b.is_empty()) {
        rows.push(("Branch".into(), b));
    }
    let pr = newest_pr(s.src);
    if let Some(p) = v.prs.first() {
        let mut parts = vec![format!("#{}", p.number)];
        match pr {
            Some(i) => {
                parts.push(if i.draft == Some(true) {
                    "draft".into()
                } else {
                    i.stage.clone()
                });
                parts.push(
                    if i.approved == Some(true) {
                        "approved"
                    } else if i.review_requested == Some(true) {
                        "review requested"
                    } else {
                        "review not asked"
                    }
                    .into(),
                );
            }
            None => parts.push(p.stage.clone()),
        }
        parts.retain(|p| !p.is_empty());
        rows.push(("PR".into(), parts.join(" · ")));
    }
    if let Some(c) = checks {
        let n = |r: CheckResult| c.rows.iter().filter(|x| x.result == r).count();
        let (total, passed) = (c.rows.len(), n(CheckResult::Passed));
        let mut t = format!("{passed} of {total} passed");
        for (r, w) in [
            (CheckResult::Failed, "failed"),
            (CheckResult::Running, "running"),
        ] {
            if n(r) > 0 {
                t.push_str(&format!(" · {} {w}", n(r)));
            }
        }
        rows.push(("Checks".into(), t));
    }
    if let Some(i) = pr
        && let (Some(a), Some(d)) = (i.additions, i.deletions)
    {
        let files = s.src.lists.and_then(|l| l.files_total);
        rows.push((
            "Diff".into(),
            match files {
                Some(f) => format!("+{a} −{d} · {f} files"),
                None => format!("+{a} −{d}"),
            },
        ));
    }
    let repo = v.facts.repo.clone().unwrap_or_default();
    let profile = crate::profiles::label_of(s.st, &v.profile);
    let place = if v.cloud_session_id.is_none() {
        "GitHub only"
    } else {
        "claude.ai"
    };
    let origin: Vec<&str> = [place, repo.as_str(), profile.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    rows.push(("Origin".into(), origin.join(" · ")));
    rows
}

pub(super) fn facts_block(s: &Src, rows: Vec<(String, String)>, per: usize) -> Option<Block> {
    if rows.is_empty() {
        return None;
    }
    let pages = rows.len().div_ceil(per);
    let page = s.pane.facts_page.min(pages - 1);
    let rows: Vec<(String, String)> = rows.into_iter().skip(page * per).take(per).collect();
    let linked = s.view.cloud_session_id.is_some();
    let sources: Vec<RowSource> = (rows.iter())
        .map(|r| reach::fact_source_linked(&r.0, true, linked))
        .collect();
    let not_reported = if linked {
        NOT_REPORTED
    } else {
        NOT_REPORTED_GITHUB_ONLY
    };
    Some(Block::Facts {
        head: reach::head_ages(sources.iter().copied(), s.st.source_as_of, s.now),
        note: (!s.room.compact() && page + 1 == pages).then(|| not_reported.to_string()),
        sources,
        rows,
        page,
        pages,
    })
}

/// Rows of Up next that the right column has room for while Set aside is drawn (§4.4: Up
/// next yields first; mockup 47). `used`: the px the other blocks need. Fewer than
/// [`super::pane::up_next_rows`] gives, never more; without Set aside the column has its
/// three rows.
fn up_next_fit(s: &Src, aside: usize, used: f32) -> usize {
    let rows = super::pane::up_next_rows(aside);
    let free = (s.room.height - FRAME_H - used - BLOCK_CHROME - GAP).max(0.0);
    rows.min((free / UP_ROW_H).floor() as usize)
}

/// The height (px) the away card or the no-link card needs in the right column, from the
/// lines its texts wrap to (about 34 characters of the title and 52 of the lines under it
/// per line).
pub(super) fn card_height(card: Option<&Block>) -> f32 {
    let lines = |t: &str, per: usize| t.chars().count().div_ceil(per).max(1) as f32;
    // Measured on the shots at 1440 × 900: a card is its head, title, lines, buttons and
    // foot, 14 px of padding each side, 10 px between parts.
    match card {
        Some(Block::Away(a)) => {
            let attach = if a.attach.is_some() { 48.0 } else { 20.0 };
            100.0 + 21.0 * lines(&a.title, 34) + 17.0 * lines(&a.note, 52) + attach + 34.0
        }
        Some(Block::NoLink(n)) => {
            let btn = if n.pr.is_some() { 40.0 } else { 0.0 };
            78.0 + 24.0 * lines(n.title, 30) + 17.0 * lines(n.note, 52) + btn + 34.0
        }
        Some(Block::Stuck(c)) => {
            let reason = if c.reason.is_some() { 56.0 } else { 0.0 };
            let btns = 46.0 + 42.0 * c.buttons.len().saturating_sub(1) as f32;
            100.0
                + 22.0 * lines(&c.title, 34)
                + 18.0 * lines(&c.lead, 52)
                + reason
                + btns
                + 17.0 * lines(&c.foot, 52)
        }
        Some(_) => 120.0,
        None => 0.0,
    }
}

fn up_next(s: &Src, rows: usize) -> Option<Block> {
    let items = &s.st.stage.queue.items;
    let rows: Vec<UpNextRow> = (items.iter())
        .skip(s.at.map_or(0, |i| i + 1))
        .take(rows)
        .map(|i| {
            let wait = age::wait_text(i.since, s.now, i.wait_at_least);
            let place = if i.here { "here" } else { "cloud" };
            let repo = rail::short_repo(&i.repo);
            let detail: Vec<&str> = [repo, place, wait.as_str()]
                .into_iter()
                .filter(|d| !d.is_empty())
                .collect();
            let detail = detail.join(" · ");
            UpNextRow {
                tag: super::line::kind_tag(i.kind),
                title: i.title.clone(),
                wait,
                detail,
                mark: super::pane::item_mark(i.kind),
            }
        })
        .collect();
    (!rows.is_empty()).then_some(Block::UpNext(rows))
}

/// The block Set aside of the right column of Triage, on a hosted pane and a watched one
/// (§7.2, §7.4): one row per opened item. `None`: nothing is opened.
pub fn set_aside(st: &UiState, ctx: &ReduceCtx, now: i64) -> Option<Block> {
    let rows: Vec<AsideLine> = (handoff::set_aside(st).into_iter())
        .map(|r| {
            let moving = r.said == handoff::Said::MovingAgain;
            let mut said = r.said_text(now);
            if !moving {
                said.push_str(&format!(
                    " · back at {}",
                    clock(
                        r.opened_at.saturating_add(super::queue::OPENED_SECS),
                        offset(ctx)
                    )
                ));
            }
            AsideLine {
                said,
                moving,
                title: r.title,
            }
        })
        .collect();
    (!rows.is_empty()).then_some(Block::Aside(rows))
}

fn away_card(s: &Src, read: &WatchedRead, time: &dyn Fn(i64) -> String) -> Option<Block> {
    let ask = read.ask.as_ref()?;
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let chips = object_chips(s.st, s.pane, scope, s.ctx);
    let named = |a: &super::StageAction| chips.iter().find(|c| c.action == a.name).cloned();
    let open = named(&super::act::AWAY_OPEN)?;
    let attach = named(&super::act::ATTACH);
    let r = reach::reach(s.view, s.st.attach_unavailable.contains(&s.view.profile));
    let wait = s
        .item
        .map(|i| age::wait_text(i.since, s.now, i.wait_at_least))
        .filter(|w| !w.is_empty())
        .map_or_else(String::new, |w| format!("waiting {w}"));
    Some(Block::Away(AwayCard {
        head: ask.head(),
        wait,
        title: ask.title().to_string(),
        note: ask.note(time),
        open,
        attach_off: (attach.is_none() && r.attach == reach::Attach::Off).then_some(ATTACH_OFF),
        attach,
        foot: AWAY_FOOT,
        one_row: s.room.compact(),
    }))
}

/// The card of a session with no claude.ai link, in the place of the away card (§7.6).
/// Its one key is `Shift+O`, and only while a pull request exists
/// ([`super::dot::related_can_open`]).
fn no_link_card(s: &Src) -> Option<Block> {
    if s.view.cloud_session_id.is_some() {
        return None;
    }
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let pr = (object_chips(s.st, s.pane, scope, s.ctx).into_iter())
        .find(|c| c.action == super::act::RELATED.name);
    let pushed = s.src.detail.and_then(|d| {
        (d.events.iter().rev())
            .find(|e| e.kind == "pr.pushed")
            .map(|e| e.ts.unix_timestamp())
    });
    Some(Block::NoLink(NoLinkCard {
        head: NO_LINK_HEAD,
        wait: pushed.filter(|t| *t > 0).map_or_else(String::new, |t| {
            format!("last push {} ago", age::age_text(t, s.now))
        }),
        title: watched::NO_LINK,
        note: NO_LINK_NOTE,
        pr,
        foot: NO_LINK_FOOT,
    }))
}

/// The card of the right column: no link, else the away card of an ask, else the stuck card.
pub(super) fn card(s: &Src, read: &WatchedRead, time: &dyn Fn(i64) -> String) -> Option<Block> {
    run_locally_card(s)
        .or_else(|| no_link_card(s))
        .or_else(|| away_card(s, read, time))
        .or_else(|| stuck_card(s, read))
}

/// The head of the card of a run-locally request (§6.1).
pub const HEAD_RUN_LOCALLY: &str = "RUN LOCALLY";
/// The words of its buttons: `Shift+S`, `Shift+X`, `i` (§6.1, §12.3).
pub const SHELL_WORDS: &str = "Open a shell with it…";
pub const SKIP_WORDS: &str = "Skip…";
pub const RESULT_WORDS: &str = "Result";

/// The card of a run-locally request (§6.1 "Run-locally request"; PLAN 14.6): what the
/// session asks, the command shown and never run (I15), and the three keys. Reading: the
/// card is the [`StuckCard`] shape (head, title, the text in a monospace box, buttons), in
/// the right column at the place of the away card, so the GUI has no block of its own; the
/// command is on this card only (I10: no Line, strip, peek or lens row has it).
fn run_locally_card(s: &Src) -> Option<Block> {
    let request = super::commit::request(s.st, &s.view.facts.id)?;
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    if scope != Scope::Object(ObjectKind::RunLocally) {
        return None;
    }
    let chips = object_chips(s.st, s.pane, scope, s.ctx);
    let buttons = [
        ("shell_with_command", SHELL_WORDS),
        ("skip", SKIP_WORDS),
        ("result", RESULT_WORDS),
    ]
    .into_iter()
    .filter_map(|(name, words)| {
        let chip = chips.iter().find(|c| c.action == name)?.clone();
        Some(CardButton {
            chip: Chip {
                label: words.to_string(),
                ..chip
            },
            words,
        })
    })
    .collect();
    Some(Block::Stuck(StuckCard {
        head: HEAD_RUN_LOCALLY,
        wait: String::new(),
        title: "It asks you to run a command on this machine.".to_string(),
        lead: "Neil does not run it. A shell opens with it pasted at the prompt.".to_string(),
        reason: Some(request.command.clone()),
        buttons,
        foot: "You press Enter in the shell to run it. Neil never does.".to_string(),
        warn: false,
    }))
}

/// §17 row 21: no pull request yet. GitHub is polled every [`POLL_SECS`]; the line names the
/// time of the next poll, from the last good check (written once with the age clock, the
/// time is a time of day, not a countdown).
fn no_pr(s: &Src) -> Option<Block> {
    if !s.view.prs.is_empty() {
        return None;
    }
    let text = match s.st.source_as_of.github {
        Some(t) => format!(
            "No pull request yet. Neil looks again at {}.",
            clock(t + POLL_SECS, offset(s.ctx))
        ),
        None => "No pull request yet. Neil has not looked at GitHub yet.".to_string(),
    };
    Some(Block::NoPr(text))
}

pub(super) fn activity_block(
    s: &Src,
    rows: &[activity::ActivityRow],
    per: usize,
    fills: bool,
) -> Block {
    let time = |t: i64| time_text(t, offset(s.ctx));
    let events = s.src.detail.map_or(&[][..], |d| &d.events[..]);
    let page = s.pane.evidence_page;
    let vm = activity::activity_vm(
        rows,
        page.saturating_mul(per),
        per,
        s.st.source_as_of,
        s.now,
        archived_on_cloud(s.view, events),
        activity::session_first_seen(s.st, s.view, events),
    );
    let foot = match vm.foot {
        _ if vm.nothing => String::new(),
        Some(f) => f.to_string(),
        None => format!(
            "{} of {} rows · older rows with PgDn",
            vm.offset + vm.rows.len(),
            vm.total
        ),
    };
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let keys = (vm.pages > 1)
        .then(|| super::pane::chip_of(scope, &"pagedown".parse().ok()?))
        .flatten()
        .map(|mut c| {
            c.label = "page".into();
            c
        })
        .into_iter()
        .collect();
    Block::Activity(ActivityBlock {
        head: vm.head.clone(),
        fills,
        empty: vm.empty_text(&time),
        archived: vm.archived.clone(),
        rows: (vm.rows.iter())
            .map(|r| ActivityLine {
                time: time(r.at),
                source: r.source,
                text: r.text.clone(),
                times: r.times(),
            })
            .collect(),
        foot,
        keys,
    })
}

pub(super) fn checks_block(vm: &ChecksVm, time: &dyn Fn(i64) -> String) -> Block {
    Block::Checks(ChecksBlock {
        head: vm.head.clone(),
        summary: vm.summary.clone(),
        rows: (vm.rows.iter())
            .map(|r| {
                let mut meta: Vec<String> = Vec::new();
                if let Some(d) = r.duration_s {
                    meta.push(age::age_text(1, 1 + d.max(0)));
                }
                if let Some(t) = r.at {
                    meta.push(time(t));
                }
                CheckLine {
                    result: r.result,
                    name: r.name.clone(),
                    meta: meta.join(" · "),
                }
            })
            .collect(),
    })
}

/// The width (px) of a commit row of column 2: the column less the padding of its block.
const COMMIT_ROW_PX: f32 = COL2_PX - 30.0;
/// The width of the sha cell and the two gaps of a commit row (`neil.css`: `.stage-sha`,
/// `.stage-tr`).
const COMMIT_SHA_PX: f32 = 58.0;
const COMMIT_GAP_PX: f32 = 10.0;

/// Commits: the subject is cut with " …" to the room that is left of the time, so a long one
/// never runs into it (measured like [`super::pane::cut_line`]).
fn commits_block(vm: &CommitsVm, time: &dyn Fn(i64) -> String, row_px: f32) -> Block {
    Block::Commits(CommitsBlock {
        head: vm.head.clone(),
        rows: (vm.rows.iter())
            .map(|r| {
                let at = r.at.map_or_else(String::new, time);
                let time_px = if at.is_empty() {
                    0.0
                } else {
                    super::pane::text_px(&at, 12.0) + COMMIT_GAP_PX
                };
                let room = row_px - COMMIT_SHA_PX - COMMIT_GAP_PX - time_px - 6.0;
                CommitLine {
                    sha: r.sha.clone(),
                    subject: super::pane::cut_line(&r.subject, room, 12.0),
                    time: at,
                }
            })
            .collect(),
    })
}

/// Changed for a watched pane: the head says the age of GitHub and `top n of m`; the rows
/// take the room that is left in column 2 (`row_px`).
fn changed_block(s: &Src, avail: f32) -> Option<Block> {
    let l = s.src.lists?;
    if l.files.is_empty() {
        return None;
    }
    let total = l.files_total.unwrap_or(l.files.len() as u32);
    let (add, del) = l.add_del.unwrap_or_else(|| {
        (
            l.files.iter().map(|f| f.1).sum(),
            l.files.iter().map(|f| f.2).sum(),
        )
    });
    let room = ((avail - BLOCK_CHROME) / (TALL_ROW_H + ROW_GAP))
        .floor()
        .max(0.0) as usize;
    let n = l
        .files
        .len()
        .min(room.clamp(CHANGED_MIN, CHANGED_MAX))
        .max(CHANGED_ROWS.min(l.files.len()).min(CHANGED_MIN));
    let row_px = ((avail - BLOCK_CHROME) / n as f32 - ROW_GAP)
        .clamp(ROW_H, 38.0)
        .floor() as u32;
    Some(Block::Changed {
        rows: l.files.iter().take(n).cloned().collect(),
        total,
        add,
        del,
        load: l.load.clone(),
        beside_recap: false,
        head: reach::changed_head(s.st.source_as_of, s.now, n, total as usize),
        row_px,
        fills: true,
    })
}

/// The blocks of the pane of a watched session, in the priority of §4.4 with the column
/// of each. `None`: not a session of a pane.
pub fn blocks(s: &Src) -> Vec<Placed> {
    let time = |t: i64| time_text(t, offset(s.ctx));
    let room = s.room;
    let compact = room.compact();
    let read = watched::watched_read(&s.view.facts.state, s.src);
    let rows = activity::session_rows(s.st, s.view, s.src);
    let two = room.two_columns();
    let as_of = s.st.source_as_of;

    let linked = s.view.cloud_session_id.is_some();
    let recap = if linked {
        read.recap.as_ref().map(|r| said_recap(r, &time))
    } else {
        said_github(s, &time)
    };
    // A session with no claude.ai link has no message of its own to show.
    let message = (read.last_message.as_ref().filter(|_| linked)).map(|m| said_message(m, &time));
    let checks = s.src.detail.and_then(|d| checks_vm(d, as_of, s.now));
    let has_pr = !s.view.prs.is_empty();
    // §7.2: the newest 5, "the last two when a pull request exists": the pull request has
    // its own block above (Checks), so the commits yield rows to what the column has room for
    // (mockups 40, 47, 48, 49 show five).
    let commit_rows = if has_pr {
        let after = room.height - FRAME_H - checks_rows_px(checks.as_ref()) - COMMITS_CHANGED_MIN;
        ((after / (TALL_ROW_H + ROW_GAP)).floor().max(0.0) as usize)
            .clamp(activity::COMMITS_ROWS_WITH_PR, activity::COMMITS_ROWS)
    } else {
        activity::COMMITS_ROWS
    };
    let commits = s
        .src
        .lists
        .and_then(|l| commits_vm(l, commit_rows, as_of, s.now));
    let fact_rows = fact_rows(s, checks.as_ref());
    let per_facts = if compact {
        FACTS_ROWS_COMPACT
    } else {
        FACTS_ROWS_WATCHED
    };
    let facts = facts_block(s, fact_rows, per_facts);
    let card = card(s, &read, &time);
    let no_pr = no_pr(s);

    // The rows of Activity: what the window height leaves under the prose above it.
    let col1 = room.col1();
    let avail = (room.height - FRAME_H).max(0.0);
    let above: f32 = if compact {
        AWAY_COMPACT_H + FACTS_ROW_COMPACT_H + GAP * 2.0
    } else {
        let h = |b: &Option<SaidVm>| {
            b.as_ref()
                .map_or(0.0, |v| said_height(&v.paras, col1) + GAP)
        };
        h(&recap) + h(&message)
    };
    let per = (((avail - above - BLOCK_CHROME - FOOT_ROW - 6.0) / ROW_H).floor() as i64)
        .max(ACTIVITY_ROWS_MIN as i64) as usize;
    let activity = activity_block(s, &rows, per, !compact);

    let mut out: Vec<Placed> = Vec::new();
    let mut put = |col: Col, b: Option<Block>| out.extend(b.map(|block| Placed { col, block }));
    let said = |v: Option<SaidVm>| v.map(Block::Said);
    if compact {
        // §4.4, Triage watched compact.
        put(Col::Main, card);
        put(Col::Main, Some(activity));
        put(Col::Main, facts);
        put(Col::Main, no_pr);
        put(Col::Main, said(message));
        put(Col::Main, said(recap));
        return out;
    }
    put(Col::Main, said(recap));
    put(Col::Main, said(message));
    put(Col::Main, Some(activity));
    if two {
        let checks_h = checks.as_ref().map_or(0.0, |c| {
            BLOCK_CHROME + c.rows.len() as f32 * (TALL_ROW_H + ROW_GAP) + GAP
        });
        let commits_h = commits.as_ref().map_or(0.0, |c| {
            BLOCK_CHROME + c.rows.len() as f32 * (TALL_ROW_H + ROW_GAP) + GAP
        });
        put(Col::Main2, changed_block(s, avail - checks_h - commits_h));
        put(Col::Main2, checks.as_ref().map(|c| checks_block(c, &time)));
        put(
            Col::Main2,
            commits
                .as_ref()
                .map(|c| commits_block(c, &time, COMMIT_ROW_PX)),
        );
    }
    let facts_h = match &facts {
        Some(Block::Facts { rows, note, .. }) => {
            BLOCK_CHROME + 26.0 * rows.len() as f32 + if note.is_some() { FOOT_ROW } else { 0.0 }
        }
        _ => 0.0,
    } + if no_pr.is_some() { 28.0 } else { 0.0 };
    put(Col::Right, facts);
    put(Col::Right, no_pr);
    // §4.4: Up next yields first; with no room for a column it is not drawn.
    let aside = set_aside(s.st, s.ctx, s.now);
    let n_aside = handoff::set_aside(s.st).len();
    let aside_h = if n_aside > 0 {
        BLOCK_CHROME + 40.0 * n_aside as f32 + GAP
    } else {
        0.0
    };
    // The notice of a hand-off takes a row of the pane.
    let notice_h = if s.st.stage_vm.notice.is_some() {
        NOTICE_H
    } else {
        0.0
    };
    let used = facts_h + aside_h + card_height(card.as_ref()) + GAP * 2.0 + notice_h;
    let rows = up_next_fit(s, n_aside, used);
    put(
        Col::Right,
        up_next(s, rows).filter(|_| room.right >= Some(400)),
    );
    put(Col::Right, aside);
    put(Col::Right, card);
    out
}

/// Why a stuck watched item is first (§7.6; mockup 49): `here because: failed on claude.ai,
/// stuck ≥ 21h`. `None`: not a stuck item of a watched session, or no reason is known
/// (the shared words of `w` then stand).
pub fn stuck_because(item: &QueueItem, v: &SessionView, now: i64) -> Option<String> {
    if item.kind != super::queue::ItemKind::Stuck {
        return None;
    }
    let why = if v.facts.state == "cloud_failed" {
        "failed on claude.ai"
    } else if item.derived {
        "no event beyond the stuck limit"
    } else if v.prs.iter().any(|p| p.light == neil_core::Light::Red) {
        "checks failed on its PR"
    } else {
        return None;
    };
    let wait = age::wait_text(item.since, now, true);
    Some(if wait.is_empty() {
        format!("here because: {why}")
    } else {
        format!("here because: {why}, stuck {wait}")
    })
}

/// The names of the failing checks of the pull request, cut to a line.
fn failing_names(d: &crate::model::SessionDetail, as_of: reach::SourceAsOf, now: i64) -> String {
    let names: Vec<String> = checks_vm(d, as_of, now)
        .map(|c| {
            (c.rows.iter())
                .filter(|r| r.result == CheckResult::Failed)
                .map(|r| r.name.clone())
                .collect()
        })
        .unwrap_or_default();
    watched::cut(&names.join(", "), 80)
}

/// The stuck limit in words: `2h`.
fn limit_text(st: &UiState) -> String {
    format!("{}h", st.stage.stuck_after_secs() / 3600)
}

/// The card of a stuck watched session or of one whose pull request is ready (§7.6), in the
/// place of the away card. The first matching row of the table:
///
/// | State | Card |
/// |-------|------|
/// | failed | `FAILED ON CLAUDE.AI`: the status detail as the reason; `Alt+Enter` (`f` is in the action row) |
/// | running, no event beyond the limit | `NO EVENT BEYOND THE LIMIT`: Neil says it derived this; `Alt+Enter` |
/// | checks failed on its PR | `CHECKS FAILED ON ITS PR`: the failing names, the last push; `f`, `Shift+O` |
/// | review ready | `READY FOR REVIEW`: the PR card with `Shift+O` |
///
/// Reading: a button is drawn only when the chip is in the object's keys now, so a card
/// never names a key that cannot act (§2.1).
fn stuck_card(s: &Src, read: &WatchedRead) -> Option<Block> {
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let chips = object_chips(s.st, s.pane, scope, s.ctx);
    let button = |name: &str, words: &'static str| {
        (chips.iter().find(|c| c.action == name)).map(|chip| CardButton {
            chip: Chip {
                label: words.to_string(),
                ..chip.clone()
            },
            words,
        })
    };
    let open = button("open_claude", OPEN_PLAIN_WORDS);
    let start = button("start_session_on", START_PR_WORDS);
    let pr = button("related_beside", NO_LINK_PR_WORDS);
    let item = s.item.filter(|i| i.kind == super::queue::ItemKind::Stuck);
    let stuck_wait = || {
        let w = item.map_or_else(String::new, |i| age::wait_text(i.since, s.now, true));
        if w.is_empty() {
            w
        } else {
            format!("stuck {w}")
        }
    };
    let pr_no = s.view.prs.first().map(|p| p.number);
    let can_start = start.is_some();
    let red = s.view.prs.iter().any(|p| p.light == neil_core::Light::Red);
    let buttons = |v: Vec<Option<CardButton>>| v.into_iter().flatten().collect::<Vec<_>>();
    if let Some(f) = read.failure.as_ref() {
        return Some(Block::Stuck(StuckCard {
            head: watched::HEAD_FAILED,
            wait: stuck_wait(),
            title: watched::FAILED_TITLE.to_string(),
            lead: match f.reason {
                Some(_) => "claude.ai gives this reason:".to_string(),
                None => "claude.ai gives no reason. The details are on claude.ai.".to_string(),
            },
            reason: f.reason.as_ref().map(|r| r.text.clone()),
            // `f` is in the action row; the card has the one way to the page (mockup 49).
            buttons: buttons(vec![open]),
            foot: if can_start {
                "Neil cannot restart it. A new session can start from its pull request."
            } else {
                "Neil cannot restart it. The details are on claude.ai."
            }
            .to_string(),
            warn: true,
        }));
    }
    if let Some(i) = item.filter(|i| i.derived) {
        let silent = age::age_text(i.since, s.now);
        return Some(Block::Stuck(StuckCard {
            head: HEAD_DERIVED,
            wait: stuck_wait(),
            title: if silent.is_empty() {
                "It has had no event for a long time.".to_string()
            } else {
                format!("It has had no event for {silent}.")
            },
            lead: format!(
                "Neil derived this: claude.ai still says it is working, and Neil calls a session stuck after {} with no event.",
                limit_text(s.st)
            ),
            reason: None,
            buttons: buttons(vec![open]),
            foot: "Neil cannot see inside it. Opening it on claude.ai shows what it does.".into(),
            warn: true,
        }));
    }
    if red && let Some(n) = pr_no {
        let names = s
            .src
            .detail
            .map(|d| failing_names(d, s.st.source_as_of, s.now))
            .filter(|n| !n.is_empty());
        let push = last_push(s.src)
            .map(|t| age::age_text(t, s.now))
            .filter(|a| !a.is_empty())
            .map(|a| format!("Last push {a} ago."));
        return Some(Block::Stuck(StuckCard {
            head: HEAD_CHECKS,
            wait: stuck_wait(),
            title: match names {
                Some(n_) => format!("Checks failed on #{n}: {n_}"),
                None => format!("Checks failed on #{n}."),
            },
            lead: push.unwrap_or_default(),
            reason: None,
            buttons: buttons(vec![start, pr]),
            foot: if can_start {
                "Neil cannot fix it. A new session can start from its pull request."
            } else {
                "Neil cannot fix it. The checks are on GitHub."
            }
            .to_string(),
            warn: true,
        }));
    }
    let ready = rail::bucket(s.view, s.now) == Bucket::Ready;
    if ready && let Some(n) = pr_no {
        let sum = s
            .src
            .detail
            .and_then(|d| checks_vm(d, s.st.source_as_of, s.now))
            .map(|c| c.summary)
            .filter(|t| !t.is_empty());
        return Some(Block::Stuck(StuckCard {
            head: HEAD_READY,
            wait: String::new(),
            title: format!("Pull request #{n} is ready for review."),
            lead: sum.unwrap_or_default(),
            reason: None,
            buttons: buttons(vec![pr]),
            foot: "It waits for a review, not for an answer. It is no queue item.".into(),
            warn: false,
        }));
    }
    None
}

/// Whether the object is a session with a pane the watched layout applies to.
pub fn applies(st: &UiState, v: Option<&SessionView>, o: &ObjectRef) -> bool {
    matches!(o, ObjectRef::Session(_))
        && v.is_some_and(|v| reach::reach(v, st.attach_unavailable.contains(&v.profile)).watched())
}

/// The spec's order of the action row of a watched ask (§7.2): the registry's rank puts
/// `Shift+D` after the keys every queue item has.
pub const ASK_ROW_ORDER: [&str; 13] = [
    "away_open",
    "open_claude",
    "start_session_on",
    "attach",
    "next_item",
    "snooze",
    "pin",
    "mute",
    "related_beside",
    "archive",
    "note",
    "why",
    "check_now",
];

/// The order of the action row of a watched session that has no away card (§7.6).
pub const STUCK_ROW_ORDER: [&str; 13] = [
    "open_claude",
    "start_session_on",
    "related_beside",
    "attach",
    "next_item",
    "snooze",
    "pin",
    "mute",
    "archive",
    "note",
    "why",
    "check_now",
    "away_open",
];

/// The chips of a watched object in the spec's order; a key that repeats an act of the
/// card (`Alt+Enter`) is left out, and the rest keep their rank.
pub fn order_row(chips: &mut Vec<Chip>) {
    let has_enter = chips.iter().any(|c| c.action == "away_open");
    chips.retain(|c| !(has_enter && c.action == "open_claude"));
    // Without the away card (a stuck session, §7.6; mockup 49) the keys that lead off the
    // page come first: `Alt+Enter`, `f`, `Shift+O`, then the queue keys.
    let order: &[&str] = if has_enter {
        &ASK_ROW_ORDER
    } else {
        &STUCK_ROW_ORDER
    };
    let pos = |c: &Chip| {
        order
            .iter()
            .position(|n| *n == c.action)
            .unwrap_or(order.len())
    };
    neil_core::sort::by_key(&mut *chips, pos);
    for c in chips.iter_mut().filter(|c| c.action == "related_beside") {
        c.label = "PR beside".into();
    }
    for c in chips.iter_mut().filter(|c| c.action == "start_session_on") {
        c.label = START_PR_LABEL.into();
    }
    // The spec writes the arrows as words (`Shift+Right`).
    for c in chips.iter_mut() {
        c.cap = c.cap.replace('→', "Right").replace('←', "Left");
    }
    if let Some(first) = chips.first_mut() {
        first.primary = true;
    }
    for c in chips.iter_mut().skip(1) {
        c.primary = false;
    }
}

/// A watched session of the demo's "Rotate auth tokens" kind, for the tests of this module
/// and of the GUI that maps it.
#[cfg(test)]
pub(crate) mod fixture {
    use super::*;
    use crate::{
        brief::Lists,
        model::{PrInfo, SessionDetail},
        stage::{
            StageKind,
            pane::{PaneVm, StageScreen, screen_with},
            queue,
            reach::SourceAsOf,
        },
    };
    use neil_core::{Event, Light, Location, SessionId, config::Config};
    use neil_rules::SessionFacts;
    use serde_json::{Value, json};
    use std::sync::OnceLock;

    pub const NOW: i64 = 2_000_000_000;

    pub fn cfg() -> &'static Config {
        static C: OnceLock<Config> = OnceLock::new();
        C.get_or_init(|| {
            neil_core::config::load_str(include_str!("../../../../examples/neil.toml")).unwrap()
        })
    }

    pub fn ev(id: i64, kind: &str, at: i64, data: Value) -> Event {
        Event {
            id,
            session_id: "auth".parse().unwrap(),
            ts: time::OffsetDateTime::from_unix_timestamp(at).unwrap(),
            kind: kind.into(),
            data,
        }
    }

    pub fn view(id: &str, state: &str, attach_off_profile: &str) -> SessionView {
        SessionView {
            facts: SessionFacts {
                id: id.parse().unwrap(),
                repo: Some("acme/api".into()),
                status: "exited".into(),
                state: state.into(),
                light: Light::Red,
                age_secs: 186_000,
                unread: 0,
                context: None,
                blocked_children: 0,
            },
            parent: None,
            title: "Rotate auth tokens".into(),
            overlay: Default::default(),
            prs: vec![neil_board::PrView {
                repo: "acme/api".into(),
                number: 482,
                light: Light::Unknown,
                stage: "draft".into(),
            }],
            archived: false,
            attention: vec![],
            profile: attach_off_profile.into(),
            cloud_session_id: Some("session_01Demo".into()),
            location: Location::Cloud,
            agent: Default::default(),
            discovered: true,
            subagents: vec![],
            branch: Some("claude/rotate-auth-tokens".into()),
            status_child: false,
            last_change: NOW - 180_960,
            last_seen: None,
            work_dir: None,
            checkout: None,
            clone_plan: None,
        }
    }

    pub const MESSAGE: &str = "Every active token now reads from tokens_v2. Dropping it cannot be undone from the branch. Drop the legacy token table? The options and the diff are on claude.ai.";

    pub const REASON: &str =
        "git push rejected: non-fast-forward on claude/rotate-auth-tokens. Fetch first.";

    /// A session of each row of the §7.6 table.
    #[derive(Clone, Copy, Debug)]
    pub enum Row {
        Failed,
        Silent,
        ChecksFailed,
        ReviewReady,
        Unknown,
    }

    pub fn row_world(row: Row) -> World {
        let mut w = World::ask();
        let v = &mut w.views[0];
        let status = |at: i64, data: serde_json::Value| ev(9, "session.cloud_status", at, data);
        match row {
            Row::Failed => {
                v.facts.state = "cloud_failed".into();
                v.facts.light = Light::Yellow;
                w.detail.events.push(status(
                    NOW - 75_540,
                    serde_json::json!({"state": "cloud_failed", "detail": REASON}),
                ));
                v.last_change = NOW - 75_540;
            }
            Row::Silent => {
                v.facts.state = "cloud_busy".into();
                v.facts.light = Light::Green;
                v.last_change = NOW - 5 * 3600 - 600;
            }
            Row::ChecksFailed => {
                v.facts.state = "cloud_busy".into();
                v.facts.light = Light::Green;
                v.last_change = NOW - 600;
                v.prs[0].light = Light::Red;
                w.detail.prs[0].check_runs = vec![
                    ("lint".into(), "pass".into()),
                    ("unit tests".into(), "fail".into()),
                    ("integration tests".into(), "fail".into()),
                ];
            }
            Row::ReviewReady => {
                v.facts.state = "cloud_pr".into();
                v.facts.light = Light::Blue;
                v.prs[0].light = Light::Blue;
                v.last_change = NOW - 600;
            }
            Row::Unknown => {
                v.facts.state = "cloud_mystery".into();
                v.facts.light = Light::Grey;
                v.last_change = NOW - 86_400;
            }
        }
        queue::refresh(&mut w.st, &w.views, NOW);
        w
    }

    pub struct World {
        pub st: UiState,
        pub views: Vec<SessionView>,
        pub detail: SessionDetail,
        pub lists: Lists,
    }

    impl World {
        /// A waiting watched session with a recap, a last message, a pull request with
        /// five checks, five commits and fourteen changed files.
        pub fn ask() -> World {
            let status = |id, at, state: &str, extra: Value| {
                let mut d =
                    json!({"state": state, "detail": "", "recap": "", "pending_action": ""});
                d.as_object_mut()
                    .unwrap()
                    .extend(extra.as_object().unwrap().clone());
                ev(id, "session.cloud_status", at, d)
            };
            let events = vec![
                ev(1, "session.discovered", NOW - 185_940, json!({})),
                status(2, NOW - 185_930, "cloud_busy", json!({})),
                ev(
                    3,
                    "pr.pushed",
                    NOW - 181_800,
                    json!({"number": 482, "head_sha": "a3f91c2d07b8"}),
                ),
                status(
                    4,
                    NOW - 180_960,
                    "cloud_waiting",
                    json!({
                        "recap": "Moved token issuance to the new table and added a dual-read path. It stopped before the cleanup step because dropping the old table cannot be undone from the branch.",
                        "last_message": MESSAGE,
                    }),
                ),
                // A later check saw the same state: the wait does not move.
                status(
                    5,
                    NOW - 100_000,
                    "cloud_waiting",
                    json!({"recap": "Moved token issuance to the new table. It stopped before the cleanup step.", "last_message": MESSAGE}),
                ),
            ];
            let pr = PrInfo {
                repo: "acme/api".into(),
                number: 482,
                stage: "open".into(),
                updated_at: NOW - 3000,
                draft: Some(true),
                review_requested: Some(false),
                additions: Some(612),
                deletions: Some(238),
                check_runs: [
                    "lint",
                    "build",
                    "unit tests",
                    "integration tests",
                    "docs check",
                ]
                .iter()
                .map(|n| (n.to_string(), "pass".to_string()))
                .collect(),
                ..Default::default()
            };
            let detail = SessionDetail {
                events,
                prs: vec![pr],
                now: NOW,
                ..Default::default()
            };
            let lists = Lists {
                commits: (0..5)
                    .map(|i| {
                        (
                            format!("{i}h"),
                            format!("Commit number {i}"),
                            format!("a3f91c{i}"),
                        )
                    })
                    .collect(),
                commit_at: (0..5).map(|i| NOW - 4000 - i * 600).collect(),
                files: (0..14)
                    .map(|i| (format!("src/auth/file{i}.rs"), 64 - i as u64, 21))
                    .collect(),
                files_total: Some(14),
                add_del: Some((612, 238)),
                ..Default::default()
            };
            let views = vec![
                view("auth", "cloud_waiting", "default"),
                view("dark", "cloud_waiting", "default"),
            ];
            let mut st = UiState {
                source_as_of: SourceAsOf {
                    cloud: Some(NOW - 12),
                    github: Some(NOW - 41),
                },
                stage_clock: NOW,
                win_h: 900.0,
                ..Default::default()
            };
            queue::refresh(&mut st, &views, NOW);
            let id: SessionId = "auth".parse().unwrap();
            st.stage_vm.panes = vec![Pane::new(ObjectRef::Session(id), StageKind::Triage)];
            st.stage_vm.focus = 0;
            World {
                st,
                views,
                detail,
                lists,
            }
        }

        /// The stage is a Focus stage on the session `auth`: the watch pane (§7.3).
        pub fn focus(&mut self) {
            let id: SessionId = "auth".parse().unwrap();
            self.st.stage_vm.kind = StageKind::Focus;
            self.st.stage_vm.panes = vec![Pane::new(ObjectRef::Session(id), StageKind::Focus)];
            self.st.stage_vm.focus = 0;
        }

        /// The caps of every key of the object in focus that acts now (the `.` list, not
        /// the action row, which drops chips to fit).
        pub fn keys(&self) -> Vec<String> {
            let ctx = ReduceCtx {
                cfg: cfg(),
                guard: &|_| None,
                has_decision: &|_| false,
                view: &|id| self.views.iter().find(|v| &v.facts.id == id).cloned(),
                screen: &|_| None,
                now: NOW,
            };
            let scope = crate::stage::scope(&self.st, &ctx);
            let p = self.st.stage_vm.pane().expect("a pane");
            (crate::stage::pane::object_chips(&self.st, p, scope, &ctx).into_iter())
                .flat_map(|c| c.chords.into_iter().map(|k| k.label()))
                .collect()
        }

        /// Whether pressing the chord of a chip (a click on it) does something now: a
        /// command, a notice, a layer, a pane more or fewer, or a change of what the pane in
        /// focus shows. A chip
        /// whose key does nothing is a dead key (§2.1).
        pub fn acts(&mut self, chord: &crate::KeyChord) -> bool {
            let ctx = ReduceCtx {
                cfg: cfg(),
                guard: &|_| None,
                has_decision: &|_| false,
                view: &|id| self.views.iter().find(|v| &v.facts.id == id).cloned(),
                screen: &|_| None,
                now: NOW,
            };
            let st = &mut self.st;
            let before = st.stage_vm.pane().cloned();
            let panes_before = st.stage_vm.panes.len();
            let stage_before = format!("{:?}", st.stage);
            let cmds = crate::stage::chip(st, chord, &ctx, 1_000_000);
            let mut after = st.stage_vm.pane().cloned();
            // The previous event moves on every key; it is no act.
            if let (Some(a), Some(b)) = (after.as_mut(), before.as_ref()) {
                a.input.prev = b.input.prev;
            }
            !cmds.is_empty()
                || after != before
                || st.stage_vm.panes.len() != panes_before
                || st.stage_vm.notice.is_some()
                || st.stage_vm.layer.is_some()
                || format!("{:?}", st.stage) != stage_before
        }

        pub fn vm_at(&mut self, w: f32, h: f32) -> PaneVm {
            self.st.win_h = h;
            self.st.win_w = w;
            let st = &self.st;
            let ctx = ReduceCtx {
                cfg: cfg(),
                guard: &|_| None,
                has_decision: &|_| false,
                view: &|id| self.views.iter().find(|v| &v.facts.id == id).cloned(),
                screen: &|_| None,
                now: NOW,
            };
            let src = PaneSrc {
                detail: Some(&self.detail),
                lists: Some(&self.lists),
                snaps: None,
            };
            match screen_with(st, &ctx, &src, w, NOW) {
                Some(StageScreen::Pane(p)) => *p,
                other => panic!("no pane: {other:?}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{fixture::*, *};
    use crate::stage::{
        pane::PaneVm,
        queue::{self, ItemKind},
    };
    use neil_core::{Light, SessionId};

    fn col(vm: &PaneVm, c: Col) -> Vec<&'static str> {
        (vm.blocks.iter().filter(|b| b.col == c))
            .map(|b| match &b.block {
                Block::Said(s) => s.title,
                Block::Activity(_) => "activity",
                Block::Changed { .. } => "changed",
                Block::Checks(_) => "checks",
                Block::Commits(_) => "commits",
                Block::Facts { .. } => "facts",
                Block::UpNext(_) => "upnext",
                Block::Aside(_) => "aside",
                Block::Away(_) => "away",
                Block::Reason(_) => "reason",
                Block::Handled(_) => "handled",
                Block::Stuck(_) => "stuck",
                other => panic!("a watched pane has no {other:?}"),
            })
            .collect()
    }

    fn away(vm: &PaneVm) -> &AwayCard {
        (vm.blocks.iter())
            .find_map(|b| match &b.block {
                Block::Away(a) => Some(a),
                _ => None,
            })
            .expect("the away card")
    }

    #[test]
    fn a_watched_ask_at_1440_has_two_main_columns_and_the_away_card_last() {
        let vm = World::ask().vm_at(1440.0, 900.0);
        assert!(!vm.compact);
        assert_eq!(
            col(&vm, Col::Main),
            ["What it did", "Its last message", "activity"]
        );
        assert_eq!(col(&vm, Col::Main2), ["changed", "checks", "commits"]);
        assert_eq!(col(&vm, Col::Right), ["facts", "upnext", "away"]);
        let a = away(&vm);
        assert_eq!(a.head, "ANSWER ON CLAUDE.AI");
        assert_eq!(a.title, "Drop the legacy token table?");
        // The wait counts from the first status that said waiting, not from the newest.
        assert_eq!(a.wait, "waiting ≥ 2d");
        assert_eq!(a.open.cap, "Enter");
        assert_eq!(a.attach.as_ref().map(|c| c.cap.as_str()), Some("Shift+D"));
        assert_eq!(a.attach_off, None);
        assert_eq!(a.foot, AWAY_FOOT);
        assert!(!a.one_row);
        assert!(vm.head.cloud);
        assert_eq!(vm.head.repo, "acme/api");
        assert_eq!(vm.head.because, "here because: oldest ask (waiting ≥ 2d)");
    }

    #[test]
    fn narrow_is_one_main_column_and_up_next_yields() {
        let vm = World::ask().vm_at(1024.0, 768.0);
        assert_eq!(
            col(&vm, Col::Main),
            ["What it did", "Its last message", "activity"]
        );
        assert!(col(&vm, Col::Main2).is_empty());
        assert_eq!(col(&vm, Col::Right), ["facts", "away"]);
    }

    /// §4.4, Triage watched compact: away card · Activity (at least 3 rows) · facts row · last
    /// message · recap. As the height shrinks the card and Activity keep their room, the
    /// rest yields from the end and is named in `behind`; the blocks shown are a prefix of
    /// the table and everything shown fits the body unless card and Activity alone do not.
    #[test]
    fn watched_compact_yields_from_the_end_at_every_height_and_zoom() {
        use crate::stage::pane::{block_px, body_px};
        let order = [
            "away",
            "activity",
            "facts",
            "Its last message",
            "What it did",
        ];
        let mut prev = order.len();
        for h in [1200.0, 900.0, 700.0, 600.0, 500.0, 450.0, 380.0, 300.0] {
            for w in [720.0, 760.0, 899.0] {
                let vm = World::ask().vm_at(w, h);
                let n = col(&vm, Col::Main);
                assert_eq!(n, order[..n.len()], "{w} x {h}: a prefix of the table");
                assert!(n.len() >= 2, "{w} x {h}: the card and Activity stay: {n:?}");
                let rows = vm.blocks.iter().find_map(|b| match &b.block {
                    Block::Activity(a) => Some(a.rows.len()),
                    _ => None,
                });
                assert!(rows >= Some(ACTIVITY_ROWS_MIN), "{w} x {h}: {rows:?}");
                assert_eq!(vm.behind.is_empty(), n.len() == order.len(), "{w} x {h}");
                let used: f32 = vm.blocks.iter().map(|b| block_px(&b.block)).sum();
                let floor: f32 = (vm.blocks.iter().take(2)).map(|b| block_px(&b.block)).sum();
                if floor <= body_px(h, false) {
                    assert!(used <= body_px(h, false), "{w} x {h}: {used} px, {n:?}");
                }
                if w == 720.0 {
                    assert!(n.len() <= prev, "{h}: a block came back");
                    prev = n.len();
                }
            }
        }
        // At 1440 x 900 zoomed to 200 % (720 x 450) the away card and Activity are what is
        // left; the facts row and the messages are behind `PgDn`.
        let z = World::ask().vm_at(720.0, 450.0);
        assert_eq!(col(&z, Col::Main), ["away", "activity"]);
        assert_eq!(z.behind, ["facts", "recap"]);
    }

    #[test]
    /// (At 1200 px high: at 800 the last message and the recap yield, §4.4 and the test below.)
    fn compact_stacks_the_card_activity_facts_message_recap() {
        let vm = World::ask().vm_at(760.0, 1200.0);
        assert!(vm.compact);
        assert!(vm.blocks.iter().all(|b| b.col == Col::Main));
        assert_eq!(
            col(&vm, Col::Main),
            [
                "away",
                "activity",
                "facts",
                "Its last message",
                "What it did"
            ]
        );
        assert!(away(&vm).one_row);
        let rows = vm.blocks.iter().find_map(|b| match &b.block {
            Block::Activity(a) => Some(a.rows.len()),
            _ => None,
        });
        assert!(rows >= Some(ACTIVITY_ROWS_MIN), "{rows:?}");
        // Three facts, `]` pages.
        assert!(vm.blocks.iter().any(|b| matches!(&b.block, Block::Facts { rows, pages, .. } if rows.len() == 3 && *pages > 1)));
    }

    #[test]
    fn an_unread_last_message_is_left_out() {
        let mut w = World::ask();
        for e in &mut w.detail.events {
            if let Some(o) = e.data.as_object_mut() {
                o.remove("last_message");
            }
        }
        let vm = w.vm_at(1440.0, 900.0);
        assert_eq!(col(&vm, Col::Main), ["What it did", "activity"]);
        // The question is then unknown, with its reason.
        let a = away(&vm);
        assert_eq!(a.title, watched::QUESTION_UNKNOWN);
        assert!(!a.note.is_empty());
    }

    #[test]
    fn attach_is_drawn_only_when_offered_else_one_dim_line() {
        let mut w = World::ask();
        w.st.attach_unavailable = vec!["default".to_string()].into_iter().collect();
        let vm = w.vm_at(1440.0, 900.0);
        let a = away(&vm);
        assert_eq!(a.attach, None);
        assert_eq!(a.attach_off, Some(ATTACH_OFF));
        assert!(vm.actions.chips.iter().all(|c| c.action != "attach"));
    }

    #[test]
    fn the_action_row_is_the_specs_order_and_has_no_forbidden_key() {
        let vm = World::ask().vm_at(1440.0, 900.0);
        let names: Vec<&str> = vm.actions.chips.iter().map(|c| c.action).collect();
        let caps: Vec<&str> = vm.actions.chips.iter().map(|c| c.cap.as_str()).collect();
        assert_eq!(
            &caps[..6],
            [
                "Enter",
                "Shift+D",
                "Down",
                "Shift+Down",
                "Shift+Up",
                "Shift+Right"
            ],
            "{caps:?}"
        );
        // `Shift+O` (the PR beside) comes after the keys every queue item has.
        let at = |n: &str| names.iter().position(|x| *x == n);
        assert!(at("related_beside") > at("mute"), "{names:?}");
        assert_eq!(names.last(), Some(&"menu"));
        for forbidden in [
            "answer_select",
            "answer_enter",
            "reply",
            "follow_up",
            "browser_check",
            "open_elsewhere",
            "terminate",
            "shell_new",
            "shell_close",
            "shell_history",
            "shell_tab",
            "terminal_view",
            "type_in_it",
            "open_claude",
        ] {
            assert!(!names.contains(&forbidden), "{forbidden} in {names:?}");
        }
        for c in &vm.actions.chips {
            for chord in &c.chords {
                let k = chord.label();
                for bad in [
                    "Alt+T",
                    "Alt+X",
                    "Alt+H",
                    "Alt+1",
                    "Alt+5",
                    "Ctrl+Shift+T",
                    "Shift+X",
                ] {
                    assert_ne!(k, bad);
                }
                assert!(
                    !["i", "t", "f", "b", "o", "y", "n"].contains(&k.as_str()),
                    "{k}"
                );
            }
            assert!(!c.inert);
        }
    }

    #[test]
    fn every_polled_row_has_its_source_age_in_its_block_head() {
        let vm = World::ask().vm_at(1440.0, 900.0);
        for b in &vm.blocks {
            match &b.block {
                Block::Activity(a) => {
                    let polled = |s: RowSource| a.rows.iter().any(|r| r.source == s);
                    assert_eq!(
                        a.head.contains("cloud 12s ago"),
                        polled(RowSource::Cloud),
                        "{}",
                        a.head
                    );
                    assert_eq!(
                        a.head.contains("github 41s ago"),
                        polled(RowSource::Github),
                        "{}",
                        a.head
                    );
                    assert!(!a.head.is_empty());
                }
                Block::Changed { head, rows, .. } => {
                    assert_eq!(*head, format!("github 41s ago · top {} of 14", rows.len()))
                }
                Block::Checks(c) => assert_eq!(c.head, "github 41s ago"),
                Block::Commits(c) => assert_eq!(c.head, "github 41s ago · newest 5"),
                Block::Facts {
                    head,
                    rows,
                    sources,
                    ..
                } => {
                    assert_eq!(rows.len(), sources.len());
                    assert_eq!(head, "cloud 12s ago · github 41s ago");
                }
                _ => {}
            }
        }
    }

    #[test]
    fn facts_say_each_fact_once_with_the_not_reported_row() {
        let vm = World::ask().vm_at(1440.0, 900.0);
        let (rows, note) = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::Facts { rows, note, .. } => Some((rows.clone(), note.clone())),
                _ => None,
            })
            .unwrap();
        let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
        assert_eq!(
            names,
            [
                "State",
                "Since",
                "Last event",
                "Branch",
                "PR",
                "Checks",
                "Diff",
                "Origin"
            ]
        );
        let get = |n: &str| rows.iter().find(|r| r.0 == n).unwrap().1.clone();
        assert_eq!(get("State"), "Waiting for you");
        assert!(get("Since").ends_with("≥ 2d"), "{}", get("Since"));
        assert_eq!(get("PR"), "#482 · draft · review not asked");
        assert_eq!(get("Checks"), "5 of 5 passed");
        assert_eq!(get("Diff"), "+612 −238 · 14 files");
        assert_eq!(get("Origin"), "claude.ai · acme/api · default");
        assert_eq!(note.as_deref(), Some(NOT_REPORTED));
    }

    #[test]
    fn activity_pages_with_pgdn_and_says_what_is_below() {
        let mut w = World::ask();
        // 40 rows of cloud check noise are not made; use a short window instead.
        let vm = w.vm_at(1440.0, 420.0);
        let a = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::Activity(a) => Some(a.clone()),
                _ => None,
            })
            .unwrap();
        assert!(a.rows.len() >= ACTIVITY_ROWS_MIN);
        if a.keys.is_empty() {
            assert_eq!(a.foot, activity::FOOT);
        } else {
            assert_eq!(a.keys[0].cap, "PgDn");
            assert!(a.foot.contains("older rows with PgDn"), "{}", a.foot);
        }
        // `/` find has no act in a pane: no cap for it.
        assert!(a.keys.iter().all(|c| c.cap != "/"));
        w.st.stage_vm.panes[0].evidence_page = 99;
        let _ = w.vm_at(1440.0, 420.0);
    }

    // --- §17 rows 6, 18 to 22 -------------------------------------------------------

    fn offset_of(c: &neil_core::config::Config) -> i32 {
        c.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60
    }

    fn caps(vm: &PaneVm) -> Vec<&str> {
        vm.actions.chips.iter().map(|c| c.cap.as_str()).collect()
    }

    /// Row 6: the cloud list is down and the ask waited when it was last checked: it
    /// stays, and the head says how old the state is. `Enter` still acts.
    #[test]
    fn row_6_a_stale_cloud_keeps_the_ask_with_a_head_note() {
        let mut w = World::ask();
        w.st.source_as_of.cloud = Some(NOW - 360);
        let vm = w.vm_at(1440.0, 900.0);
        assert!(vm.head.notes.contains(&"cloud state 6m old".to_string()));
        assert_eq!(away(&vm).open.cap, "Enter");
        assert!(w.keys().contains(&"r".to_string()));
        // The Line says the same: the chip (warn), and the wait as a lower bound.
        let line = crate::stage::line::line_vm(&w.st, None, None);
        let chip = line
            .chips
            .iter()
            .find(|c| c.text.starts_with("stale: cloud"));
        let chip = chip.expect("the stale chip");
        assert_eq!(chip.text, "stale: cloud 6m");
        assert_eq!(chip.tone, crate::stage::line::Tone::Warn);
        assert!(line.oldest.starts_with('≥'), "{:?}", line.oldest);
        // A fresh cloud has no such note.
        let vm = World::ask().vm_at(1440.0, 900.0);
        assert!(vm.head.notes.iter().all(|n| !n.starts_with("cloud state")));
    }

    /// Row 18: the question is unknown: the card says so with the reason; `Enter` acts.
    #[test]
    fn row_18_an_unknown_question_keeps_enter() {
        let mut w = World::ask();
        w.detail.events.clear();
        let vm = w.vm_at(1440.0, 900.0);
        let a = away(&vm);
        assert_eq!(a.title, watched::QUESTION_UNKNOWN);
        assert!(!a.note.is_empty());
        assert_eq!(a.open.cap, "Enter");
        assert!(caps(&vm).contains(&"Enter"));
        assert!(w.keys().contains(&"Enter".to_string()));
    }

    /// Row 19: opened and still waiting: the head note, a Set aside row for the others,
    /// and `Enter`.
    #[test]
    fn row_19_opened_and_still_waiting() {
        let mut w = World::ask();
        let (auth, dark): (SessionId, SessionId) =
            ("auth".parse().unwrap(), "dark".parse().unwrap());
        w.st.stage.returned.insert(auth, NOW - 600);
        w.st.stage.opened.insert(dark, NOW - 100);
        let vm = w.vm_at(1440.0, 900.0);
        assert!(
            vm.head
                .notes
                .contains(&"opened 10m ago · still waits".to_string())
        );
        assert_eq!(away(&vm).open.cap, "Enter");
        let aside = vm.blocks.iter().find_map(|b| match &b.block {
            Block::Aside(a) => Some(a.clone()),
            _ => None,
        });
        let aside = aside.expect("the Set aside block");
        assert_eq!(aside.len(), 1);
        let back = clock(NOW - 100 + queue::OPENED_SECS, offset_of(cfg()));
        assert_eq!(
            aside[0].said,
            format!("still waits · checked 12s ago · back at {back}")
        );
        assert!(!aside[0].moving);
        assert_eq!(col(&vm, Col::Right), ["facts", "upnext", "aside", "away"]);
    }

    fn no_link(w: &mut World) {
        w.views[0].cloud_session_id = None;
        w.views[0].facts.state = "cloud_quiet".into();
        w.views[0].facts.light = Light::Blue;
        queue::refresh(&mut w.st, &w.views, NOW);
    }

    /// Row 20: no claude.ai link: the card says so; no `Enter`, no `Alt+Enter`, no attach;
    /// `Shift+O` (its pull request in a pane beside) is its one key.
    #[test]
    fn row_20_no_link_has_the_card_and_no_key_to_open_a_page() {
        let mut w = World::ask();
        no_link(&mut w);
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            let card = vm.blocks.iter().find_map(|b| match &b.block {
                Block::NoLink(c) => Some(c.clone()),
                _ => None,
            });
            let card = card.expect("the no-link card");
            assert_eq!(card.title, watched::NO_LINK);
            // `Shift+O` acts at every width (one pane: it replaces the pane), so the card
            // has its button (§2.1).
            let cap = card.pr.as_ref().map(|c| c.cap.as_str());
            assert_eq!(cap, Some("Shift+O"), "{width}");
            assert!(vm.blocks.iter().all(|b| !matches!(b.block, Block::Away(_))));
            let names: Vec<&str> = vm.actions.chips.iter().map(|c| c.action).collect();
            for no in ["away_open", "open_claude", "attach", "answer_enter"] {
                assert!(!names.contains(&no), "{no} in {names:?} at {width}");
            }
            let keys = w.keys();
            assert!(keys.contains(&"Shift+O".to_string()), "{keys:?}");
            assert!(card.foot.contains("pull request"), "{}", card.foot);
            for no in ["Enter", "Alt+Enter", "Shift+D"] {
                assert!(!keys.contains(&no.to_string()), "{no} in {keys:?}");
            }
            assert!(vm.head.github_only, "GITHUB ONLY in the head");
        }
        // Without a pull request there is no `Shift+O` and the card names none.
        w.views[0].prs.clear();
        let vm = w.vm_at(1440.0, 900.0);
        let card = vm.blocks.iter().find_map(|b| match &b.block {
            Block::NoLink(c) => Some(c.clone()),
            _ => None,
        });
        assert_eq!(card.expect("the card").pr, None);
        assert!(!w.keys().contains(&"Shift+O".to_string()));
    }

    /// Mockup 48: a session found on GitHub only shows what GitHub gives. No `cloud` row
    /// and no `cloud` age in any head, State is Unknown, the recap is synthesized from the
    /// pushes and the pull request, and what is not reported says so.
    #[test]
    fn row_20_a_github_only_session_shows_only_what_github_gives() {
        let mut w = World::ask();
        no_link(&mut w);
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            for b in &vm.blocks {
                match &b.block {
                    Block::Activity(a) => {
                        assert!(
                            a.rows.iter().all(|r| r.source != RowSource::Cloud),
                            "a cloud row at {width}: {:?}",
                            a.rows
                        );
                        assert!(a.rows.iter().any(|r| r.source == RowSource::Github));
                        assert_eq!(a.head, "github 41s ago");
                        // Neil says what it looked for, not what the state was.
                        assert!(
                            a.rows
                                .iter()
                                .any(|r| r.text == "looked for a claude.ai link: none found"),
                            "{:?}",
                            a.rows
                        );
                        assert!(a.rows.iter().all(|r| !r.text.starts_with("cloud check")));
                    }
                    Block::Facts {
                        head,
                        rows,
                        note,
                        pages,
                        ..
                    } => {
                        assert_eq!(head, "github 41s ago");
                        let get = |n: &str| rows.iter().find(|r| r.0 == n).map(|r| r.1.clone());
                        assert_eq!(get("State").as_deref(), Some("Unknown"));
                        assert!(get("Last push").is_some_and(|t| t.ends_with("ago")));
                        assert_eq!(get("Since"), None);
                        assert_eq!(get("Last event"), None);
                        if *pages == 1 {
                            assert_eq!(
                                get("Origin").as_deref(),
                                Some("GitHub only · acme/api · default")
                            );
                        }
                        if let Some(n) = note {
                            assert_eq!(n, NOT_REPORTED_GITHUB_ONLY);
                        }
                    }
                    Block::Said(v) if v.title == "What it did" => {
                        assert!(v.head.starts_with("github · "), "{}", v.head);
                        assert!(!v.head.contains("claude.ai"));
                        assert_eq!(
                            v.paras[0],
                            "A branch with 1 push and an open draft pull request. Its last push: “Commit number 0”."
                        );
                        assert_eq!(
                            v.paras[1],
                            "No state is reported for it: it may work, wait or be finished."
                        );
                    }
                    Block::Said(v) => panic!("{} of a session with no message", v.title),
                    _ => {}
                }
            }
        }
        let vm = w.vm_at(1440.0, 900.0);
        let has = |name: &str| {
            vm.blocks.iter().any(|b| match &b.block {
                Block::Said(v) => v.title == name,
                _ => false,
            })
        };
        assert!(has("What it did") && !has("Its last message"));
    }

    // --- §7.6: stuck, failed, done and unknown -------------------------------------

    fn stuck(vm: &PaneVm) -> Option<&StuckCard> {
        vm.blocks.iter().find_map(|b| match &b.block {
            Block::Stuck(c) => Some(c),
            _ => None,
        })
    }

    fn button_caps(c: &StuckCard) -> Vec<&str> {
        c.buttons.iter().map(|b| b.chip.cap.as_str()).collect()
    }

    fn item_of(w: &World) -> Option<&QueueItem> {
        w.st.stage.queue.items.iter().find(|i| i.key.id == "auth")
    }

    /// failed: a stuck item; the status detail is the reason; `Alt+Enter`, and `f` while a
    /// pull request exists.
    #[test]
    fn row_failed_is_stuck_with_the_status_detail_as_the_reason() {
        let mut w = row_world(Row::Failed);
        let i = item_of(&w).expect("an item");
        assert_eq!((i.kind, i.derived), (ItemKind::Stuck, false));
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            assert_eq!(vm.head.boxed, Some("STUCK"), "{width}");
            let c = stuck(&vm).expect("the card");
            assert_eq!(c.head, watched::HEAD_FAILED);
            assert_eq!(c.title, watched::FAILED_TITLE);
            assert_eq!(c.lead, "claude.ai gives this reason:");
            assert_eq!(c.reason.as_deref(), Some(REASON));
            assert!(c.wait.starts_with("stuck ≥ "), "{:?}", c.wait);
            assert_eq!(button_caps(c), ["Alt+Enter"]);
            assert!(w.keys().contains(&"f".to_string()), "`f` stays a key");
            assert!(c.foot.starts_with("Neil cannot restart it."));
            assert!(c.warn);
            // The row: the keys that lead off the page first.
            if width > 1000.0 {
                let caps = caps(&vm);
                assert_eq!(&caps[..3], ["Alt+Enter", "f", "Shift+O"], "{caps:?}");
            }
            assert!(vm.blocks.iter().all(|b| !matches!(b.block, Block::Away(_))));
        }
        // No pull request: no `f`, the card says where the details are.
        w.views[0].prs.clear();
        w.detail.prs.clear();
        queue::refresh(&mut w.st, &w.views, NOW);
        let vm = w.vm_at(1440.0, 900.0);
        let c = stuck(&vm).expect("the card");
        assert_eq!(button_caps(c), ["Alt+Enter"]);
        assert_eq!(
            c.foot,
            "Neil cannot restart it. The details are on claude.ai."
        );
        assert!(!w.keys().contains(&"f".to_string()));
        // No reason from claude.ai: the card says so and shows no box.
        let mut w = row_world(Row::Failed);
        w.detail.events.pop();
        let c = stuck(&w.vm_at(1440.0, 900.0)).cloned().expect("the card");
        assert_eq!(c.reason, None);
        assert!(
            c.lead.starts_with("claude.ai gives no reason"),
            "{}",
            c.lead
        );
    }

    /// running, no event beyond the limit: stuck; the card says Neil derived it, and
    /// `Alt+Enter` is its key. It has no `f`: its checks did not fail.
    #[test]
    fn row_silent_is_stuck_and_says_neil_derived_it() {
        let mut w = row_world(Row::Silent);
        let i = item_of(&w).expect("an item");
        assert_eq!((i.kind, i.derived), (ItemKind::Stuck, true));
        let vm = w.vm_at(1440.0, 900.0);
        assert_eq!(vm.head.boxed, Some("STUCK"));
        let c = stuck(&vm).expect("the card");
        assert_eq!(c.head, HEAD_DERIVED);
        assert_eq!(c.title, "It has had no event for 5h 10m.");
        assert!(c.lead.starts_with("Neil derived this:"), "{}", c.lead);
        assert!(c.lead.contains("after 2h"), "{}", c.lead);
        assert_eq!(c.reason, None);
        assert_eq!(button_caps(c), ["Alt+Enter"]);
        let keys = w.keys();
        assert!(keys.contains(&"Alt+Enter".to_string()), "{keys:?}");
        assert!(!keys.contains(&"f".to_string()), "{keys:?}");
        // The limit is the config's.
        w.st.stage.stuck_after_h = Some(4);
        queue::refresh(&mut w.st, &w.views, NOW);
        assert!(
            stuck(&w.vm_at(1440.0, 900.0))
                .unwrap()
                .lead
                .contains("after 4h")
        );
        // Activity is the evidence, and Facts say the state with its age.
        let vm = w.vm_at(1440.0, 900.0);
        assert!(
            vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::Activity(_)))
        );
        assert!(vm.blocks.iter().any(
            |b| matches!(&b.block, Block::Facts { rows, .. } if rows.iter().any(|r| r.0 == "State" && r.1 == "Working"))
        ));
    }

    /// checks failed on its PR: stuck; the failing check names and the last push; `f` on
    /// the PR.
    #[test]
    fn row_checks_failed_names_the_checks_and_the_last_push() {
        let mut w = row_world(Row::ChecksFailed);
        let i = item_of(&w).expect("an item");
        assert_eq!((i.kind, i.derived), (ItemKind::Stuck, false));
        let vm = w.vm_at(1440.0, 900.0);
        let c = stuck(&vm).expect("the card");
        assert_eq!(c.head, HEAD_CHECKS);
        assert_eq!(
            c.title,
            "Checks failed on #482: unit tests, integration tests"
        );
        assert_eq!(c.lead, "Last push 2d ago.");
        assert_eq!(button_caps(c), ["f", "Shift+O"]);
        let caps = caps(&vm);
        assert_eq!(&caps[..3], ["Alt+Enter", "f", "Shift+O"], "{caps:?}");
        // The Checks block says the same, by name and result.
        let fails: Vec<&str> = (vm.blocks.iter())
            .filter_map(|b| match &b.block {
                Block::Checks(c) => Some(c),
                _ => None,
            })
            .flat_map(|c| c.rows.iter())
            .filter(|r| r.result == CheckResult::Failed)
            .map(|r| r.name.as_str())
            .collect();
        assert_eq!(fails, ["unit tests", "integration tests"]);
    }

    /// completed, review ready: a Line state, no queue item; the PR card with its `Shift+O`
    /// button.
    #[test]
    fn row_review_ready_is_a_line_state_with_a_pr_card() {
        let mut w = row_world(Row::ReviewReady);
        assert!(item_of(&w).is_none(), "no queue item");
        let q = &w.st.stage.queue;
        assert_eq!(q.counts.review, 1);
        assert!(!q.items.iter().any(|i| i.key.id == "auth"));
        let line = crate::stage::line::line_of(&w.st);
        assert!(
            line.fleet
                .iter()
                .any(|f| f.kind == crate::stage::line::FleetKind::Review && f.n == 1)
        );
        let vm = w.vm_at(1440.0, 900.0);
        let c = stuck(&vm).expect("the card");
        assert_eq!(c.head, HEAD_READY);
        assert_eq!(c.title, "Pull request #482 is ready for review.");
        assert_eq!(button_caps(c), ["Shift+O"]);
        assert!(!c.warn);
        assert!(vm.head.boxed.is_none());
        assert!(w.keys().contains(&"Shift+O".to_string()));
    }

    /// unknown: not in the queue; a quiet ring and "Unknown state"; `Alt+Enter`.
    #[test]
    fn row_unknown_is_quiet_with_alt_enter_and_no_card() {
        let mut w = row_world(Row::Unknown);
        assert!(item_of(&w).is_none(), "no queue item");
        assert_eq!(w.st.stage.queue.counts.quiet, 1);
        let vm = w.vm_at(1440.0, 900.0);
        assert!(stuck(&vm).is_none());
        assert!(
            vm.blocks
                .iter()
                .all(|b| !matches!(b.block, Block::Away(_) | Block::NoLink(_)))
        );
        assert_eq!(vm.head.mark, Some(crate::rail::Mark::Rest));
        let state = vm.blocks.iter().find_map(|b| match &b.block {
            Block::Facts { rows, .. } => rows.iter().find(|r| r.0 == "State").map(|r| r.1.clone()),
            _ => None,
        });
        assert_eq!(state.as_deref(), Some("Unknown state"));
        let keys = w.keys();
        assert!(keys.contains(&"Alt+Enter".to_string()), "{keys:?}");
        assert!(!keys.contains(&"Enter".to_string()), "{keys:?}");
        assert_eq!(caps(&vm)[0], "Alt+Enter");
    }

    /// No link: the card is the no-link card, whatever the PR does; no key at all for it.
    #[test]
    fn row_no_link_keeps_its_own_card_over_a_failed_pr() {
        let mut w = World::ask();
        no_link(&mut w);
        w.views[0].prs[0].light = Light::Red;
        queue::refresh(&mut w.st, &w.views, NOW);
        let vm = w.vm_at(1440.0, 900.0);
        assert!(stuck(&vm).is_none());
        assert!(
            vm.blocks
                .iter()
                .any(|b| matches!(b.block, Block::NoLink(_)))
        );
        let keys = w.keys();
        for no in ["Enter", "Alt+Enter", "Shift+D"] {
            assert!(!keys.contains(&no.to_string()), "{no} in {keys:?}");
        }
        assert!(keys.contains(&"Shift+O".to_string()));
    }

    /// §2.1 and §7.5 for every row: each key drawn (the action row, a card button) acts
    /// through the reducer; no key of a send route or a terminal is drawn or bound.
    #[test]
    fn every_key_of_a_stuck_row_acts_and_none_is_a_send_route() {
        for row in [
            Row::Failed,
            Row::Silent,
            Row::ChecksFailed,
            Row::ReviewReady,
            Row::Unknown,
        ] {
            let mut w = row_world(row);
            let vm = w.vm_at(1440.0, 900.0);
            let mut drawn: Vec<&Chip> = vm.actions.chips.iter().collect();
            if let Some(c) = stuck(&vm) {
                drawn.extend(c.buttons.iter().map(|b| &b.chip));
            }
            assert!(!drawn.is_empty(), "{row:?}");
            for chip in drawn {
                assert!(!chip.inert, "{row:?}: {} is dim", chip.cap);
                let chord = chip.chords.first().expect("a chord");
                // A fresh world per key: a key may change what the next one means.
                let mut fresh = row_world(row);
                let _ = fresh.vm_at(1440.0, 900.0);
                assert!(
                    fresh.acts(chord),
                    "{row:?}: a dead key {} ({})",
                    chip.cap,
                    chip.label
                );
            }
            // Bound keys: none of §7.5, `f` only on a failed session or failed checks.
            let keys = w.keys();
            for no in [
                "i",
                "t",
                "b",
                "o",
                "y",
                "n",
                "Shift+X",
                "Alt+T",
                "Alt+X",
                "Alt+H",
                "Alt+1",
                "Alt+5",
                "Ctrl+Shift+T",
            ] {
                assert!(!keys.contains(&no.to_string()), "{row:?}: {no} in {keys:?}");
            }
            let may_start = matches!(row, Row::Failed | Row::ChecksFailed);
            assert_eq!(
                keys.contains(&"f".to_string()),
                may_start,
                "{row:?}: {keys:?}"
            );
            // Nothing drawn says terminal, tail or live.
            let text = format!("{:?}", vm.blocks).to_lowercase();
            for bad in ["terminal", " tail", "live"] {
                assert!(!text.contains(bad), "{row:?}: {bad}");
            }
            let _ = &mut w;
        }
    }

    /// Mockup 49: the head says why a stuck watched session is first, in the card's words.
    #[test]
    fn the_head_of_a_stuck_watched_session_says_why_it_is_first() {
        let mut w = row_world(Row::Failed);
        let b = w.vm_at(1440.0, 900.0).head.because;
        assert!(
            b.starts_with("here because: failed on claude.ai, stuck ≥ "),
            "{b}"
        );
        let b = row_world(Row::Silent).vm_at(1440.0, 900.0).head.because;
        assert!(
            b.starts_with("here because: no event beyond the stuck limit, stuck ≥ "),
            "{b}"
        );
        let b = row_world(Row::ChecksFailed)
            .vm_at(1440.0, 900.0)
            .head
            .because;
        assert!(
            b.starts_with("here because: checks failed on its PR, stuck ≥ "),
            "{b}"
        );
    }

    /// §7.2: the commits are the newest five while the column has the room, and the last
    /// two when it has not (a pull request exists).
    #[test]
    fn commits_are_five_with_room_and_two_without() {
        let heads = |h: f32| {
            let vm = World::ask().vm_at(1440.0, h);
            vm.blocks
                .iter()
                .find_map(|b| match &b.block {
                    Block::Commits(c) => Some(c.rows.len()),
                    _ => None,
                })
                .expect("commits")
        };
        assert_eq!(heads(900.0), 5);
        assert_eq!(heads(560.0), 2);
    }

    /// §2.1: `[` has a cap only with an earlier page of Facts and `]` only with a later one;
    /// with one page the row has neither (a key that cannot act is not drawn).
    #[test]
    fn the_facts_page_keys_are_in_the_row_only_when_they_page() {
        let mut w = World::ask();
        let names = |vm: &PaneVm| -> Vec<&'static str> {
            vm.actions.chips.iter().map(|c| c.action).collect()
        };
        let one = w.vm_at(1440.0, 900.0);
        assert!(
            one.blocks
                .iter()
                .any(|b| matches!(&b.block, Block::Facts { pages: 1, .. }))
        );
        assert!(
            names(&one)
                .iter()
                .all(|n| !matches!(*n, "facts_prev" | "facts_next"))
        );
        // A compact pane has three facts a page, so it has pages to turn.
        w.st.stage_vm.panes[0].facts_page = 1;
        let mid = w.vm_at(760.0, 800.0);
        let at = mid.blocks.iter().find_map(|b| match &b.block {
            Block::Facts { page, pages, .. } => Some((*page, *pages)),
            _ => None,
        });
        assert!(
            at.is_some_and(|(page, pages)| page == 1 && pages > 2),
            "{at:?}"
        );
    }

    /// A subject that is wider than the room left of the time is cut with " …" (the time
    /// is never run into); a short one is not touched.
    #[test]
    fn a_long_commit_subject_is_cut_with_a_mark_before_the_time() {
        let mut w = World::ask();
        w.lists.commits[0].1 =
            "Link the release notes from the changelog and the index of every release".into();
        w.lists.commits[1].1 = "Short one".into();
        let vm = w.vm_at(1440.0, 900.0);
        let rows = vm
            .blocks
            .iter()
            .find_map(|b| match &b.block {
                Block::Commits(c) => Some(c.rows.clone()),
                _ => None,
            })
            .expect("commits");
        assert!(rows[0].subject.ends_with(" …"), "{:?}", rows[0].subject);
        assert!(rows[0].subject.starts_with("Link the release notes"));
        assert_eq!(rows[1].subject, "Short one");
        for r in &rows {
            let room = COMMIT_ROW_PX
                - COMMIT_SHA_PX
                - COMMIT_GAP_PX
                - super::super::pane::text_px(&r.time, 12.0)
                - COMMIT_GAP_PX;
            assert!(
                super::super::pane::text_px(&r.subject, 12.0) <= room,
                "{:?} is wider than {room}",
                r.subject
            );
        }
    }

    /// Row 21: no pull request yet: the line says when Neil looks again; `r` acts.
    #[test]
    fn row_21_no_pull_request_yet_says_when_neil_looks_again() {
        let mut w = World::ask();
        let with = w.vm_at(1440.0, 900.0);
        assert!(
            with.blocks
                .iter()
                .all(|b| !matches!(b.block, Block::NoPr(_)))
        );
        w.views[0].prs.clear();
        w.detail.prs.clear();
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            let line = vm.blocks.iter().find_map(|b| match &b.block {
                Block::NoPr(t) => Some(t.clone()),
                _ => None,
            });
            let line = line.unwrap_or_else(|| panic!("no line at {width}"));
            let at = clock(NOW - 41 + 60, offset_of(cfg()));
            assert_eq!(
                line,
                format!("No pull request yet. Neil looks again at {at}.")
            );
            let keys = w.keys();
            assert!(!keys.contains(&"Shift+O".to_string()), "{keys:?}");
            assert!(keys.contains(&"r".to_string()), "{keys:?}");
            let _ = vm;
        }
    }

    /// §3.1: the item on the stage is not in `next`, and `+n` counts what is not named:
    /// total − 1 on the stage − entries shown.
    #[test]
    fn the_line_does_not_name_the_item_on_the_stage() {
        let mut w = World::ask();
        let head = crate::stage::line::line_of(&w.st);
        assert_eq!(head.on_stage, 1);
        assert!(
            head.next.iter().all(|n| n.key.id != "auth"),
            "{:?}",
            head.next.iter().map(|n| &n.key).collect::<Vec<_>>()
        );
        assert_eq!(head.next.first().map(|n| n.key.id.as_str()), Some("dark"));
        assert_eq!(head.total, 2);
        assert_eq!(head.next_more, 0);
        // A third ask: `+n` is total − 1 − the entries named.
        let mut third = w.views[0].clone();
        third.facts.id = "third".parse().unwrap();
        third.title = "Third".into();
        w.views.push(third);
        queue::refresh(&mut w.st, &w.views, NOW);
        let l = crate::stage::line::line_of(&w.st);
        assert_eq!((l.total, l.next.len(), l.next_more), (3, 2, 0));
        let mut fourth = w.views[0].clone();
        fourth.facts.id = "fourth".parse().unwrap();
        fourth.title = "Fourth".into();
        w.views.push(fourth);
        queue::refresh(&mut w.st, &w.views, NOW);
        let l = crate::stage::line::line_of(&w.st);
        assert_eq!((l.total, l.next.len(), l.next_more), (4, 2, 1));
        // Another view of the app is a lens: nothing is on the stage.
        w.st.view = crate::registry::ViewId::Prs;
        assert_eq!(crate::stage::line::line_of(&w.st).on_stage, 0);
    }

    #[test]
    fn no_word_of_a_watched_pane_says_terminal_tail_or_live() {
        let mut w = World::ask();
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let vm = w.vm_at(width, h);
            let mut text = String::new();
            for b in &vm.blocks {
                text.push_str(&format!("{:?}\n", b.block));
            }
            // The words of the view-model, without field names.
            let words = text.to_lowercase();
            for bad in ["terminal", "live", " tail"] {
                assert!(!words.contains(bad), "{bad} at {width}");
            }
        }
    }
}
