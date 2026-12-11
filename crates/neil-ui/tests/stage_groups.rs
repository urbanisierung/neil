//! The own groups of the Sessions lens (stage-spec §9.3 "Own groups", §12.4; B49):
//! `Shift+G` the group picker, `Shift+N` new group from the marks, `F2` rename the own
//! group under the selection, `Alt+J` `Alt+K` move that group. Every test drives the real
//! reducer (`neil_ui::stage::event`) on fixture F, with own groups put on its board.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::GroupEdit;
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, ReduceCtx,
    stage::{
        Input, Layer, LensId, ObjectRef, event,
        keys::{LensKind, Scope, act},
        layers::{self, LayerVm},
        lens::{self, LensRow, RowId},
        own_groups::{Draft, NEW_GROUP},
    },
};
use stage_fixture::*;
use std::time::Instant;

/// Quiet sessions of fixture F (no ask, not stuck): never in Needs you.
const QUIET_A: usize = 1500;
const QUIET_B: usize = 1600;
const QUIET_C: usize = 1700;

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    cmds: Vec<Cmd>,
}

fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

impl H {
    /// Fixture F with the Sessions lens open.
    fn new() -> H {
        let fx = fixture_f();
        let mut h = H {
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            now_ms: fx.now * 1000,
            cmds: vec![],
            fx,
        };
        h.press("alt+s");
        assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Sessions)));
        h
    }

    /// [`H::new`], then these own groups on the board: (id, title, members by index into
    /// the fixture, or `None` for the session selected in the lens).
    fn grouped(groups: &[(i64, &str, &[Option<usize>])]) -> H {
        let mut h = H::new();
        let sel = h.selected();
        let groups: Vec<(i64, &str, Vec<SessionId>)> = (groups.iter())
            .map(|(id, t, m)| {
                let m = (m.iter())
                    .map(|i| i.map_or_else(|| sel.clone(), |i| h.id(i)))
                    .collect();
                (*id, *t, m)
            })
            .collect();
        with_own_groups(&mut h.fx, &groups);
        assert_eq!(h.selected(), sel, "the selection stays");
        h
    }

    fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    fn with<R>(&mut self, f: impl FnOnce(&mut neil_ui::UiState, &ReduceCtx) -> R) -> R {
        let Fixture {
            views, meta, state, ..
        } = &mut self.fx;
        let at = |id: &SessionId| views.iter().position(|v| &v.facts.id == id);
        let hosted = |id: &SessionId| at(id).filter(|i| !meta[*i].watched);
        let guard = |id: &SessionId| {
            hosted(id).map(|i| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: views[i].facts.state.clone(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let has_decision =
            |id: &SessionId| at(id).is_some_and(|i| views[i].facts.state == "needs_me");
        let view = |id: &SessionId| at(id).map(|i| views[i].clone());
        let screen = |id: &SessionId| hosted(id).map(|_| "working\n".to_string());
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        f(state, &ctx)
    }

    fn event(&mut self, ev: Input) {
        let now = self.now_ms;
        let out = self.with(|st, ctx| event(st, ev, ctx, now));
        self.cmds.extend(out);
    }

    /// Chords, separated by blanks.
    fn press(&mut self, s: &str) -> &mut H {
        for c in s.split_whitespace() {
            let chord = chord(c);
            let typed = match chord.key.as_str() {
                "space" => Some(" ".to_string()),
                k if k.chars().count() == 1 && !chord.ctrl && !chord.alt => Some(if chord.shift {
                    k.to_uppercase()
                } else {
                    k.to_string()
                }),
                _ => None,
            };
            self.event(Input::Key {
                chord: &chord,
                typed: typed.as_deref(),
                repeat: false,
            });
        }
        self
    }

    /// Text, one key a character.
    fn text(&mut self, s: &str) -> &mut H {
        for c in s.chars() {
            let name = if c == ' ' {
                "Space".to_string()
            } else {
                c.to_string()
            };
            let chord = KeyChord::from_key_name(&name, false, c.is_uppercase(), false);
            let typed = c.to_string();
            self.event(Input::Key {
                chord: &chord,
                typed: Some(&typed),
                repeat: false,
            });
        }
        self
    }

    fn take(&mut self) -> Vec<Cmd> {
        std::mem::take(&mut self.cmds)
    }

    fn layer(&self) -> Option<Layer> {
        self.fx.state.stage_vm.layer
    }

    fn object(&self) -> Option<ObjectRef> {
        self.fx.state.stage_vm.pane().map(|p| p.object.clone())
    }

    /// The session of the selected row of the Sessions lens.
    fn selected(&self) -> SessionId {
        match lens::selected(&self.fx.state, LensId::Sessions) {
            Some(RowId::Object(ObjectRef::Session(id))) => id,
            other => panic!("no session selected: {other:?}"),
        }
    }

    fn drawn(&mut self) -> Option<LayerVm> {
        self.with(|st, ctx| layers::view(st, ctx, 900.0))
    }

    fn toast(&self) -> String {
        (self.fx.state.toast.as_ref()).map_or_else(String::new, |t| t.text.clone())
    }

    /// Nothing changed: no command, no layer, no draft.
    fn unchanged(&mut self, what: &str) {
        assert!(self.take().is_empty(), "{what}");
        assert_eq!(self.layer(), None, "{what}");
        assert_eq!(self.fx.state.stage_vm.group, None, "{what}");
    }
}

fn group(cmds: &[Cmd]) -> GroupEdit {
    match cmds {
        [Cmd::Group(e)] => e.clone(),
        other => panic!("not one group edit: {other:?}"),
    }
}

/// §12.4: the five keys are bound in the Sessions lens, with and without marks, and in
/// no other lens.
#[test]
fn keys_are_bound_in_the_sessions_lens_only() {
    let keys = [
        ("shift+g", &act::GROUP_MOVE_TO),
        ("shift+n", &act::GROUP_NEW),
        ("f2", &act::GROUP_RENAME),
        ("alt+j", &act::GROUP_DOWN),
        ("alt+k", &act::GROUP_UP),
    ];
    for marks in [false, true] {
        let s = Scope::Lens {
            kind: LensKind::Sessions,
            marks,
        };
        for (k, a) in keys {
            assert_eq!(s.resolve(&chord(k)), Some(a), "{k}, marks {marks}");
        }
    }
    for kind in [LensKind::Queue, LensKind::PullRequests] {
        let s = Scope::Lens { kind, marks: false };
        for (k, a) in keys {
            assert_ne!(s.resolve(&chord(k)), Some(a), "{k} in {kind:?}");
        }
    }
}

/// `Shift+G`: the picker lists the own groups in order, then "new group…". It opens with
/// no row chosen; `Enter` acts only after `Up` or `Down`; a group moves the selected
/// session into it.
#[test]
fn shift_g_moves_the_selection_to_a_group() {
    let mut h = H::grouped(&[
        (1, "Alpha", &[Some(QUIET_A)]),
        (2, "Beta", &[Some(QUIET_B)]),
    ]);
    let sel = h.selected();
    h.press("shift+g");
    assert_eq!(h.layer(), Some(Layer::GroupPick));
    match h.drawn() {
        Some(LayerVm::GroupPick(p)) => {
            let labels: Vec<&str> = p.rows.iter().map(|r| r.label.as_str()).collect();
            assert_eq!(labels, ["Alpha", "Beta", NEW_GROUP]);
            assert!(p.rows.iter().all(|r| !r.chosen && !r.current));
            assert_eq!(p.title, "Move 1 session to");
        }
        other => panic!("not drawn: {other:?}"),
    }
    // `Enter` with no row chosen does nothing; the picker stays.
    h.press("enter");
    assert!(h.take().is_empty());
    assert_eq!(h.layer(), Some(Layer::GroupPick));
    // Text and other keys are used up: the picker is modal.
    h.press("a alt+g");
    assert!(h.take().is_empty());
    assert_eq!(h.layer(), Some(Layer::GroupPick));
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Sessions)));
    h.press("down down enter");
    assert_eq!(
        group(&h.take()),
        GroupEdit::Assign {
            sessions: vec![sel],
            group: Some(2),
            at: None,
        }
    );
    h.unchanged("the picker closed");
}

