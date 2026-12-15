//! User groups in the rail: prompts, "Move to group…", keyboard reorder, pointer drag.
mod common;
use common::*;
use neil_board::{BoardFilter, BoardInput, SessionView, UserGroup, build};
use neil_core::{Light, LightRank, SessionId};
use neil_orchestrator::GroupEdit;
use neil_runner::PtyGuard;
use neil_ui::{Action::*, DropTarget, actions::type_text, view::*, *};

fn guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|_| false,
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| None,
            now: 1000,
        }
    };
}

fn views() -> Vec<SessionView> {
    ["a", "b", "c", "d", "e"]
        .iter()
        .map(|i| view(i, Light::Green, "working", None))
        .collect()
}

fn groups(collapsed: bool) -> Vec<UserGroup> {
    vec![
        UserGroup {
            id: 1,
            title: "Epic".into(),
            collapsed,
            auto: false,
            members: vec![sid("a"), sid("b"), sid("c")],
        },
        UserGroup {
            id: 2,
            title: "Other".into(),
            ..Default::default()
        },
    ]
}

fn board_of(
    c: &neil_core::config::Config,
    v: &[SessionView],
    g: &[UserGroup],
) -> neil_board::Board {
    let rank = LightRank::default_rank();
    build(&BoardInput {
        cfg: c,
        user_groups: g,
        rank: &rank,
        sessions: v,
        now: 0,
        filter: BoardFilter::default(),
    })
}

fn state(v: &[SessionView]) -> UiState {
    let mut st = UiState::default();
    set_board(&mut st, board_of(&cfg(), v, &groups(false)));
    st
}

fn only(cmds: Vec<Cmd>) -> GroupEdit {
    assert_eq!(cmds.len(), 1, "{cmds:?}");
    match cmds.into_iter().next() {
        Some(Cmd::Group(e)) => e,
        c => panic!("not a group edit: {c:?}"),
    }
}

fn assign(ids: &[&str], group: Option<i64>, at: Option<usize>) -> GroupEdit {
    GroupEdit::Assign {
        sessions: ids.iter().map(|i| sid(i)).collect(),
        group,
        at,
    }
}

#[test]
fn new_group_prompts_for_a_title_then_creates_with_the_marked_sessions() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("d"));
    st.marked.insert(sid("d"));
    st.marked.insert(sid("e"));
    assert!(reduce(&mut st, GroupNew, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::GroupName { .. }));
    // an empty title is refused in words, the prompt stays
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::GroupName { .. }));
    type_text(&mut st, "Auth");
    let e = only(reduce(&mut st, Submit, &ctx!(c, v)));
    assert_eq!(
        e,
        GroupEdit::Create {
            title: "Auth".into(),
            sessions: vec![sid("d"), sid("e")],
            auto: false
        }
    );
}

#[test]
fn rename_is_prefilled_and_needs_a_group() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("d"));
    reduce(&mut st, GroupRename, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Normal), "d has no group");
    st.selected = Some(sid("b"));
    reduce(&mut st, GroupRename, &ctx!(c, v));
    type_text(&mut st, "!");
    let e = only(reduce(&mut st, Submit, &ctx!(c, v)));
    assert_eq!(
        e,
        GroupEdit::Rename {
            id: 1,
            title: "Epic!".into()
        }
    );
}

#[test]
fn delete_asks_first() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    assert!(reduce(&mut st, GroupDelete, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::Confirm(_)));
    assert_eq!(
        only(reduce(&mut st, Submit, &ctx!(c, v))),
        GroupEdit::Delete { id: 1 }
    );
}

#[test]
fn move_to_lists_groups_new_and_none() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("d"));
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    let labels: Vec<_> = groups::move_dests(&st).into_iter().map(|d| d.0).collect();
    assert_eq!(
        labels,
        [
            "Move to: Epic",
            "Move to: Other",
            "Move to: New group…",
            "Move to: No group"
        ]
    );
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    assert_eq!(
        only(reduce(&mut st, Submit, &ctx!(c, v))),
        assign(&["d"], Some(2), None)
    );
    // New group…: the title prompt follows
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    reduce(&mut st, ChoicePrev, &ctx!(c, v)); // wraps to "No group"
    assert_eq!(
        only(reduce(&mut st, Submit, &ctx!(c, v))),
        assign(&["d"], None, None)
    );
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    reduce(&mut st, ChoiceNext, &ctx!(c, v));
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::GroupName { .. }));
}

