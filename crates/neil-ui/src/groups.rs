//! User groups in the rail: prompts, "Move to group…", keyboard reorder and the rail's own
//! pointer drag (`docs/design/sidebar.md` 3.1–3.3). Pure reducer helpers; the app executes the
//! `Cmd::Group` they return off the UI thread.

use crate::{
    actions::Cmd,
    lineedit::LineEdit,
    model::{Confirm, ConfirmKind, Drag, DropTarget, GroupTarget, Mode, Toast, UiState},
};
use neil_board::{GroupNode, user_key};
use neil_core::SessionId;
use neil_orchestrator::GroupEdit;

/// A choice of "Move to group…".
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Dest {
    Group(i64),
    New,
    NoGroup,
}

pub(crate) fn warn(st: &mut UiState, m: &str) -> Vec<Cmd> {
    st.toast = Some(Toast::warn(m));
    vec![]
}

pub(crate) fn user_groups(st: &UiState) -> Vec<&GroupNode> {
    st.all.groups.iter().filter(|g| g.user.is_some()).collect()
}

/// The user group a session sits in and its place among the group's roots.
pub(crate) fn place(st: &UiState, id: &SessionId) -> Option<(i64, usize)> {
    user_groups(st).into_iter().find_map(|g| {
        let i = g.roots.iter().position(|r| crate::view::holds(r, id))?;
        Some((g.user?, i))
    })
}

fn group_title(st: &UiState, gid: i64) -> String {
    user_groups(st)
        .into_iter()
        .find(|g| g.user == Some(gid))
        .map(|g| g.title.clone())
        .unwrap_or_default()
}

/// The marked sessions, or the selected one.
fn targets(st: &UiState) -> Vec<SessionId> {
    if st.marked.is_empty() {
        st.selected.iter().cloned().collect()
    } else {
        st.marked.iter().cloned().collect()
    }
}

fn open_name(st: &mut UiState, target: GroupTarget, text: &str) -> Vec<Cmd> {
    let mut buf = LineEdit::with_text(text, false);
    buf.max_chars = Some(GroupEdit::MAX_TITLE_CHARS);
    st.mode = Mode::GroupName { buf, target };
    vec![]
}

pub(crate) fn new_group(st: &mut UiState) -> Vec<Cmd> {
    let ids = targets(st);
    if ids.is_empty() {
        return warn(st, "No session selected");
    }
    open_name(st, GroupTarget::New(ids), "")
}

pub(crate) fn rename(st: &mut UiState) -> Vec<Cmd> {
    let Some((gid, _)) = st.selected.as_ref().and_then(|id| place(st, id)) else {
        return warn(st, "The session is not in a group");
    };
    let t = group_title(st, gid);
    open_name(st, GroupTarget::Rename(gid), &t)
}

pub(crate) fn delete(st: &mut UiState) -> Vec<Cmd> {
    let Some(id) = st.selected.clone() else {
        return warn(st, "No session selected");
    };
    if place(st, &id).is_none() {
        return warn(st, "The session is not in a group");
    }
    st.mode = Mode::Confirm(Confirm {
        kind: ConfirmKind::DeleteGroup,
        id,
        ids: vec![],
    });
    vec![]
}

pub(crate) fn confirm_delete(st: &mut UiState, id: &SessionId) -> Vec<Cmd> {
    match place(st, id) {
        Some((gid, _)) => vec![Cmd::Group(GroupEdit::Delete { id: gid })],
        None => warn(st, "The group is gone already"),
    }
}

/// Submit of the title prompt.
pub(crate) fn submit_name(st: &mut UiState, buf: LineEdit, target: GroupTarget) -> Vec<Cmd> {
    let title = buf.as_str().trim().to_string();
    if title.is_empty() {
        st.mode = Mode::GroupName { buf, target };
        return warn(st, "Type a name for the group");
    }
    vec![Cmd::Group(match target {
        GroupTarget::New(sessions) => GroupEdit::Create {
            title,
            sessions,
            auto: false,
        },
        GroupTarget::Rename(id) => GroupEdit::Rename { id, title },
    })]
}

