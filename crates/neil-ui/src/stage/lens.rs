//! The state of a lens and its keys (stage-spec §9.1, §9.3, §9.4, §12.4; PLAN phase 10).
//! Reducer part only: rows, the selection, marks, bulk acts. Nothing here has an outside
//! effect but through a confirm ([`Confirm::ArchiveRows`], `Ctrl+S`).
//!
//! **Rows** ([`rows`]). The model is the one of the classic rail (`rail.rs`: the facts
//! of the board read, its marks, its search index); nothing is read here.
//! - Sessions lens (§9.3 "Order of the list"; a session is listed once): 1. Needs you,
//!   every session that asks or is stuck in queue order, the opened ones last, two lines
//!   each, within its budget ([`needs_budget`]); 2. the more line for the rest; 3. the
//!   stale fold (`ui.stale_days`, [`super::queue::StageData::stale_days`]), one for all
//!   groups; 4. the person's own groups in the person's order, then one group for each
//!   repository by name. In a group: title rows (two or more sessions with one title key,
//!   [`super::title_key`]) and session rows in the order of the sort, a session with
//!   children as a parent row, then one seen fold (quiet, seen, unchanged since:
//!   `rail::folds`). 5. Archived sessions are one group, listed by the filter word
//!   `archived` only. A group head counts the sessions of its group, with those listed in
//!   Needs you and in the stale fold.
//! - Queue lens (§9.2; [`queue_rows`]): the queue in rank order, one line a row
//!   ([`LensRow::Queued`]: position · kind · title · repo · what it needs · profile ·
//!   wait · why here), then the head **Handled** and the last acts of `ui.handled`, newest
//!   first ([`LensRow::Handled`], §6.5 rule 5). `s` sorts by rank, age or kind
//!   ([`super::queue::QueueSort`]); the position is the place in the queue whatever the
//!   sort. The filter reads `here`, the kinds (`asks` `stuck` `prs` `runs` `config`
//!   `neil`) and words of title, repository and profile ([`super::queue::ItemFilter`]);
//!   Handled is in no filter and in no count. The list is one wide column
//!   ([`LensState::room`]). No row says what a session asks: its `what it needs` is a
//!   reason of the fixed list (I10).
//! - Pull requests, Feed, Ledger, Diary, Settings: the body and the reducer of the hub view,
//!   no rows here ([`super::hub_lens`], §9.5). Workflows: the body and the reducer of `views::workflows`,
//!   no rows here ([`super::wf_lens`], §9.5). Artifacts, Notices (by name): the body and the
//!   reducer of `views::named` ([`super::named_lens`], §9.5).
//!
//! The rows are made once for a change of their inputs (the facts, the queue, the
//! filter, the sort, a fold, the page) and kept in the state of the lens ([`RowCache`],
//! [`refresh`]): a key and a draw read them, they do not make them. The title keys are
//! numbers of the key table (`title_key::KeyTable`), made when a title changes.
//!
//! **Filter** (`/`; [`Query`], words by `rail_search::words`). The words `asks` `stuck`
//! `review` `moving` `quiet` (also `is:asks` …), `needs`, `cloud` `local` `here` `opened`,
//! `unread`, `stale` and `archived` narrow by a fact; every other word must be found in
//! the search text of the session (title, repository, branch, group, profile; like the
//! classic rail), case ignored. All words must match. A filter looks inside every fold and
//! title row: a fold and a title row count what matches (`× 3 of 12`; one match is a
//! session row). A click on a state count of the head ([`Click::FilterWord`]) is
//! [`toggle_word`]. `Enter` in the field opens the first match (§12.5: a session row on
//! the stage, a title row unfolded); `Down` leaves the field for the list. Both keep the
//! filter; `Esc` clears it.
//!
//! **Sort and layout** (`s`, `v`). Sort: name (the title key rank), last event, state
//! (asks first, then name). Reading: the order is a pure function of the sort key of each
//! row (rank, last change, bucket) and the title and id, so a row whose age text or dot
//! changed does not move; with `last event` the key is the last change itself. Layout:
//! by repository (the first one, or by state when `rail.group_by` is `status`), by state
//! (groups `Review`, `Moving`, `Quiet` after Needs you; asks and stuck that the queue
//! does not list are read as Review), table (the rows of by repository in one list column
//! over the room of both, [`LensState::room`]; [`LensVm::table`] and [`TableCells`] are
//! its data, the drawing is task 10b.9).
//!
//! **View-model** ([`lens_vm`], [`LensVm`]): the head, the filter, the rows of the page
//! and the action row. Plain data; made on a change of the model or after a key, with
//! the 10 s clock of `stage::age`, never for a frame (I22).
//! - Rows ([`LensRowVm`], [`RowKind`]; §9.3 "Rows"): a needs-you row (two lines: mark ·
//!   title · unread dot · where · wait; reason · repo · profile), a session row, a parent
//!   row (`▸ +n`), a title row (title without counter · `n sessions` · state counts with their words · `+n in Needs you`
//!   · `cl` / `lo` / `mix` · newest age), a member row (indent, branch), a group head
//!   (count, state counts above zero), the continued head, a fold line, the more line.
//!   The reason of a needs-you row is from the fixed list of `queue::Reason`, never text
//!   of the session (I10). [`row_aria`] is the label of a row (§16).
//! - Head ([`LensHead`]): the filter field, the count, the five count buttons, and the
//!   drop order of a narrow head as a priority per part ([`HeadPart`]).
//! - Peek and foot (`stage::peek`): [`PeekVm`], [`FootVm`]; the verdict is
//!   `stage::verdict`. What needs a load comes in by [`PeekSrc`] ([`lens_vm_with`]).
//!
//! **Selection** ([`selected`], §9.1 "Start of the selection"). A lens that is opened
//! selects its first row that is not a group head or a fold line ([`first`]). The
//! remembered selection wins only when the lens comes back by `Esc` from a row it opened
//! ([`reopened`]). A remembered row that is gone is the first row again.
//!
//! **Marks** (§9.4). `Space` marks a row, on a fold line all rows of the fold.
//! `Shift+J` `Shift+K` (with marks also `Shift+Down` `Shift+Up`, by the registry) mark the
//! row, move and mark the row reached. `Esc` clears the marks. Only session rows take a
//! mark. One bulk act on the marked rows is one `Ctrl+Z` entry ([`bulk`], [`archive`]).
//!
//! **The `.` list of marked rows** ([`dot_rows`], [`marked_words`]): snooze, pin, mute,
//! each only when it works on all marked rows. `Enter` on a chosen row does it
//! ([`super::dot`]); like the list of an object it needs a chosen row and `Up`, `Down`
//! or a click directly before (I8).
//!
//! Readings:
//! - **A word that is matched, `stale` and `archived` leave the fold lines out**: the
//!   matches of the stale fold and the seen folds are rows of their groups (and of their
//!   title rows), so no fold hides a match. The budget of Needs you stays.
//! - **A group with no row** (all its sessions are in Needs you or the stale fold) has no
//!   head. The head of Needs you has no state counts.
//! - **Children**: the sessions under a root of the board's tree, at every depth, are the
//!   children of that root. They are under it while the root is a row of its group; a
//!   child that asks, is stuck or stale is listed there and not under its parent. With
//!   the parent in Needs you, in a fold or out of the filter, its children are rows of
//!   their own groups.
//! - **Subagents** (the board's `TreeNode::subagents` of a root) are counted in `▸ +n`
//!   with the children, and a session with subagents and no child session is a parent
//!   row too. Under the open row they are lines ([`LensRow::Subagent`]) before the child
//!   sessions, with their state word in the place of where. They are no sessions: no
//!   head count, no title row, no mark and no selection has them (a line of the list,
//!   like a head, so `rows a–b of n` counts it); the subagents of a child are in the
//!   peek of that child only.
//! - **Groups by repository are named by the full name** (`acme/api`,
//!   `rail::Fact::repo_full`), so two owners with one repository name are two groups.
//! - **Line 2 of a needs-you row** names the person's own group of the session when it
//!   is in one (`asks a question · on claude.ai · Auth epic`), else its repository
//!   (`acme/api`); with more than one profile (configured, or in the queue) also its
//!   profile.
//! - **The wait of a needs-you row** counts from the queue item's `since`, drawn as a
//!   plain age (`2d`; `≥` is not drawn in a lens, user feedback round 2).
//! - **An age in a row** (the wait, the age, `oldest`, `newest`) is one unit: `21h`,
//!   `1h`, `22m` (mockups 12, 26; the end cell of a row is 72 px). The peek and the Line
//!   write two (`waiting 1h 1m`, §7.1).
//! - **An own group and a repository of one name** are two groups with equal heads.
//! - **Small fleets** (§21.1): title rows and parent rows are open by themselves when the
//!   lines of the list with all of them open are not more than the lines of the page
//!   (lines of a column × columns). `h` does not close such a row.
//! - **`Enter` on a parent row** opens its session: it is a session row (§12.4 names a
//!   title row and a fold for "unfold"). `l` unfolds it and selects its first child.
//! - **A key that is not offered on the selected row** ([`offered_on_row`]: `t`,
//!   `Alt+Enter` and the queue order on a title row) does nothing there, like `t` on a
//!   watched row.
//! - **The continued head** is for every group, Needs you too (it is a group with its
//!   head; the more line is its last row). The stale fold and its rows are in no group.
//! - **`rows a–b of n`** counts the rows of the list (heads and fold lines are rows, a
//!   continued head is none); `page x of y` is of the pages counted from row 0.
//! - **A row of a session with `stream: none`** offers no action that needs a stream or
//!   a send route ([`offered`], I19, registry test 8): `t` and `Alt+Enter` do nothing on
//!   it. On a hosted row `Alt+Enter` opens the row; the keyboard goes to its terminal
//!   with the pane frame (task 7.4), never here (I11).
//! - **Marks stay** when the lens is left and opened again; they are drawn, and `Esc`
//!   clears them. A marked row that is gone at the act is left out.
//! - **A bulk snooze** on rows of which some were snoozed already: `Ctrl+Z` takes the
//!   snooze off all of them (one entry holds one earlier time, a bulk entry none).
//! - **`here`** is "Neil hosts it", read from the rail's fact (`local`), like `local`.
//!   The two differ only for a cloud session that runs here, which the rail calls cloud.
//! - **`archived`** lists the archived group in the place of the others (the classic
//!   rail shows the group by a chord that is "approve all" here).
//! - **`Esc`** in a lens clears the marks first, then a filter, then goes back.
//! - **A watched row** has its age from the source that reads it (the head names the
//!   source and its age) and no last line; no word of a row says how it is read (I19).
use super::{
    ActKind, Confirm, DotRow, HandledAct, Layer, LensId, ObjectRef, Press, StageAction, act,
    age::{age_short, age_text},
    answer,
    fit::{self, Peek, StageClass},
    keys::{Scope, chord_text},
    line::group_digits,
    queue::{self, ItemFilter, ItemKind, Queue, QueueSort},
    reach, recover, sessions_head,
    title_key::{KeyTable, NO_KEY},
};
use crate::{
    Cmd, KeyChord, ReduceCtx, UiState,
    bulk::Batch,
    lineedit::LineEdit,
    rail::{Bucket, Check, Fact, Facts, Mark},
    rail_search::Index,
    view::{self, LENS_FREE, LENS_HEAD, LENS_LINE_PX, LensWindow},
};
use neil_core::SessionId;
use neil_orchestrator::OverlayEdit;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    sync::Arc,
};

/// The name of the head of part 1 of the Sessions lens (§9.3).
pub const NEEDS_YOU: &str = "Needs you";

/// The key of the stale fold of the Sessions lens (§9.3 part 3): one fold for the stale
/// sessions of every group, directly under Needs you and its more line.
pub const STALE_FOLD: &str = "stale";

/// What names a title row: its group (an own group or a repository) and the title key
/// of its sessions ([`super::title_key`]). Title rows never span two groups (§21.1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TitleId {
    pub group: String,
    pub key: String,
}

/// One row of a lens, in the order drawn (§9.3 "Rows"). A session is on one row, or
/// behind the count of one row that is closed; never both, never twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LensRow {
    /// A group head, one line: [`NEEDS_YOU`], an own group, a repository, a state (layout
    /// "by state"), `Archived`. Never selected. The continued head of a column is no row
    /// (`view::LensWindow::continued`).
    Head { name: String },
    /// The head of a group the person folded (`c`, `h`; §12.4), one line: `▸` name · count
    /// · the state counts, as [`LensRow::Head`]. No row of the group follows it: `ids` are
    /// its sessions (not those in Needs you), behind its count. It is selected as
    /// [`RowId::Group`]; `c`, `l`, `Enter` and a click unfold it. Kept in
    /// [`LensState::folded`].
    Folded { name: String, ids: Vec<SessionId> },
    /// A fold line, one line: the stale fold ([`STALE_FOLD`]) and the seen fold at the
    /// end of a group. `ids` are its sessions; they follow it as session rows when `open`.
    Fold {
        /// Stable for the run: the selection and the fold state are kept by it.
        key: String,
        ids: Vec<SessionId>,
        open: bool,
    },
    /// A row that opens on the stage, one line. A session here is a session row of a
    /// group or of an open fold.
    Object(ObjectRef),
    /// A needs-you row, two lines: a session that asks or is stuck, in queue order;
    /// opened sessions last. Part 1 has no title rows and no fold; the rows over its
    /// budget ([`needs_budget`]) are behind [`LensRow::More`].
    NeedsYou(SessionId),
    /// The more line, one line: `+294 more need you · oldest 3h`. `ids` are the sessions
    /// of Needs you over the budget, in queue order. `l` lifts the budget until the lens
    /// closes ([`LensState::budget_lifted`]); the line is then gone.
    More { ids: Vec<SessionId> },
    /// A title row, one line: two or more sessions of one group with the same title key
    /// that are not in Needs you, not in the stale fold, not in the seen fold and not
    /// children of a shown parent. An empty key makes no title row.
    Title {
        id: TitleId,
        /// Its sessions that the filter keeps, in the order of the sort: `× n`. They
        /// follow as [`LensRow::Member`] rows when `open`.
        ids: Vec<SessionId>,
        /// The sessions the row stands for with no filter: `× 3 of 12`. Equal to
        /// `ids.len()` with no filter; the sessions in Needs you are not in it.
        of: usize,
        /// Sessions of this title and group that are listed in Needs you: `+2 in Needs you`.
        above: usize,
        open: bool,
    },
    /// A session with child sessions (the same parent, or the same branch), one line:
    /// a session row with `▸ +n`. `children` follow as [`LensRow::Member`] rows when
    /// `open` (kept in [`LensState::unfolded`] under the id of the session). Children are
    /// not put into title rows.
    Parent {
        id: SessionId,
        children: Vec<SessionId>,
        /// Its subagents: counted in `+n` with the children. They follow the row as
        /// [`LensRow::Subagent`] lines when `open`, before the children.
        subagents: usize,
        open: bool,
    },
    /// A subagent of the parent row `of`, one line under it when it is open: its type and
    /// its state word (`running`, `done`) in the place of where (§9.3 "Children"). It is
    /// no session: it has no id, is never selected or marked and is in no count of a head.
    Subagent {
        of: SessionId,
        kind: String,
        running: bool,
    },
    /// A local session Neil did not start (`claude agents --json`, track B1), one line,
    /// in the group [`OUTSIDE`] at the end. It is no session of Neil: no id, never
    /// selected or marked; its state is in the counts of its head.
    Outside {
        title: String,
        /// Line 2 in words: `waiting · acme-web · Should I also…`.
        sub: String,
        bucket: Bucket,
    },
    /// A member row, one line: a session under an open title row or parent row (`of`).
    /// `h` on it closes the row above.
    Member { id: SessionId, of: RowId },
    /// A row of the Queue lens, one line (§9.2): the item and its place in the queue
    /// (1-based, rank order, whatever the sort). A session item is a session row for
    /// marks and bulk acts; a pull request, run, config change or Neil item is not.
    Queued { object: ObjectRef, pos: usize },
    /// A row of Handled at the end of the Queue lens, one line (§6.5 rule 5): one act of
    /// `ui.handled`. It holds no text; its title is read when the row is drawn.
    Handled(HandledAct),
}

/// What names a row that can be selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    Object(ObjectRef),
    Fold(String),
    /// A title row.
    Title(TitleId),
    /// The more line of Needs you.
    More,
    /// A folded group head ([`LensRow::Folded`]), by the name of its group.
    Group(String),
    /// A row of Handled: the act, its item and its time name it.
    Handled(HandledAct),
}

impl RowId {
    /// A text that names the row for a list key of the window.
    pub fn key(&self) -> String {
        match self {
            RowId::Fold(k) => format!("fold:{k}"),
            RowId::Title(t) => format!("title:{}/{}", t.group, t.key),
            RowId::More => "more".into(),
            RowId::Group(g) => format!("group:{g}"),
            RowId::Handled(h) => {
                format!("handled:{:?}/{}/{:?}/{}", h.key.kind, h.key.id, h.act, h.at)
            }
            RowId::Object(ObjectRef::Session(id)) => id.as_str().into(),
            RowId::Object(o) => format!("{o:?}"),
        }
    }
}

impl LensRow {
    /// The row as a selection; a head has none. A needs-you row, a member row and a
    /// parent row are selected as their session.
    pub fn id(&self) -> Option<RowId> {
        match self {
            LensRow::Head { .. } | LensRow::Subagent { .. } | LensRow::Outside { .. } => None,
            LensRow::Fold { key, .. } => Some(RowId::Fold(key.clone())),
            LensRow::Object(o) => Some(RowId::Object(o.clone())),
            LensRow::Title { id, .. } => Some(RowId::Title(id.clone())),
            LensRow::More { .. } => Some(RowId::More),
            LensRow::Folded { name, .. } => Some(RowId::Group(name.clone())),
            LensRow::Queued { object, .. } => Some(RowId::Object(object.clone())),
            LensRow::Handled(h) => Some(RowId::Handled(h.clone())),
            LensRow::NeedsYou(id) | LensRow::Parent { id, .. } | LensRow::Member { id, .. } => {
                Some(RowId::Object(ObjectRef::Session(id.clone())))
            }
        }
    }

    /// The session of a row that is one session: a session row, a needs-you row, a
    /// member row, a parent row.
    pub fn session(&self) -> Option<&SessionId> {
        match self {
            LensRow::Object(ObjectRef::Session(id))
            | LensRow::Queued {
                object: ObjectRef::Session(id),
                ..
            }
            | LensRow::NeedsYou(id)
            | LensRow::Parent { id, .. }
            | LensRow::Member { id, .. } => Some(id),
            _ => None,
        }
    }

    /// The sessions behind the count of the row: a fold, a title row, the more line, a
    /// folded group head.
    pub fn counted(&self) -> &[SessionId] {
        match self {
            LensRow::Fold { ids, .. }
            | LensRow::Title { ids, .. }
            | LensRow::More { ids }
            | LensRow::Folded { ids, .. } => ids,
            _ => &[],
        }
    }
}

/// The budget of Needs you (§9.3): how many needs-you rows are shown before the more
/// line, for a column of `lines` lines. Needs you with its head, its more line and the
/// stale fold never takes more than the first column: floor((lines − 3) / 2) with two
/// columns (33 lines: 15, 40 lines: 18). With one column it takes half of it:
/// floor((lines / 2 − 3) / 2), at least 3. So the first group head is on the first page.
pub fn needs_budget(lines: u32, cols: usize) -> usize {
    let rows = |lines: u32| (lines.saturating_sub(3) / 2) as usize;
    if cols >= 2 {
        rows(lines)
    } else {
        rows(lines / 2).max(3)
    }
}

/// Whether `a` is offered on `row` (§12.4, §9.3): a title row has the lens keys but the
/// terminal view (`t`), "go type in it" (`Alt+Enter`) and the queue order (`Shift`+arrow:
/// snooze, pin, mute); a head, a fold line and the more line have no queue order either.
/// What is not offered is not bound there and not drawn (registry, `tests/stage_registry.rs`).
/// The more line and a head are no rows `a` archives; `Enter` does nothing on a head (a
/// head is never selected). A row that is one session, and a row of another object, has
/// every key of its lens (its `reach` narrows them, [`offered`]).
///
/// Reading: `t` and `Alt+Enter` are not offered on a fold line, the more line and a head
/// either (they act on one session).
pub fn offered_on_row(a: &StageAction, row: &LensRow) -> bool {
    if row.session().is_some() || matches!(row, LensRow::Object(_) | LensRow::Queued { .. }) {
        return true;
    }
    if a.housekeeping || *a == act::TERMINAL_VIEW || *a == act::GO_TYPE {
        return false;
    }
    match row {
        LensRow::Head { .. } => *a != act::ROW_OPEN && *a != act::ARCHIVE,
        // A folded head: `Enter` unfolds it; no mark and no archive of a whole group.
        LensRow::Folded { .. } => *a != act::ARCHIVE && *a != act::MARK,
        // Never selected: nothing is offered on it.
        LensRow::Subagent { .. } | LensRow::Outside { .. } => false,
        LensRow::More { .. } => *a != act::ARCHIVE,
        _ => true,
    }
}

/// What names a group of the Sessions lens for its fold ([`LensState::folded`]): its
/// name and its grouping. The layout by state groups by state; by repository and the
/// table group alike (own groups, repositories, `Archived`), so they share their folds.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GroupKey {
    pub by_state: bool,
    pub name: String,
}

/// The room of the list of a lens: the height of a column in px, the columns (1 or 2),
/// the width of a column and the peek (§4.1). The window sets it ([`set_page`],
/// [`fit_page`]); before that it is two columns of 40 lines and a side peek.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub height: u32,
    pub cols: usize,
    pub col_w: u32,
    pub peek: Peek,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            height: 40 * LENS_LINE_PX,
            cols: 2,
            col_w: 480,
            peek: Peek::Side(480),
        }
    }
}

/// The state of one lens, kept in memory for the run (§2.2).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensState {
    /// The remembered selection. `None`: the first row ([`first`]).
    pub selected: Option<RowId>,
    /// The marked rows (§9.4).
    pub marks: BTreeSet<SessionId>,
    /// Fold lines that are unfolded (`l`), and parent rows by the id of their session.
    pub unfolded: BTreeSet<String>,
    /// Title rows the person opened (`l`, `Enter`, a click), kept for the run (§9.3).
    /// Default: closed. Reading: when every row of the list fits its page a title row is
    /// open by itself (§21.1), which this set does not record.
    pub open_titles: BTreeSet<TitleId>,
    /// Groups the person folded (`c`, `h`; §12.4), by the grouping they are of; kept for
    /// the run, through a board read, a filter and a change of layout. Default: open.
    pub folded: BTreeSet<GroupKey>,
    /// `l` on the more line: Needs you shows all its rows until the lens closes (§9.3).
    pub budget_lifted: bool,
    /// The row `Enter` opened last: `Esc` from it keeps the selection (§9.1).
    pub opened: Option<ObjectRef>,
    /// The one paging offset (§9.1): the first row drawn (`view::lens_window`).
    pub offset: usize,
    /// The wheel moved the offset (B19): a board read keeps it, even with the selection off
    /// the page, until a key moves the selection into view ([`show`] clears it).
    pub scrolled: bool,
    /// The room the offset pages by.
    pub page: Page,
    /// The filter field (`/`): its text narrows the rows while it is typed.
    pub filter: LineEdit,
    /// `s`.
    pub sort: Sort,
    /// `s` in the Queue lens (§9.2).
    pub queue_sort: QueueSort,
    /// `v`: only the value; the list draws by it (task 10.4).
    pub layout: Layout,
    /// The rows as last made ([`refresh`]). No state: it never makes two states differ.
    pub cache: RowCache,
}

impl LensState {
    /// The page as the layout uses it: the table is one list column over the room of both.
    /// The Queue lens is always that, and its column names take the first line.
    pub fn room(&self, lens: LensId) -> Page {
        room_of(lens, self.page, self.layout)
    }
}

