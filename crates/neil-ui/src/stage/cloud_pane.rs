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
use super::{
    ObjectRef, Pane,
    activity::{
        self, Archived, CheckResult, ChecksVm, CommitsVm, archived_on_cloud, checks_vm, commits_vm,
        time_text,
    },
    age, handoff,
    pane::{Block, CHANGED_ROWS, Chip, Col, PaneSrc, Placed, UpNextRow, object_chips, wrap},
    queue::QueueItem,
    reach,
    reach::RowSource,
    watched::{self, WatchedRead},
};
use crate::{ReduceCtx, UiState, brief, inbox, rail};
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
/// The words of the away card's button.
pub const OPEN_WORDS: &str = "Open on claude.ai and answer there";
/// The words of its second button, and the command it stands for.
pub const ATTACH_WORDS: &str = "Attach here…";
pub const ATTACH_CMD: &str = "claude --cloud";
/// The one dim line when attach is off for the login (§7.2).
pub const ATTACH_OFF: &str = "Attach here is not available for this login.";
/// The foot of the away card (§7.2).
pub const AWAY_FOOT: &str = "Neil cannot send to this session. Opening sets it aside for 10 min; it comes back if it still waits.";

// Measures (px) the row estimates use; they are those of `neil.css`.
const BLOCK_CHROME: f32 = 38.0;
const FOOT_ROW: f32 = 22.0;
const ROW_H: f32 = 24.0;
const TALL_ROW_H: f32 = 30.0;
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

/// One row of Set aside (§7.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsideLine {
    pub title: String,
    /// `still waits · checked 12s ago`, `moving again`.
    pub said: String,
}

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