#[test]
fn clicking_a_move_to_row_moves_the_session() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("d"));
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    assert_eq!(
        only(reduce(
            &mut st,
            PickChoice("Move to: Other".into()),
            &ctx!(c, v)
        )),
        assign(&["d"], Some(2), None)
    );
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    assert_eq!(
        only(reduce(
            &mut st,
            PickChoice("Move to: No group".into()),
            &ctx!(c, v)
        )),
        assign(&["d"], None, None)
    );
    // An unknown row (stale click) does nothing and keeps the picker open.
    reduce(&mut st, GroupMoveTo, &ctx!(c, v));
    assert!(reduce(&mut st, PickChoice("nope".into()), &ctx!(c, v)).is_empty());
    assert!(matches!(st.mode, Mode::MoveTo { .. }));
}

#[test]
fn move_up_and_down_step_one_place() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    assert_eq!(
        only(reduce(&mut st, MoveUp, &ctx!(c, v))),
        assign(&["b"], Some(1), Some(0))
    );
    assert_eq!(
        only(reduce(&mut st, MoveDown, &ctx!(c, v))),
        assign(&["b"], Some(1), Some(2))
    );
    st.selected = Some(sid("a"));
    assert!(reduce(&mut st, MoveUp, &ctx!(c, v)).is_empty());
    st.selected = Some(sid("c"));
    assert!(reduce(&mut st, MoveDown, &ctx!(c, v)).is_empty());
    // a session in a config group: a hint, no edit
    st.selected = Some(sid("d"));
    assert!(reduce(&mut st, MoveUp, &ctx!(c, v)).is_empty());
    assert!(
        st.toast
            .as_ref()
            .is_some_and(|t| t.text.contains("group first"))
    );
    // a folded group moves as a whole
    st.selected = Some(sid("b"));
    reduce(&mut st, ToggleGroup("u:1".into()), &ctx!(c, v));
    assert_eq!(
        only(reduce(&mut st, MoveDown, &ctx!(c, v))),
        GroupEdit::Move { id: 1, to: 1 }
    );
}

fn drag(
    st: &mut UiState,
    c: &neil_core::config::Config,
    v: &[SessionView],
    from: &str,
    to: DropTarget,
) -> Vec<Cmd> {
    reduce(st, DragArm(sid(from)), &ctx!(c, v));
    reduce(st, DragOver(to), &ctx!(c, v));
    reduce(st, DragDrop, &ctx!(c, v))
}

#[test]
fn drag_into_header_before_row_and_out() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    let h = |k: &str| DropTarget::Header(k.into());
    assert_eq!(
        only(drag(&mut st, &c, &v, "d", h("u:2"))),
        assign(&["d"], Some(2), None)
    );
    assert_eq!(
        only(drag(&mut st, &c, &v, "d", DropTarget::Before(sid("b")))),
        assign(&["d"], Some(1), Some(1))
    );
    // reorder inside: c before a; a before c (counts the group without a)
    assert_eq!(
        only(drag(&mut st, &c, &v, "c", DropTarget::Before(sid("a")))),
        assign(&["c"], Some(1), Some(0))
    );
    assert_eq!(
        only(drag(&mut st, &c, &v, "a", DropTarget::Before(sid("c")))),
        assign(&["a"], Some(1), Some(1))
    );
    // out of the group: onto a config header or a config row
    let cfg_key = fleet_rows_for(&st)
        .into_iter()
        .find(|r| r.id.is_none() && r.group.is_none())
        .unwrap()
        .key;
    assert_eq!(
        only(drag(&mut st, &c, &v, "a", h(&cfg_key))),
        assign(&["a"], None, None)
    );
    assert_eq!(
        only(drag(&mut st, &c, &v, "b", DropTarget::Before(sid("e")))),
        assign(&["b"], None, None)
    );
    // an ungrouped session onto a config header: nothing to do
    assert!(drag(&mut st, &c, &v, "d", h(&cfg_key)).is_empty());
    assert!(st.drag.is_none());
}