/// [`LensState::room`] of a measured page and a layout.
fn room_of(lens: LensId, page: Page, layout: Layout) -> Page {
    let one = |p: Page| Page {
        cols: 1,
        col_w: p.col_w * p.cols as u32,
        ..p
    };
    match (lens, layout) {
        (LensId::Queue, _) => Page {
            height: page.height.saturating_sub(LENS_LINE_PX),
            ..one(page)
        },
        (_, Layout::Table) if page.cols > 1 => one(page),
        _ => page,
    }
}

/// The layout of a lens: its own once it has a state, else the first one
/// (`rail.group_by`).
fn layout_in(st: &UiState, s: Option<&LensState>) -> Layout {
    s.map_or_else(|| Layout::first(st.group_by), |s| s.layout)
}

/// `s` in the Sessions lens: the order of the rows of a repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    /// By title: a row keeps its place (the stable order of the classic rail).
    #[default]
    Name,
    /// The newest event first.
    LastEvent,
    /// By state (asks, stuck, review, moving, quiet), then by name.
    State,
}

impl Sort {
    pub fn next(self) -> Self {
        match self {
            Sort::Name => Sort::LastEvent,
            Sort::LastEvent => Sort::State,
            Sort::State => Sort::Name,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Sort::Name => "name",
            Sort::LastEvent => "last event",
            Sort::State => "state",
        }
    }
}

/// `v` (§9.3): by repository, by state, table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Layout {
    /// Own groups, then one group for each repository.
    #[default]
    ByRepository,
    /// Needs you, then `Review`, `Moving`, `Quiet`.
    ByState,
    /// As by repository, in one list column over the room of both, with a head line.
    Table,
}

impl Layout {
    /// The layout a lens starts in: `rail.group_by` (`status` is by state; every other
    /// value is by repository).
    pub fn first(by: crate::rail::GroupBy) -> Self {
        match by {
            crate::rail::GroupBy::Status => Layout::ByState,
            crate::rail::GroupBy::Repo => Layout::ByRepository,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Layout::ByRepository => Layout::ByState,
            Layout::ByState => Layout::Table,
            Layout::Table => Layout::ByRepository,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Layout::ByRepository => "by repository",
            Layout::ByState => "by state",
            Layout::Table => "table",
        }
    }
}

/// The filter words of the Sessions lens (§9.3) that narrow by a fact; each is also read
/// as `is:word`.
pub const FILTER_WORDS: [&str; 14] = [
    "asks", "stuck", "review", "moving", "quiet", "needs", "cloud", "local", "here", "opened",
    "unread", "stale", "archived", "is:",
];

/// The five states in the order of their counts, with the mark of each (§9.3).
pub const STATES: [(Bucket, Mark, &str, &str); 5] = [
    (Bucket::Needs, Mark::Blocked, "ask", "asks"),
    (Bucket::Stuck, Mark::Stuck, "stuck", "stuck"),
    (Bucket::Ready, Mark::Ready, "review", "review"),
    (Bucket::Moving, Mark::Flowing, "moving", "moving"),
    (Bucket::Quiet, Mark::Rest, "quiet", "quiet"),
];

/// The word of a state mark after its count in a title row or a head: `2 asks`, `1 ask`,
/// `13 quiet` (the words of [`STATES`]; user feedback round 2). Empty for another mark.
pub fn state_count_word(m: Mark, n: usize) -> &'static str {
    STATES
        .iter()
        .find(|s| s.1 == m)
        .map_or("", |s| if n == 1 { s.2 } else { s.3 })
}

/// Sessions by state, in the order of [`STATES`].
pub type StateCounts = [usize; 5];

/// What the head of the Sessions lens counts: every session that is not archived, with
/// no filter; `shown` is what the filter keeps.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub all: usize,
    pub cloud: usize,
    pub local: usize,
    pub states: StateCounts,
    pub shown: usize,
    /// Queue lens: the items that wait on claude.ai (`answer` is not `here`) and pass
    /// every word of the filter but `here`: what the `here` filter hides.
    pub away: usize,
}

/// The rows of a lens with what they were made from.
pub struct Built {
    lens: LensId,
    rail: Arc<Facts>,
    queue: Arc<Queue>,
    search: Arc<Index>,
    now: i64,
    /// `ui.stale_days` the rows were built with.
    stale_days: u32,
    filter: String,
    sort: Sort,
    queue_sort: QueueSort,
    /// The acts of Handled the Queue lens lists (empty for every other lens).
    handled: Vec<HandledAct>,
    layout: Layout,
    unfolded: BTreeSet<String>,
    open_titles: BTreeSet<TitleId>,
    folded: BTreeSet<GroupKey>,
    /// The groups are states (layout by state, no `archived` word): [`GroupKey::by_state`].
    by_state: bool,
    budget_lifted: bool,
    /// The lines of a column and the columns of the page: the budget of Needs you and
    /// what is open by itself depend on them.
    page: (u32, usize),
    /// The opened sessions: they are last in Needs you.
    opened: Vec<SessionId>,
    /// [`board_sig`] of the board the rows were made from.
    board: u64,
    /// Track B: the local sessions and the cloud list state the rows were made from.
    local: Vec<crate::model::LocalAgent>,
    held: Option<i64>,
    pub rows: Vec<LensRow>,
    /// [`lines`] of `rows`.
    pub lines: Vec<u8>,
    /// The first row of each page of `rows` at `page` (`view::lens_pages`): `page x of y`.
    pub pages: Vec<usize>,
    /// The state counts of the group heads: (row, counts), in row order.
    heads: Vec<(usize, StateCounts)>,
    pub totals: Totals,
}

impl Built {
    /// Whether the rows are still the rows of `st`. Pointer and value compares only.
    fn fresh(&self, st: &UiState, lens: LensId, s: Option<&LensState>) -> bool {
        self.lens == lens
            && Arc::ptr_eq(&self.rail, &st.rail)
            && Arc::ptr_eq(&self.queue, &st.stage.queue)
            && Arc::ptr_eq(&self.search, &st.search_idx)
            && self.now == st.rail_now
            && self.stale_days == st.stage.stale_days()
            && self.filter == s.map_or("", |s| s.filter.text.as_str())
            && self.sort == s.map_or(Sort::default(), |s| s.sort)
            && self.queue_sort == s.map_or(QueueSort::default(), |s| s.queue_sort)
            && self.handled == handled_of(st, lens)
            && self.layout == layout_in(st, s)
            && s.map_or(self.unfolded.is_empty(), |s| s.unfolded == self.unfolded)
            && s.map_or(self.open_titles.is_empty(), |s| {
                s.open_titles == self.open_titles
            })
            && s.map_or(self.folded.is_empty(), |s| s.folded == self.folded)
            && self.budget_lifted == s.is_some_and(|s| s.budget_lifted)
            && self.page == page_lines(lens, s)
            && self.opened.iter().eq(st.stage.opened.keys())
            && self.board == board_sig(st)
            && self.held == sessions_head::held_since(st)
            && self.local == st.local_agents
    }

    pub(super) fn counts(&self, row: usize) -> Option<StateCounts> {
        let at = self.heads.binary_search_by_key(&row, |h| h.0).ok()?;
        Some(self.heads[at].1)
    }
}

/// The lines of a column and the columns of the page of a lens.
fn page_lines(lens: LensId, s: Option<&LensState>) -> (u32, usize) {
    let p = s.map_or_else(
        || room_of(lens, Page::default(), Layout::default()),
        |s| s.room(lens),
    );
    (p.height / LENS_LINE_PX, p.cols)
}

/// The rows of a lens as last made. Derived from the model and the rest of the state,
/// so it is equal to every other one: a `StageVm` with new rows is no new value.
#[derive(Clone, Default)]
pub struct RowCache(Option<Arc<Built>>);

impl PartialEq for RowCache {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for RowCache {}

impl std::fmt::Debug for RowCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let n = self.0.as_ref().map(|b| b.rows.len());
        write!(f, "RowCache({n:?})")
    }
}

/// The lens of the pane in focus.
pub fn lens_in_focus(st: &UiState) -> Option<LensId> {
    match st.stage_vm.pane()?.object {
        ObjectRef::Lens(l) => Some(l),
        _ => None,
    }
}

/// The state of `lens`; `None` before it was first used.
pub fn state(st: &UiState, lens: LensId) -> Option<&LensState> {
    (st.stage_vm.lenses.iter())
        .find(|(l, _)| *l == lens)
        .map(|(_, s)| s)
}

fn used_mut(st: &mut UiState, lens: LensId) -> Option<&mut LensState> {
    let v = &mut st.stage_vm.lenses;
    v.iter_mut().find(|(l, _)| *l == lens).map(|(_, s)| s)
}

fn state_mut(st: &mut UiState, lens: LensId) -> &mut LensState {
    let v = &mut st.stage_vm.lenses;
    let at = v.iter().position(|(l, _)| *l == lens).unwrap_or_else(|| {
        let layout = Layout::first(st.group_by);
        v.push((
            lens,
            LensState {
                layout,
                ..LensState::default()
            },
        ));
        v.len() - 1
    });
    &mut v[at].1
}

/// Whether the lens in focus has marks: the scope of its keys (§9.4).
pub fn has_marks(st: &UiState) -> bool {
    lens_in_focus(st)
        .and_then(|l| state(st, l))
        .is_some_and(|s| !s.marks.is_empty())
}

/// `Ctrl+Shift+P` (§5): the filter of every lens off, the rows made again.
pub(super) fn filters_off(st: &mut UiState) {
    for (_, s) in &mut st.stage_vm.lenses {
        s.filter.clear();
    }
    refresh(st);
}

/// The rows of `lens` (module doc), from the last board read; nothing is read here.
/// The kept rows while they are the rows of `st`, else made now.
pub fn rows(st: &UiState, lens: LensId) -> Vec<LensRow> {
    built(st, lens).rows.clone()
}

/// [`rows`] with what is counted for the heads, not copied.
pub fn built(st: &UiState, lens: LensId) -> Arc<Built> {
    let s = state(st, lens);
    match s.and_then(|s| s.cache.0.as_ref()) {
        Some(b) if b.fresh(st, lens, s) => b.clone(),
        _ => Arc::new(build(st, lens, s)),
    }
}

/// The rows of `lens` made now, whatever is kept: the cost of one row pass (the bench
/// `lens_rows @2000`). The key table is the kept one while it is the table of the facts.
pub fn rebuilt(st: &UiState, lens: LensId) -> Built {
    build(st, lens, state(st, lens))
}

/// [`built`], kept in the state of the lens for the next read. A lens that was never
/// used has no state and keeps nothing.
fn sync(st: &mut UiState, lens: LensId) -> Arc<Built> {
    sync_keys(st);
    let b = built(st, lens);
    if let Some(s) = used_mut(st, lens)
        && !(s.cache.0.as_ref()).is_some_and(|c| Arc::ptr_eq(c, &b))
    {
        s.cache = RowCache(Some(b.clone()));
    }
    b
}

/// The model changed (a board read): the lens in focus makes its rows again, once, and
/// its window shows the selection. Not for a frame.
pub fn refresh(st: &mut UiState) {
    if let Some(lens) = lens_in_focus(st) {
        if state(st, lens).is_some_and(|s| s.scrolled) {
            // A wheel-scrolled page stays where it is; only a list that got shorter pulls
            // it back (the last row is the furthest it can start).
            let n = sync(st, lens).lines.len();
            let s = state_mut(st, lens);
            s.offset = s.offset.min(n.saturating_sub(1));
            return;
        }
        let was = state(st, lens).and_then(|s| {
            let old = s.cache.0.clone().filter(|b| b.lens == lens)?;
            Some((old, s.selected.clone()?, s.offset))
        });
        if let Some((old, id, offset)) = was {
            hold_line(st, lens, &old, &id, offset);
        }
        show(st, lens);
    }
}

/// §9.3 "Sort and order": the row under the selection keeps its screen line when rows
/// above it change. `old` are the rows as last drawn, at `offset`. When the selected
/// row `id` is on another line of the page now, the offset becomes the one that draws
/// it in the same column on the same line. The cost is two looks for the row and, only
/// when it moved, some pages; paid on a change of the model, never for a frame.
///
/// Reading: the offset is then no page start of the list counted from row 0; the next
/// `PgDn` or `PgUp` goes to one. Where no offset gives the same line (rows of two lines,
/// a continued head, the start of the list) the page of the row is shown as before.
fn hold_line(st: &mut UiState, lens: LensId, old: &Arc<Built>, id: &RowId, offset: usize) {
    let b = sync(st, lens);
    if Arc::ptr_eq(old, &b) || old.page != b.page {
        return;
    }
    let p = paging(st, lens).1;
    let at = |rows: &[LensRow]| rows.iter().position(|r| r.id().as_ref() == Some(id));
    let (Some(was), Some(now)) = (at(&old.rows), at(&b.rows)) else {
        return;
    };
    let place = |lines: &[u8], o: usize, row| view::lens_place(lines, o, row, p.height, p.cols);
    let Some(want) = place(&old.lines, offset, was) else {
        return;
    };
    if place(&b.lines, offset, now) == Some(want) {
        return;
    }
    let base = offset as isize + now as isize - was as isize;
    let span = (b.page.0 as isize) * (b.page.1.max(1) as isize);
    let fits = |o: &isize| {
        (0..=now as isize).contains(o) && place(&b.lines, *o as usize, now) == Some(want)
    };
    let to = (0..=span).flat_map(|d| [base - d, base + d]).find(fits);
    if let Some(to) = to {
        state_mut(st, lens).offset = to as usize;
    }
}

/// The filter of the Sessions lens, read from its text (§9.3 "Filter"). The words are
/// read by [`crate::rail_search::words`].
struct Query {
    cloud: bool,
    local: bool,
    opened: bool,
    archived: bool,
    stale: bool,
    unread: bool,
    /// The states kept, a bit for each [`Bucket`]: `asks` … `quiet`, `needs`.
    states: u8,
    /// The other words, lower case: each must match.
    rest: Vec<String>,
}

impl Query {
    fn of(text: &str) -> Query {
        let mut q = Query {
            cloud: false,
            local: false,
            opened: false,
            archived: false,
            stale: false,
            unread: false,
            states: u8::MAX,
            rest: vec![],
        };
        let bit = |b: Bucket| 1u8 << b as u8;
        for w in crate::rail_search::words(text) {
            match w.as_str() {
                "cloud" => q.cloud = true,
                "local" | "here" => q.local = true,
                "opened" => q.opened = true,
                "archived" => q.archived = true,
                "stale" => q.stale = true,
                "unread" => q.unread = true,
                "asks" => q.states &= bit(Bucket::Needs),
                "stuck" => q.states &= bit(Bucket::Stuck),
                "review" => q.states &= bit(Bucket::Ready),
                "moving" => q.states &= bit(Bucket::Moving),
                "quiet" => q.states &= bit(Bucket::Quiet),
                "needs" => q.states &= bit(Bucket::Needs) | bit(Bucket::Stuck),
                _ => q.rest.push(w),
            }
        }
        q
    }

    /// A word that is matched, and the words `stale`, `unread` and `archived`, list their
    /// matches: no fold line hides one (the stale fold and the seen folds are left out).
    /// A title row stays and counts what matches.
    fn flat(&self) -> bool {
        !self.rest.is_empty() || self.archived || self.stale || self.unread
    }
}

/// `text` with `word` written into it, or taken out when it is in it (`is:word` too): a
/// click on a state count of the head (§9.3 "Head"). Other words and their order stay.
pub fn toggle_word(filter: &str, word: &str) -> String {
    let is = |w: &str| {
        let w = w.to_lowercase();
        w.strip_prefix("is:").unwrap_or(&w) == word
    };
    if filter.split_whitespace().any(is) {
        (filter.split_whitespace().filter(|w| !is(w)))
            .collect::<Vec<_>>()
            .join(" ")
    } else if filter.trim().is_empty() {
        word.into()
    } else {
        format!("{} {word}", filter.trim())
    }
}

/// A click on a count of the head: its word goes into the filter of `lens`, or out of it
/// (§9.3 "Head"). The rows are made again and the selection starts at the first.
pub(super) fn toggle_filter(st: &mut UiState, lens: LensId, word: &str) {
    let text = toggle_word(
        &state(st, lens).map_or(String::new(), |s| s.filter.text.clone()),
        word,
    );
    state_mut(st, lens).filter.set_text(&text);
    filtered(st, lens);
}

fn build(st: &UiState, lens: LensId, s: Option<&LensState>) -> Built {
    let filter = s.map_or("", |s| s.filter.text.as_str());
    let q = Query::of(filter);
    let mut b = Built {
        lens,
        rail: st.rail.clone(),
        queue: st.stage.queue.clone(),
        search: st.search_idx.clone(),
        now: st.rail_now,
        stale_days: st.stage.stale_days(),
        filter: filter.into(),
        sort: s.map_or(Sort::default(), |s| s.sort),
        queue_sort: s.map_or(QueueSort::default(), |s| s.queue_sort),
        handled: handled_of(st, lens).to_vec(),
        layout: layout_in(st, s),
        unfolded: s.map_or_else(BTreeSet::new, |s| s.unfolded.clone()),
        open_titles: s.map_or_else(BTreeSet::new, |s| s.open_titles.clone()),
        folded: s.map_or_else(BTreeSet::new, |s| s.folded.clone()),
        by_state: false,
        budget_lifted: s.is_some_and(|s| s.budget_lifted),
        page: page_lines(lens, s),
        opened: st.stage.opened.keys().cloned().collect(),
        board: board_sig(st),
        local: st.local_agents.clone(),
        held: sessions_head::held_since(st),
        rows: vec![],
        lines: vec![],
        pages: vec![],
        heads: vec![],
        totals: Totals::default(),
    };
    match lens {
        LensId::Sessions => {
            session_rows(st, &q, &mut b);
            outside_rows(st, &q, &mut b);
        }
        LensId::Queue => queue_rows(st, filter, &mut b),
        _ => {}
    }
    b.lines = lines(&b.rows);
    b.pages = view::lens_pages(&b.lines, b.page.0 * LENS_LINE_PX, b.page.1);
    b
}

/// B2: a row of the cloud list: while the list is refused it is a row of the last good
/// poll (greyed "as of", gone after a day, in no needs-you row).
fn listed(f: &Fact) -> bool {
    !f.local
}

/// The group of the local sessions Neil did not start (track B1), last in the lens.
pub const OUTSIDE: &str = "Local, not started by Neil";

/// The bucket of a local session by its `claude agents --json` status.
fn outside_bucket(status: &str) -> Bucket {
    match status {
        "waiting" | "requires_action" => Bucket::Needs,
        "busy" => Bucket::Moving,
        _ => Bucket::Quiet,
    }
}

/// B1: the group [`OUTSIDE`]: the rows of `claude agents --json` that are no session of
/// Neil, in its order, with their counts in the head and the totals (as local sessions).
fn outside_rows(st: &UiState, q: &Query, b: &mut Built) {
    if q.archived || q.cloud {
        return;
    }
    let mut counts = StateCounts::default();
    let (mut rows, mut needs) = (vec![], vec![]);
    for a in st.local_agents.iter().filter(|a| a.session_id.is_none()) {
        let bucket = outside_bucket(&a.status);
        let place = a.cwd.rsplit('/').find(|p| !p.is_empty()).unwrap_or("");
        let t = &mut b.totals;
        t.all += 1;
        t.local += 1;
        t.states[bucket as usize] += 1;
        let hay = format!("{} {place} {}", a.title, a.status).to_lowercase();
        let kept = q.states & (1 << bucket as u8) != 0
            && !q.stale
            && !q.unread
            && !q.opened
            && q.rest
                .iter()
                .all(|w| crate::palette::score(w, &hay).is_some());
        if !kept {
            continue;
        }
        t.shown += 1;
        let status = if bucket == Bucket::Needs {
            "waiting"
        } else {
            a.status.as_str()
        };
        let sub = [status, place, a.last.as_str()]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        let row = LensRow::Outside {
            title: a.title.clone(),
            sub,
            bucket,
        };
        // Z: one that waits for the person is in Needs you (goal 1: which ones need me),
        // not in the group; a session is listed once.
        if bucket == Bucket::Needs {
            needs.push(row);
        } else {
            counts[bucket as usize] += 1;
            rows.push(row);
        }
    }
    needs_outside(b, needs);
    if rows.is_empty() {
        return;
    }
    b.heads.push((b.rows.len(), counts));
    b.rows.push(LensRow::Head {
        name: OUTSIDE.into(),
    });
    b.rows.extend(rows);
}

/// Z: the outside local sessions that wait for the person go last in Needs you (after its
/// needs-you rows, before its more line); with no Needs you yet, it starts the list. The
/// heads after them move down.
fn needs_outside(b: &mut Built, rows: Vec<LensRow>) {
    if rows.is_empty() {
        return;
    }
    let has = matches!(b.rows.first(), Some(LensRow::Head { name }) if name == NEEDS_YOU);
    let at = match has {
        true => {
            1 + (b.rows[1..].iter())
                .take_while(|r| matches!(r, LensRow::NeedsYou(_)))
                .count()
        }
        false => 0,
    };
    let mut add = rows;
    if !has {
        add.insert(
            0,
            LensRow::Head {
                name: NEEDS_YOU.into(),
            },
        );
    }
    let n = add.len();
    for h in &mut b.heads {
        if h.0 >= at {
            h.0 += n;
        }
    }
    b.rows.splice(at..at, add);
}

/// The name of the head of Handled at the end of the Queue lens (§6.5 rule 5).
pub const HANDLED: &str = "Handled";

/// The acts of Handled that the rows of `lens` list: the Queue lens only.
fn handled_of(st: &UiState, lens: LensId) -> &[HandledAct] {
    match lens {
        LensId::Queue => &st.stage_vm.handled,
        _ => &[],
    }
}

/// The rows of the Queue lens (§9.2): the items the filter keeps in the order of the
/// sort, then Handled. The position is the place in the queue. One pass over the queue;
/// made on a data change, a key or a filter change, never for a frame.
fn queue_rows(st: &UiState, filter: &str, b: &mut Built) {
    let q = &st.stage.queue;
    let f = ItemFilter::of(filter);
    b.totals.all = q.items.len();
    // B2: a refused cloud list makes no queue item of its rows of the last good poll.
    let held = |item: &queue::QueueItem| b.held.is_some() && item.watched;
    for i in queue::sorted(&q.items, b.queue_sort) {
        let item = &q.items[i];
        if held(item) || !f.keeps_but_here(item) {
            continue;
        }
        b.totals.away += usize::from(!item.here);
        if !f.keeps(item) {
            continue;
        }
        if let Some(object) = ObjectRef::of_item(&item.key) {
            b.rows.push(LensRow::Queued { object, pos: i + 1 });
        }
    }
    b.totals.shown = b.rows.len();
    if !b.handled.is_empty() {
        b.rows.push(LensRow::Head {
            name: HANDLED.into(),
        });
        let acts = b.handled.clone();
        b.rows.extend(acts.into_iter().map(LensRow::Handled));
    }
}

/// Whether a quiet session is in the stale fold.
pub(super) fn stale(f: &Fact, now: i64, days: u32) -> bool {
    f.bucket == Bucket::Quiet
        && !f.pinned
        && f.last_change > 0
        && now - f.last_change >= i64::from(days) * 86_400
}

/// The key table for the facts of `st`: the kept one while it is theirs, else one made
/// now (a read with no state to keep it in; [`sync`] keeps it).
fn key_table(st: &UiState) -> Arc<KeyTable> {
    let t = &st.stage.titles;
    if t.is_for(&st.rail) {
        return t.clone();
    }
    let mut t = KeyTable::clone(t);
    t.update(&st.rail);
    Arc::new(t)
}

/// A data change: the key table follows the facts. Keys are made for new titles only.
fn sync_keys(st: &mut UiState) {
    if !st.stage.titles.is_for(&st.rail) {
        let rail = st.rail.clone();
        Arc::make_mut(&mut st.stage.titles).update(&rail);
    }
}