/// `Shift+G` on a session that is in a group marks that group `now`; choosing it changes
/// nothing. `Down` and `Up` stay in bounds.
#[test]
fn the_picker_stays_in_bounds_and_names_the_current_group() {
    let mut h = H::grouped(&[(1, "Alpha", &[None]), (2, "Beta", &[])]);
    h.press("shift+g up up up up");
    match h.drawn() {
        Some(LayerVm::GroupPick(p)) => {
            assert!(p.rows[0].current && p.rows[0].chosen, "{p:?}");
        }
        other => panic!("{other:?}"),
    }
    h.press("enter");
    h.unchanged("already in Alpha");
    h.press("shift+g down down down down down");
    match h.drawn() {
        Some(LayerVm::GroupPick(p)) => assert!(p.rows[2].chosen, "{p:?}"),
        other => panic!("{other:?}"),
    }
}

/// "new group…" in the picker opens the title field; `Enter` makes the group with the
/// selected session in it.
#[test]
fn shift_g_new_group_asks_for_a_title() {
    let mut h = H::new();
    let sel = h.selected();
    // With no own group the picker has one row: "new group…".
    h.press("shift+g down enter");
    assert_eq!(h.layer(), Some(Layer::GroupName));
    match h.drawn() {
        Some(LayerVm::GroupName(f)) => {
            assert_eq!(f.title, "New group · 1 session");
            assert!(f.edit.text.is_empty());
            assert!(
                f.hints
                    .iter()
                    .any(|x| x.keys == "Enter" && x.label == "save")
            );
        }
        other => panic!("{other:?}"),
    }
    h.text("Release 3");
    assert!(h.take().is_empty(), "typing sends nothing");
    h.press("enter");
    assert_eq!(
        group(&h.take()),
        GroupEdit::Create {
            title: "Release 3".into(),
            sessions: vec![sel],
            auto: false,
        }
    );
    h.unchanged("saved");
}