#[test]
fn drag_marks_rows_and_esc_cancels() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, DragArm(sid("d")), &ctx!(c, v));
    assert!(
        fleet_rows_for(&st).iter().all(|r| !r.dragging),
        "armed, not started"
    );
    reduce(&mut st, DragOver(DropTarget::Before(sid("b"))), &ctx!(c, v));
    let rows = fleet_rows_for(&st);
    assert!(rows.iter().any(|r| r.dragging && r.id == Some(sid("d"))));
    assert!(
        rows.iter()
            .any(|r| r.drop == "drop-before" && r.id == Some(sid("b")))
    );
    reduce(&mut st, Cancel, &ctx!(c, v));
    assert!(st.drag.is_none());
    assert!(reduce(&mut st, DragDrop, &ctx!(c, v)).is_empty());
}

#[test]
fn group_header_drag_moves_the_group() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, DragArmGroup("u:1".into()), &ctx!(c, v));
    reduce(
        &mut st,
        DragOver(DropTarget::Header("u:2".into())),
        &ctx!(c, v),
    );
    assert_eq!(
        only(reduce(&mut st, DragDrop, &ctx!(c, v))),
        GroupEdit::Move { id: 1, to: 1 }
    );
}

#[test]
fn a_click_without_a_move_still_selects() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, DragArm(sid("d")), &ctx!(c, v));
    assert!(reduce(&mut st, DragDrop, &ctx!(c, v)).is_empty());
    reduce(&mut st, Select(sid("d")), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("d")));
}

#[test]
fn toggling_a_user_group_stores_the_fold_and_the_stored_fold_shows() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    assert_eq!(
        only(reduce(&mut st, ToggleGroup("u:1".into()), &ctx!(c, v))),
        GroupEdit::Collapse { id: 1, on: true }
    );
    assert_eq!(
        only(reduce(&mut st, ToggleGroup("u:1".into()), &ctx!(c, v))),
        GroupEdit::Collapse { id: 1, on: false }
    );
    // a config group folds locally only
    assert!(reduce(&mut st, ToggleGroup("x".into()), &ctx!(c, v)).is_empty());
    // the stored state arrives with the board
    let mut st = UiState::default();
    set_board(&mut st, board_of(&c, &v, &groups(true)));
    assert!(st.collapsed.contains("u:1") && !st.collapsed.contains("u:2"));
    set_board(&mut st, board_of(&c, &v, &groups(false)));
    assert!(!st.collapsed.contains("u:1"));
    let h = fleet_rows_for(&st)
        .into_iter()
        .find(|r| r.group == Some(1))
        .unwrap();
    assert_eq!(h.stats.sessions, 3);
}

#[test]
fn subagent_leaf_drags_its_session() {
    use neil_board::SubagentView;
    let c = cfg();
    let mut v = views();
    v[3].subagents = vec![SubagentView {
        id: "a1".into(),
        kind: "Explore".into(),
        running: true,
    }];
    let mut st = state(&v);
    let leaf = fleet_rows_for(&st)
        .into_iter()
        .find_map(|r| r.leaf)
        .expect("leaf row");
    assert_eq!(leaf.owner, sid("d"));
    // Press on the leaf, move over session b: the owner moves before b.
    reduce(&mut st, DragArm(leaf.owner.clone()), &ctx!(c, v));
    reduce(&mut st, DragOver(DropTarget::Before(sid("b"))), &ctx!(c, v));
    let rows = fleet_rows_for(&st);
    assert!(
        rows.iter().any(|r| r.leaf.is_some() && r.dragging),
        "leaf shows the drag"
    );
    assert_eq!(
        only(reduce(&mut st, DragDrop, &ctx!(c, v))),
        assign(&["d"], Some(1), Some(1))
    );
}