/// What the rows read of the board besides the facts: the own groups and which session
/// has child sessions. A cheap value that differs when one of them changed.
fn board_sig(st: &UiState) -> u64 {
    let mut sig = st.all.groups.len() as u64;
    for g in st.all.groups.iter().filter(|g| g.user.is_some()) {
        let id = g.user.unwrap_or(0) as u64;
        sig = (sig.rotate_left(7) ^ id).wrapping_mul(0x100_0000_01b3) ^ g.roots.len() as u64;
    }
    sig
}

/// A hasher for the numbers of the row pass (key numbers, places): one multiply.
#[derive(Default)]
struct NumHasher(u64);

impl std::hash::Hasher for NumHasher {
    fn finish(&self) -> u64 {
        self.0 ^ (self.0 >> 32)
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.write_u64(u64::from(*b));
        }
    }

    fn write_u32(&mut self, n: u32) {
        self.write_u64(u64::from(n));
    }

    fn write_usize(&mut self, n: usize) {
        self.write_u64(n as u64);
    }

    fn write_u64(&mut self, n: u64) {
        self.0 = (self.0.rotate_left(5) ^ n).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type NumMap<K, V> = HashMap<K, V, std::hash::BuildHasherDefault<NumHasher>>;

/// Where a session is listed (§9.3 "Order of the list").
#[derive(Clone, Copy, PartialEq, Eq)]
enum Part {
    /// Part 1.
    Needs,
    /// Part 3.
    Stale,
    /// The seen fold of its group.
    Seen,
    /// A session row of its group, or behind a title row.
    Plain,
    /// A session row with `▸ +n`.
    Parent,
    /// Under a parent row.
    Child,
}

/// One session in the row pass: its facts and its numbers.
struct It<'a> {
    id: &'a SessionId,
    f: &'a Fact,
    /// The number of its group in the pass.
    group: u32,
    /// The number of its own group or repository: title rows never span two (§21.1).
    home: u32,
    /// The number of its title key.
    key: u32,
    /// The place of its key in name order.
    rank: u32,
    /// The filter keeps it.
    kept: bool,
    part: Part,
}

/// Between the state group and the repository (or own group) in the [`TitleId::group`] of
/// a title row of the layout by state.
const BY_STATE_SEP: &str = " · ";

/// The groups of the layout by state, in order; the head of Needs you is part 1.
const STATE_GROUPS: [&str; 3] = ["Review", "Moving", "Quiet"];

/// The group of a session in the layout by state (index into [`STATE_GROUPS`]). A session
/// that asks or is stuck and is not in Needs you (the queue does not list it) is read as
/// Review: it waits for the person, who would look for it there.
fn state_group(b: Bucket) -> u32 {
    match b {
        Bucket::Needs | Bucket::Stuck | Bucket::Ready => 0,
        Bucket::Moving => 1,
        Bucket::Quiet => 2,
    }
}

/// A title of a group in the pass: what is counted for (group, key number).
#[derive(Clone, Copy, Default)]
struct Slot {
    /// Sessions of a title row that the filter keeps.
    shown: u32,
    /// Sessions the title row stands for with no filter.
    of: u32,
    /// Sessions of the title in Needs you.
    above: u32,
    /// Its place in the titles of the pass, plus one; 0: none yet.
    at: u32,
}

/// A row of a group before it is known what is open.
enum Planned<'a> {
    Head(u32),
    Row(&'a SessionId),
    Parent(
        &'a SessionId,
        Vec<SessionId>,
        &'a [neil_board::SubagentView],
    ),
    Title(usize),
    Seen(u32, Vec<SessionId>),
    /// A folded group: its head and its sessions.
    Folded(u32, Vec<SessionId>),
}

struct TitleRow {
    id: TitleId,
    ids: Vec<SessionId>,
    of: usize,
    above: usize,
}

/// The state of a session in the lens: the bucket of the rail, but a session the queue
/// lists (`in_needs`) while the rail has it moving is stuck by Neil's own rule (§3: a
/// watched session with no event beyond the stuck limit). So the counts of the head are
/// the counts of the Line, and the row has the mark of what it is.
pub(super) fn state_in(f: &Fact, in_needs: bool) -> Bucket {
    match f.bucket {
        Bucket::Moving if in_needs => Bucket::Stuck,
        b => b,
    }
}

/// The rows of the Sessions lens (§9.3 "Order of the list"; module doc). One pass over the
/// facts, one hash map by (group, key number), one sort of numbers, one pass over the
/// groups. No title key is made here ([`KeyTable`]).
fn session_rows(st: &UiState, q: &Query, b: &mut Built) {
    let table = key_table(st);
    let rail: &Facts = &st.rail;
    // Needs you: what the queue lists as asks and stuck, then the opened sessions.
    let mut order: Vec<&str> = vec![];
    if !q.archived {
        let items = st.stage.queue.items.iter();
        order.extend(
            items
                .filter(|i| matches!(i.kind, ItemKind::Ask | ItemKind::Stuck))
                .map(|i| i.key.id.as_str()),
        );
        order.extend(st.stage.opened.keys().map(SessionId::as_str));
    }
    // By the place of their facts: one cheap look for each session of the pass.
    let needs: NumMap<*const Fact, ()> = (order.iter())
        .filter_map(|id| rail.get(&id.parse::<SessionId>().ok()?))
        .map(|f| (std::ptr::from_ref(f), ()))
        .collect();
    // Every word must match the text of the session (title, repository, branch, group,
    // profile; the index of the classic rail), case ignored.
    let matches = |id: &SessionId, f: &Fact| {
        let own;
        let hay = match st.search_idx.get(id) {
            Some(hay) => hay,
            None => {
                own = format!("{} {}", f.title, f.repo).to_lowercase();
                &own
            }
        };
        q.rest
            .iter()
            .all(|w| crate::palette::score(w, hay).is_some())
    };
    let by_state = b.layout == Layout::ByState && !q.archived;
    b.by_state = by_state;
    // The board: the own groups in the person's order, and the sessions with children.
    let mut names: Vec<&str> = vec![];
    let mut own: HashMap<&SessionId, u32> = HashMap::new();
    let mut families: Vec<(&SessionId, Vec<&SessionId>)> = vec![];
    // The subagents of the roots (§9.3 "Children"): lines under their session, no sessions.
    let mut agents: HashMap<&SessionId, &[neil_board::SubagentView]> = HashMap::new();
    fn below<'a>(n: &'a neil_board::TreeNode, out: &mut Vec<&'a SessionId>) {
        for c in &n.children {
            out.push(&c.id);
            below(c, out);
        }
    }
    if q.archived {
        names.push("Archived");
    } else {
        if by_state {
            names.extend(STATE_GROUPS);
        }
        for g in &st.all.groups {
            let group = g.user.map(|_| {
                names.push(&g.title);
                names.len() as u32 - 1
            });
            for root in &g.roots {
                let mut under = vec![];
                below(root, &mut under);
                if let Some(group) = group {
                    own.insert(&root.id, group);
                    own.extend(under.iter().map(|id| (*id, group)));
                }
                if !root.subagents.is_empty() {
                    agents.insert(&root.id, &root.subagents);
                }
                if !under.is_empty() || !root.subagents.is_empty() {
                    families.push((&root.id, under));
                }
            }
        }
    }
    // Sessions started from another (alongside, teleport) are its children (C1).
    let by_link = super::links::families(st);
    for (root, kids) in &by_link {
        let Some((root, _)) = st.rail.get_key_value(root) else {
            continue;
        };
        let taken = |c: &SessionId| (families.iter()).any(|(r, u)| *r == c || u.contains(&c));
        let kids: Vec<&SessionId> = (kids.iter())
            .filter_map(|c| st.rail.get_key_value(c).map(|(k, _)| k))
            .filter(|c| !taken(c))
            .collect();
        if kids.is_empty() || taken(root) && !families.iter().any(|(r, _)| *r == root) {
            continue;
        }
        match families.iter_mut().find(|(r, _)| *r == root) {
            Some((_, under)) => under.extend(kids),
            None => families.push((root, kids)),
        }
    }
    let owned = names.len();
    let in_family: HashSet<&SessionId> = (families.iter())
        .flat_map(|(root, under)| under.iter().copied().chain([*root]))
        .collect();
    let mut at: HashMap<&SessionId, usize> = HashMap::with_capacity(in_family.len());
    let mut repo_group: Vec<u32> = vec![u32::MAX; table.repos()];

    // The facts, once: the head counts, the filter, the part and the numbers of each.
    let flat = q.flat();
    let (now, days) = (b.now, b.stale_days);
    let mut all: Vec<It> = Vec::with_capacity(rail.len());
    let t = &mut b.totals;
    debug_assert!(table.is_for(&st.rail));
    let held = b.held;
    for ((id, f), rec) in rail.iter().zip(table.in_order()) {
        // B2: while the cloud list is refused, its rows of the last good poll stay a day
        // (greyed, "as of") and ask nothing (no needs-you row, no queue item).
        let held_row = held.is_some() && listed(f);
        if held_row && held.is_some_and(|a| !sessions_head::kept(a, now)) {
            continue;
        }
        let in_needs = !held_row && !needs.is_empty() && needs.contains_key(&std::ptr::from_ref(f));
        let state = state_in(f, in_needs);
        if !f.archived {
            t.all += 1;
            *(if f.local { &mut t.local } else { &mut t.cloud }) += 1;
            t.states[state as usize] += 1;
        }
        if f.archived != q.archived {
            continue;
        }
        let kept = !(q.cloud && f.local)
            && !(q.local && !f.local)
            && q.states & (1 << state as u8) != 0
            && (!q.stale || stale(f, now, days))
            && (!q.unread || crate::rail::unread(f))
            && (!q.opened || st.stage.opened.contains_key(id))
            && (q.rest.is_empty() || matches(id, f));
        t.shown += usize::from(kept);
        let part = if in_needs {
            Part::Needs
        } else if q.archived || flat {
            Part::Plain
        } else if stale(f, now, days) {
            Part::Stale
        } else if crate::rail::folds(f) {
            Part::Seen
        } else {
            Part::Plain
        };
        let home = if q.archived {
            0
        } else if let Some(g) = (!own.is_empty()).then(|| own.get(id)).flatten() {
            *g
        } else {
            let slot = &mut repo_group[rec.repo as usize];
            if *slot == u32::MAX {
                *slot = names.len() as u32;
                names.push(&f.repo_full);
            }
            *slot
        };
        let group = if by_state && !q.archived {
            state_group(f.bucket)
        } else {
            home
        };
        if !in_family.is_empty() && in_family.contains(id) {
            at.insert(id, all.len());
        }
        all.push(It {
            id,
            f,
            group,
            home,
            // The archived group has no title rows.
            key: if q.archived { NO_KEY } else { rec.key },
            rank: rec.rank,
            kept,
            part,
        });
    }
    // A session with children that is a row of its group is a parent row; its children
    // that are no row of another part are under it, in its group.
    let mut children: HashMap<&SessionId, Vec<SessionId>> = HashMap::new();
    for (root, under) in &families {
        let Some(&r) = at.get(root) else { continue };
        if !all[r].kept || all[r].part != Part::Plain {
            continue;
        }
        let mut ids = vec![];
        for c in under.iter().filter_map(|c| at.get(c).copied()) {
            if all[c].kept && matches!(all[c].part, Part::Plain | Part::Seen) {
                all[c].part = Part::Child;
                all[c].group = all[r].group;
                all[c].home = all[r].home;
                ids.push(all[c].id.clone());
            }
        }
        if !ids.is_empty() || agents.contains_key(root) {
            all[r].part = Part::Parent;
            children.insert(all[r].id, ids);
        }
    }
    // One hash map by (group, key number); the counts of the group heads; what is sorted.
    let mut slots: NumMap<(u32, u32, u32), Slot> = NumMap::default();
    slots.reserve(all.len());
    let mut counts = vec![StateCounts::default(); names.len()];
    let mut sorted: Vec<u32> = Vec::with_capacity(all.len());
    let mut old: Vec<&It> = Vec::with_capacity(all.len());
    let mut waits: HashMap<&str, &SessionId> = HashMap::new();
    for (i, it) in all.iter().enumerate() {
        if it.kept {
            counts[it.group as usize][state_in(it.f, it.part == Part::Needs) as usize] += 1;
            match it.part {
                Part::Needs => drop(waits.insert(it.id.as_str(), it.id)),
                Part::Stale => old.push(it),
                Part::Child => {}
                Part::Seen | Part::Plain | Part::Parent => sorted.push(i as u32),
            }
        }
        if it.key != NO_KEY && matches!(it.part, Part::Plain | Part::Needs) {
            let slot = slots.entry((it.group, it.home, it.key)).or_default();
            match it.part {
                Part::Needs => slot.above += 1,
                _ => {
                    slot.of += 1;
                    slot.shown += u32::from(it.kept);
                }
            }
        }
    }
    // The groups: the own ones in the person's order, then the repositories by name.
    let mut place = vec![0u32; names.len()];
    let mut repos: Vec<u32> = (owned as u32..names.len() as u32).collect();
    neil_core::sort::by_key(&mut repos, |g| names[*g as usize]);
    for (i, g) in (0..owned as u32).chain(repos).enumerate() {
        place[g as usize] = i as u32;
    }
    // Stable order: the group, then the sort, then title and id.
    let sort = b.sort;
    neil_core::sort::by(&mut sorted, |x, y| {
        let (x, y) = (&all[*x as usize], &all[*y as usize]);
        let by = match sort {
            Sort::Name => x.rank.cmp(&y.rank),
            Sort::LastEvent => y.f.last_change.cmp(&x.f.last_change),
            Sort::State => (x.f.bucket as u8)
                .cmp(&(y.f.bucket as u8))
                .then(x.rank.cmp(&y.rank)),
        };
        (place[x.group as usize].cmp(&place[y.group as usize]))
            .then(by)
            .then_with(|| x.f.title.cmp(&y.f.title))
            .then_with(|| x.id.cmp(y.id))
    });
    neil_core::sort::by(&mut old, |x, y| {
        x.f.title.cmp(&y.f.title).then_with(|| x.id.cmp(y.id))
    });

    // The groups as planned rows. A title row is where its first session is in the sort.
    let mut plan: Vec<Planned> = Vec::with_capacity(sorted.len() + 2 * names.len());
    let mut titles: Vec<TitleRow> = vec![];
    for group in sorted.chunk_by(|x, y| all[*x as usize].group == all[*y as usize].group) {
        let g = all[group[0] as usize].group;
        // A folded group (§12.4 `c`): its head, its sessions behind the count.
        if !b.folded.is_empty() && b.folded.contains(&group_key(by_state, names[g as usize])) {
            let mut ids = Vec::with_capacity(group.len());
            for it in group.iter().map(|i| &all[*i as usize]) {
                ids.push(it.id.clone());
                if it.part == Part::Parent {
                    ids.extend(children.remove(it.id).unwrap_or_default());
                }
            }
            plan.push(Planned::Folded(g, ids));
            continue;
        }
        plan.push(Planned::Head(g));
        let mut seen = vec![];
        for it in group.iter().map(|i| &all[*i as usize]) {
            match it.part {
                Part::Seen => seen.push(it.id.clone()),
                Part::Parent => {
                    let ids = children.remove(it.id).unwrap_or_default();
                    let subs = agents.get(it.id).copied().unwrap_or(&[]);
                    plan.push(Planned::Parent(it.id, ids, subs));
                }
                _ => match slots
                    .get_mut(&(g, it.home, it.key))
                    .filter(|s| s.shown >= 2)
                {
                    None => plan.push(Planned::Row(it.id)),
                    Some(slot) => {
                        if slot.at == 0 {
                            titles.push(TitleRow {
                                id: TitleId {
                                    group: match by_state {
                                        true => format!(
                                            "{}{BY_STATE_SEP}{}",
                                            names[g as usize], names[it.home as usize]
                                        ),
                                        false => names[g as usize].into(),
                                    },
                                    key: table.text(it.key).into(),
                                },
                                ids: Vec::with_capacity(slot.shown as usize),
                                of: slot.of as usize,
                                above: slot.above as usize,
                            });
                            slot.at = titles.len() as u32;
                            plan.push(Planned::Title(titles.len() - 1));
                        }
                        titles[slot.at as usize - 1].ids.push(it.id.clone());
                    }
                },
            }
        }
        if !seen.is_empty() {
            plan.push(Planned::Seen(g, seen));
        }
    }

    // Parts 1 to 3: Needs you in queue order within its budget, the more line, the stale
    // fold.
    let mut first: Vec<SessionId> = Vec::with_capacity(waits.len());
    for id in order {
        if let Some(id) = waits.remove(id) {
            first.push(id.clone());
        }
    }
    let budget = match b.budget_lifted {
        true => usize::MAX,
        false => needs_budget(b.page.0, b.page.1),
    };
    let more = first.split_off(budget.min(first.len()));
    let old: Vec<SessionId> = old.into_iter().map(|it| it.id.clone()).collect();
    let (unfolded, open_titles) = (&b.unfolded, &b.open_titles);
    let seen_key = |g: u32| format!("{}/seen", names[g as usize]);
    // §21.1: when every row fits with the title rows and the parent rows open, they are
    // open by themselves.
    let mut lines = 0;
    let mut closed = 0;
    if !first.is_empty() {
        lines += 1 + 2 * first.len() + usize::from(!more.is_empty());
    }
    if !old.is_empty() {
        lines += 1 + old.len() * usize::from(unfolded.contains(STALE_FOLD));
    }
    for p in &plan {
        lines += 1;
        match p {
            Planned::Parent(id, ids, subs) if !unfolded.contains(id.as_str()) => {
                closed += ids.len() + subs.len();
            }
            Planned::Title(t) if !open_titles.contains(&titles[*t].id) => {
                closed += titles[*t].ids.len();
            }
            Planned::Seen(g, ids) if unfolded.contains(&seen_key(*g)) => lines += ids.len(),
            Planned::Parent(_, ids, subs) => lines += ids.len() + subs.len(),
            Planned::Title(t) => lines += titles[*t].ids.len(),
            _ => {}
        }
    }
    let room = b.page.0 as usize * b.page.1;
    let auto = closed > 0 && lines + closed <= room;

    let out = &mut b.rows;
    out.reserve(lines + if auto { closed } else { 0 });
    let session = |id: SessionId| LensRow::Object(ObjectRef::Session(id));
    if !first.is_empty() {
        out.push(LensRow::Head {
            name: NEEDS_YOU.into(),
        });
        out.extend(first.into_iter().map(LensRow::NeedsYou));
        if !more.is_empty() {
            out.push(LensRow::More { ids: more });
        }
    }
    if !old.is_empty() {
        let open = unfolded.contains(STALE_FOLD);
        out.push(LensRow::Fold {
            key: STALE_FOLD.into(),
            ids: old.clone(),
            open,
        });
        if open {
            out.extend(old.into_iter().map(session));
        }
    }
    let mut titles = titles.into_iter().map(Some).collect::<Vec<_>>();
    for p in plan {
        match p {
            Planned::Head(g) => {
                b.heads.push((out.len(), counts[g as usize]));
                out.push(LensRow::Head {
                    name: names[g as usize].into(),
                });
            }
            Planned::Row(id) => out.push(session(id.clone())),
            Planned::Parent(id, ids, subs) => {
                let open = auto || unfolded.contains(id.as_str());
                let of = RowId::Object(ObjectRef::Session(id.clone()));
                let under = open.then(|| ids.clone());
                out.push(LensRow::Parent {
                    id: id.clone(),
                    children: ids,
                    subagents: subs.len(),
                    open,
                });
                if open {
                    out.extend(subs.iter().map(|a| LensRow::Subagent {
                        of: id.clone(),
                        kind: a.kind.clone(),
                        running: a.running,
                    }));
                }
                let under = under.into_iter().flatten();
                out.extend(under.map(|id| LensRow::Member { id, of: of.clone() }));
            }
            Planned::Title(t) => {
                let Some(t) = titles[t].take() else { continue };
                let open = auto || open_titles.contains(&t.id);
                let of = RowId::Title(t.id.clone());
                let under = open.then(|| t.ids.clone());
                out.push(LensRow::Title {
                    id: t.id,
                    ids: t.ids,
                    of: t.of,
                    above: t.above,
                    open,
                });
                let under = under.into_iter().flatten();
                out.extend(under.map(|id| LensRow::Member { id, of: of.clone() }));
            }
            Planned::Folded(g, ids) => {
                b.heads.push((out.len(), counts[g as usize]));
                out.push(LensRow::Folded {
                    name: names[g as usize].into(),
                    ids,
                });
            }
            Planned::Seen(g, ids) => {
                let key = seen_key(g);
                let open = unfolded.contains(&key);
                let under = open.then(|| ids.clone());
                out.push(LensRow::Fold { key, ids, open });
                out.extend(under.into_iter().flatten().map(session));
            }
        }
    }
}

/// The key of group `name` in [`LensState::folded`].
fn group_key(by_state: bool, name: &str) -> GroupKey {
    GroupKey {
        by_state,
        name: name.into(),
    }
}

/// §9.1: the first row that is not a group head or a fold line. A list of fold lines
/// only starts at its first fold line, so that a key can move in it.
pub fn first(rows: &[LensRow]) -> Option<RowId> {
    let plain = |r: &&LensRow| {
        !matches!(
            r,
            LensRow::Head { .. }
                | LensRow::Folded { .. }
                | LensRow::Fold { .. }
                | LensRow::More { .. }
                | LensRow::Subagent { .. }
                | LensRow::Outside { .. }
        )
    };
    (rows.iter().find(plain))
        .or_else(|| rows.iter().find(|r| r.id().is_some()))
        .and_then(LensRow::id)
}

/// The index of the selected row in `rows`: the remembered row while it is there, else
/// the first row of [`first`].
fn selected_at(st: &UiState, lens: LensId, rows: &[LensRow]) -> Option<usize> {
    let at = |id: &RowId| rows.iter().position(|r| r.id().as_ref() == Some(id));
    (state(st, lens).and_then(|s| s.selected.as_ref()))
        .and_then(at)
        .or_else(|| first(rows).as_ref().and_then(at))
}

/// The session of the selected row of the Sessions or Queue lens, when the row is one
/// session: the object a key of a session acts on in a lens ([`super::commit::object_session`]).
pub(super) fn selected_session(st: &UiState, lens: LensId) -> Option<SessionId> {
    if !matches!(lens, LensId::Sessions | LensId::Queue) {
        return None;
    }
    let b = built(st, lens);
    let at = selected_at(st, lens, &b.rows)?;
    b.rows[at].session().cloned()
}

/// The selected row of `lens`.
pub fn selected(st: &UiState, lens: LensId) -> Option<RowId> {
    let b = built(st, lens);
    selected_at(st, lens, &b.rows).and_then(|i| b.rows[i].id())
}

/// The lens was opened by its `Alt` key, the menu or `Enter` on its name: the selection
/// starts at the first row (§9.1).
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    // A lens that was never used has no state: it is at its first row.
    if let Some(s) = used_mut(st, lens) {
        s.selected = None;
        s.opened = None;
        s.offset = 0;
        // The budget of Needs you is lifted until the lens closes (§9.3).
        s.budget_lifted = false;
    }
    super::hub_lens::opened(st, lens);
    super::wf_lens::opened(st, lens);
    super::named_lens::opened(st, lens);
    super::allow_lens::opened(st, lens);
}

/// `Esc` put a lens back on the stage; `from` is the object that was in focus. The
/// remembered selection wins only when `from` is the row the lens opened (§9.1).
pub(super) fn reopened(st: &mut UiState, lens: LensId, from: Option<&ObjectRef>) {
    let Some(s) = used_mut(st, lens) else { return };
    let kept = s.opened.take().is_some_and(|o| Some(&o) == from);
    if !kept {
        s.selected = None;
        s.offset = 0;
    }
}

