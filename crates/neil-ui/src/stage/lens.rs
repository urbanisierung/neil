//! The state of a lens and its keys (stage-spec §9.1, §9.3, §9.4, §12.4; PLAN phase 10).
//! Reducer part only: rows, the selection, marks, bulk acts. Nothing here has an outside
//! effect but through a confirm ([`Confirm::ArchiveRows`], `Ctrl+Enter`).
//!
//! **Rows** ([`rows`]). Task 10.1 lists the least that the keys need; task 10.3 builds
//! `LensVm` over the rows of `rail.rs` (groups, stable order, filter, sort) and replaces
//! the body of [`rows`], not its shape:
//! - Sessions lens: by repository. A head per repository; the sessions of it that ask
//!   or are stuck are one fold line ("in the queue", `l` unfolds); then the others.
//!   Archived sessions are not listed.
//! - Queue lens: the queue in rank order.
//! - Every other lens: no rows yet (phase 11).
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
//! - **A row of a session with `stream: none`** offers no action that needs a stream or
//!   a send route ([`offered`], I19, registry test 8): `t` and `Alt+Enter` do nothing on
//!   it. On a hosted row `Alt+Enter` opens the row; the keyboard goes to its terminal
//!   with the pane frame (task 7.4), never here (I11).
//! - **Marks stay** when the lens is left and opened again; they are drawn, and `Esc`
//!   clears them. A marked row that is gone at the act is left out.
//! - **A bulk snooze** on rows of which some were snoozed already: `Ctrl+Z` takes the
//!   snooze off all of them (one entry holds one earlier time, a bulk entry none).
use super::{
    ActKind, Confirm, DotRow, LensId, ObjectRef, StageAction, act, answer, keys::Scope,
    queue::ItemKind, reach, recover,
};
use crate::{
    Cmd, ReduceCtx, UiState,
    bulk::Batch,
    view::{self, LENS_HEAD, LENS_LINE_PX, LensWindow},
};
use neil_core::SessionId;
use neil_orchestrator::OverlayEdit;
use std::collections::BTreeSet;

/// One line of a lens, in the order drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LensRow {
    /// A group head (Sessions lens: a repository). Never selected.
    Head { name: String },
    /// A fold line: `ids` are its rows, which follow it when `open`.
    Fold {
        /// Stable for the run: the selection and the fold state are kept by it.
        key: String,
        ids: Vec<SessionId>,
        open: bool,
    },
    /// A row that opens on the stage.
    Object(ObjectRef),
}

/// What names a row that can be selected.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowId {
    Object(ObjectRef),
    Fold(String),
}

impl LensRow {
    /// The row as a selection; a head has none.
    pub fn id(&self) -> Option<RowId> {
        match self {
            LensRow::Head { .. } => None,
            LensRow::Fold { key, .. } => Some(RowId::Fold(key.clone())),
            LensRow::Object(o) => Some(RowId::Object(o.clone())),
        }
    }

    /// The session of a session row.
    pub fn session(&self) -> Option<&SessionId> {
        match self {
            LensRow::Object(ObjectRef::Session(id)) => Some(id),
            _ => None,
        }
    }
}

/// The room of the list of a lens: the height of a column in px and the columns. The
/// window sets it ([`set_page`]); before that it is the page of §9.3, 4 columns of 40
/// lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub height: u32,
    pub cols: usize,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            height: 40 * LENS_LINE_PX,
            cols: 4,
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
    /// Fold lines that are unfolded (`l`).
    pub unfolded: BTreeSet<String>,
    /// The row `Enter` opened last: `Esc` from it keeps the selection (§9.1).
    pub opened: Option<ObjectRef>,
    /// The one paging offset (§9.1): the first row drawn (`view::lens_window`).
    pub offset: usize,
    /// The room the offset pages by.
    pub page: Page,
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
        v.push((lens, LensState::default()));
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

/// The rows of `lens` (module doc). Made on a key and for a draw from the last board
/// read; nothing is read here.
pub fn rows(st: &UiState, lens: LensId) -> Vec<LensRow> {
    match lens {
        LensId::Sessions => session_rows(st, state(st, lens)),
        LensId::Queue => (st.stage.queue.items.iter())
            .filter_map(|i| ObjectRef::of_item(&i.key))
            .map(LensRow::Object)
            .collect(),
        _ => vec![],
    }
}

