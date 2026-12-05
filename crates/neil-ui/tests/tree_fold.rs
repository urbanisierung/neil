//! Sessions tree: h / l fold and unfold children, parents and groups; a selection hidden in a
//! folded group shows on the header and moves from there.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::{Action::*, view::*, *};

fn guard(_: &SessionId) -> Option<PtyGuard> {
    None
}

/// a ─ a1 ─ a2 ; b ; c ; d (all in one group, `b`..`d` childless roots)
fn views() -> Vec<SessionView> {
    vec![
        view("a", Light::Green, "working", None),
        view("a1", Light::Green, "working", Some("a")),
        view("a2", Light::Green, "working", Some("a1")),
        view("b", Light::Green, "working", None),
        view("c", Light::Green, "working", None),
        view("d", Light::Green, "working", None),
    ]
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

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st
}

fn ids(st: &UiState) -> Vec<String> {
    visible_ids(st).iter().map(|i| i.to_string()).collect()
}

fn header(st: &UiState) -> FleetRow {
    fleet_rows_for(st)
        .into_iter()
        .find(|r| r.id.is_none())
        .unwrap()
}

#[test]
fn h_on_a_childless_root_folds_its_group_and_l_unfolds_it() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("c"));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(ids(&st).is_empty(), "group folded: {:?}", ids(&st));
    let h = header(&st);
    assert!(h.collapsed && h.selected);
    assert!(row_a11y(&h).ends_with(", selected"), "{}", row_a11y(&h));
    // h again: nothing
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(header(&st).collapsed);
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(!header(&st).collapsed && !header(&st).selected);
    assert_eq!(st.selected, Some(sid("c")));
    assert_eq!(ids(&st).len(), 6);
    assert!(
        fleet_rows_for(&st)
            .iter()
            .any(|r| r.selected && r.id == Some(sid("c")))
    );
}

#[test]
fn h_climbs_child_parent_group_and_l_descends() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("a2"));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a1")));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(st.folded.contains(&sid("a1")));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a")));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(st.folded.contains(&sid("a")) && !header(&st).collapsed);
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(header(&st).collapsed && header(&st).selected);
    // l: group, then the parent, then its first child
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(!header(&st).collapsed);
    assert_eq!(st.selected, Some(sid("a")));
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(!st.folded.contains(&sid("a")) && st.selected == Some(sid("a")));
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("a1")));
}

#[test]
fn moving_from_a_folded_group_uses_the_header_place_and_keeps_it_folded() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("c"));
    reduce(&mut st, FoldTree, &ctx!(c, v));
    // one group only: nothing to land on
    reduce(&mut st, SelectDown, &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("c")));
    assert!(header(&st).collapsed, "moving never expands");

    // two groups (by repo): the neighbours of a folded header
    let mut v2 = views();
    for i in [4, 5] {
        v2[i].facts.repo = Some("zzz/other".into());
    }
    let mut st = state(&v2);
    let keys: Vec<_> = fleet_rows_for(&st)
        .into_iter()
        .filter(|r| r.id.is_none())
        .map(|r| r.key)
        .collect();
    assert_eq!(keys.len(), 2, "{keys:?}");
    st.selected = Some(sid("a"));
    reduce(&mut st, ToggleGroup(keys[0].clone()), &ctx!(c, v2));
    reduce(&mut st, SelectDown, &ctx!(c, v2));
    assert_eq!(st.selected, Some(sid("c")), "down from folded group 1");
    assert!(st.collapsed.contains(&keys[0]));
    st.selected = Some(sid("a"));
    reduce(&mut st, SelectUp, &ctx!(c, v2));
    assert_eq!(st.selected, Some(sid("c")), "nothing above: first visible");
    reduce(&mut st, ToggleGroup(keys[1].clone()), &ctx!(c, v2));
    reduce(&mut st, ToggleGroup(keys[0].clone()), &ctx!(c, v2));
    st.selected = Some(sid("c"));
    reduce(&mut st, SelectUp, &ctx!(c, v2));
    assert_eq!(st.selected, Some(sid("b")), "up from folded group 2");
    assert!(st.collapsed.contains(&keys[1]));
}

#[test]
fn group_fold_survives_set_board() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    let key = group_of(&st.board, &sid("b")).unwrap();
    reduce(&mut st, ToggleGroup(key.clone()), &ctx!(c, v));
    assert!(ids(&st).is_empty());
    set_board(&mut st, board(&c, &v, BoardFilter::default()));
    assert!(st.collapsed.contains(&key) && ids(&st).is_empty());
    assert_eq!(st.selected, Some(sid("b")));
    assert!(header(&st).selected);
    // a light change on a hidden session
    let mut v2 = views();
    v2[4].facts.light = Light::Red;
    v2[4].facts.state = "needs_me".into();
    set_board(&mut st, board(&c, &v2, BoardFilter::default()));
    assert!(st.collapsed.contains(&key) && ids(&st).is_empty());
    // a subtree fold survives too
    reduce(&mut st, UnfoldTree, &ctx!(c, v2));
    st.selected = Some(sid("a"));
    reduce(&mut st, FoldTree, &ctx!(c, v2));
    set_board(&mut st, board(&c, &v2, BoardFilter::default()));
    assert!(st.folded.contains(&sid("a")));
}