/// `Esc` in a lens with marks clears the marks (§9.4); with none, a filter. Returns
/// whether there was one of them.
pub(super) fn clear_marks(st: &mut UiState) -> bool {
    let Some(lens) = lens_in_focus(st) else {
        return false;
    };
    if has_marks(st) {
        state_mut(st, lens).marks.clear();
        return true;
    }
    if state(st, lens).is_none_or(|s| s.filter.is_empty()) {
        return false;
    }
    state_mut(st, lens).filter.clear();
    filtered(st, lens);
    true
}

/// `Esc` in the filter field: the text goes.
pub(super) fn clear_filter(st: &mut UiState) {
    let Some(lens) = lens_in_focus(st) else {
        return;
    };
    if state(st, lens).is_some_and(|s| !s.filter.is_empty()) {
        state_mut(st, lens).filter.clear();
        filtered(st, lens);
    }
}

/// The filter text changed: the selection starts at the first row of what is left.
fn filtered(st: &mut UiState, lens: LensId) {
    // §3: the word `here` in the Queue lens filter is the stage filter.
    if lens == LensId::Queue {
        let on = state(st, lens).is_some_and(|s| has_word(&s.filter.text, "here"));
        if on && !st.stage.here_only {
            (st.stage.here_only, st.stage.here_by_lens) = (true, true);
            st.stage.here_dirty = true;
        } else if !on && st.stage.here_only && st.stage.here_by_lens {
            (st.stage.here_only, st.stage.here_by_lens) = (false, false);
            st.stage.here_dirty = true;
        }
    }
    let s = state_mut(st, lens);
    s.selected = None;
    s.offset = 0;
    super::hub_lens::filtered(st, lens);
    super::wf_lens::filtered(st, lens);
    super::named_lens::filtered(st, lens);
    super::allow_lens::filtered(st, lens);
    sync(st, lens);
}

/// A key while the filter field (`/`, [`Layer::Find`]) is open over a lens (§12.5).
/// Text and the editing keys change the filter, and the rows with it. `Enter` and `Down`
/// go to the list: the field closes, the filter stays; `Enter` opens the first match.
/// Returns whether the key was the field's; `Esc` and the chords of every field are the
/// caller's.
pub(super) fn filter_key(
    st: &mut UiState,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> bool {
    let Some(lens) = lens_in_focus(st) else {
        return false;
    };
    match action {
        None => {
            let s = state_mut(st, lens);
            let was = s.filter.text.clone();
            super::commit::edit(&mut s.filter, k);
            if s.filter.text != was {
                filtered(st, lens);
            }
        }
        Some(a) if *a == act::FIELD_UNDO => {
            state_mut(st, lens).filter.handle(k.chord);
            filtered(st, lens);
        }
        Some(a) if *a == act::FILTER_ACCEPT || *a == act::FILTER_TO_LIST => {
            if !k.repeat {
                st.stage_vm.layer = None;
                // `Enter` opens the first match (§12.5): a session row on the stage, a title
                // row unfolded with its first session selected. `Down` only leaves the
                // field. Reading: "next match" is `Enter` in the list, now the keyboard is
                // there (a field that is open has no second `Enter`).
                if *a == act::FILTER_ACCEPT {
                    let b = sync(st, lens);
                    let row = selected_at(st, lens, &b.rows).map(|i| b.rows[i].clone());
                    open_row(st, lens, row, &act::ROW_OPEN, ctx);
                }
            }
        }
        Some(_) => return false,
    }
    true
}

/// Whether `a` is offered for an object with this reach (I19, registry test 8): an
/// object with `stream: none` offers no action that needs a stream or a send route, and
/// none that gives the keyboard to a terminal.
pub fn offered(a: &StageAction, r: reach::Reach) -> bool {
    r.hosted() || !(a.needs.stream || a.needs.send || a.terminal_focus)
}

pub(super) fn reach_of(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> Option<reach::Reach> {
    (ctx.view)(id).map(|v| reach::reach(&v, st.attach_unavailable.contains(&v.profile)))
}

/// The marked rows that are still rows of the lens, in the order drawn.
pub fn marked(st: &UiState, lens: LensId) -> Vec<SessionId> {
    let Some(s) = state(st, lens).filter(|s| !s.marks.is_empty()) else {
        return vec![];
    };
    let mut out: Vec<SessionId> = vec![];
    let mut seen: HashSet<&SessionId> = HashSet::new();
    let b = built(st, lens);
    for r in &b.rows {
        let ids = match r.session() {
            Some(id) => std::slice::from_ref(id),
            None => r.counted(),
        };
        for id in ids {
            if s.marks.contains(id) && seen.insert(id) {
                out.push(id.clone());
            }
        }
    }
    out
}

/// The queue-order acts of a lens: on the row with no marks, in the `.` list with marks.
const BULK: [(&StageAction, ActKind); 3] = [
    (&act::SNOOZE, ActKind::Snoozed),
    (&act::PIN, ActKind::Pinned),
    (&act::MUTE, ActKind::Muted),
];

/// The `.` list of the marked rows (§9.4): snooze, pin, mute, each only when it works
/// on all marked rows. Empty with no marks. A row's chord is the key the act has on a
/// row with no marks; with marks it is not a key (`Shift+Down` extends), so the list
/// draws the words only ([`marked_words`]).
pub fn dot_rows(st: &UiState, ctx: &ReduceCtx) -> Vec<DotRow> {
    let Some(lens) = lens_in_focus(st) else {
        return vec![];
    };
    dot_rows_of(lens, &marked(st, lens), ctx)
}

fn dot_rows_of(lens: LensId, ids: &[SessionId], ctx: &ReduceCtx) -> Vec<DotRow> {
    if ids.is_empty() {
        return vec![];
    }
    let keys = Scope::Lens {
        kind: lens.kind(),
        marks: false,
    }
    .bindings();
    (BULK.iter())
        .filter(|(a, _)| (ids.iter()).all(|id| !answer::queue_order(a, id, ctx).is_empty()))
        .filter_map(|(a, _)| {
            let b = keys.iter().find(|b| b.action == Some(*a))?;
            Some(DotRow {
                chord: b.chord.clone(),
                action: b.action?,
            })
        })
        .collect()
}

/// The words of a row of [`dot_rows`]: `snooze 8 marked`.
pub fn marked_words(a: &StageAction, n: usize) -> String {
    format!("{} {n} marked", a.label)
}

/// A bulk act on the marked rows of the lens in focus (§9.4): one command, one
/// `Ctrl+Z` entry, one line each in Handled. A pin on pinned rows and a mute on muted
/// ones changes nothing: those rows are left out. The marks are used up.
pub(super) fn bulk(st: &mut UiState, action: &StageAction, ctx: &ReduceCtx) -> Vec<Cmd> {
    let Some(lens) = lens_in_focus(st) else {
        return vec![];
    };
    let Some(done) = BULK.iter().find(|b| b.0 == action).map(|b| b.1) else {
        return vec![];
    };
    let ids = marked(st, lens);
    // "Only keys that work on all marked rows" (§9.3): the edit is allowed or it is not.
    let Some(Cmd::Overlay { edit, .. }) =
        (ids.first()).and_then(|id| answer::queue_order(action, id, ctx).pop())
    else {
        return vec![];
    };
    let ids: Vec<SessionId> = (ids.into_iter())
        .filter(|id| {
            let o = (ctx.view)(id).map(|v| v.overlay);
            match done {
                ActKind::Pinned => !o.is_some_and(|o| o.pinned),
                ActKind::Muted => !o.is_some_and(|o| o.muted),
                _ => true,
            }
        })
        .collect();
    state_mut(st, lens).marks.clear();
    if ids.is_empty() {
        return vec![];
    }
    let before = st.stage_vm.snapshot(false);
    recover::did_many(st, &ids, done, before, ctx);
    vec![batch_overlay(ids, edit)]
}

fn batch_overlay(mut ids: Vec<SessionId>, edit: OverlayEdit) -> Cmd {
    if ids.len() == 1 {
        let id = ids.remove(0);
        Cmd::Overlay { id, edit }
    } else {
        Cmd::Batch(Batch::Overlay { ids, edit })
    }
}

/// Whether the archive confirm of these rows still has a row to archive.
pub(super) fn archive_offered(ids: &[SessionId], ctx: &ReduceCtx) -> bool {
    (ids.iter()).any(|id| (ctx.view)(id).is_some_and(|v| !v.archived))
}

/// `Ctrl+S` in [`Confirm::ArchiveRows`]: the rows are archived in Neil (nothing
/// stops), as one command and one `Ctrl+Z` entry. The marks are used up.
pub(super) fn archive(st: &mut UiState, ids: &[SessionId], ctx: &ReduceCtx) -> Vec<Cmd> {
    let ids: Vec<SessionId> = (ids.iter())
        .filter(|id| (ctx.view)(id).is_some_and(|v| !v.archived))
        .cloned()
        .collect();
    if ids.is_empty() {
        return vec![];
    }
    if let Some(lens) = lens_in_focus(st) {
        let s = state_mut(st, lens);
        s.marks.retain(|m| !ids.contains(m));
    }
    let before = st.stage_vm.snapshot(false);
    recover::did_many(st, &ids, ActKind::Archived, before, ctx);
    vec![match ids.as_slice() {
        [id] => Cmd::Archive(id.clone()),
        _ => Cmd::Batch(Batch::Archive(ids)),
    }]
}

/// The words of [`Confirm::ArchiveRows`] (§9.3). The list of the rows is drawn under it
/// by the lens (task 10.4).
pub(super) fn archive_text(ids: &[SessionId], st: &UiState, ctx: &ReduceCtx) -> String {
    let watched = |id: &SessionId| reach_of(st, id, ctx).is_some_and(reach::Reach::watched);
    let all_watched = ids.iter().all(watched);
    match ids {
        [id] => {
            let title = recover::title(st, id, ctx);
            let runs = if all_watched {
                "It keeps running on claude.ai."
            } else {
                "The session keeps running."
            };
            format!("Archive {title} in Neil? {runs} Neil stops showing it.")
        }
        _ => {
            let n = ids.len();
            let runs = if all_watched {
                "They keep running on claude.ai."
            } else {
                "They keep running."
            };
            format!("Archive {n} sessions in Neil? {runs} Neil stops showing them.")
        }
    }
}

/// The lines of `rows` for `view::lens_window`: a needs-you row is two 24 px lines, every
/// other row one (§9.1, §9.3). A group head carries [`LENS_HEAD`]; the stale fold and the
/// rows of it that follow it carry [`LENS_FREE`] (they are in no group).
pub fn lines(rows: &[LensRow]) -> Vec<u8> {
    let mut free = 0;
    (rows.iter())
        .map(|r| match r {
            LensRow::Head { .. } | LensRow::Folded { .. } => 1 | LENS_HEAD,
            LensRow::Fold { key, ids, open } if key == STALE_FOLD => {
                free = if *open { ids.len() } else { 0 };
                1 | LENS_FREE
            }
            LensRow::NeedsYou(_) | LensRow::Outside { .. } => 2,
            _ if free > 0 => {
                free -= 1;
                1 | LENS_FREE
            }
            _ => 1,
        })
        .collect()
}

fn paging(st: &UiState, lens: LensId) -> (usize, Page) {
    state(st, lens).map_or_else(
        || (0, room_of(lens, Page::default(), Layout::default())),
        |s| (s.offset, s.room(lens)),
    )
}

/// The page the window measured, whatever the layout makes of it.
fn measured(st: &UiState, lens: LensId) -> Page {
    state(st, lens).map_or_else(Page::default, |s| s.page)
}

/// The page of `lens` as drawn: the rows of each column.
pub fn window(st: &UiState, lens: LensId) -> LensWindow {
    let (offset, p) = paging(st, lens);
    view::lens_window(&built(st, lens).lines, offset, p.height, p.cols)
}

/// The wheel over a lens pane (§4.3): the first row drawn moves by `by` rows (up: negative),
/// kept in the list. The selection stays where it is; it is no key, so nothing is read or
/// acted on. Returns whether the page moved.
pub fn scroll(st: &mut UiState, lens: LensId, by: i32) -> bool {
    let n = built(st, lens).lines.len();
    let (offset, _) = paging(st, lens);
    let to = (offset as i64 + i64::from(by)).clamp(0, n.saturating_sub(1) as i64) as usize;
    if to == offset {
        return false;
    }
    let s = state_mut(st, lens);
    s.offset = to;
    s.scrolled = true;
    true
}

/// The window found room for `cols` columns of `height` px. The offset moves only when
/// the selection is not on its page any more. The width and the peek stay as they were.
pub fn set_page(st: &mut UiState, lens: LensId, height: u32, cols: usize) {
    let page = Page {
        height,
        cols,
        ..measured(st, lens)
    };
    set_measures(st, lens, page);
}

fn set_measures(st: &mut UiState, lens: LensId, page: Page) {
    if measured(st, lens) != page {
        state_mut(st, lens).page = page;
        show(st, lens);
    }
}

/// The lines of the whole list of `lens`, for [`fit::lens_page`].
fn list_lines(st: &UiState, lens: LensId) -> u32 {
    let lines = &built(st, lens).lines;
    lines
        .iter()
        .map(|l| u32::from((l & !(LENS_HEAD | LENS_FREE)).max(1)))
        .sum()
}

/// [`set_page`] for every lens pane, from the window size (§4.1: [`fit::lens_page`]); a
/// pane has its own width (the window's, divided by the pane count). Compact is one
/// column and the foot. Only for a resize or a change of pane, never per frame;
/// idempotent.
pub fn fit_page(st: &mut UiState, win_w: f32, win_h: f32) {
    let n = st.stage_vm.panes.len();
    let widths = super::panes::widths(win_w, n);
    let focus = st.stage_vm.focus;
    let mut lenses: Vec<(LensId, f32)> = Vec::new();
    for (i, p) in st.stage_vm.panes.iter().enumerate() {
        if let ObjectRef::Lens(l) = p.object {
            lenses.push((l, widths[i.min(widths.len() - 1)]));
        }
    }
    let focused = (st.stage_vm.panes.get(focus)).and_then(|p| match p.object {
        ObjectRef::Lens(l) => Some(l),
        _ => None,
    });
    // The lens in focus is last: with the same lens twice, the pane in focus wins.
    neil_core::sort::by_key(&mut lenses, |(l, _)| Some(*l) == focused);
    // B2/Z: the strip of a refused or missing cloud list takes one line of the lens.
    let strip = sessions_head::degraded(st) as u32 as f32 * LENS_LINE_PX as f32;
    for (l, w) in lenses {
        let foot = StageClass::of(w) == StageClass::Compact;
        let m = match l {
            LensId::Queue => fit::queue_page(w, win_h - strip, foot),
            // Z (stage rubric: at most 2 columns): the Sessions list is one column beside
            // its peek; a longer list pages.
            LensId::Sessions => fit::lens_page(w, win_h - strip, foot, 0),
            _ => fit::lens_page(w, win_h, foot, list_lines(st, l)),
        };
        let height = m.lines.max(1) * LENS_LINE_PX;
        set_measures(
            st,
            l,
            Page {
                height,
                cols: m.cols,
                col_w: m.col_w,
                peek: m.peek,
            },
        );
    }
}

/// The selection drives the window (§9.1): after a key that moved the selection or
/// changed the rows, the offset is the one that shows the selected row. It stays while
/// the row is on its page. Never run for a frame.
fn show(st: &mut UiState, lens: LensId) {
    if let Some(s) = used_mut(st, lens) {
        s.scrolled = false;
    }
    let b = sync(st, lens);
    let (offset, p) = paging(st, lens);
    let at = selected_at(st, lens, &b.rows).unwrap_or(0);
    let to = view::lens_reveal(&b.lines, offset, at, p.height, p.cols);
    if to != offset {
        state_mut(st, lens).offset = to;
    }
}

/// `PgDn` / `PgUp`: the offset goes one page on or back and the selection to the first
/// row of that page that can be selected. On the last page `PgDn` selects the last row,
/// on the first page `PgUp` the first. A page back and a page on undo each other.
fn page(st: &mut UiState, lens: LensId, down: bool) {
    let b = sync(st, lens);
    let (rows, lines) = (&b.rows, &b.lines);
    let (offset, p) = paging(st, lens);
    let to = if down {
        view::lens_page_next(lines, offset, p.height, p.cols)
    } else {
        view::lens_page_back(lines, offset, p.height, p.cols)
    };
    let mut stops = (0..rows.len()).filter(|i| rows[*i].id().is_some());
    let row = match (to == offset, down) {
        (true, true) => stops.next_back(),
        (true, false) => stops.next(),
        (false, _) => stops.clone().find(|i| *i >= to).or(stops.next_back()),
    };
    let Some(row) = row else { return };
    let s = state_mut(st, lens);
    s.offset = to;
    s.selected = rows[row].id();
    show(st, lens);
}

/// Moves the selection by `by` rows that can be selected (`isize::MAX`: the last row,
/// `isize::MIN`: the first); it stays at an end. Returns the row left and the row reached.
fn step(st: &mut UiState, lens: LensId, by: isize) -> Option<(LensRow, LensRow)> {
    let b = sync(st, lens);
    let rows = &b.rows;
    let at = selected_at(st, lens, rows)?;
    let stop = |i: &usize| rows[*i].id().is_some();
    // The cost is the rows passed, not the list.
    let to = match by {
        isize::MAX => (at..rows.len()).rev().find(stop),
        isize::MIN => (0..=at).find(stop),
        1.. => (at + 1..rows.len()).filter(stop).nth(by.unsigned_abs() - 1),
        _ => (0..at).rev().filter(stop).nth(by.unsigned_abs().max(1) - 1),
    }
    .unwrap_or(at);
    state_mut(st, lens).selected = rows[to].id();
    show(st, lens);
    Some((rows[at].clone(), rows[to].clone()))
}

/// `l` and `h`, and `Enter` (`enter`) on a row that unfolds (§9.3, §12.4).
/// - A title row and a parent row: `l` opens it and the selection goes to its first
///   member; `h` closes it. A member row: `h` closes the row above and selects it.
/// - A fold line: `l` opens it and `h` closes it, the selection stays; `Enter` opens it
///   and selects its first session.
/// - The more line: `l` and `Enter` lift the budget of Needs you; the line is gone, the
///   selection is the first session it stood for.
///
/// Only the fold state and the selection change: no session opens, nothing leaves Neil.
fn fold(st: &mut UiState, lens: LensId, row: Option<LensRow>, open: bool, enter: bool) {
    let Some(row) = row else { return };
    let first = |ids: &[SessionId]| {
        ids.first()
            .map(|id| RowId::Object(ObjectRef::Session(id.clone())))
    };
    let s = state_mut(st, lens);
    let mut to = None;
    match &row {
        LensRow::Title { id, ids, .. } if open => {
            s.open_titles.insert(id.clone());
            to = first(ids);
        }
        LensRow::Title { id, .. } => {
            s.open_titles.remove(id);
        }
        LensRow::Parent { id, children, .. } if open => {
            s.unfolded.insert(id.as_str().to_string());
            to = first(children);
        }
        LensRow::Parent { id, .. } => {
            s.unfolded.remove(id.as_str());
        }
        LensRow::Fold { key, ids, .. } if open => {
            s.unfolded.insert(key.clone());
            to = first(ids).filter(|_| enter);
        }
        LensRow::Fold { key, .. } => {
            s.unfolded.remove(key);
        }
        LensRow::More { ids } if open => {
            s.budget_lifted = true;
            to = first(ids);
        }
        LensRow::Member { of, .. } if !open => {
            match of {
                RowId::Title(t) => {
                    s.open_titles.remove(t);
                }
                RowId::Object(ObjectRef::Session(p)) => {
                    s.unfolded.remove(p.as_str());
                }
                _ => {}
            }
            to = Some(of.clone());
        }
        _ => return,
    }
    if let Some(to) = to {
        let b = sync(st, lens);
        // A row that is not there (a filter took it) is no selection.
        if b.rows.iter().any(|r| r.id().as_ref() == Some(&to)) {
            state_mut(st, lens).selected = Some(to);
        }
    }
    show(st, lens);
}

/// The head of the group row `at` is in (§9.3 part 4): a [`LensRow::Head`] or a
/// [`LensRow::Folded`]. `None` for Needs you, its more line, the stale fold and its rows:
/// they are in no group `c` folds. The cost is the rows of the group above `at`.
fn group_of(rows: &[LensRow], at: usize) -> Option<usize> {
    for i in (0..=at.min(rows.len().checked_sub(1)?)).rev() {
        match &rows[i] {
            LensRow::Head { name } => return (name != NEEDS_YOU).then_some(i),
            LensRow::Folded { .. } => return (i == at).then_some(i),
            LensRow::Fold { key, .. } if key == STALE_FOLD => return None,
            LensRow::More { .. } => return None,
            _ => {}
        }
    }
    None
}

/// `c` (§12.4 "collapse the group"), `h` on a row with nothing open, and the unfold of a
/// folded head (`c`, `l`, `Enter`, a click). Folded: the head is selected. Unfolded: the
/// first row of the group is. Only the fold state and the selection change.
fn fold_group(st: &mut UiState, lens: LensId, name: &str, fold: bool) {
    let key = group_key(sync(st, lens).by_state, name);
    let s = state_mut(st, lens);
    if fold {
        s.folded.insert(key);
        s.selected = Some(RowId::Group(name.into()));
    } else {
        s.folded.remove(&key);
        let b = sync(st, lens);
        let at = (b.rows.iter()).position(|r| matches!(r, LensRow::Head { name: n } if n == name));
        let to = at.and_then(|h| {
            (b.rows[h + 1..].iter())
                .take_while(|r| !matches!(r, LensRow::Head { .. } | LensRow::Folded { .. }))
                .find_map(LensRow::id)
        });
        if let Some(to) = to {
            state_mut(st, lens).selected = Some(to);
        }
    }
    show(st, lens);
}

/// `[` and `]` (§12.4): the group head before and the next one. An open head is never
/// selected, so the selection goes to the first row of that group that can be; a folded
/// head is that row.
///
/// Reading: `[` inside a group goes to the first row of that group, and from there to
/// the first row of the group before; with no head above, to the first row of the list.
/// `]` at the last group does nothing.
fn group_step(st: &mut UiState, lens: LensId, next: bool) {
    let b = sync(st, lens);
    let rows = &b.rows;
    let Some(at) = selected_at(st, lens, rows) else {
        return;
    };
    let head = |i: &usize| matches!(rows[*i], LensRow::Head { .. } | LensRow::Folded { .. });
    let stop = |i: &usize| rows[*i].id().is_some();
    let first_of = |h: usize| (h..rows.len()).find(stop);
    let to = if next {
        (at + 1..rows.len()).find(head).and_then(first_of)
    } else {
        match (0..at).rev().find(head) {
            None => (0..at).find(stop),
            Some(h) => first_of(h).filter(|f| *f < at).or_else(|| {
                let before = (0..h).rev().find(head).and_then(first_of);
                before.or_else(|| (0..h).find(stop))
            }),
        }
    };
    if let Some(to) = to {
        state_mut(st, lens).selected = rows[to].id();
        show(st, lens);
    }
}

/// A key of the lens in focus (§12.4). `None`: `action` is no key the lens reads here
/// (a key of §12.1, the filter, the layout, the sort and the keys of the later tasks).
pub(super) fn key(
    st: &mut UiState,
    scope: Scope,
    action: &'static StageAction,
    ctx: &ReduceCtx,
) -> Option<Vec<Cmd>> {
    let lens = lens_in_focus(st).filter(|_| scope.is_lens())?;
    // §9.5: a hub view in a lens has the body and the reducer of the view (no rows here).
    if let Some(v) = lens.view() {
        return super::hub_lens::key(st, lens, v, action, ctx);
    }
    // §9.5: the Workflows lens has the body and the reducer of `views::workflows`.
    if lens == LensId::Workflows {
        return super::wf_lens::key(st, action);
    }
    // §9.5: Artifacts and Notices, by name.
    if let Some(w) = super::named_lens::which(lens) {
        return super::named_lens::key(st, w, action);
    }
    // §9.5: Allow rules, by name (improve 12.4).
    if lens == LensId::AllowRules {
        return super::allow_lens::key(st, action);
    }
    let is = |a: &StageAction| action == a;
    let b = sync(st, lens);
    let at = selected_at(st, lens, &b.rows);
    let row = at.map(|i| b.rows[i].clone());
    // §9.3, §12.4: a key that is not offered on the selected row is not bound there.
    if row.as_ref().is_some_and(|r| !offered_on_row(action, r)) {
        return Some(vec![]);
    }
    let session = row.as_ref().and_then(LensRow::session).cloned();
    if is(&act::ROW_DOWN) {
        step(st, lens, 1);
    } else if is(&act::ROW_UP) {
        step(st, lens, -1);
    } else if is(&act::ROW_END) {
        step(st, lens, isize::MAX);
    } else if is(&act::ROW_HOME) {
        step(st, lens, isize::MIN);
    } else if is(&act::GROUP_PREV) || is(&act::GROUP_NEXT) {
        group_step(st, lens, is(&act::GROUP_NEXT));
    } else if is(&act::PAGE_DOWN) || is(&act::PAGE_UP) {
        page(st, lens, is(&act::PAGE_DOWN));
    } else if let (Some(LensRow::Folded { name, .. }), true) = (&row, is(&act::UNFOLD)) {
        fold_group(st, lens, name, false);
    } else if is(&act::FOLD) && lens == LensId::Sessions && row.as_ref().is_some_and(shut) {
        // `h` on a session row of a group folds the group (§12.4).
        let head = at.and_then(|i| group_of(&b.rows, i));
        if let Some(LensRow::Head { name }) = head.map(|h| &b.rows[h]) {
            fold_group(st, lens, name, true);
        }
    } else if is(&act::FOLD) || is(&act::UNFOLD) {
        fold(st, lens, row, is(&act::UNFOLD), false);
    } else if lens == LensId::Sessions && is(&act::COLLAPSE) {
        // `c` (§12.4): the group of the row folds; on a folded head it unfolds. Needs you
        // and the stale fold are in no group: nothing.
        match at.and_then(|i| group_of(&b.rows, i)).map(|h| &b.rows[h]) {
            Some(LensRow::Head { name }) => fold_group(st, lens, name, true),
            Some(LensRow::Folded { name, .. }) => fold_group(st, lens, name, false),
            _ => {}
        }
    } else if lens == LensId::Sessions && super::own_groups::is_key(action) {
        // §9.3 "Own groups" (B49): the picker, the title field, the order keys.
        let ids = row.as_ref().map(row_sessions).unwrap_or_default();
        let marks = marked(st, lens);
        return Some(super::own_groups::key(st, action, marks, ids));
    } else if lens == LensId::Queue && is(&act::SORT) {
        // `s` (§9.2): rank, age, kind. The selected row stays selected; the window follows it.
        let s = state_mut(st, lens);
        s.queue_sort = s.queue_sort.next();
        show(st, lens);
    } else if lens == LensId::Sessions && (is(&act::SORT) || is(&act::LAYOUT)) {
        // `s`, `v` (§9.3). The selected row stays selected; the window follows it.
        let s = state_mut(st, lens);
        if is(&act::SORT) {
            s.sort = s.sort.next();
        } else {
            s.layout = s.layout.next();
        }
        show(st, lens);
    } else if lens == LensId::Sessions && is(&act::UNREAD) {
        // `u` (§12.4, B24): the word `unread` goes into the filter, or out of it, as a
        // click on a count of the head does.
        toggle_filter(st, lens, "unread");
    } else if is(&act::MARK) {
        let ids = row.as_ref().map(row_sessions).unwrap_or_default();
        let s = state_mut(st, lens);
        // A fold whose rows are all marked, and a marked row: the mark goes.
        if ids.iter().all(|id| s.marks.contains(id)) {
            s.marks.retain(|m| !ids.contains(m));
        } else {
            s.marks.extend(ids);
        }
    } else if is(&act::EXTEND_DOWN) || is(&act::EXTEND_UP) {
        let by = if is(&act::EXTEND_DOWN) { 1 } else { -1 };
        if let Some((from, to)) = step(st, lens, by) {
            let ids = [from.session().cloned(), to.session().cloned()];
            state_mut(st, lens).marks.extend(ids.into_iter().flatten());
        }
    } else if is(&act::CLAUDE_HOME)
        && let Some(id) = session.as_ref().filter(|id| cloud_row(st, id))
    {
        // Z: `o` on a cloud row opens that session on claude.ai, whether the cloud list
        // works or is refused; on any other row it opens claude.ai.
        return Some(answer::open_claude(st, id, None, ctx));
    } else if is(&act::GO_TYPE)
        && let Some(id) = session.as_ref().filter(|id| on_claude_ai(st, id, ctx))
    {
        // B3: a cloud row has nothing to type in here; `Alt+Enter` opens its claude.ai
        // page (the `Alt+Enter` of a watched pane, §7.2) and gives no keyboard.
        return Some(answer::open_claude(st, id, None, ctx));
    } else if is(&act::ROW_OPEN) || is(&act::GO_TYPE) {
        open_row(st, lens, row, action, ctx);
    } else if is(&act::ARCHIVE) || is(&act::ARCHIVE_MARKED) {
        // §10: `a` only opens its confirm, with the rows it is about.
        // A title row and a fold: all their sessions (§9.3); the confirm lists them.
        let ids = if is(&act::ARCHIVE_MARKED) {
            marked(st, lens)
        } else {
            row.as_ref().map(row_sessions).unwrap_or_default()
        };
        if archive_offered(&ids, ctx)
            && let Some(p) = st.stage_vm.pane_mut()
        {
            p.input.confirm = Some(Confirm::ArchiveRows(ids));
        }
    } else if super::commit::confirm_of(action).is_some() {
        // A key of a session (a confirm of it) acts on the selected row, with its guards;
        // with no one session selected it says so.
        match session {
            Some(id) => {
                super::commit::ask(st, action, &id, ctx);
            }
            None => st.toast = Some(crate::Toast::warn(super::commit::NO_SESSION)),
        }
    } else {
        let done = BULK.iter().find(|b| b.0 == action).map(|b| b.1)?;
        // No marks (§12.4): snooze, pin, mute the row. The row stays until the next
        // board read; nothing advances in a lens.
        let Some(id) = session else {
            // A row of an item that is no session (a pull request, a run, a config
            // change, a Neil item): its overlay is Neil's own (`item_overlay`).
            let key = match &row {
                Some(LensRow::Object(o) | LensRow::Queued { object: o, .. }) => {
                    recover::key_of(st, o)
                }
                _ => None,
            };
            let done = key.and_then(|k| super::item_overlay::press(st, action, &k, ctx));
            return Some(done.map_or_else(Vec::new, |d| d.1));
        };
        let cmds = answer::queue_order(action, &id, ctx);
        let o = (ctx.view)(&id).map(|v| v.overlay);
        let changed = match done {
            ActKind::Pinned => !o.as_ref().is_some_and(|o| o.pinned),
            ActKind::Muted => !o.as_ref().is_some_and(|o| o.muted),
            _ => true,
        };
        if !cmds.is_empty() {
            let before = changed.then(|| st.stage_vm.snapshot(false));
            recover::did(st, &id, done, before, None, ctx);
            let until = (o.and_then(|o| o.snooze_until)).filter(|t| *t > ctx.now);
            if done == ActKind::Snoozed
                && let Some(a) = st.stage_vm.undo.last_mut()
            {
                a.snoozed_until = until;
            }
        }
        return Some(cmds);
    }
    Some(vec![])
}

/// A row `h` folds the group of (§12.4): a plain session row of a group, which has
/// nothing to close. A closed title row, parent row or fold keeps `h` a no-op there.
fn shut(r: &LensRow) -> bool {
    matches!(r, LensRow::Object(ObjectRef::Session(_)))
}

/// `Enter` / `Alt+Enter` on `row` (§12.4): an object row opens on the stage and is the
/// row `Esc` comes back to (§9.1).
fn open_row(
    st: &mut UiState,
    lens: LensId,
    row: Option<LensRow>,
    action: &'static StageAction,
    ctx: &ReduceCtx,
) {
    // A title row, a fold and the more line open no object (§12.4): `Enter` and a double
    // click unfold them and select their first session.
    if let Some(LensRow::Title { .. } | LensRow::Fold { .. } | LensRow::More { .. }) = row {
        if *action == act::ROW_OPEN {
            fold(st, lens, row, true, true);
        }
        return;
    }
    // A folded group head: `Enter` and a click unfold it (§12.4).
    if let Some(LensRow::Folded { name, .. }) = &row {
        if *action == act::ROW_OPEN {
            fold_group(st, lens, name, false);
        }
        return;
    }
    // A row of Handled opens its item in the handled state (§6.5 rule 5): `Esc` comes back
    // to the row. The item is no queue item any more when it was acted on; it opens as the
    // object it is.
    if let Some(LensRow::Handled(h)) = &row {
        if *action == act::ROW_OPEN
            && let Some(o) = ObjectRef::of_item(&h.key)
        {
            let s = state_mut(st, lens);
            s.selected = Some(RowId::Handled(h.clone()));
            s.opened = Some(o.clone());
            super::open(st, o);
            recover::mark_handled(st, ctx);
        }
        return;
    }
    let o = match row {
        Some(LensRow::Object(o) | LensRow::Queued { object: o, .. }) => o,
        Some(r) => match r.session() {
            Some(id) => ObjectRef::Session(id.clone()),
            None => return,
        },
        None => return,
    };
    let session = match &o {
        ObjectRef::Session(id) => Some(id.clone()),
        _ => None,
    };
    // I19: no "go type in it" on a row with no stream.
    let can = match &session {
        Some(id) => reach_of(st, id, ctx).is_some_and(|r| offered(action, r)),
        None => *action == act::ROW_OPEN,
    };
    if can {
        let s = state_mut(st, lens);
        s.selected = Some(RowId::Object(o.clone()));
        s.opened = Some(o.clone());
        super::open(st, o);
    }
}

/// B3: a watched cloud row with a claude.ai link: `Alt+Enter` opens the page.
/// Z: a row of a cloud session: `o` opens it on claude.ai (the same key in every state of
/// the cloud list).
fn cloud_row(st: &UiState, id: &SessionId) -> bool {
    st.rail.get(id).is_some_and(|f| !f.local)
}

fn on_claude_ai(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> bool {
    reach_of(st, id, ctx).is_some_and(|r| r.watched() && !offered(&act::GO_TYPE, r))
        && (ctx.view)(id).is_some_and(|v| v.cloud_session_id.is_some())
}

/// What the pointer did on a row (§12.4): the modifier and the part of the row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pointer {
    /// `Shift` was down: the rows from the selection to this one are marked.
    pub shift: bool,
    /// The second click of a double click: the row opens, as with `Enter`.
    pub double: bool,
    /// The click was on the check box: the row's mark toggles (a fold's: all in it).
    pub on_box: bool,
}

/// The sessions a row stands for: the sessions of a fold, a title row or the more line,
/// the session of a row that is one session.
fn row_sessions(r: &LensRow) -> Vec<SessionId> {
    match r.session() {
        Some(id) => vec![id.clone()],
        None => r.counted().to_vec(),
    }
}

/// A click on a row of the lens in focus (§12.4). It selects the row; the check box
/// toggles its mark; `Shift` marks the rows from the selection to it; a double click
/// opens it. It only moves the selection and the marks, and opens a row: nothing leaves
/// Neil (I1, I7), archive stays `a` and `Ctrl+S`. Returns whether the lens took it.
pub(super) fn click(st: &mut UiState, row: &RowId, p: Pointer, ctx: &ReduceCtx) -> bool {
    let Some(lens) = lens_in_focus(st) else {
        return false;
    };
    // A confirm is answered with its own keys.
    if (st.stage_vm.pane()).is_some_and(|p| p.input.confirm.is_some()) {
        return true;
    }
    let b = sync(st, lens);
    let Some(to) = b.rows.iter().position(|r| r.id().as_ref() == Some(row)) else {
        return false;
    };
    let from = selected_at(st, lens, &b.rows);
    let s = state_mut(st, lens);
    s.selected = Some(row.clone());
    if p.shift {
        let (a, z) = from.map_or((to, to), |f| (f.min(to), f.max(to)));
        s.marks.extend(b.rows[a..=z].iter().flat_map(row_sessions));
    } else if p.on_box {
        let ids = row_sessions(&b.rows[to]);
        if ids.iter().all(|id| s.marks.contains(id)) {
            s.marks.retain(|m| !ids.contains(m));
        } else {
            s.marks.extend(ids);
        }
    }
    show(st, lens);
    if p.double && !p.shift && !p.on_box {
        open_row(st, lens, Some(b.rows[to].clone()), &act::ROW_OPEN, ctx);
    }
    true
}

// ---------------------------------------------------------------------------------------
// The view-model (§9.1, §9.3, §9.4)
// ---------------------------------------------------------------------------------------

/// The head of a lens (§9.1, §9.3 "Head"): title · filter field · count · the state counts
/// as buttons · cloud and local · layout and sort · rows and page · source ages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensHead {
    pub title: &'static str,
    /// `2,000 · 1,760 cloud (cl) · 240 local (lo) · 45 asks · …`; with a filter
    /// `120 of 2,000 · …`. The whole head in words (a screen reader, a narrow pane).
    pub summary: String,
    /// The state counts of the summary with their marks, for a head that draws them.
    pub states: Vec<(Mark, usize)>,
    /// `cloud 12s ago · age = last event` ([`HeadPart::Ages`]).
    pub right: String,
    /// A source that is stale or failing (§17 row 30): `cloud: last ok 6m ago — {reason}`,
    /// `github: last ok 4m ago — {error}`. Empty while both are fresh. Never dropped.
    pub stale: Vec<String>,
    /// `by repository · name`: the layout and the sort ([`HeadPart::Order`]).
    pub order: String,
    /// `rows 1–58 of 388` ([`HeadPart::Rows`]): the rows of the page of the rows of the
    /// list. Empty for an empty list.
    pub rows: String,
    /// `page 1 of 7`; never dropped. Empty for an empty list.
    pub page: String,
    /// The filter field; always drawn (§9.1).
    pub field: HeadField,
    /// The session count: `2,015`; with a filter `58 of 2,015`. Never dropped.
    pub count: String,
    /// The five state counts, each a button (§9.3 "Head"): a click writes its word into
    /// the filter, a second click removes it ([`Click::FilterWord`](super::Click)).
    pub buttons: Vec<CountButton>,
    /// `1,614 cloud (cl) · 401 local (lo)` ([`HeadPart::Places`]).
    pub places: String,
    /// B2/Z: the state of the cloud list while it is refused or missing, one line under
    /// the head (its own strip, not beside the page count), with the time of the last good
    /// poll once: `… still work. Cloud rows as of 21:26.` Empty while the list works.
    pub strip: String,
    /// "N hidden by profile scope" on the Sessions lens; empty when nothing is hidden.
    pub scope: String,
}

/// The filter field of the head (§9.1 "Filter field").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HeadField {
    /// The key cap in the field: `/`.
    pub key: &'static str,
    /// The dim text of the empty field: [`FILTER_PLACEHOLDER`].
    pub placeholder: &'static str,
    /// The text of the filter.
    pub value: String,
    /// Text in the field: the accent border.
    pub accent: bool,
    /// The field has the keyboard (mode `Input`).
    pub open: bool,
    /// §16: `textbox`, "Filter sessions"; with a filter the match count is in it
    /// ("Filter sessions, 58 of 2,015").
    pub label: String,
}