/// `Shift+N` (`Ctrl+N` is new session, TUI plan E4): a new group from the marks, which
/// are used up.
#[test]
fn ctrl_n_makes_a_group_of_the_marks() {
    let mut h = H::new();
    h.press("space shift+j shift+j");
    let marked = lens::marked(&h.fx.state, LensId::Sessions);
    assert_eq!(marked.len(), 3);
    h.press("shift+n");
    assert_eq!(h.layer(), Some(Layer::GroupName));
    match h.drawn() {
        Some(LayerVm::GroupName(f)) => assert_eq!(f.title, "New group · 3 sessions"),
        other => panic!("{other:?}"),
    }
    h.text("Docs").press("enter");
    assert_eq!(
        group(&h.take()),
        GroupEdit::Create {
            title: "Docs".into(),
            sessions: marked,
            auto: false,
        }
    );
    h.unchanged("saved");
    assert!(lens::marked(&h.fx.state, LensId::Sessions).is_empty());
}

/// `Esc` in the picker and in the title field changes nothing: no command, the marks
/// stay.
#[test]
fn esc_cancels_with_no_change() {
    let mut h = H::grouped(&[(1, "Alpha", &[None])]);
    h.press("space");
    let marked = lens::marked(&h.fx.state, LensId::Sessions);
    assert_eq!(marked.len(), 1);
    for keys in [
        "shift+g esc",
        "shift+g down esc",
        "shift+g down down enter esc",
        "shift+n esc",
        "f2 esc",
    ] {
        h.press(keys);
        h.unchanged(keys);
        assert_eq!(
            lens::marked(&h.fx.state, LensId::Sessions),
            marked,
            "{keys}"
        );
    }
    let mut h = H::grouped(&[(1, "Alpha", &[None])]);
    h.press("shift+n").text("Gone").press("esc");
    h.unchanged("shift+n typed then esc");
    h.press("f2").text(" two").press("esc");
    h.unchanged("f2 typed then esc");
    // Opened again, the field starts from the title, not the draft.
    h.press("f2");
    match h.drawn() {
        Some(LayerVm::GroupName(f)) => assert_eq!(f.edit.text, "Alpha"),
        other => panic!("{other:?}"),
    }
}

/// An empty or blank title is refused: the field stays open and says so.
#[test]
fn empty_name_is_rejected() {
    let mut h = H::grouped(&[(1, "Alpha", &[None])]);
    for keys in ["shift+n", "shift+g down down enter"] {
        h.press(keys);
        assert_eq!(h.layer(), Some(Layer::GroupName), "{keys}");
        h.press("enter");
        assert!(h.take().is_empty(), "{keys}");
        assert_eq!(h.layer(), Some(Layer::GroupName), "{keys}: still open");
        assert!(h.toast().contains("name"), "{keys}: {}", h.toast());
        h.text("   ").press("enter");
        assert!(h.take().is_empty(), "{keys}: blank");
        assert_eq!(h.layer(), Some(Layer::GroupName));
        h.press("esc");
        h.unchanged(keys);
    }
    // A rename to nothing is refused the same way.
    h.press("f2 ctrl+a backspace enter");
    assert!(h.take().is_empty());
    assert_eq!(h.layer(), Some(Layer::GroupName));
}

