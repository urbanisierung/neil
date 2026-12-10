//! The own groups of the Sessions lens (stage-spec §9.3 "Own groups", §12.4; B49):
//! `Shift+G` new group or move to group (a group picker), `Ctrl+N` new group from the
//! marks (a title field), `F2` rename the own group under the selection (a title field),
//! `Alt+J` `Alt+K` move that group down / up one place.
//!
//! Nothing here is new state of the groups: the groups are the board's
//! (`UiState::all.groups`, the ones with a `user` id), and each key returns the
//! `Cmd::Group` of the classic rail ([`crate::groups`]), which the app runs off the UI
//! thread and stores in Neil's own database. The next board read shows the change.
//!
//! The picker and the field are layers ([`Layer::GroupPick`], [`Layer::GroupName`]) with
//! their state in `StageVm::group` ([`Draft`]). Both are modal and inside Neil:
//! - **The picker** lists the own groups in the person's order, then "new group…". It
//!   opens with no row chosen; `Up` `Down` choose; `Enter` acts only on a chosen row and
//!   only directly after `Up` or `Down` (the rule of the profile list and the `.` list);
//!   `Esc` closes it and changes nothing. A group moves the sessions into it; "new group…"
//!   opens the title field for them.
//! - **The title field** has the keys of the note field (§12.5): text, `Enter` save,
//!   `Ctrl+Z` undo, `Esc` cancel. An empty title is refused and the field stays open.
//!
//! Readings:
//! - **What moves**: the marked rows, else the sessions of the selected row (a title row,
//!   a fold: all its sessions). The marks are used up by a move or a new group.
//! - **The own group under the selection** is the own group of the selected row's first
//!   session. `F2`, `Alt+J` and `Alt+K` on a row in no own group say so and do nothing.
//! - **The order keys stay in bounds**: `Alt+K` on the first group and `Alt+J` on the
//!   last do nothing.
//! - **Every other key is used up** while the picker or the field is open (`Ctrl+Shift+P`
//!   excepted, as in every layer): nothing behind them acts.
use super::{Layer, Press, keys::StageAction, keys::act, lens};
use crate::{Cmd, UiState, groups::warn, lineedit::LineEdit, model::GroupTarget};
use neil_core::SessionId;
use neil_orchestrator::GroupEdit;

/// What the open picker or title field is about (`StageVm::group`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Draft {
    /// The group picker: the sessions it moves.
    Pick(Vec<SessionId>),
    /// The title field: a new group for these sessions, or the new title of a group.
    Name { target: GroupTarget, edit: LineEdit },
}

/// One row of the picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PickRow {
    pub label: String,
    /// The own group; `None` is "new group…".
    pub group: Option<i64>,
    /// Every session that moves is in this group already.
    pub current: bool,
}

/// The words of the last row of the picker.
pub const NEW_GROUP: &str = "new group…";

/// The five keys of this module.
pub fn is_key(a: &StageAction) -> bool {
    [
        &act::GROUP_MOVE_TO,
        &act::GROUP_NEW,
        &act::GROUP_RENAME,
        &act::GROUP_DOWN,
        &act::GROUP_UP,
    ]
    .into_iter()
    .any(|x| x == a)
}

/// The own groups, in the person's order: (id, title).
fn own(st: &UiState) -> Vec<(i64, &str)> {
    crate::groups::user_groups(st)
        .into_iter()
        .filter_map(|g| Some((g.user?, g.title.as_str())))
        .collect()
}

/// The own group of `id`, if it is in one.
fn group_of(st: &UiState, id: &SessionId) -> Option<i64> {
    crate::groups::place(st, id).map(|(g, _)| g)
}

/// Every session of `ids` (one at least) is in the own group `g` already.
fn all_in(st: &UiState, ids: &[SessionId], g: i64) -> bool {
    !ids.is_empty() && ids.iter().all(|id| group_of(st, id) == Some(g))
}

/// The rows of the open picker; empty when none is open.
pub fn rows(st: &UiState) -> Vec<PickRow> {
    let Some(Draft::Pick(ids)) = &st.stage_vm.group else {
        return vec![];
    };
    let mut out: Vec<PickRow> = (own(st).into_iter())
        .map(|(g, title)| PickRow {
            label: title.to_string(),
            group: Some(g),
            current: all_in(st, ids, g),
        })
        .collect();
    out.push(PickRow {
        label: NEW_GROUP.into(),
        group: None,
        current: false,
    });
    out
}

fn open_name(st: &mut UiState, target: GroupTarget, text: &str) {
    let mut edit = LineEdit::with_text(text, false);
    edit.max_chars = Some(GroupEdit::MAX_TITLE_CHARS);
    st.stage_vm.group = Some(Draft::Name { target, edit });
    st.stage_vm.layer = Some(Layer::GroupName);
}

fn close(st: &mut UiState) {
    st.stage_vm.group = None;
    st.stage_vm.layer = None;
    st.stage_vm.dot_row = None;
    st.stage_vm.dot_armed = false;
}