/// The dim text of the empty filter field (§9.1).
pub const FILTER_PLACEHOLDER: &str = "filter: title, repo, branch, state";

/// The placeholder a head draws: the whole text when the field has its 280 px, the word
/// before the colon (`filter`) in the compact head's field of 160, where it would be cut.
pub fn placeholder_for(placeholder: &'static str, compact: bool) -> &'static str {
    match compact {
        true => placeholder.split(':').next().unwrap_or(placeholder),
        false => placeholder,
    }
}

/// A state count of the head as a button.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CountButton {
    /// The filter word the click writes or removes; also the word drawn (`asks`).
    pub word: &'static str,
    pub mark: Mark,
    pub count: usize,
    /// `1,282`.
    pub text: String,
    /// Its word is in the filter.
    pub active: bool,
    /// A narrow head draws the mark and the count without the word
    /// ([`HeadPart::StateWords`]): `review`, `moving`, `quiet`. Asks and stuck keep it.
    pub word_drops: bool,
    /// §16: "247 asks, filter" / "247 asks, filter on".
    pub label: String,
}

/// The parts of the head that a narrow head drops, in the order of §9.3 "Head". Never
/// dropped: the filter field, the session count, asks, stuck, the page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum HeadPart {
    /// Source ages and `age = last event` ([`LensHead::right`]).
    Ages,
    /// `by repository · name` ([`LensHead::order`]).
    Order,
    /// The cloud and local counts ([`LensHead::places`]).
    Places,
    /// The words `review` `moving` `quiet` of the buttons ([`CountButton::word_drops`]).
    StateWords,
    /// `rows a–b of n` ([`LensHead::rows`]).
    Rows,
}

/// [`HeadPart`] in the order dropped.
pub const HEAD_DROP: [HeadPart; 5] = [
    HeadPart::Ages,
    HeadPart::Order,
    HeadPart::Places,
    HeadPart::StateWords,
    HeadPart::Rows,
];

impl HeadPart {
    /// The place in the drop order: 1 is dropped first, 5 last. A head that is `n` parts
    /// too narrow draws the parts with a priority above `n`.
    pub fn priority(self) -> u8 {
        self as u8 + 1
    }
}

/// The px of a head text at 12 px, by its letters (a measure for the drop order, not for
/// a layout).
const HEAD_CH: f32 = 6.6;
/// The filter field of a head that drops parts (280; the compact head has a field of 160
/// and draws no part that drops) and the gaps of the head.
const HEAD_FIELD: f32 = 280.0;
const HEAD_GAP: f32 = 14.0;

impl LensHead {
    /// The width in px the head needs with the first `dropped` parts of [`HEAD_DROP`]
    /// left out. Reading: the spec gives the drop order and no widths; the measure is the
    /// letters of each part at 12 px, a mark of 14 px for a button and the field of 280.
    pub fn width(&self, dropped: u8) -> f32 {
        let text = |s: &str| match s.is_empty() {
            true => 0.0,
            false => s.chars().count() as f32 * HEAD_CH + HEAD_GAP,
        };
        let keeps = |p: HeadPart| p.priority() > dropped;
        let mut w = text(self.title) + HEAD_FIELD + HEAD_GAP + text(&self.count);
        for b in &self.buttons {
            let word = !b.word_drops || keeps(HeadPart::StateWords);
            w += 14.0 + text(&b.text) + if word { text(b.word) } else { 0.0 };
        }
        for (part, s) in [
            (HeadPart::Ages, &self.right),
            (HeadPart::Order, &self.order),
            (HeadPart::Places, &self.places),
            (HeadPart::Rows, &self.rows),
        ] {
            if keeps(part) {
                w += text(s);
            }
        }
        // The state lines are never dropped; each wraps to two lines (`.lens-note.stale`).
        let stale: f32 = self
            .stale
            .iter()
            .map(|s| (s.chars().count() as f32 / 2.0).ceil() * HEAD_CH + HEAD_GAP)
            .sum();
        w + text(&self.page) + stale
    }

    /// How many parts of [`HEAD_DROP`] a head `width_px` wide leaves out: 0 when all of it
    /// fits, 5 when only what is never dropped is drawn.
    pub fn drops(&self, width_px: f32) -> u8 {
        (0..=HEAD_DROP.len() as u8)
            .find(|n| self.width(*n) <= width_px)
            .unwrap_or(HEAD_DROP.len() as u8)
    }

    /// Whether a head that leaves out `dropped` parts draws `part`.
    pub fn keeps(part: HeadPart, dropped: u8) -> bool {
        part.priority() > dropped
    }
}

/// The filter of a lens: its text, whether its field has the keyboard, its words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensFilter {
    pub text: String,
    pub open: bool,
    pub words: &'static [&'static str],
}

/// What a line of a lens is (§9.3 "Rows").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RowKind {
    /// A group head: `▾` name · session count · the state counts above zero.
    Head,
    /// The head of a group again as the first line of a column, dim, with `continued`
    /// (§9.1). No row: not selected, not counted ([`LensRowVm::continued`]).
    Continued,
    /// A fold line: `▸` text; a check box when `Space` can mark it.
    Fold,
    /// The more line of Needs you: `▸ +294 more need you · oldest 3h`.
    More,
    /// A needs-you row, two lines.
    Needs,
    /// A session row.
    Session,
    /// A session row with children: `▸ +n`.
    Parent,
    /// A title row: `▸` title `× n`, a count for each state present, `+2 in Needs you`.
    Title,
    /// A member row under an open title row or parent row.
    Member,
    /// A subagent of an open parent row: its type and its state word. No session.
    Subagent,
    /// A row of the Queue lens (§9.2): position · kind · title · repo · what it needs ·
    /// profile · wait · why here.
    Queued,
    /// A row of Handled (§6.5 rule 5): the act · kind · title · repo · age · what undoes it.
    Handled,
    /// A row that is no session (a pull request, a run, … of another lens).
    #[default]
    Other,
}

impl RowKind {
    /// The row has a `▸` / `▾` and `aria-expanded` (§16).
    pub fn folds(self) -> bool {
        matches!(
            self,
            RowKind::Head | RowKind::Fold | RowKind::More | RowKind::Parent | RowKind::Title
        )
    }
}

/// One row of the page of a lens (§9.3 "Rows"), its parts left to right. A part that a
/// kind does not have is empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensRowVm {
    pub kind: RowKind,
    /// `None`: a group head, a continued head.
    pub id: Option<RowId>,
    /// The state of a session row.
    pub mark: Option<Mark>,
    /// A head: the name of the group. A fold, the more line: its words. A session: its
    /// title as given. A title row: the title of its newest session without the counter.
    pub title: String,
    /// A title row: `12 sessions`; with a filter `3 of 12 sessions` (words, not a glyph
    /// and a number: no legend is needed; in a narrow column [`LensRowVm::x`] is drawn).
    pub times: String,
    /// A title row, in the short cells ([`TitleCells::short`]): `× 12`, `× 3/12` with a
    /// filter.
    pub x: String,
    /// A title row, a session row, a needs-you row: its title cut to its room, ending
    /// with `…`; empty when it fits ([`title_cells`]). [`LensRowVm::title`] stays whole for the labels.
    pub cut: String,
    /// A parent row: `+2`, its children (drawn `▸ +2`).
    pub children: String,
    /// A title row: a count with its mark for each state present. A group head: the
    /// state counts above zero.
    pub states: Vec<(Mark, usize)>,
    /// A title row: `+2 in Needs you`, its sessions that are listed in Needs you.
    pub above: String,
    /// The unread dot: the session changed since the person last had it selected.
    pub unread: bool,
    /// `cl` / `lo`; a title row also `mix`; empty where it has no meaning.
    pub place: &'static str,
    /// A subagent child: its state word (`running`, `done`) in the place of where.
    pub state_word: &'static str,
    /// A session row: a quiet hint after the title (`may be waiting`, improve 11.3). No
    /// mark and no count change: the row stays in its group.
    pub hint: &'static str,
    /// The age of the last event, as text of the 10 s clock; a title row: of its newest
    /// session; a needs-you row: its wait, with `≥` when it is watched.
    pub age: String,
    /// A needs-you row, line 2: reason · repo · profile (with more than one profile).
    pub sub: String,
    /// A needs-you row: its reason, from the fixed list (`queue::Reason`; I10).
    pub reason: String,
    /// A member row: its branch (11 px mono, dim), cut with `…`.
    pub branch: String,
    /// A group head: its session count, `951`.
    pub count: String,
    /// A head of Needs you: `oldest ≥ 2d`. The more line: `l unfold`. A continued head:
    /// `continued`.
    pub note: String,
    /// Marked; a fold and a title row when every session of it is.
    pub marked: bool,
    /// `Space` can mark the row: it has a check box.
    pub can_mark: bool,
    pub selected: bool,
    /// A fold, a title row, a parent row that is unfolded.
    pub open: bool,
    /// `aria-expanded` (§16): a title row, a parent row, a fold, the more line, a head.
    pub expanded: Option<bool>,
    /// Dim: an opened session in Needs you, a continued head.
    pub dim: bool,
    /// The indent in px: 16 for a member row.
    pub indent: u8,
    /// A child of a parent row: a 1 px line at the indent.
    pub rule: bool,
    /// The lines of the row: 2 for a needs-you row, else 1.
    pub lines: u8,
    /// A Queue row: its place in the queue, `4`.
    pub pos: String,
    /// A Queue row, a Handled row: the word of the kind (`ask`, `stuck`, `PR`, `run`,
    /// `config`, `Neil`), drawn in a box after the mark.
    pub kind_word: &'static str,
    /// A Queue row, a Handled row: the repository without its owner (`api`).
    pub repo: String,
    /// A Queue row: the profile, when there is more than one.
    pub profile: String,
    /// A Queue row: `ask, waited 19h, weight 4×` ([`queue::why_here`]).
    pub why: String,
    /// A Handled row: what was done (`sent y`, `snoozed`; [`queue::handled_word`]).
    pub act: String,
    /// A group head: the five state counts, in the order of [`STATES`].
    pub counts: Option<StateCounts>,
    /// Compact, hosted rows only: the last terminal line above the open question (I10).
    pub last_line: Option<String>,
    /// The cells of the layout table that the other layouts have no column for; `None` in
    /// the other layouts and for rows that are no session or title row.
    pub cells: Option<TableCells>,
    /// A title row: the count cells it leaves out ([`title_cells`]).
    pub no_cells: TitleCells,
}

