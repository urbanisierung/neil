//! Round-3 rail in the reducer (docs/design/ui-redesign/round-3.md WP3, WP4, WP7): `j` / `k`
//! stop on section heads, folds and group heads; a selected line shows its table and leaves no
//! session selected behind it; `Enter` on a fold table archives through the confirm; `l`
//! opens a fold for the run; `g` goes to stuck when nothing waits.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::rail::{Entry, Section, Stop};
use neil_ui::{Action::*, *};

const NOW: i64 = 1_000_000;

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
            now: NOW,
        }
    };
}

fn quiet(id: &str) -> SessionView {
    let mut v = view(id, Light::Grey, "cloud_quiet", None);
    v.facts.status = "exited".into();
    v.prs.clear();
    v.last_change = NOW - 7200;
    v.last_seen = Some(NOW - 60);
    v
}

/// n (waiting), s (stuck), m (moving), q1..q3 (quiet, seen: folded)
fn views() -> Vec<SessionView> {
    let mut n = view("n", Light::Red, "needs_me", None);
    n.prs.clear();
    let mut s = view("s", Light::Yellow, "stalled", None);
    s.prs.clear();
    let mut m = view("m", Light::Green, "working", None);
    m.prs.clear();
    vec![n, s, m, quiet("q1"), quiet("q2"), quiet("q3")]
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st.rail = std::sync::Arc::new(rail::facts(
        v,
        &Default::default(),
        &Default::default(),
        NOW,
    ));
    st.rail_now = NOW;
    st
}

fn id(s: &str) -> SessionId {
    s.parse().unwrap()
}

#[test]
fn j_and_k_stop_on_heads_folds_and_group_heads() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    let e = view::rail_entries(&st);
    assert_eq!(e[0], Entry::Stop(Stop::Head(Section::Needs)));
    assert_eq!(e[1], Entry::Session(id("n")));
    assert_eq!(e[2], Entry::Stop(Stop::Head(Section::Stuck)));
    assert!(e.contains(&Entry::Stop(Stop::Fold("acme/api".into()))));
    st.selected = Some(id("n"));
    reduce(&mut st, SelectUp, &ctx!(c, v));
    assert_eq!(st.rail_stop_active(), Some(&Stop::Head(Section::Needs)));
    assert_eq!(
        st.selected, None,
        "no session stays selected behind the table"
    );
    let t = table::for_state(&st).expect("table");
    assert_eq!(t.verdict, "1 session waits for you.");
    // digits and answer keys have nothing to act on
    assert!(reduce(&mut st, AnswerYes, &ctx!(c, v)).is_empty());
    reduce(&mut st, SelectDown, &ctx!(c, v));
    assert_eq!(st.selected, Some(id("n")));
    assert!(table::for_state(&st).is_none());
}

#[test]
fn enter_on_the_fold_table_archives_through_the_confirm() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(
        &mut st,
        RailStop(Stop::Fold("acme/api".into())),
        &ctx!(c, v),
    );
    let t = table::for_state(&st).unwrap();
    assert_eq!(t.verdict, "3 sessions, 3 safe to archive.");
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert!(cmds.is_empty(), "nothing runs before the confirm");
    assert!(matches!(st.mode, Mode::Confirm(_)), "{:?}", st.mode);
    assert_eq!(st.marked.len(), 3);
}

#[test]
fn l_opens_the_fold_for_the_run() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    let listed = |st: &UiState| {
        view::rail_entries(st)
            .into_iter()
            .filter(|e| matches!(e, Entry::Session(_)))
            .count()
    };
    assert_eq!(listed(&st), 3);
    reduce(
        &mut st,
        RailStop(Stop::Fold("acme/api".into())),
        &ctx!(c, v),
    );
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert_eq!(listed(&st), 6);
}

#[test]
fn g_goes_to_stuck_when_nothing_waits() {
    let (c, mut v) = (cfg(), views());
    v.remove(0);
    let mut st = state(&v);
    reduce(&mut st, NextNeedsMe, &ctx!(c, v));
    assert_eq!(st.selected, Some(id("s")));
}

#[test]
fn without_rail_facts_the_tree_rail_is_unchanged() {
    let v = views();
    let mut st = state(&v);
    st.rail = Default::default();
    assert!(view::fleet_rows_for(&st).iter().all(|r| !r.shaped));
}