fn offset(ctx: &ReduceCtx) -> i32 {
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

fn said_height(paras: &[String], col: f32) -> f32 {
    let lines: usize = paras.iter().map(|p| prose_lines(p, col)).sum();
    BLOCK_CHROME + 6.0 + lines as f32 * PROSE_LINE
}

fn said_recap(r: &watched::Recap, time: &dyn Fn(i64) -> String) -> SaidVm {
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

/// The facts of a watched session (§7.2): State · Since · Last event · Branch · PR ·
/// Checks · Diff · Origin. A fact that no source gave is left out; none is made up.
fn fact_rows(s: &Src, read: &WatchedRead, checks: Option<&ChecksVm>) -> Vec<(String, String)> {
    let v = s.view;
    let time = |t: i64| time_text(t, offset(s.ctx));
    let events = s.src.detail.map(|d| d.events.as_slice());
    let mut rows: Vec<(String, String)> = Vec::new();
    let archived = events.is_some_and(|e| archived_on_cloud(v, e) != Archived::No);
    let word = if archived {
        Some("Done")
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
    if since > 0 {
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
    if let Some(t) = last.filter(|t| *t > 0) {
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
    let origin: Vec<&str> = ["claude.ai", repo.as_str(), profile.as_str()]
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect();
    rows.push(("Origin".into(), origin.join(" · ")));
    let _ = read;
    rows
}

fn facts_block(s: &Src, rows: Vec<(String, String)>, per: usize) -> Option<Block> {
    if rows.is_empty() {
        return None;
    }
    let pages = rows.len().div_ceil(per);
    let page = s.pane.facts_page.min(pages - 1);
    let rows: Vec<(String, String)> = rows.into_iter().skip(page * per).take(per).collect();
    let sources: Vec<RowSource> = (rows.iter())
        .map(|r| reach::fact_source(&r.0, true))
        .collect();
    Some(Block::Facts {
        head: reach::head_ages(sources.iter().copied(), s.st.source_as_of, s.now),
        note: (!s.room.compact() && page + 1 == pages).then(|| NOT_REPORTED.to_string()),
        sources,
        rows,
        page,
        pages,
    })
}

fn up_next(s: &Src) -> Option<Block> {
    let items = &s.st.stage.queue.items;
    let rows: Vec<UpNextRow> = (items.iter())
        .skip(s.at.map_or(0, |i| i + 1))
        .take(super::pane::UP_NEXT_ROWS)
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

fn set_aside(s: &Src) -> Option<Block> {
    let rows: Vec<AsideLine> = (handoff::set_aside(s.st).into_iter())
        .map(|r| AsideLine {
            said: r.said_text(s.now),
            title: r.title,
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

fn activity_block(s: &Src, rows: &[activity::ActivityRow], per: usize) -> Block {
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
        fills: !s.room.compact(),
        empty: vm.empty_text(&time),
        archived: vm.archived.clone(),
        rows: (vm.rows.iter())
            .map(|r| ActivityLine {
                time: time(r.at),
                source: r.source,
                text: r.text.clone(),
            })
            .collect(),
        foot,
        keys,
    })
}

fn checks_block(vm: &ChecksVm, time: &dyn Fn(i64) -> String) -> Block {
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

fn commits_block(vm: &CommitsVm, time: &dyn Fn(i64) -> String) -> Block {
    Block::Commits(CommitsBlock {
        head: vm.head.clone(),
        rows: (vm.rows.iter())
            .map(|r| CommitLine {
                sha: r.sha.clone(),
                subject: r.subject.clone(),
                time: r.at.map_or_else(String::new, time),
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
    let room = ((avail - BLOCK_CHROME) / TALL_ROW_H).floor().max(0.0) as usize;
    let n = l
        .files
        .len()
        .min(room.clamp(CHANGED_MIN, CHANGED_MAX))
        .max(CHANGED_ROWS.min(l.files.len()).min(CHANGED_MIN));
    let row_px = ((avail - BLOCK_CHROME) / n as f32)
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

    let recap = read.recap.as_ref().map(|r| said_recap(r, &time));
    let message = read.last_message.as_ref().map(|m| said_message(m, &time));
    let checks = s.src.detail.and_then(|d| checks_vm(d, as_of, s.now));
    let has_pr = !s.view.prs.is_empty();
    let commits = s.src.lists.and_then(|l| {
        let n = if has_pr {
            activity::COMMITS_ROWS_WITH_PR
        } else {
            activity::COMMITS_ROWS
        };
        commits_vm(l, n, as_of, s.now)
    });
    let fact_rows = fact_rows(s, &read, checks.as_ref());
    let per_facts = if compact {
        FACTS_ROWS_COMPACT
    } else {
        FACTS_ROWS_WATCHED
    };
    let facts = facts_block(s, fact_rows, per_facts);
    let card = away_card(s, &read, &time).or_else(|| failed_card(s, &read));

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
    let activity = activity_block(s, &rows, per);

    let mut out: Vec<Placed> = Vec::new();
    let mut put = |col: Col, b: Option<Block>| out.extend(b.map(|block| Placed { col, block }));
    let said = |v: Option<SaidVm>| v.map(Block::Said);
    if compact {
        // §4.4, Triage watched compact.
        put(Col::Main, card);
        put(Col::Main, Some(activity));
        put(Col::Main, facts);
        put(Col::Main, said(message));
        put(Col::Main, said(recap));
        return out;
    }
    put(Col::Main, said(recap));
    put(Col::Main, said(message));
    put(Col::Main, Some(activity));
    if two {
        let checks_h = checks.as_ref().map_or(0.0, |c| {
            BLOCK_CHROME + c.rows.len() as f32 * TALL_ROW_H + GAP
        });
        let commits_h = commits.as_ref().map_or(0.0, |c| {
            BLOCK_CHROME + c.rows.len() as f32 * TALL_ROW_H + GAP
        });
        put(Col::Main2, changed_block(s, avail - checks_h - commits_h));
        put(Col::Main2, checks.as_ref().map(|c| checks_block(c, &time)));
        put(
            Col::Main2,
            commits.as_ref().map(|c| commits_block(c, &time)),
        );
    }
    put(Col::Right, facts);
    // §4.4: Up next yields first; with no room for a column it is not drawn.
    put(Col::Right, up_next(s).filter(|_| room.right >= Some(400)));
    put(Col::Right, set_aside(s));
    put(Col::Right, card);
    out
}

/// The card of a watched session that failed (§7.6): the reason as claude.ai gives it, and
/// the keys of the item.
fn failed_card(s: &Src, read: &WatchedRead) -> Option<Block> {
    let f = read.failure.as_ref()?;
    let scope = super::pane_scope(s.st, s.pane, s.ctx);
    let mut keys = object_chips(s.st, s.pane, scope, s.ctx);
    keys.truncate(3);
    let mut lines = f.lines().into_iter();
    let _title = lines.next();
    Some(Block::Reason(super::pane::ReasonCard {
        reason: watched::FAILED_TITLE.to_string(),
        evidence: lines.collect(),
        keys,
    }))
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

/// The chips of a watched object in the spec's order; a key that repeats an act of the
/// card (`Alt+Enter`) is left out, and the rest keep their rank.
pub fn order_row(chips: &mut Vec<Chip>) {
    let has_enter = chips.iter().any(|c| c.action == "away_open");
    chips.retain(|c| !(has_enter && c.action == "open_claude"));
    let pos = |c: &Chip| {
        ASK_ROW_ORDER
            .iter()
            .position(|n| *n == c.action)
            .unwrap_or(ASK_ROW_ORDER.len())
    };
    chips.sort_by_key(pos);
    for c in chips.iter_mut().filter(|c| c.action == "related_beside") {
        c.label = "PR beside".into();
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
        }
    }

    pub const MESSAGE: &str = "Every active token now reads from tokens_v2. Dropping it cannot be undone from the branch. Drop the legacy token table? The options and the diff are on claude.ai.";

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
    use crate::stage::pane::PaneVm;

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

    #[test]
    fn compact_stacks_the_card_activity_facts_message_recap() {
        let vm = World::ask().vm_at(760.0, 800.0);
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
        let pr = vm
            .actions
            .chips
            .iter()
            .find(|c| c.action == "related_beside");
        assert_eq!(pr.map(|c| c.label.as_str()), Some("PR beside"));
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
                Block::Commits(c) => assert_eq!(c.head, "github 41s ago · newest 2"),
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