/// The names of the columns of the table layout, left to right (§9.3 "Layout"): the head
/// line of the table.
pub const TABLE_COLUMNS: [&str; 8] = [
    "",
    "title",
    "repository",
    "branch",
    "PR and checks",
    "reason",
    "where",
    "age",
];

/// The names of the columns of the Queue lens, left to right (§9.2).
pub const QUEUE_COLUMNS: [&str; 8] = [
    "#",
    "kind",
    "title",
    "repo",
    "what it needs",
    "profile",
    "wait",
    "why here",
];

/// The width of each cell of a Queue row in px (`.lq*` in `neil.css`); the title (index 2)
/// takes the rest and needs [`QUEUE_TITLE_MIN`].
const QUEUE_CELL_PX: [u32; 8] = [22, 62, 0, 64, 190, 60, 40, 210];
const QUEUE_TITLE_MIN: u32 = 150;
/// The cells a narrow list drops, first to last: profile, repo, wait, what it needs. `#`,
/// kind, title and why here stay (§9.2).
const QUEUE_DROPS: [usize; 4] = [5, 3, 6, 4];

/// Which of [`QUEUE_COLUMNS`] fit in a list `width` px wide: whole cells, never a cut word.
pub fn queue_keep(width: u32) -> [bool; 8] {
    let mut keep = [true; 8];
    let need = |k: &[bool; 8]| {
        let cells: u32 = (0..8)
            .filter(|i| k[*i] && *i != 2)
            .map(|i| QUEUE_CELL_PX[i] + 8)
            .sum();
        27 + QUEUE_TITLE_MIN + 8 + cells
    };
    for d in QUEUE_DROPS {
        if need(&keep) <= width {
            break;
        }
        keep[d] = false;
    }
    keep
}

/// The words the filter field of the Queue lens names while it is open (§9.2).
pub const QUEUE_FILTER_WORDS: [&str; 8] = [
    "here", "asks", "stuck", "prs", "runs", "config", "neil", "is:",
];

/// The cells of a row of the table layout after the title (`where` and `age` are the
/// cells every row has: [`LensRowVm::place`], [`LensRowVm::age`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableCells {
    pub repository: String,
    pub branch: String,
    /// `#479 · checks failed`; empty with no pull request.
    pub pr: String,
    /// What the rail says of the session (`needs a permission`, …).
    pub reason: String,
}

/// The pull request and its checks in words. Reading: the rail knows the first pull
/// request and one state of its checks, not how many of them failed; the counts of
/// `#479 · 1 of 5 failed` are in the peek, where the checks are loaded.
pub(super) fn pr_words(f: &Fact) -> String {
    let Some(n) = f.pr else {
        return String::new();
    };
    match f.check {
        Some(Check::Failed) => format!("#{n} · checks failed"),
        Some(Check::Running) => format!("#{n} · checks running"),
        Some(Check::Ok) => format!("#{n} · checks passed"),
        None => format!("#{n}"),
    }
}

/// The count cells of a title row that are not drawn: a cell that no title row of the
/// page fills takes no room, so the title has it (a column of 480 has room for a title
/// and the cells in use, not for all five). The cells that are drawn are the same on
/// every title row of the page: they stay aligned.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TitleCells {
    pub review: bool,
    pub moving: bool,
    pub quiet: bool,
    pub above: bool,
    /// The total is short: `× 18` for `18 sessions`. The counts keep their words; a count
    /// that does not fit is dropped (`review`, `moving`, `quiet` above) and stays in the
    /// screen-reader label ([`row_aria`]).
    pub short: bool,
}

/// The room a title row leaves its title, in px (§9.3 "Rows"): below it the total goes
/// short and the counts quiet, moving, review go one by one.
pub const TITLE_ROW_MIN: u32 = 230;
/// A title row's fixed parts (px at 100 % zoom; `.lrow`, `.lx`, `.lsl`, `.labove`, `.lend`):
/// padding, border and chevron; the gap between parts; the cell of `n sessions` and of
/// `× 18`; a state cell with its word and with its number only; the `+n in Needs you` cell
/// and the where-and-age cell.
const TROW_BASE: u32 = 14 + 10 + 3 + 12;
const TROW_GAP: u32 = 8;
const TROW_X: [u32; 2] = [64, 44];
const TROW_STATE: [u32; 2] = [70, 70];
const TROW_ABOVE: u32 = 88;
const TROW_END: u32 = 72;

/// The room the title of a title row has in a column `col_w` px wide, with the cells
/// that `no` leaves out and in the short form or not.
pub fn title_room(col_w: u32, no: &TitleCells) -> u32 {
    let k = usize::from(no.short);
    let states = [!no.review, !no.moving, !no.quiet]
        .into_iter()
        .filter(|d| *d);
    let cells = [TROW_X[k]]
        .into_iter()
        .chain(states.map(|_| TROW_STATE[k]))
        .chain((!no.above).then_some(TROW_ABOVE))
        .chain([TROW_END])
        .collect::<Vec<_>>();
    let fixed = TROW_BASE + cells.iter().sum::<u32>() + TROW_GAP * cells.len() as u32;
    col_w.saturating_sub(fixed)
}

/// Set [`LensRowVm::no_cells`] on the title rows of a page of columns `col_w` px wide, and
/// [`LensRowVm::cut`] on a title that is longer than its room. A column that leaves a
/// title less than [`TITLE_ROW_MIN`] drops `+n in Needs you`, then the counts `quiet`,
/// `moving`, `review` in that order, and last draws `× n` for the total, until the title
/// has its room. The counts that stay are words.
pub fn title_cells(columns: &mut [Vec<LensRowVm>], col_w: u32) {
    let mut no = TitleCells {
        review: true,
        moving: true,
        quiet: true,
        above: true,
        short: false,
    };
    let titles = |r: &&mut LensRowVm| r.kind == RowKind::Title;
    for r in columns
        .iter()
        .flatten()
        .filter(|r| r.kind == RowKind::Title)
    {
        let has = |m: Mark| r.states.iter().any(|s| s.0 == m);
        no.review &= !has(Mark::Ready);
        no.moving &= !has(Mark::Flowing);
        no.quiet &= !has(Mark::Rest);
        no.above &= r.above.is_empty();
    }
    // The words of the counts stay (`2 review · 3 moving · 13 quiet`); a narrow column
    // drops cells, never the title.
    // B16: the room a title needs is its real width (the widest title of the page, bold),
    // up to [`TITLE_ROW_MIN`]: a short title keeps the cells it has room for.
    let widest = (columns
        .iter()
        .flatten()
        .filter(|r| r.kind == RowKind::Title))
    .map(|r| title_px(&r.title))
    .fold(0.0_f32, f32::max);
    let need = (widest.ceil() as u32 + 4).min(TITLE_ROW_MIN);
    let fits = |no: &TitleCells| title_room(col_w, no) >= need;
    // Round 2 (counts are words, not bare marks): `+n in Needs you` goes first (those
    // sessions are listed in Needs you), then quiet, moving, review; `× n` for `n sessions`
    // only when nothing else is left to drop.
    for step in 0..5 {
        if fits(&no) {
            break;
        }
        match step {
            0 => no.above = true,
            1 => no.quiet = true,
            2 => no.moving = true,
            3 => no.review = true,
            _ => no.short = true,
        }
    }
    // A title that does not fit ends with `…` (the renderer paints none): the estimate
    // of the bold face, which is the wider.
    let room = title_room(col_w, &no) as f32 - 4.0;
    for r in columns.iter_mut().flatten().filter(titles) {
        r.no_cells = no;
        let cut = view::ellipsize(&r.title, room, TITLE_FONT, true);
        r.cut = if cut == r.title { String::new() } else { cut };
    }
    // B15: a session row's title takes what the other cells leave and ends with `…`.
    for r in columns.iter_mut().flatten() {
        if let Some((room, font)) = session_room(r, col_w) {
            let cut = view::ellipsize(&r.title, room, font, true);
            r.cut = if cut == r.title { String::new() } else { cut };
        }
    }
}

/// The room (px) and font of the title of a session row in a column `col_w` px wide, from
/// the cells `neil.css` draws beside it (`.lrow`, `.lnr`; each cell and its 8 px gap); the
/// estimate is the bold face (the selected row is bold) and never larger than the drawing.
/// `None` for the rows that are no session row.
fn session_room(r: &LensRowVm, col_w: u32) -> Option<(f32, f32)> {
    let cell = |w: u32| w + TROW_GAP;
    let (pad, font, mut fixed) = match r.kind {
        // padding 14 + 10, border 3, the column's own border 1
        RowKind::Session | RowKind::Parent | RowKind::Member => (28, TITLE_FONT, 0),
        // padding 7 + 10, border 3, the border 1
        RowKind::Needs => (21, 13.0, 0),
        _ => return None,
    };
    if r.indent > 0 {
        fixed += cell(16);
    }
    if r.marked {
        fixed += cell(12);
    }
    if r.mark.is_some() {
        fixed += cell(10);
    }
    if r.unread {
        // The dot; a needs-you row also writes `unread`.
        fixed += cell(6);
        if r.kind == RowKind::Needs {
            fixed += cell(44);
        }
    }
    if r.kind == RowKind::Parent {
        fixed += cell(16 + 7 * r.children.chars().count() as u32);
    }
    if !r.branch.is_empty() {
        fixed += cell(190);
    }
    if r.cells.is_some() {
        fixed += cell(110) + cell(160) + cell(150) + cell(150);
    }
    if r.last_line.is_some() {
        fixed += cell(120);
    }
    fixed += cell(TROW_END);
    let room = col_w.saturating_sub(pad + fixed) as f32 - 4.0;
    // `char_em` is a table for any face; Inter at 12–13 px draws about 0.76 of it (shot
    // 313: "Cap the backoff at 30 s" is 110 px drawn, 145 estimated). 0.88 keeps a margin
    // and does not cut a title that fits.
    Some((room.max(40.0), font * SESSION_FACE))
}

/// The share of the [`view::char_em`] estimate the row face draws, with a margin.
const SESSION_FACE: f32 = 0.88;

/// Font size of a row's title (`.lrow`, `--cv-fs-sm`).
const TITLE_FONT: f32 = 12.0;

/// The drawn width of a title row's title (px, bold, the estimate of [`view::ellipsize`]).
fn title_px(t: &str) -> f32 {
    t.chars().map(view::char_em).sum::<f32>() * TITLE_FONT * 1.06
}

/// A chip of the action row: its keys as the registry writes them, and its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensAction {
    /// The [`StageAction::name`] of the chip (the first, for a chip of two keys).
    pub action: &'static str,
    pub keys: Vec<String>,
    /// The caps as the screen writes them, one a key (`Enter`, `Shift+Down`, `t`;
    /// `KeyChord::label`, as the chips of a pane).
    pub caps: Vec<String>,
    pub label: String,
}

impl LensAction {
    fn of(action: &'static str, chords: &[&KeyChord], label: String) -> Self {
        LensAction {
            action,
            keys: chords.iter().map(|c| chord_text(c)).collect(),
            caps: (chords.iter())
                .map(|c| super::keys::commit::shown(c).label())
                .collect(),
            label,
        }
    }
}

/// A lens as drawn. Plain data: made after a key and a change of the model, and written
/// only when it differs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LensVm {
    pub head: LensHead,
    pub filter: LensFilter,
    pub sort: Sort,
    pub layout: Layout,
    /// The head line of the table layout: the names of its columns
    /// ([`TABLE_COLUMNS`]); empty in the other layouts. The Queue lens: [`QUEUE_COLUMNS`].
    pub table: Vec<&'static str>,
    /// `table` is the head line of the Queue lens, not of the table layout.
    pub queue_cols: bool,
    /// The Queue lens: which of [`QUEUE_COLUMNS`] the width keeps ([`queue_keep`]).
    pub queue_keep: [bool; 8],
    /// The rows of the page, column by column (`view::lens_window`).
    pub columns: Vec<Vec<LensRowVm>>,
    /// Per column, the name of the group whose head is drawn again as its first line,
    /// dim, with the word `continued` (§9.1). It is no row: not selected, not counted.
    pub continued: Vec<Option<String>>,
    /// The width of a column in px (§4.1), 0 before the window set the page.
    pub col_w: u32,
    /// The width of the side peek in px; 0: the peek is a foot.
    pub peek_w: u32,
    /// The first row of the page and the rows of the list.
    pub offset: usize,
    pub rows: usize,
    /// The marked rows of the list.
    pub marked: usize,
    pub actions: Vec<LensAction>,
    /// The selected row, on the page.
    pub selected: Option<RowId>,
    /// The peek of the selected row (§9.1). `None` at compact (one column, no peek) and
    /// for a row that has nothing to show. The window shows it only once
    /// [`PeekFollow`] has settled on its row.
    pub peek: Option<PeekVm>,
    /// The foot of a list with no side peek (§9.3 "Compact and a lens in a pane"): four
    /// lines of the selected row.
    pub foot: Option<FootVm>,
    /// §17 rows 28 and 29, and for the Queue lens its own words when no item is kept (the
    /// rows of Handled may follow): the list has no row. "No match for “{text}” in 2,015
    /// sessions." with a filter (the field keeps the text), "{Lens} is empty." without.
    /// Empty when the list has rows.
    pub empty: String,
    /// §17 row 29a: [`NOTHING_NEEDS_YOU`], one dim line where Needs you is, when nothing
    /// asks and nothing is stuck; else empty.
    pub needs_none: &'static str,
    /// The lock bar (§9.7): the pane is locked, the action row is these three caps.
    pub lock: Option<LensLock>,
    /// The confirm that asks before rows are archived (§9.3).
    pub confirm: Option<LensConfirm>,
}

/// The lock bar of a lens (§9.7, T5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensLock {
    /// `Keys are off. You typed `r`. Nothing was sent.`
    pub text: String,
    /// Exactly three caps: `esc`, `ctrl+z`, `ctrl+k` (the menu, also in a terminal without
    /// the kitty protocol, TUI plan E4).
    pub caps: Vec<String>,
}

/// The archive confirm of a lens (§9.3): its words, the first rows it names, the rest as
/// a count, and its keys.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LensConfirm {
    pub text: String,
    pub rows: Vec<String>,
    pub more: usize,
    pub caps: Vec<LensAction>,
    /// An offer (clone, work here, alongside), not a destructive act: drawn as a pane
    /// confirm, not red.
    pub offer: bool,
}

/// §17 row 29a.
pub const NOTHING_NEEDS_YOU: &str = "Nothing needs you.";

/// The rows a confirm names before it says "and n more".
const CONFIRM_ROWS: usize = 8;
pub use super::peek::{FootVm, PeekSrc, PeekVm, peek_vm};

/// The peek follows the selection after this long (§4.3).
pub const PEEK_FOLLOW_MS: i64 = 120;

/// The 120 ms follow of the peek: it shows the row it settled on, and settles on the
/// selection once the selection has stayed for [`PEEK_FOLLOW_MS`]. Meanwhile the window
/// draws static skeleton blocks. One timer per change of the selection, never per frame:
/// [`PeekFollow::observe`] says how long to wait.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PeekFollow {
    started: bool,
    settled: Option<RowId>,
    pending: Option<(Option<RowId>, i64)>,
}

impl PeekFollow {
    /// The selection is `selected` at `now_ms`. Returns the time to wait before asking
    /// again, or `None` when the peek shows the selection. The first selection of a lens
    /// settles at once (nothing was shown before it).
    pub fn observe(&mut self, selected: Option<&RowId>, now_ms: i64) -> Option<i64> {
        if !self.started {
            self.started = true;
            self.settled = selected.cloned();
            return None;
        }
        if self.settled.as_ref() == selected {
            self.pending = None;
            return None;
        }
        let since = match &self.pending {
            Some((p, t)) if p.as_ref() == selected => *t,
            _ => {
                self.pending = Some((selected.cloned(), now_ms));
                now_ms
            }
        };
        let left = PEEK_FOLLOW_MS - (now_ms - since).max(0);
        if left <= 0 {
            self.settled = selected.cloned();
            self.pending = None;
            return None;
        }
        Some(left)
    }

    /// The row the peek shows.
    pub fn settled(&self) -> Option<&RowId> {
        self.settled.as_ref()
    }
}

/// The name of a lens in its head.
pub fn title(lens: LensId) -> &'static str {
    match lens {
        LensId::Queue => "Queue",
        LensId::Sessions => "Sessions",
        LensId::PullRequests => "Pull requests",
        LensId::Workflows => "Workflows",
        LensId::Feed => "Feed",
        LensId::Ledger => "Ledger",
        LensId::Diary => "Diary",
        LensId::Settings => "Settings",
        LensId::Artifacts => "Artifacts",
        LensId::Notices => "Notices",
        LensId::AllowRules => "Allow rules",
        LensId::ReviewQueue => "Review queue",
    }
}

pub(super) fn count_word(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", group_digits(n), if n == 1 { one } else { many })
}

fn head(st: &UiState, lens: LensId, b: &Built, now: i64) -> LensHead {
    head_of(st, lens, b, now)
}

/// B2/Z: [`LensHead::strip`] of `lens`: the sentence of a refused or missing cloud list,
/// and the time of its last good poll once (the rows show their own end cell).
fn strip_of(st: &UiState, lens: LensId, zone: i32) -> String {
    if !matches!(lens, LensId::Sessions | LensId::Queue) {
        return String::new();
    }
    let Some(line) = sessions_head::line(st) else {
        return String::new();
    };
    match sessions_head::held_since(st).filter(|at| *at > 0) {
        Some(at) => {
            let hm = super::send_delay::clock(at, zone);
            format!("{line} Cloud rows as of {}.", &hm[..5])
        }
        None => line,
    }
}

fn head_of(st: &UiState, lens: LensId, b: &Built, now: i64) -> LensHead {
    let title = title(lens);
    if lens == LensId::Queue {
        return queue_head(st, b, now);
    }
    if lens != LensId::Sessions {
        return LensHead {
            title,
            summary: group_digits(b.rows.len()),
            ..LensHead::default()
        };
    }
    let t = &b.totals;
    let mut words = vec![match b.filter.trim().is_empty() {
        true => group_digits(t.all),
        false => format!("{} of {}", group_digits(t.shown), group_digits(t.all)),
    }];
    words.push(format!("{} cloud (cl)", group_digits(t.cloud)));
    words.push(format!("{} local (lo)", group_digits(t.local)));
    let states = STATES.iter().zip(t.states).filter(|s| s.1 > 0);
    words.extend(states.clone().map(|(s, n)| count_word(n, s.2, s.3)));
    // The source of the cloud rows, while there is one; the age is text of `now`.
    let cloud = (st.source_as_of.cloud)
        .filter(|_| t.cloud > 0)
        .map(|at| format!("cloud {} ago", age_text(at, now)));
    let right = cloud.into_iter().chain(["age = last event".into()]);
    let s = state(st, lens);
    let order = format!(
        "{} · {}",
        layout_in(st, s).word(),
        s.map_or(Sort::default(), |s| s.sort).word()
    );
    let filtered = !b.filter.trim().is_empty();
    let count = words[0].clone();
    let buttons = (STATES.iter().zip(t.states))
        .map(|(s, n)| {
            let active = has_word(&b.filter, s.3);
            CountButton {
                word: s.3,
                mark: s.1,
                count: n,
                text: group_digits(n),
                active,
                word_drops: !matches!(s.0, Bucket::Needs | Bucket::Stuck),
                label: format!(
                    "{}, filter{}",
                    count_word(n, s.2, s.3),
                    if active { " on" } else { "" }
                ),
            }
        })
        .collect();
    LensHead {
        title,
        order,
        summary: words.join(" · "),
        states: states.map(|(s, n)| (s.1, n)).collect(),
        right: right.collect::<Vec<_>>().join(" · "),
        field: HeadField {
            key: "/",
            placeholder: FILTER_PLACEHOLDER,
            value: b.filter.clone(),
            accent: filtered,
            open: lens_in_focus(st) == Some(lens) && st.stage_vm.layer == Some(Layer::Find),
            label: match filtered {
                true => format!("Filter sessions, {count}"),
                false => "Filter sessions".into(),
            },
        },
        count,
        buttons,
        places: words[1..3].join(" · "),
        ..LensHead::default()
    }
}

/// The head of the Queue lens (§9.2, §3.1): `75 waiting · 40 asks · 23 stuck · 9 PRs · 2
/// runs · 1 config · oldest 2d`. With no filter the count is the queue length, the one
/// the Line and `n of m` print (I16); with a filter `27 of 75`. The counts are those of
/// the queue ([`queue::Counts`]), never of the rows. Asks and stuck are buttons.
fn queue_head(st: &UiState, b: &Built, now: i64) -> LensHead {
    let q = &*st.stage.queue;
    let c = &q.counts;
    let t = &b.totals;
    let filtered = !b.filter.trim().is_empty();
    let count = match filtered {
        true => format!("{} of {}", group_digits(t.shown), group_digits(t.all)),
        false => group_digits(t.all),
    };
    let kinds = [
        (c.neil, "Neil", "Neil"),
        (c.prs, "PR", "PRs"),
        (c.runs, "run", "runs"),
        (c.config, "config", "config"),
    ];
    let places: Vec<String> = (kinds.iter())
        .filter(|k| k.0 > 0)
        .map(|(n, one, many)| match *many {
            "Neil" | "config" => format!("{} {one}", group_digits(*n)),
            _ => count_word(*n, one, many),
        })
        .collect();
    let buttons: Vec<CountButton> = [
        (Mark::Blocked, "asks", "ask", c.asks),
        (Mark::Stuck, "stuck", "stuck", c.stuck),
    ]
    .into_iter()
    .map(|(mark, word, one, n)| {
        let active = has_word(&b.filter, word);
        CountButton {
            word,
            mark,
            count: n,
            text: group_digits(n),
            active,
            word_drops: false,
            label: format!(
                "{}, filter{}",
                count_word(n, one, word),
                if active { " on" } else { "" }
            ),
        }
    })
    .collect();
    // The longest wait: `≥` when it is a watched ask's (§3).
    let oldest = (q.items.iter())
        .filter(|i| i.since > 0)
        .min_by_key(|i| i.since)
        .map(|i| format!("oldest {}", super::age::wait_short(i.since, now)))
        .filter(|w| !w.ends_with(' '));
    let cloud = (st.source_as_of.cloud)
        .filter(|_| q.watched > 0)
        .map(|at| format!("cloud {} ago", age_text(at, now)));
    let mut words = vec![format!("{count} waiting")];
    words.extend(buttons.iter().map(|b| {
        count_word(
            b.count,
            if b.word == "asks" { "ask" } else { "stuck" },
            b.word,
        )
    }));
    words.extend(places.iter().cloned());
    words.extend(oldest.clone());
    LensHead {
        title: "Queue",
        summary: words.join(" · "),
        states: vec![(Mark::Blocked, c.asks), (Mark::Stuck, c.stuck)],
        right: oldest
            .into_iter()
            .chain(cloud)
            .collect::<Vec<_>>()
            .join(" · "),
        order: b.queue_sort.word().into(),
        field: HeadField {
            key: "/",
            placeholder: QUEUE_PLACEHOLDER,
            value: b.filter.clone(),
            accent: filtered,
            open: lens_in_focus(st) == Some(LensId::Queue)
                && st.stage_vm.layer == Some(Layer::Find),
            label: match filtered {
                true => format!("Filter the queue, {count}"),
                false => "Filter the queue".into(),
            },
        },
        count: format!("{count} waiting"),
        buttons,
        places: places.join(" · "),
        ..LensHead::default()
    }
}