/// `F2` renames the own group under the selection, and only an own group.
#[test]
fn f2_renames_only_an_own_group() {
    let mut h = H::new();
    h.press("f2");
    h.unchanged("no own group");
    assert!(h.toast().contains("own group"), "{}", h.toast());

    let mut h = H::grouped(&[(4, "Beta", &[Some(QUIET_A)]), (7, "Alpha", &[None])]);
    h.press("f2");
    assert_eq!(h.layer(), Some(Layer::GroupName));
    match h.drawn() {
        Some(LayerVm::GroupName(f)) => {
            assert_eq!(f.title, "Rename group");
            assert_eq!(f.edit.text, "Alpha");
        }
        other => panic!("{other:?}"),
    }
    h.text(" 2").press("enter");
    assert_eq!(
        group(&h.take()),
        GroupEdit::Rename {
            id: 7,
            title: "Alpha 2".into(),
        }
    );
    h.unchanged("saved");
    // The same title again: nothing to store.
    h.press("f2 enter");
    h.unchanged("same title");
}

/// `Alt+J` `Alt+K`: the own group under the selection one place down / up, never out of
/// bounds; on a row in no own group nothing moves.
#[test]
fn alt_j_k_reorder_and_stay_in_bounds() {
    let groups = |first: bool| -> Vec<(i64, &'static str, Vec<Option<usize>>)> {
        let (a, c) = if first {
            (vec![None], vec![Some(QUIET_C)])
        } else {
            (vec![Some(QUIET_A)], vec![None])
        };
        vec![(1, "A", a), (2, "B", vec![Some(QUIET_B)]), (3, "C", c)]
    };
    let mk = |first: bool| {
        let g = groups(first);
        let g: Vec<(i64, &str, &[Option<usize>])> =
            g.iter().map(|(i, t, m)| (*i, *t, m.as_slice())).collect();
        H::grouped(&g)
    };
    // The first group: up is out of bounds, down moves it to place 1.
    let mut h = mk(true);
    h.press("alt+k");
    h.unchanged("the first group goes no higher");
    h.press("alt+j");
    assert_eq!(group(&h.take()), GroupEdit::Move { id: 1, to: 1 });
    // The last group: down is out of bounds, up moves it to place 1.
    let mut h = mk(false);
    h.press("alt+j");
    h.unchanged("the last group goes no lower");
    h.press("alt+k");
    assert_eq!(group(&h.take()), GroupEdit::Move { id: 3, to: 1 });
    // No own group under the selection.
    let mut h = H::new();
    h.press("alt+j alt+k");
    h.unchanged("no own group");
}

/// §9.3: a session in an own group is listed under its group, not under its repository.
#[test]
fn a_grouped_session_is_not_listed_under_its_repository() {
    let mut h = H::grouped(&[(1, "Alpha", &[Some(QUIET_A)])]);
    let x = h.id(QUIET_A);
    let rows = lens::rows(&h.fx.state, LensId::Sessions);
    let mut head = String::new();
    let mut under = vec![];
    for r in &rows {
        if let LensRow::Head { name } | LensRow::Folded { name, .. } = r {
            head = name.clone();
        }
        let ids = r.session().map(std::slice::from_ref).unwrap_or(r.counted());
        if ids.contains(&x) {
            under.push(head.clone());
        }
    }
    assert_eq!(under, ["Alpha"], "listed once, under its own group");
    let _ = h.take();
}

/// Help in the Sessions lens names the keys; in the Queue lens it does not.
#[test]
fn help_lists_the_keys_where_they_act() {
    let words = |h: &mut H| -> String {
        let s = h.with(|st, ctx| layers::help_sections(st, ctx));
        format!("{s:?}")
    };
    let mut h = H::new();
    let here = words(&mut h);
    for w in [
        "move to group…",
        "new group",
        "rename group",
        "move down one place",
    ] {
        assert!(here.contains(w), "{w:?} not in help: {here}");
    }
    h.press("alt+g");
    let here = words(&mut h);
    assert!(!here.contains("rename group"), "{here}");
}

/// The draft is there exactly while the picker or the field is open.
#[test]
fn the_draft_goes_with_its_layer() {
    let mut h = H::new();
    h.press("shift+g");
    assert!(matches!(h.fx.state.stage_vm.group, Some(Draft::Pick(_))));
    h.press("down enter");
    assert!(matches!(
        h.fx.state.stage_vm.group,
        Some(Draft::Name { .. })
    ));
    h.press("ctrl+shift+p");
    // `Ctrl+Shift+P` works in every layer and leaves the field open.
    assert_eq!(h.layer(), Some(Layer::GroupName));
    h.press("esc");
    assert_eq!(h.fx.state.stage_vm.group, None);
}