/// The list of "Move to group…": every user group, then a new one, then none.
pub fn move_dests(st: &UiState) -> Vec<(String, Dest)> {
    let mut v: Vec<(String, Dest)> = user_groups(st)
        .into_iter()
        .filter_map(|g| Some((format!("Move to: {}", g.title), Dest::Group(g.user?))))
        .collect();
    v.push(("Move to: New group…".into(), Dest::New));
    v.push(("Move to: No group".into(), Dest::NoGroup));
    v
}

pub(crate) fn move_to(st: &mut UiState) -> Vec<Cmd> {
    let ids = targets(st);
    if ids.is_empty() {
        return warn(st, "No session selected");
    }
    st.mode = Mode::MoveTo { ids };
    st.choice = 0;
    vec![]
}

pub(crate) fn submit_move_to(st: &mut UiState, ids: Vec<SessionId>) -> Vec<Cmd> {
    let dests = move_dests(st);
    let Some((_, d)) = dests.get(st.choice.min(dests.len().saturating_sub(1))) else {
        return vec![];
    };
    st.choice = 0;
    match d {
        Dest::New => open_name(st, GroupTarget::New(ids), ""),
        Dest::Group(g) => vec![Cmd::Group(GroupEdit::Assign {
            sessions: ids,
            group: Some(*g),
            at: None,
        })],
        Dest::NoGroup => vec![Cmd::Group(GroupEdit::Assign {
            sessions: ids,
            group: None,
            at: None,
        })],
    }
}

/// `Alt+↑/↓`: one place inside the user group, or the folded group itself.
pub(crate) fn step(st: &mut UiState, delta: i64) -> Vec<Cmd> {
    let Some(id) = st.selected.clone() else {
        return warn(st, "No session selected");
    };
    let Some((gid, i)) = place(st, &id) else {
        return warn(st, "Put it in a group first (Shift+G)");
    };
    let groups = user_groups(st);
    if st.collapsed.contains(&user_key(gid)) {
        let k = groups.iter().position(|g| g.user == Some(gid)).unwrap_or(0) as i64;
        let to = k + delta;
        if to < 0 || to >= groups.len() as i64 {
            return vec![];
        }
        return vec![Cmd::Group(GroupEdit::Move {
            id: gid,
            to: to as usize,
        })];
    }
    let len = groups
        .iter()
        .find(|g| g.user == Some(gid))
        .map_or(0, |g| g.roots.len()) as i64;
    let to = i as i64 + delta;
    if to < 0 || to >= len {
        return vec![];
    }
    vec![Cmd::Group(GroupEdit::Assign {
        sessions: vec![id],
        group: Some(gid),
        at: Some(to as usize),
    })]
}

/// `ToggleGroup` of a user group key also stores the fold.
pub(crate) fn stored_fold(key: &str, now_collapsed: bool) -> Vec<Cmd> {
    match key.strip_prefix("u:").and_then(|n| n.parse::<i64>().ok()) {
        Some(id) => vec![Cmd::Group(GroupEdit::Collapse {
            id,
            on: now_collapsed,
        })],
        None => vec![],
    }
}

// --- drag and drop

/// Status groups are not drop targets: dragging is for the repo mode only.
fn status_mode(st: &UiState) -> bool {
    st.relevance.is_some() && st.group_by == crate::rail::GroupBy::Status
}

pub(crate) fn arm(st: &mut UiState, id: SessionId) {
    if !matches!(st.mode, Mode::Normal) || status_mode(st) {
        return;
    }
    let ids = if st.marked.contains(&id) {
        st.marked.iter().cloned().collect()
    } else {
        vec![id]
    };
    st.drag = Some(Drag {
        ids,
        header: None,
        over: None,
        started: false,
    });
}