/// The dim text of the empty filter field of the Queue lens (§9.1).
pub const QUEUE_PLACEHOLDER: &str = "filter: title, repo, kind, here";

/// Whether `word` (or `is:word`) is a word of the filter text.
fn has_word(filter: &str, word: &str) -> bool {
    filter.split_whitespace().any(|w| {
        let w = w.to_lowercase();
        w.strip_prefix("is:").unwrap_or(&w) == word
    })
}

/// The words of a fold line (§9.3): `412 stale · no event for 14d or more`,
/// `214 quiet · seen · newest 2d`.
pub(super) fn fold_words(key: &str, ids: &[SessionId], st: &UiState, now: i64) -> String {
    if key == STALE_FOLD {
        return format!(
            "{} stale · no event for {}d or more",
            group_digits(ids.len()),
            st.stage.stale_days()
        );
    }
    let newest = ids
        .iter()
        .filter_map(|id| st.rail.get(id))
        .map(|f| f.last_change);
    format!(
        "{} quiet · seen · newest {}",
        group_digits(ids.len()),
        age_short(newest.max().unwrap_or(0), now)
    )
}

/// The words of the more line (§9.3): `+294 more need you · oldest 3h`.
pub(super) fn more_words(ids: &[SessionId], st: &UiState, now: i64) -> String {
    let since = ids.iter().filter_map(|id| st.rail.get(id)).map(|f| f.since);
    format!(
        "+{} more need you · oldest {}",
        group_digits(ids.len()),
        age_short(since.min().unwrap_or(now), now)
    )
}

/// The terminal lines above the open question of a hosted session, the last `keep` of
/// them, trimmed, without blanks (§9.1, I10). `None`: no stream here (I19), no screen, or
/// a question that cannot be told from the lines above it. Nothing from the question down
/// is ever read into the result.
pub(super) fn above_lines(
    st: &UiState,
    id: &SessionId,
    ctx: &ReduceCtx,
    keep: usize,
) -> Option<Vec<String>> {
    if !reach_of(st, id, ctx)?.hosted() {
        return None;
    }
    let screen = (ctx.screen)(id)?;
    let above = match crate::decision::extract(&screen) {
        Some(d) => {
            let q = d.question.lines().map(str::trim).find(|l| !l.is_empty())?;
            screen.lines().position(|l| l.contains(q))?
        }
        // It asks, and where the question starts is not known: nothing is shown.
        None if (ctx.has_decision)(id) => return None,
        None => usize::MAX,
    };
    let mut lines: Vec<String> = (screen.lines().take(above).map(str::trim))
        .filter(|l| !is_rule(l))
        .map(|l| l.chars().take(200).collect())
        .collect();
    lines.drain(..lines.len().saturating_sub(keep));
    Some(lines)
}

/// A line with no letter or digit in it: blank, or the border of a box (`╭───╮`). It is no
/// "last line" for the foot of a peek, which would show as an empty box (§4.1).
pub(super) fn is_rule(line: &str) -> bool {
    !line.chars().any(char::is_alphanumeric)
}

/// The last terminal line above the open question of a hosted session (§9.1, I10).
pub(super) fn last_line(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> Option<String> {
    above_lines(st, id, ctx, 1)?.pop()
}

/// The letters of a branch on a member row before it is cut with `…` (§9.3 "Rows").
pub const BRANCH_CHARS: usize = 28;

/// `text` cut to `max` letters, the last one `…`.
pub(super) fn cut(text: &str, max: usize) -> String {
    match text.chars().count() > max {
        true => {
            let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
            out.push('…');
            out
        }
        false => text.into(),
    }
}

/// What the rows of one page are made with.
struct RowCx<'a> {
    st: &'a UiState,
    s: Option<&'a LensState>,
    ctx: &'a ReduceCtx<'a>,
    b: &'a Built,
    now: i64,
    compact: bool,
    table: bool,
    /// More than one profile: a needs-you row names its profile.
    profiles: bool,
    /// The person has own groups: a needs-you row of a session in one names it.
    own_groups: bool,
    /// The queue items of the sessions, by id; made for a page with a needs-you row only.
    items: HashMap<&'a str, &'a super::queue::QueueItem>,
    /// Seconds east of UTC (`notify.quiet.utc_offset_minutes`), for `returns at`.
    zone: i32,
}

impl<'a> RowCx<'a> {
    fn new(
        st: &'a UiState,
        s: Option<&'a LensState>,
        ctx: &'a ReduceCtx<'a>,
        b: &'a Built,
        (now, compact): (i64, bool),
        rows: impl Iterator<Item = usize>,
    ) -> Self {
        let mut needs = false;
        for i in rows {
            needs |= matches!(b.rows[i], LensRow::NeedsYou(_));
        }
        let items = match needs {
            true => (st.stage.queue.items.iter())
                .filter(|i| i.kind.session())
                .map(|i| (i.key.id.as_str(), i))
                .collect(),
            false => HashMap::new(),
        };
        RowCx {
            st,
            s,
            ctx,
            b,
            now,
            compact,
            table: s.is_some_and(|s| s.layout == Layout::Table),
            profiles: st.profiles.len() > 1 || st.stage.queue.by_profile.len() > 1,
            own_groups: needs && st.all.groups.iter().any(|g| g.user.is_some()),
            items,
            zone: super::cloud_pane::offset(ctx),
        }
    }

    fn marked(&self, id: &SessionId) -> bool {
        self.s.is_some_and(|s| s.marks.contains(id))
    }

    /// The parts every row of one session has: mark · title · unread dot · where · age.
    fn session(&self, row: &LensRow, id: &SessionId, kind: RowKind) -> LensRowVm {
        let (st, now) = (self.st, self.now);
        let f = st.rail.get(id);
        let mut vm = LensRowVm {
            kind,
            id: row.id(),
            mark: f.map(|f| f.mark),
            title: f.map(|f| f.title.clone()).unwrap_or_default(),
            unread: f.is_some_and(crate::rail::unread),
            place: match f {
                Some(f) if f.local => "lo",
                Some(_) => "cl",
                None => "",
            },
            age: f.map_or_else(String::new, |f| age_short(f.last_change, now)),
            marked: self.marked(id),
            can_mark: true,
            hint: match f.map(|f| f.screen) {
                Some(crate::rail::ScreenHint::MaybeWaiting) => MAYBE_WAITING,
                _ => "",
            },
            lines: 1,
            last_line: (self.compact)
                .then(|| last_line(st, id, self.ctx))
                .flatten(),
            cells: f.filter(|_| self.table).map(|f| TableCells {
                repository: f.repo_full.clone(),
                branch: f.branch.clone().unwrap_or_default(),
                pr: pr_words(f),
                reason: f.cause.clone(),
            }),
            ..LensRowVm::default()
        };
        // B2: a cloud row of the last good poll while the list is refused: grey; the time
        // of that poll is said once, in the strip under the head ([`LensHead::strip`]).
        if sessions_head::held_since(st).is_some() && f.is_some_and(listed) {
            vm.dim = true;
        }
        // C1 seam (Phase 0): line 2 of a linked session row.
        if let Some(link) = super::links::line(st, id, matches!(row, LensRow::Member { .. })) {
            vm.sub = link;
            vm.lines = 2;
        }
        vm
    }

    /// A needs-you row (§9.3 "Rows"): line 1 with the wait, line 2 reason · repo · profile.
    fn needs(&self, row: &LensRow, id: &SessionId) -> LensRowVm {
        let (st, now) = (self.st, self.now);
        let mut vm = self.session(row, id, RowKind::Needs);
        vm.lines = 2;
        let Some(f) = st.rail.get(id) else {
            return vm;
        };
        let item = self.items.get(id.as_str());
        // An opened session is no queue item: it is last in Needs you, dim.
        let opened = match item {
            Some(_) => None,
            None => st.stage.opened.get(id).copied(),
        };
        let watched = item.map_or(!f.local, |i| i.watched);
        let reason = super::queue::reason(f, item.and_then(|i| i.ask), opened);
        vm.reason = reason.words(watched, now);
        vm.dim = opened.is_some();
        // Stuck by Neil's own rule: the mark of what it is ([`state_in`]).
        if state_in(f, true) != f.bucket {
            vm.mark = Some(Mark::Stuck);
        }
        // The wait of a watched row is a lower bound: `≥` (§9.3 "Rows").
        vm.age = super::age::wait_short(item.map_or(f.since, |i| i.since), now);
        // An opened session is no queue item: its profile is of its view.
        let view = match item {
            None if self.profiles => (self.ctx.view)(id),
            _ => None,
        };
        let group = match self.own_groups {
            true => super::peek::own_group(st, id),
            false => None,
        };
        let repo = match (&group, item) {
            (Some(g), _) => g.as_str(),
            (None, Some(i)) if !i.repo.is_empty() => i.repo.as_str(),
            _ if !f.repo_full.is_empty() => f.repo_full.as_str(),
            _ => f.repo.as_str(),
        };
        let profile = match (item, &view) {
            _ if !self.profiles => "",
            (Some(i), _) => i.profile.as_str(),
            (None, Some(v)) => v.profile.as_str(),
            (None, None) => "",
        };
        vm.sub = [vm.reason.as_str(), repo, profile]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join(" · ");
        vm
    }

    /// A group head: `▾` name · session count · the state counts above zero. The head of
    /// Needs you: `Needs you · 312 · oldest ≥ 2d`.
    fn head(&self, i: usize, name: &str) -> LensRowVm {
        let counts = self.b.counts(i);
        let mut vm = LensRowVm {
            kind: RowKind::Head,
            title: name.into(),
            counts,
            expanded: Some(true),
            open: true,
            lines: 1,
            ..LensRowVm::default()
        };
        if let Some(c) = counts {
            vm.count = group_digits(c.iter().sum());
            vm.states = (STATES.iter().zip(c))
                .filter(|s| s.1 > 0)
                .map(|(s, n)| (s.1, n))
                .collect();
        } else if name == HANDLED && self.b.lens == LensId::Queue {
            // §6.5 rule 5: the last 20 acts; in no count; kept over a restart (`ui.handled`).
            vm.count = group_digits(self.b.handled.len());
            vm.note = format!(
                "last {} · not in the count · kept over a restart",
                crate::stage::HANDLED_MAX
            );
        } else if name == NEEDS_YOU && self.b.lens == LensId::Sessions {
            // Its sessions: the needs-you rows under it and those behind the more line.
            let (mut n, mut oldest, mut at_least) = (0, i64::MAX, false);
            let mut see = |id: &SessionId| {
                n += 1;
                let Some(f) = self.st.rail.get(id) else {
                    return;
                };
                // As the rows: the wait of the queue item, `≥` when it is watched.
                let item = self.items.get(id.as_str());
                let since = item.map_or(f.since, |i| i.since);
                if since < oldest {
                    (oldest, at_least) = (since, item.map_or(!f.local, |i| i.watched));
                }
            };
            let mut outside = 0;
            for r in &self.b.rows[i + 1..] {
                match r {
                    LensRow::NeedsYou(id) => see(id),
                    LensRow::More { ids } => ids.iter().for_each(&mut see),
                    // Z: an outside local session that waits (no time known: not in oldest).
                    LensRow::Outside { .. } => outside += 1,
                    _ => break,
                }
            }
            n += outside;
            vm.count = group_digits(n);
            if n > 0 {
                let wait = super::age::wait_short(oldest, self.now);
                vm.note = format!("oldest {wait}");
            }
        }
        vm
    }

    /// A title row (§9.3): `▸` title · `× n` · a count for each state present · `+2 in Needs you`
    /// · where · the age of the newest.
    fn title(&self, row: &LensRow) -> LensRowVm {
        let LensRow::Title {
            id,
            ids,
            of,
            above,
            open,
        } = row
        else {
            return LensRowVm::default();
        };
        let rail = &self.st.rail;
        let mut counts: StateCounts = [0; 5];
        let (mut cloud, mut local, mut marked) = (false, false, !ids.is_empty());
        let mut newest: Option<&Fact> = None;
        for sid in ids {
            marked &= self.marked(sid);
            let Some(f) = rail.get(sid) else { continue };
            counts[f.bucket as usize] += 1;
            *(if f.local { &mut local } else { &mut cloud }) = true;
            if newest.is_none_or(|n| f.last_change > n.last_change) {
                newest = Some(f);
            }
        }
        LensRowVm {
            kind: RowKind::Title,
            id: row.id(),
            title: match newest {
                Some(f) => super::title_key::without_counters(&f.title).into(),
                None => id.key.clone(),
            },
            times: match ids.len() == *of {
                true => format!("{} sessions", ids.len()),
                false => format!("{} of {of} sessions", ids.len()),
            },
            x: match ids.len() == *of {
                true => format!("× {}", ids.len()),
                false => format!("× {}/{of}", ids.len()),
            },
            states: (STATES.iter().zip(counts))
                .filter(|s| s.1 > 0)
                .map(|(s, n)| (s.1, n))
                .collect(),
            above: match above {
                0 => String::new(),
                n => format!("+{n} in Needs you"),
            },
            place: match (cloud, local) {
                (true, true) => "mix",
                (true, false) => "cl",
                (false, true) => "lo",
                (false, false) => "",
            },
            age: newest.map_or_else(String::new, |f| age_short(f.last_change, self.now)),
            marked,
            can_mark: true,
            open: *open,
            expanded: Some(*open),
            lines: 1,
            cells: self.table.then(|| TableCells {
                repository: (id.group.rsplit_once(BY_STATE_SEP))
                    .map_or(id.group.as_str(), |g| g.1)
                    .into(),
                ..TableCells::default()
            }),
            ..LensRowVm::default()
        }
    }

    /// A row of the Queue lens (§9.2): position · kind · title · repo · what it needs ·
    /// profile · wait · why here. The reason is of the fixed list (I10); no word of the
    /// session's question or options is in a row.
    fn queued(&self, row: &LensRow, object: &ObjectRef, pos: usize) -> LensRowVm {
        let now = self.now;
        let item =
            (self.st.stage.queue.items.get(pos.wrapping_sub(1))).filter(|i| object.is_item(&i.key));
        let Some(item) = item else {
            return LensRowVm {
                kind: RowKind::Queued,
                id: row.id(),
                pos: pos.to_string(),
                lines: 1,
                ..LensRowVm::default()
            };
        };
        let fact = match object {
            ObjectRef::Session(id) => self.st.rail.get(id),
            _ => None,
        };
        let session = row.session();
        LensRowVm {
            kind: RowKind::Queued,
            id: row.id(),
            mark: match item.kind {
                ItemKind::Ask => Some(Mark::Blocked),
                ItemKind::Stuck => Some(Mark::Stuck),
                _ => None,
            },
            kind_word: item.kind.word(),
            pos: pos.to_string(),
            title: item.title.clone(),
            repo: short_repo(&item.repo),
            reason: queue::needs_words(item, fact, now),
            profile: if self.profiles {
                item.profile.clone()
            } else {
                String::new()
            },
            age: super::age::wait_short(item.since, now),
            why: queue::why_here(item, now),
            unread: fact.is_some_and(crate::rail::unread),
            marked: session.is_some_and(|id| self.marked(id)),
            can_mark: session.is_some(),
            lines: 1,
            ..LensRowVm::default()
        }
    }

    /// A row of Handled (§6.5 rule 5, §7.4): the act · kind · title · repo · age ago ·
    /// what undoes it. The title is read here, from the rail or the outside items: the act
    /// holds no text (I10).
    fn handled(&self, row: &LensRow, h: &HandledAct) -> LensRowVm {
        let st = self.st;
        let id: Option<SessionId> = h
            .key
            .kind
            .session()
            .then(|| h.key.id.parse().ok())
            .flatten();
        let fact = id.as_ref().and_then(|id| st.rail.get(id));
        let ext = (st.stage.extra.iter()).find(|e| e.kind == h.key.kind && e.id == h.key.id);
        let (title, repo) = match (fact, ext) {
            (Some(f), _) => (f.title.clone(), f.repo_full.clone()),
            (None, Some(e)) => (e.title.clone(), e.repo.clone()),
            (None, None) => (h.key.id.clone(), String::new()),
        };
        let ago = age_short(h.at, self.now);
        LensRowVm {
            kind: RowKind::Handled,
            id: row.id(),
            act: queue::handled_word(h.act),
            mark: match h.key.kind {
                ItemKind::Ask => Some(Mark::Blocked),
                ItemKind::Stuck => Some(Mark::Stuck),
                _ => None,
            },
            kind_word: h.key.kind.word(),
            title,
            repo: short_repo(&repo),
            age: if ago.is_empty() {
                ago
            } else {
                format!("{ago} ago")
            },
            note: queue::handled_note(st, h, self.zone),
            lines: 1,
            ..LensRowVm::default()
        }
    }

    fn row(&self, i: usize) -> LensRowVm {
        let row = &self.b.rows[i];
        let (st, now) = (self.st, self.now);
        match row {
            LensRow::NeedsYou(id) => self.needs(row, id),
            LensRow::Subagent { kind, running, .. } => subagent_row(kind, *running),
            LensRow::Outside { title, sub, bucket } => LensRowVm {
                kind: RowKind::Needs,
                mark: STATES.iter().find(|s| s.0 == *bucket).map(|s| s.1),
                title: title.clone(),
                sub: sub.clone(),
                place: "lo",
                lines: 2,
                ..LensRowVm::default()
            },
            LensRow::Parent {
                id,
                children,
                subagents,
                open,
            } => LensRowVm {
                children: format!("+{}", children.len() + subagents),
                open: *open,
                expanded: Some(*open),
                ..self.session(row, id, RowKind::Parent)
            },
            LensRow::Member { id, of } => {
                let branch = st.rail.get(id).and_then(|f| f.branch.as_deref());
                LensRowVm {
                    branch: cut(branch.unwrap_or(""), BRANCH_CHARS),
                    indent: 16,
                    rule: matches!(of, RowId::Object(_)),
                    ..self.session(row, id, RowKind::Member)
                }
            }
            LensRow::Title { .. } => self.title(row),
            LensRow::Queued { object, pos } => self.queued(row, object, *pos),
            LensRow::Handled(h) => self.handled(row, h),
            LensRow::More { ids } => LensRowVm {
                kind: RowKind::More,
                id: row.id(),
                title: more_words(ids, st, now),
                note: "l unfold".into(),
                expanded: Some(false),
                lines: 1,
                ..LensRowVm::default()
            },
            LensRow::Head { name } => self.head(i, name),
            // A folded head: the same head, `▸`, a row that is selected (§12.4 `c`).
            LensRow::Folded { name, .. } => LensRowVm {
                id: row.id(),
                open: false,
                expanded: Some(false),
                ..self.head(i, name)
            },
            LensRow::Fold { key, ids, open } => LensRowVm {
                kind: RowKind::Fold,
                id: row.id(),
                title: fold_words(key, ids, st, now),
                marked: !ids.is_empty() && ids.iter().all(|id| self.marked(id)),
                can_mark: true,
                open: *open,
                expanded: Some(*open),
                lines: 1,
                ..LensRowVm::default()
            },
            LensRow::Object(ObjectRef::Session(id)) => self.session(row, id, RowKind::Session),
            LensRow::Object(o) => LensRowVm {
                id: row.id(),
                title: match o {
                    ObjectRef::Pr(t)
                    | ObjectRef::Run(t)
                    | ObjectRef::ConfigChange(t)
                    | ObjectRef::NeilItem(t) => t.clone(),
                    ObjectRef::Lens(l) => title(*l).into(),
                    ObjectRef::Session(id) => id.as_str().into(),
                },
                lines: 1,
                ..LensRowVm::default()
            },
        }
    }
}

/// The hint of a session row whose quiet screen shows the cursor (`maybe_waiting`).
pub const MAYBE_WAITING: &str = "may be waiting";

/// The name of a repository without its owner: `acme/api` is `api`.
fn short_repo(full: &str) -> String {
    full.rsplit_once('/').map_or(full, |r| r.1).into()
}

/// A subagent of an open parent row as a child line (§9.3 "Children"): its type as the
/// title and its state word (`running`, `done`) in the place of where, with the 1 px line
/// at the indent. It is no session: no id, no mark, never selected.
pub fn subagent_row(kind: &str, running: bool) -> LensRowVm {
    LensRowVm {
        kind: RowKind::Subagent,
        title: kind.into(),
        state_word: if running { "running" } else { "done" },
        dim: !running,
        indent: 16,
        rule: true,
        lines: 1,
        ..LensRowVm::default()
    }
}

impl LensRowVm {
    /// The continued head of a column (§9.1): the name of the group and `continued`, dim.
    /// One line; no row.
    pub fn continued(name: &str) -> LensRowVm {
        LensRowVm {
            kind: RowKind::Continued,
            title: name.into(),
            note: "continued".into(),
            dim: true,
            lines: 1,
            ..LensRowVm::default()
        }
    }

    /// The list key of the row: its object, or the name of a group head.
    pub fn key(&self) -> String {
        match &self.id {
            Some(id) => id.key(),
            None => format!("head:{}", self.title),
        }
    }

    /// The right cells of the row: where (`cl` / `lo` / `mix`, or the state word of a
    /// subagent) and age, in one text of a monospace cell, so a row has one node less
    /// (node budget, §9.3).
    pub fn end(&self) -> String {
        let place = match self.state_word.is_empty() {
            true => self.place,
            false => self.state_word,
        };
        format!("{place:<2} {:>4}", self.age)
    }

    /// The title as drawn: cut with `…` when it does not fit ([`LensRowVm::cut`]).
    pub fn drawn_title(&self) -> &str {
        match self.cut.is_empty() {
            true => &self.title,
            false => &self.cut,
        }
    }

    /// The label of the row's check box: `marked` says it is ticked (§9.4).
    pub fn box_label(&self) -> &'static str {
        if self.marked { "marked" } else { "not marked" }
    }
}