/// A key of this module in the Sessions lens. `marks`: the marked rows; `row`: the
/// sessions of the selected row (its first one names the own group under it).
pub(super) fn key(
    st: &mut UiState,
    action: &StageAction,
    marks: Vec<SessionId>,
    row: Vec<SessionId>,
) -> Vec<Cmd> {
    let is = |a: &StageAction| action == a;
    let first = row.first().cloned();
    let ids = if marks.is_empty() { row } else { marks };
    let new = is(&act::GROUP_NEW);
    if new || is(&act::GROUP_MOVE_TO) {
        if ids.is_empty() {
            return warn(st, "No session selected");
        }
        if new {
            open_name(st, GroupTarget::New(ids), "");
        } else {
            st.stage_vm.group = Some(Draft::Pick(ids));
            st.stage_vm.layer = Some(Layer::GroupPick);
            st.stage_vm.dot_row = None;
            st.stage_vm.dot_armed = false;
        }
        return vec![];
    }
    let Some(gid) = first.and_then(|id| group_of(st, &id)) else {
        return warn(st, "Not in an own group: shift+g puts it in one");
    };
    // `F2` rename; `Alt+J` down, `Alt+K` up: one place among the own groups, never out of
    // bounds.
    let groups = own(st);
    let Some(at) = groups.iter().position(|(g, _)| *g == gid) else {
        return vec![];
    };
    if is(&act::GROUP_RENAME) {
        let title = groups[at].1.to_string();
        open_name(st, GroupTarget::Rename(gid), &title);
        return vec![];
    }
    let to = if is(&act::GROUP_DOWN) {
        at + 1
    } else if let Some(to) = at.checked_sub(1) {
        to
    } else {
        return vec![];
    };
    if to >= groups.len() {
        return vec![];
    }
    vec![Cmd::Group(GroupEdit::Move { id: gid, to })]
}

/// A key while the picker or the title field has the keyboard. Every key is used up.
pub(super) fn layer_key(
    st: &mut UiState,
    layer: Layer,
    action: Option<&'static StageAction>,
    k: &Press,
) -> Vec<Cmd> {
    let is = |a: &StageAction| action.is_some_and(|x| x == a);
    if action.is_some_and(|a| k.repeat && !a.repeats()) {
        return vec![];
    }
    if is(&act::BACK) {
        // `Esc`: nothing changes.
        close(st);
        return vec![];
    }
    match layer {
        Layer::GroupPick if is(&act::DOT_UP) || is(&act::DOT_DOWN) => {
            // The own groups, then "new group…" ([`rows`]).
            let n = own(st).len() + 1;
            let vm = &mut st.stage_vm;
            let at = match (vm.dot_row, is(&act::DOT_UP)) {
                (None, true) => n - 1,
                (None, false) => 0,
                (Some(i), up) => i.saturating_add_signed(if up { -1 } else { 1 }).min(n - 1),
            };
            vm.dot_row = Some(at);
            vm.dot_armed = true;
            vec![]
        }
        Layer::GroupPick if is(&act::DOT_ENTER) => pick(st, k.dot_armed),
        Layer::GroupName => {
            let Some(Draft::Name { edit, .. }) = st.stage_vm.group.as_mut() else {
                close(st);
                return vec![];
            };
            // The keys of every field of Neil's own text (B53, [`super::text_field`]);
            // `Esc` was taken above.
            match super::text_field::step(edit, action, k) {
                super::text_field::Step::Save => save(st),
                _ => vec![],
            }
        }
        _ => vec![],
    }
}

/// `Enter` in the picker: only on a chosen row, only directly after `Up` or `Down`.
fn pick(st: &mut UiState, armed: bool) -> Vec<Cmd> {
    let (true, Some(i), Some(Draft::Pick(ids))) =
        (armed, st.stage_vm.dot_row, st.stage_vm.group.clone())
    else {
        return vec![];
    };
    // Row `i` of [`rows`]: an own group, or "new group…" after the last.
    let groups = own(st);
    if i > groups.len() {
        return vec![];
    }
    match groups.get(i).map(|(g, _)| *g) {
        None => {
            st.stage_vm.dot_row = None;
            st.stage_vm.dot_armed = false;
            open_name(st, GroupTarget::New(ids), "");
            vec![]
        }
        Some(g) => {
            let current = all_in(st, &ids, g);
            close(st);
            lens::clear_marks(st);
            if current {
                return vec![];
            }
            vec![Cmd::Group(GroupEdit::Assign {
                sessions: ids,
                group: Some(g),
                at: None,
            })]
        }
    }
}

/// `Enter` in the title field: an empty title is refused, the field stays open.
fn save(st: &mut UiState) -> Vec<Cmd> {
    let Some(Draft::Name { target, edit }) = st.stage_vm.group.clone() else {
        return vec![];
    };
    let title = edit.as_str().trim().to_string();
    if title.is_empty() {
        return warn(st, "Type a name for the group");
    }
    close(st);
    vec![Cmd::Group(match target {
        GroupTarget::New(sessions) => {
            lens::clear_marks(st);
            GroupEdit::Create {
                title,
                sessions,
                auto: false,
            }
        }
        GroupTarget::Rename(id) => {
            let old = (own(st).into_iter()).find(|(g, _)| *g == id);
            if old.is_some_and(|(_, t)| t == title) {
                return vec![];
            }
            GroupEdit::Rename { id, title }
        }
    })]
}