/// Relevance rail (docs/design/sidebar-relevance.md): j/k still walk the sections, the moving
/// session sits in ACTIVE, the group head is a stop; `l` / `h` and the caret open and close
/// the group and the choice is remembered in the view preferences.
#[test]
fn relevance_rail_keys_open_and_remember_groups() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.relevance = Some(rail::Relevance::default());
    let sessions = |st: &UiState| {
        view::rail_entries(st)
            .into_iter()
            .filter_map(|e| match e {
                Entry::Session(id) => Some(id),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let e = view::rail_entries(&st);
    assert_eq!(e[0], Entry::Stop(Stop::Head(Section::Needs)));
    assert!(e.contains(&Entry::Stop(Stop::Group("acme/api".into()))));
    assert_eq!(sessions(&st), vec![id("n"), id("s"), id("m")]);
    // g still walks attention
    st.selected = None;
    reduce(&mut st, NextNeedsMe, &ctx!(c, v));
    assert!(
        st.selected
            .as_ref()
            .is_some_and(|s| *s == id("n") || *s == id("s"))
    );
    // l on the group head opens it (the quiet fold inside stays folded)
    reduce(
        &mut st,
        RailStop(Stop::Group("acme/api".into())),
        &ctx!(c, v),
    );
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(st.rail_kept.contains(&rail::key_hash("acme/api")));
    assert!(view::rail_entries(&st).contains(&Entry::Stop(Stop::Fold("acme/api".into()))));
    assert_eq!(prefs::Prefs::of(&st).open_n, 1, "remembered");
    // h closes it again; the caret toggles the same set
    reduce(&mut st, FoldTree, &ctx!(c, v));
    assert!(st.rail_kept.is_empty());
    reduce(&mut st, ToggleGroup("acme/api".into()), &ctx!(c, v));
    assert!(st.rail_kept.contains(&rail::key_hash("acme/api")));
    assert!(
        st.collapsed.is_empty(),
        "the tree's own fold state is untouched"
    );
}

/// Status mode: the sidebar switch (action), the remembered choice, per-mode open state,
/// drag off, and `l` / `h` on a status group head.
#[test]
fn group_by_status_switch_is_remembered_and_keeps_state_per_mode() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.relevance = Some(rail::Relevance::default());
    assert_eq!(st.group_by, rail::GroupBy::Repo);
    assert_eq!(
        prefs::Prefs::of(&st).group_by,
        None,
        "not chosen: config decides"
    );
    reduce(&mut st, ToggleGroup("acme/api".into()), &ctx!(c, v));
    reduce(&mut st, CycleGroupBy, &ctx!(c, v));
    assert_eq!(st.group_by, rail::GroupBy::Status);
    let p = prefs::Prefs::of(&st);
    assert_eq!(p.group_by, Some(rail::GroupBy::Status));
    assert_eq!(prefs::Prefs::parse(&p.to_toml()), Some(p));
    let mut back = state(&v);
    p.apply(&mut back);
    assert_eq!(back.group_by, rail::GroupBy::Status);
    // no repo group in the rail; no drag arms
    let e = view::rail_entries(&st);
    assert!(!e.contains(&Entry::Stop(Stop::Group("acme/api".into()))));
    reduce(&mut st, DragArm(id("m")), &ctx!(c, v));
    assert!(st.drag.is_none(), "no drag in status mode");
    // opening a status group does not touch the repo group's state
    let heads: Vec<_> = e
        .iter()
        .filter_map(|x| match x {
            Entry::Stop(Stop::Group(k)) => Some(k.clone()),
            _ => None,
        })
        .collect();
    assert!(heads.iter().all(|k| k.starts_with("status:")), "{heads:?}");
    let k = heads[0].clone();
    reduce(&mut st, RailStop(Stop::Group(k.clone())), &ctx!(c, v));
    reduce(&mut st, UnfoldTree, &ctx!(c, v));
    assert!(st.rail_kept.contains(&rail::key_hash(&k)));
    assert!(
        st.rail_kept.contains(&rail::key_hash("acme/api")),
        "repo state kept"
    );
    // back to repo: the repo group is open as before, the status group is not listed
    reduce(&mut st, CycleGroupBy, &ctx!(c, v));
    assert_eq!(st.group_by, rail::GroupBy::Repo);
    assert!(view::rail_entries(&st).contains(&Entry::Stop(Stop::Group("acme/api".into()))));
    // without relevance the switch does nothing
    st.relevance = None;
    reduce(&mut st, CycleGroupBy, &ctx!(c, v));
    assert_eq!(st.group_by, rail::GroupBy::Repo);
}