/// What a screen reader says of a row (§16): a title row, a parent row, a fold and a group
/// head say their count ("Add the CSV import, 12 sessions, 3 moving, 9 quiet"; they carry
/// `aria-expanded`, [`LensRowVm::expanded`]); a needs-you row says its reason; a marked
/// row says `marked`. Then state, where, age.
pub fn row_aria(r: &LensRowVm) -> String {
    let mut v = vec![r.title.clone()];
    let states = |v: &mut Vec<String>| {
        for (m, n) in &r.states {
            let word = STATES.iter().find(|s| s.1 == *m);
            v.push(count_word(
                *n,
                word.map_or("", |s| s.2),
                word.map_or("", |s| s.3),
            ));
        }
    };
    match r.kind {
        RowKind::Head => {
            v.push("group".into());
            if !r.count.is_empty() {
                let one = r.count == "1";
                v.push(format!(
                    "{} {}",
                    r.count,
                    if one { "session" } else { "sessions" }
                ));
            }
            states(&mut v);
            if !r.note.is_empty() {
                v.push(r.note.clone());
            }
        }
        RowKind::Continued => v.push(r.note.clone()),
        RowKind::Title => {
            v.push(r.times.clone());
            states(&mut v);
            if !r.above.is_empty() {
                let n = r.above.replace(" in Needs you", "").replace('+', "");
                v.push(format!("{n} more in Needs you"));
            }
        }
        RowKind::Parent => {
            let n = r.children.replace('+', "");
            v.push(format!(
                "{n} {}",
                if n == "1" { "child" } else { "children" }
            ));
        }
        RowKind::Needs => v.push(r.sub.clone()),
        RowKind::Subagent => v.push("subagent".into()),
        RowKind::Queued => {
            // The mark says asks and stuck; the others say their kind.
            match r.kind_word {
                "PR" => v.push("pull request".into()),
                "run" => v.push("workflow run".into()),
                "config" => v.push("config change".into()),
                "Neil" => v.push("Neil item".into()),
                _ => {}
            }
            v.push(format!("position {}", r.pos));
            v.push(r.reason.clone());
            if !r.profile.is_empty() {
                v.push(r.profile.clone());
            }
            v.push(r.why.clone());
        }
        RowKind::Handled => {
            v.push(format!("handled, {}", r.act));
            v.push(r.kind_word.into());
            v.push(r.note.clone());
        }
        _ => {}
    }
    if let Some(m) = r.mark {
        v.push(mark_word(m).into());
    }
    if r.unread {
        v.push("unread".into());
    }
    if !r.branch.is_empty() {
        v.push(r.branch.clone());
    }
    match r.place {
        "cl" => v.push("cloud".into()),
        "lo" => v.push("local".into()),
        "mix" => v.push("cloud and local".into()),
        _ => {}
    }
    if !r.state_word.is_empty() {
        v.push(r.state_word.into());
    }
    if !r.hint.is_empty() {
        v.push(r.hint.into());
    }
    if !r.age.is_empty() {
        v.push(r.age.clone());
    }
    if r.marked {
        v.push("marked".into());
    }
    if r.selected {
        v.push("selected".into());
    }
    v.join(", ")
}

/// The label of the check box of a row (§9.4): a marked box says "marked".
pub fn box_label(r: &LensRowVm) -> &'static str {
    r.box_label()
}

pub(super) fn mark_word(m: Mark) -> &'static str {
    match m {
        Mark::Blocked => "asks you",
        Mark::Stuck => "stuck",
        Mark::Ready => "ready for review",
        Mark::Flowing => "moving",
        Mark::Rest => "quiet",
    }
}

/// The lock bar and the confirm of the lens in focus (§9.7).
fn layers(st: &UiState, lens: LensId, ctx: &ReduceCtx) -> (Option<LensLock>, Option<LensConfirm>) {
    let Some(p) = (lens_in_focus(st) == Some(lens))
        .then(|| st.stage_vm.pane())
        .flatten()
    else {
        return (None, None);
    };
    let chord = |s: &str| chord_text(&s.parse().expect("a fixed chord"));
    let lock = p.input.locked.as_ref().map(|typed| LensLock {
        text: format!(
            "Keys are off. You typed {}. Nothing was sent.",
            (typed.iter())
                .map(|k| format!("`{}`", chord_text(k)))
                .collect::<Vec<_>>()
                .join(" ")
        ),
        caps: ["esc", "ctrl+z", "ctrl+k"].map(chord).to_vec(),
    });
    let confirm = match &p.input.confirm {
        Some(Confirm::ArchiveRows(ids)) => Some(LensConfirm {
            text: archive_text(ids, st, ctx),
            rows: (ids.iter().take(CONFIRM_ROWS))
                .map(|id| recover::title(st, id, ctx))
                .collect(),
            more: ids.len().saturating_sub(CONFIRM_ROWS),
            caps: [(super::keys::commit::CANON, "archive"), ("esc", "cancel")]
                .map(|(k, label)| {
                    let c: KeyChord = k.parse().expect("a fixed chord");
                    LensAction::of("", &[&c], label.into())
                })
                .to_vec(),
            offer: false,
        }),
        // A key of the selected session (work on it here…, alongside…): its words, as on
        // a pane; the keys are those of the archive confirm.
        Some(Confirm::Teleport | Confirm::FromPr | Confirm::Alongside | Confirm::CloneFirst(_)) => {
            let clone = matches!(p.input.confirm, Some(Confirm::CloneFirst(_)));
            super::commit::confirm_text(st, ctx).map(|text| LensConfirm {
                text,
                rows: vec![],
                more: 0,
                caps: [(super::keys::commit::CANON, "confirm"), ("esc", "cancel")]
                    .into_iter()
                    .chain(clone.then_some(("r", "set a path")))
                    .map(|(k, label)| {
                        let c: KeyChord = k.parse().expect("a fixed chord");
                        LensAction::of("", &[&c], label.into())
                    })
                    .collect(),
                offer: true,
            })
        }
        _ => None,
    };
    (lock, confirm)
}

/// The action row (§9.3, §9.4). No marks, by the key rule: `Enter` with what it does on
/// the row (`open on the stage`; a title row, a fold, the more line: `show its 12`) ·
/// `/` filter · the keys of the selected row, by its `reach` (a row with no stream has no
/// key that needs one, I19) and by what the row is ([`offered_on_row`]) · `Space` mark ·
/// `[` `]` group · `h` `l` fold · `.` `,`. Marks: `Shift+Down` `Shift+Up`
/// extend, `.` lists what works on all marked rows, `a` archives them; no queue-order
/// chip.
fn actions(
    st: &UiState,
    lens: LensId,
    b: &Built,
    ctx: &ReduceCtx,
    width_px: f32,
) -> Vec<LensAction> {
    let ids = marked(st, lens);
    let keys = Scope::Lens {
        kind: lens.kind(),
        marks: !ids.is_empty(),
    }
    .bindings();
    let key = |a: &StageAction| {
        let b = keys.iter().find(|b| b.action.is_some_and(|x| x == a))?;
        Some(&b.chord)
    };
    let mut out = vec![];
    let row = selected_at(st, lens, &b.rows).map(|i| &b.rows[i]);
    let session = row.and_then(LensRow::session);
    // Z: a cloud row says `o` open on claude.ai first, in every state of the cloud list.
    let cloud = session.filter(|id| cloud_row(st, id)).is_some() && ids.is_empty();
    if cloud && let Some(c) = key(&act::CLAUDE_HOME) {
        out.push(LensAction::of(
            act::CLAUDE_HOME.name,
            &[c],
            act::OPEN_CLAUDE.label.into(),
        ));
    }
    // B2: while the cloud list is refused or missing, `open claude.ai` comes first: by its
    // key, else by name (`,` then its words).
    if !cloud && matches!(lens, LensId::Sessions | LensId::Queue) && sessions_head::degraded(st) {
        let home = &act::CLAUDE_HOME;
        match key(home) {
            Some(c) => out.push(LensAction::of(home.name, &[c], home.label.into())),
            None => {
                if let Some(c) = key(&act::MENU) {
                    let label = format!("then {}", home.label);
                    out.push(LensAction::of(home.name, &[c], label));
                }
            }
        }
    }
    let mut chip = |acts: &[&StageAction], label: String| {
        let chords: Vec<&KeyChord> = acts.iter().filter_map(|a| key(a)).collect();
        if chords.len() == acts.len() {
            out.push(LensAction::of(acts[0].name, &chords, label));
        }
    };
    if !ids.is_empty() {
        let n = ids.len();
        chip(&[&act::EXTEND_DOWN, &act::EXTEND_UP], "extend".into());
        let list = dot_rows_of(lens, &ids, ctx);
        if !list.is_empty() {
            let words: Vec<&str> = list.iter().map(|r| r.action.label).collect();
            chip(&[&act::ALL_ACTIONS], format!("{} {n}…", words.join(", ")));
        }
        if archive_offered(&ids, ctx) {
            chip(&[&act::ARCHIVE_MARKED], format!("archive {n}…"));
        }
        chip(&[&act::BACK], "clear the marks".into());
        return out;
    }
    // 1. `Enter`, with what it does on the row.
    let reach = session.and_then(|id| reach_of(st, id, ctx));
    match row {
        Some(
            LensRow::Title { ids, .. }
            | LensRow::Fold { ids, .. }
            | LensRow::More { ids }
            | LensRow::Folded { ids, .. },
        ) => {
            chip(
                &[&act::ROW_OPEN],
                format!("show its {}", group_digits(ids.len())),
            );
        }
        Some(LensRow::Object(_) | LensRow::Queued { .. }) if session.is_none() => {
            chip(&[&act::ROW_OPEN], act::ROW_OPEN.label.into());
        }
        // §9.2, §6.5 rule 5: Handled opens one act's item.
        Some(LensRow::Handled(_)) => {
            chip(&[&act::ROW_OPEN], "open it".into());
        }
        Some(_) if reach.is_some_and(|r| offered(&act::ROW_OPEN, r)) => {
            chip(&[&act::ROW_OPEN], act::ROW_OPEN.label.into());
        }
        _ => {}
    }
    // 2. The filter, always in sight (§9.1); the Queue lens also names its sort (§9.2).
    chip(&[&act::FILTER], act::FILTER.label.into());
    if lens == LensId::Queue {
        chip(&[&act::SORT], act::SORT.label.into());
    }
    // 3. The keys of the row by its `reach`, only those offered on it.
    let on = |a: &StageAction| row.is_some_and(|r| offered_on_row(a, r));
    if let Some(id) = session {
        for a in [&act::GO_TYPE, &act::TERMINAL_VIEW] {
            if reach.is_some_and(|r| offered(a, r)) {
                chip(&[a], a.label.into());
            }
        }
        for (a, _) in BULK {
            if !answer::queue_order(a, id, ctx).is_empty() {
                chip(&[a], a.label.into());
            }
        }
    }
    let ids = row.map(row_sessions).unwrap_or_default();
    if on(&act::ARCHIVE) && archive_offered(&ids, ctx) {
        chip(&[&act::ARCHIVE], act::ARCHIVE.label.into());
    }
    if on(&act::MARK) && !ids.is_empty() && !matches!(row, Some(LensRow::More { .. })) {
        chip(&[&act::MARK], act::MARK.label.into());
    }
    // 4. `[` `]` in a list with group heads; `h` `l` on a row that folds.
    if b.rows.iter().any(|r| matches!(r, LensRow::Head { .. })) {
        chip(&[&act::GROUP_PREV, &act::GROUP_NEXT], "group".into());
    }
    match row {
        Some(LensRow::Title { .. } | LensRow::Fold { .. } | LensRow::Parent { .. }) => {
            chip(&[&act::FOLD, &act::UNFOLD], act::FOLD.label.into());
        }
        Some(LensRow::Member { .. }) => chip(&[&act::FOLD], act::FOLD.label.into()),
        Some(LensRow::More { .. }) => chip(&[&act::UNFOLD], act::UNFOLD.label.into()),
        _ => {}
    }
    // `c` (§12.4): fold the group of the row; unfold a folded head.
    if lens == LensId::Sessions {
        match selected_at(st, lens, &b.rows).and_then(|i| group_of(&b.rows, i)) {
            Some(h) if matches!(b.rows[h], LensRow::Folded { .. }) => {
                chip(&[&act::COLLAPSE], act::UNFOLD.label.into());
            }
            Some(_) => chip(&[&act::COLLAPSE], "fold group".into()),
            None => {}
        }
    }
    // 5. All actions, the menu and back (mockup 12: `. all actions · , menu · Esc back`).
    chip(&[&act::ALL_ACTIONS], act::ALL_ACTIONS.label.into());
    chip(&[&act::MENU], "menu".into());
    chip(&[&act::BACK], act::BACK.label.into());
    // The chips of the row itself: after `/` filter, before `.`.
    let at = |a: &StageAction| {
        let k = chord_text(key(a)?);
        out.iter().position(|c| c.keys == [k.as_str()])
    };
    match (at(&act::FILTER), at(&act::ALL_ACTIONS)) {
        (Some(f), Some(d)) if f < d => fit_actions(out, f + 1..d, width_px),
        _ => out,
    }
}

/// Action row of a lens (px at 100 % zoom; the `.lens-acts`, `.lact` and `.kbd` rules):
/// side padding, the gap between chips, the gap inside a chip, the padding and border of
/// a cap, and the letters of a cap (mono, 11 px) and of the words (12 px).
const ACTS_PAD: f32 = 20.0 * 2.0;
const ACTS_GAP: f32 = 14.0;
const ACTS_INNER: f32 = 6.0;
const ACTS_CAP_PAD: f32 = 6.0 * 2.0 + 2.0;
const ACTS_CAP_CH: f32 = 11.0 * 0.602;
const ACTS_FONT: f32 = 12.0;
/// Measured against the drawn rows (shots 314 and 347: 1163 px drawn, 1165 estimated; 992,
/// 994): the estimate is within 2 px of the drawing. This much more, once, keeps the
/// estimate from ever being the smaller.
const ACTS_SLACK: f32 = 4.0;

/// Width of a chip of the action row: its caps, then its words, by the letter widths of
/// the footer hints (`view::char_em`; `pane::Chip::px` is the same estimate for a pane).
fn action_px(a: &LensAction) -> f32 {
    let caps: f32 = (a.caps.iter())
        .map(|k| (k.chars().count() as f32 * ACTS_CAP_CH).max(8.0) + ACTS_CAP_PAD + ACTS_INNER)
        .sum();
    let words: f32 = a.label.chars().map(view::char_em).sum::<f32>() * ACTS_FONT;
    match a.label.is_empty() {
        true => caps - ACTS_INNER,
        false => caps + words,
    }
}

/// Width of an action row.
pub fn actions_px(acts: &[LensAction]) -> f32 {
    let gaps = ACTS_GAP * acts.len().saturating_sub(1) as f32;
    ACTS_PAD + ACTS_SLACK + acts.iter().map(action_px).sum::<f32>() + gaps
}

/// Fit an action row into `width_px` (§4.3, §9.3; as `pane::fit_row`). `own`: the chips of
/// the selected row, between `/` filter and `.`; they are dropped whole from the right
/// until the row fits, and the `.` chip then says `all actions (+n)`. A row that is still
/// too wide drops the chip after `,` (`Esc back`). `Enter`, `/` filter, `.` and `,` are
/// never dropped.
pub fn fit_actions(
    mut acts: Vec<LensAction>,
    own: std::ops::Range<usize>,
    width_px: f32,
) -> Vec<LensAction> {
    let own = own.start.min(acts.len())..own.end.min(acts.len());
    let words = acts.get(own.end).map(|d| d.label.clone());
    let mut end = own.end;
    while actions_px(&acts) > width_px && end > own.start {
        end -= 1;
        acts.remove(end);
        if let (Some(d), Some(w)) = (acts.get_mut(end), words.as_ref()) {
            d.label = format!("{w} (+{})", own.end - end);
        }
    }
    // `.` and `,` follow the own chips; what is after them goes last.
    while actions_px(&acts) > width_px && acts.len() > end + 2 {
        acts.pop();
    }
    acts
}

/// §17 rows 1, 3 and 28 for the Queue lens: what the list says when it keeps no item (the
/// rows of Handled may follow it). Never a false all-clear (I17): an empty queue says what
/// the stage says ([`super::clear::clear_vm`]: nothing hides it and a source was checked,
/// or what hides it, or what could not be checked); a `here` word that keeps nothing says
/// how many wait on claude.ai; any other filter says it matched nothing. Empty when the
/// list has an item.
fn queue_empty(st: &UiState, b: &Built, now: i64) -> String {
    if b.totals.shown > 0 {
        return String::new();
    }
    if st.stage.queue.items.is_empty() {
        return match super::clear::clear_vm(st, now) {
            Some(c) => [Some(c.text), c.card]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" "),
            None => "Queue is empty.".into(),
        };
    }
    let text = b.filter.trim();
    if ItemFilter::of(text).here && b.totals.away > 0 {
        return format!(
            "Nothing here needs you. {} wait on claude.ai.",
            group_digits(b.totals.away)
        );
    }
    format!(
        "No match for “{text}” in {} items.",
        group_digits(b.totals.all)
    )
}

/// The head notes of a source that is stale or failing (§17 row 30): `cloud: last ok 6m ago
/// — {reason}`, `github: last ok 4m ago — {error}`; the reason is the one the source gave
/// ([`super::clear::failed_reason`]), none when it only is old. A source never checked has
/// no "last ok" and no note here (the Line's chip says so).
fn source_notes(st: &UiState, now: i64) -> Vec<String> {
    let a = &st.source_as_of;
    [("cloud", a.cloud), ("github", a.github)]
        .into_iter()
        .filter_map(|(name, at)| {
            let why = super::clear::failed_reason(st, name);
            let old = at.is_some_and(|t| now - t > super::line::STALE_SECS);
            if !old && why.is_none() {
                return None;
            }
            let mut s = format!("{name}: last ok {} ago", age_text(at?, now));
            if let Some(w) = why {
                s.push_str(&format!(" — {w}"));
            }
            Some(s)
        })
        .collect()
}

/// What fills an empty lens (§17 row 28), after "{Lens} is empty.".
fn fills(l: LensId) -> &'static str {
    match l {
        LensId::Queue => "What waits for you is listed here.",
        LensId::Sessions => "A session you start or one Neil finds on claude.ai is listed here.",
        LensId::PullRequests => "Pull requests you review, approve or have ready are listed here.",
        LensId::Workflows => "Runs of your workflows are listed here.",
        LensId::Feed => "What changed since you last looked is listed here.",
        LensId::Ledger => "Usage and limits are listed here.",
        LensId::Diary => "What Neil did and what you decided is listed here.",
        LensId::Settings => "Settings are listed here.",
        LensId::Artifacts => "Files that sessions made are listed here.",
        LensId::Notices => "What Neil told you is listed here.",
        LensId::AllowRules => "Suggested and allowed rules are listed here.",
        LensId::ReviewQueue => "Pull requests that wait for a review step are listed here.",
    }
}

/// The lens as drawn (module doc). `now` is the 10 s clock (`stage::age::AgeClock`);
/// `compact` is the width class in which a hosted row gains its last output line. The
/// cost is the rows of the page; the rows of the list are the kept ones ([`refresh`]).
pub fn lens_vm(st: &UiState, lens: LensId, ctx: &ReduceCtx, now: i64, compact: bool) -> LensVm {
    lens_vm_with(st, lens, ctx, now, compact, &PeekSrc::default())
}

/// [`lens_vm`] with what the window loaded for the session of the selected row (the
/// detail, Changed, the checks), off the reducer: the blocks of the peek and the foot
/// that need it. Without it they are absent, never a placeholder (§9.1).
pub fn lens_vm_with(
    st: &UiState,
    lens: LensId,
    ctx: &ReduceCtx,
    now: i64,
    compact: bool,
    src: &PeekSrc,
) -> LensVm {
    let b = built(st, lens);
    let s = state(st, lens);
    let s_ref = s;
    let (offset, p) = paging(st, lens);
    let win = view::lens_window(&b.lines, offset, p.height, p.cols);
    let selected = selected_at(st, lens, &b.rows);
    let continued = (win.continued.iter())
        .map(|h| match h.map(|i| &b.rows[i]) {
            Some(LensRow::Head { name }) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let mut head = head(st, lens, &b, now);
    head.stale.splice(0..0, source_notes(st, now));
    head.strip = strip_of(st, lens, super::cloud_pane::offset(ctx));
    if lens == LensId::Sessions {
        head.scope = crate::profiles::scope_hidden_line(st.scope_hidden).unwrap_or_default();
    }
    if !b.rows.is_empty() {
        // The page of the offset, of the pages counted from row 0.
        let page = b.pages.partition_point(|start| *start <= offset).max(1);
        let (from, to) = (group_digits(offset + 1), group_digits(win.end));
        head.rows = format!("rows {from}–{to} of {}", group_digits(b.rows.len()));
        head.page = format!("page {page} of {}", b.pages.len().max(page));
    }
    let on_page = win.cols.iter().flat_map(|c| c.clone());
    let cx = RowCx::new(st, s, ctx, &b, (now, compact), on_page);
    let mut columns: Vec<Vec<LensRowVm>> = (win.cols.into_iter())
        .map(|col| {
            col.map(|i| LensRowVm {
                selected: selected == Some(i),
                ..cx.row(i)
            })
            .collect()
        })
        .collect();
    title_cells(&mut columns, p.col_w);
    let in_focus = lens_in_focus(st) == Some(lens);
    let selected_id = selected.and_then(|i| b.rows[i].id());
    // The side peek, or the foot of a list in one column with no room for it (§9.3
    // "Compact and a lens in a pane").
    let side = match p.peek {
        Peek::Side(w) if !compact => Some(w),
        _ => None,
    };
    let peek_of = |id: &RowId| {
        let lines = super::peek::lines_that_fit(p.height / LENS_LINE_PX);
        peek_vm(st, lens, ctx, now, id, src, lines)
    };
    let mut peek = None;
    let mut foot = None;
    if let Some(id) = selected_id.as_ref() {
        match side {
            Some(w) => {
                // With marks set the peek is the table of the marked sessions (§9.4).
                let marks = s.map(|s| &s.marks).filter(|m| !m.is_empty());
                peek = match marks {
                    Some(m) => Some(super::peek::marks_vm(st, m, Some(id.clone()), now)),
                    None => peek_of(id),
                }
                .map(|mut p| {
                    p.two_columns = w >= super::peek::TWO_COLUMNS_FROM;
                    p
                });
            }
            None => foot = super::peek::foot_vm(st, lens, ctx, now, id, src),
        }
    }
    let filter_text = b.filter.trim();
    let empty = match (b.rows.is_empty(), filter_text.is_empty()) {
        _ if lens == LensId::Queue => queue_empty(st, &b, now),
        (false, _) => String::new(),
        // §17 row 29.
        (true, false) => format!(
            "No match for “{filter_text}” in {} sessions.",
            group_digits(b.totals.all)
        ),
        // §17 row 28.
        (true, true) => match lens {
            LensId::Sessions => "Sessions is empty. A session you start or one Neil finds \
                                 on claude.ai is listed here."
                .into(),
            l => format!("{} is empty. {}", title(l), fills(l)),
        },
    };
    // §17 row 29a: nothing asks and nothing is stuck. One dim line where Needs you is.
    let needs_none = lens == LensId::Sessions
        && !b.rows.is_empty()
        && filter_text.is_empty()
        && !matches!(b.rows.first(), Some(LensRow::Head { name }) if name == NEEDS_YOU);
    let (lock, confirm) = layers(st, lens, ctx);
    LensVm {
        head,
        filter: LensFilter {
            text: b.filter.clone(),
            open: in_focus && st.stage_vm.layer == Some(Layer::Find),
            words: match lens {
                LensId::Sessions => &FILTER_WORDS,
                LensId::Queue => &QUEUE_FILTER_WORDS,
                _ => &[],
            },
        },
        sort: s.map_or(Sort::default(), |s| s.sort),
        layout: layout_in(st, s_ref),
        table: match (lens, layout_in(st, s_ref)) {
            (LensId::Queue, _) => QUEUE_COLUMNS.to_vec(),
            (_, Layout::Table) => TABLE_COLUMNS.to_vec(),
            _ => vec![],
        },
        queue_cols: lens == LensId::Queue,
        queue_keep: queue_keep(p.col_w),
        columns,
        continued,
        col_w: p.col_w,
        peek_w: match p.peek {
            Peek::Side(w) => w,
            Peek::Foot => 0,
        },
        offset,
        rows: b.rows.len(),
        marked: s.map_or(0, |s| s.marks.len()),
        actions: actions(st, lens, &b, ctx, {
            let peek_w = match p.peek {
                Peek::Side(w) => w,
                Peek::Foot => 0,
            };
            (p.cols as u32 * p.col_w + peek_w) as f32
        }),
        selected: selected_id,
        peek,
        foot,
        empty,
        needs_none: if needs_none { NOTHING_NEEDS_YOU } else { "" },
        lock,
        confirm,
    }
}