pub(crate) fn arm_group(st: &mut UiState, key: String) {
    if matches!(st.mode, Mode::Normal) && key.starts_with("u:") && !status_mode(st) {
        st.drag = Some(Drag {
            ids: vec![],
            header: Some(key),
            over: None,
            started: false,
        });
    }
}

pub(crate) fn over(st: &mut UiState, t: DropTarget) {
    if let Some(d) = st.drag.as_mut() {
        d.started = true;
        d.over = Some(t);
    }
}

pub(crate) fn cancel(st: &mut UiState) {
    st.drag = None;
}

/// Release: a started drag becomes one edit; an unstarted one was a click.
pub(crate) fn drop_it(st: &mut UiState) -> Vec<Cmd> {
    let Some(d) = st.drag.take() else {
        return vec![];
    };
    let (true, Some(over)) = (d.started, d.over) else {
        return vec![];
    };
    if let Some(key) = d.header {
        let DropTarget::Header(to) = over else {
            return vec![];
        };
        let groups = user_groups(st);
        let (Some(from), Some(at)) = (
            groups.iter().position(|g| g.key == key),
            groups.iter().position(|g| g.key == to),
        ) else {
            return vec![];
        };
        let gid = groups[from].user;
        return match gid {
            Some(id) if from != at => vec![Cmd::Group(GroupEdit::Move { id, to: at })],
            _ => vec![],
        };
    }
    let any_grouped = d.ids.iter().any(|i| place(st, i).is_some());
    let ungroup = |any: bool, ids: Vec<SessionId>| {
        if any {
            vec![Cmd::Group(GroupEdit::Assign {
                sessions: ids,
                group: None,
                at: None,
            })]
        } else {
            vec![]
        }
    };
    match over {
        DropTarget::Header(key) => match key.strip_prefix("u:").and_then(|n| n.parse().ok()) {
            Some(g) => vec![Cmd::Group(GroupEdit::Assign {
                sessions: d.ids,
                group: Some(g),
                at: None,
            })],
            None if key == crate::view::ARCHIVED_KEY => vec![],
            None => ungroup(any_grouped, d.ids),
        },
        DropTarget::Before(row) => match place(st, &row) {
            Some((g, i)) => {
                // `at` counts the group without the moved sessions.
                let at = user_groups(st)
                    .into_iter()
                    .find(|x| x.user == Some(g))
                    .map_or(i, |x| {
                        x.roots[..i]
                            .iter()
                            .filter(|r| !d.ids.iter().any(|m| crate::view::holds(r, m)))
                            .count()
                    });
                vec![Cmd::Group(GroupEdit::Assign {
                    sessions: d.ids,
                    group: Some(g),
                    at: Some(at),
                })]
            }
            None => ungroup(any_grouped, d.ids),
        },
    }
}

/// Mark the dragged rows and the drop target on the rail rows.
pub(crate) fn mark_rows(st: &UiState, rows: &mut [crate::view::FleetRow]) {
    let Some(d) = st.drag.as_ref().filter(|d| d.started) else {
        return;
    };
    for r in rows.iter_mut() {
        match &r.id {
            Some(id) => {
                r.dragging = d.ids.contains(id);
                if d.over == Some(DropTarget::Before(id.clone())) {
                    r.drop = "drop-before";
                }
            }
            None if r.leaf.is_none() => {
                r.dragging = d.header.as_deref() == Some(r.key.as_str());
                if d.over == Some(DropTarget::Header(r.key.clone())) {
                    r.drop = "drop-into";
                }
            }
            // A subagent leaf drags (and drops) as the session it runs under.
            None => {
                if let Some(l) = &r.leaf {
                    r.dragging = d.ids.contains(&l.owner);
                    if d.over == Some(DropTarget::Before(l.owner.clone())) {
                        r.drop = "drop-before";
                    }
                }
            }
        }
    }
}