fn session_rows(st: &UiState, state: Option<&LensState>) -> Vec<LensRow> {
    let queued: BTreeSet<&str> = (st.stage.queue.items.iter())
        .filter(|i| matches!(i.kind, ItemKind::Ask | ItemKind::Stuck))
        .map(|i| i.key.id.as_str())
        .collect();
    // Stable order: repository, then title, then id.
    let mut all: Vec<_> = (st.rail.iter()).filter(|(_, f)| !f.archived).collect();
    all.sort_by(|a, b| (&a.1.repo, &a.1.title, a.0).cmp(&(&b.1.repo, &b.1.title, b.0)));
    let mut out = vec![];
    for group in all.chunk_by(|a, b| a.1.repo == b.1.repo) {
        let repo = &group[0].1.repo;
        out.push(LensRow::Head { name: repo.clone() });
        let (asks, rest): (Vec<_>, Vec<_>) =
            (group.iter().copied()).partition(|(id, _)| queued.contains(id.as_str()));
        let session = |r: &(&SessionId, &crate::rail::Fact)| ObjectRef::Session(r.0.clone());
        if !asks.is_empty() {
            let key = format!("{repo}/queue");
            let open = state.is_some_and(|s| s.unfolded.contains(&key));
            out.push(LensRow::Fold {
                key,
                ids: asks.iter().map(|(id, _)| (*id).clone()).collect(),
                open,
            });
            if open {
                out.extend(asks.iter().map(session).map(LensRow::Object));
            }
        }
        out.extend(rest.iter().map(session).map(LensRow::Object));
    }
    out
}

/// §9.1: the first row that is not a group head or a fold line.
pub fn first(rows: &[LensRow]) -> Option<RowId> {
    (rows.iter())
        .find(|r| matches!(r, LensRow::Object(_)))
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

/// The selected row of `lens`.
pub fn selected(st: &UiState, lens: LensId) -> Option<RowId> {
    let rows = rows(st, lens);
    selected_at(st, lens, &rows).and_then(|i| rows[i].id())
}

/// The lens was opened by its `Alt` key, the menu or `Enter` on its name: the selection
/// starts at the first row (§9.1).
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    // A lens that was never used has no state: it is at its first row.
    if let Some(s) = used_mut(st, lens) {
        s.selected = None;
        s.opened = None;
        s.offset = 0;
    }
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

/// `Esc` in a lens with marks clears the marks (§9.4). Returns whether there were any.
pub(super) fn clear_marks(st: &mut UiState) -> bool {
    let Some(lens) = lens_in_focus(st).filter(|_| has_marks(st)) else {
        return false;
    };
    state_mut(st, lens).marks.clear();
    true
}

/// Whether `a` is offered for an object with this reach (I19, registry test 8): an
/// object with `stream: none` offers no action that needs a stream or a send route, and
/// none that gives the keyboard to a terminal.
pub fn offered(a: &StageAction, r: reach::Reach) -> bool {
    r.hosted() || !(a.needs.stream || a.needs.send || a.terminal_focus)
}

fn reach_of(st: &UiState, id: &SessionId, ctx: &ReduceCtx) -> Option<reach::Reach> {
    (ctx.view)(id).map(|v| reach::reach(&v, st.attach_unavailable.contains(&v.profile)))
}

/// The marked rows that are still rows of the lens, in the order drawn.
pub fn marked(st: &UiState, lens: LensId) -> Vec<SessionId> {
    let Some(s) = state(st, lens).filter(|s| !s.marks.is_empty()) else {
        return vec![];
    };
    let mut out: Vec<SessionId> = vec![];
    for r in rows(st, lens) {
        let ids = match &r {
            LensRow::Fold { ids, .. } => ids.as_slice(),
            LensRow::Object(ObjectRef::Session(id)) => std::slice::from_ref(id),
            _ => &[],
        };
        for id in ids {
            if s.marks.contains(id) && !out.contains(id) {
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
    let ids = marked(st, lens);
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

/// `Ctrl+Enter` in [`Confirm::ArchiveRows`]: the rows are archived in Neil (nothing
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

/// The lines of `rows` for `view::lens_window`: every row is one 24 px line (§9.1); a
/// group head carries [`LENS_HEAD`].
pub fn lines(rows: &[LensRow]) -> Vec<u8> {
    (rows.iter())
        .map(|r| match r {
            LensRow::Head { .. } => 1 | LENS_HEAD,
            _ => 1,
        })
        .collect()
}

fn paging(st: &UiState, lens: LensId) -> (usize, Page) {
    state(st, lens).map_or((0, Page::default()), |s| (s.offset, s.page))
}

/// The page of `lens` as drawn: the rows of each column.
pub fn window(st: &UiState, lens: LensId) -> LensWindow {
    let (offset, p) = paging(st, lens);
    view::lens_window(&lines(&rows(st, lens)), offset, p.height, p.cols)
}

/// The window found room for `cols` columns of `height` px. The offset moves only when
/// the selection is not on its page any more.
pub fn set_page(st: &mut UiState, lens: LensId, height: u32, cols: usize) {
    let page = Page { height, cols };
    if paging(st, lens).1 != page {
        state_mut(st, lens).page = page;
        show(st, lens);
    }
}

/// The selection drives the window (§9.1): after a key that moved the selection or
/// changed the rows, the offset is the one that shows the selected row. It stays while
/// the row is on its page. Never run for a frame.
fn show(st: &mut UiState, lens: LensId) {
    let rows = rows(st, lens);
    let (offset, p) = paging(st, lens);
    let at = selected_at(st, lens, &rows).unwrap_or(0);
    let to = view::lens_reveal(&lines(&rows), offset, at, p.height, p.cols);
    if to != offset {
        state_mut(st, lens).offset = to;
    }
}

/// `PgDn` / `PgUp`: the offset goes one page on or back and the selection to the first
/// row of that page that can be selected. On the last page `PgDn` selects the last row,
/// on the first page `PgUp` the first. A page back and a page on undo each other.
fn page(st: &mut UiState, lens: LensId, down: bool) {
    let rows = rows(st, lens);
    let lines = lines(&rows);
    let (offset, p) = paging(st, lens);
    let to = if down {
        view::lens_page_next(&lines, offset, p.height, p.cols)
    } else {
        view::lens_page_back(&lines, offset, p.height, p.cols)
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

/// Moves the selection by `by` rows that can be selected (`isize::MAX`: the last row);
/// it stays at an end. Returns the row left and the row reached.
fn step(st: &mut UiState, lens: LensId, by: isize) -> Option<(LensRow, LensRow)> {
    let rows = rows(st, lens);
    let stops: Vec<usize> = (0..rows.len())
        .filter(|i| rows[*i].id().is_some())
        .collect();
    let at = selected_at(st, lens, &rows)?;
    let pos = stops.iter().position(|i| *i == at)?;
    let to = stops[pos.saturating_add_signed(by).min(stops.len() - 1)];
    state_mut(st, lens).selected = rows[to].id();
    show(st, lens);
    Some((rows[at].clone(), rows[to].clone()))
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
    let is = |a: &StageAction| action == a;
    let rows = rows(st, lens);
    let row = selected_at(st, lens, &rows).map(|i| rows[i].clone());
    let session = row.as_ref().and_then(LensRow::session).cloned();
    if is(&act::ROW_DOWN) {
        step(st, lens, 1);
    } else if is(&act::ROW_UP) {
        step(st, lens, -1);
    } else if is(&act::ROW_END) {
        step(st, lens, isize::MAX);
    } else if is(&act::PAGE_DOWN) || is(&act::PAGE_UP) {
        page(st, lens, is(&act::PAGE_DOWN));
    } else if is(&act::FOLD) || is(&act::UNFOLD) {
        if let Some(LensRow::Fold { key, .. }) = row {
            let s = state_mut(st, lens);
            if is(&act::UNFOLD) {
                s.unfolded.insert(key);
            } else {
                s.unfolded.remove(&key);
            }
            show(st, lens);
        }
    } else if is(&act::MARK) {
        let ids = match row {
            Some(LensRow::Fold { ids, .. }) => ids,
            _ => session.into_iter().collect(),
        };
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
    } else if is(&act::ROW_OPEN) || is(&act::GO_TYPE) {
        let Some(LensRow::Object(o)) = row else {
            return Some(vec![]);
        };
        // I19: no "go type in it" on a row with no stream.
        let can = match &session {
            Some(id) => reach_of(st, id, ctx).is_some_and(|r| offered(action, r)),
            None => is(&act::ROW_OPEN),
        };
        if can {
            let s = state_mut(st, lens);
            s.selected = Some(RowId::Object(o.clone()));
            s.opened = Some(o.clone());
            super::open(st, o);
        }
    } else if is(&act::ARCHIVE) || is(&act::ARCHIVE_MARKED) {
        // §10: `a` only opens its confirm, with the rows it is about.
        let ids = if is(&act::ARCHIVE_MARKED) {
            marked(st, lens)
        } else {
            session.into_iter().collect()
        };
        if archive_offered(&ids, ctx)
            && let Some(p) = st.stage_vm.pane_mut()
        {
            p.input.confirm = Some(Confirm::ArchiveRows(ids));
        }
    } else {
        let done = BULK.iter().find(|b| b.0 == action).map(|b| b.1)?;
        // No marks (§12.4): snooze, pin, mute the row. The row stays until the next
        // board read; nothing advances in a lens.
        let Some(id) = session else {
            return Some(vec![]);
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
