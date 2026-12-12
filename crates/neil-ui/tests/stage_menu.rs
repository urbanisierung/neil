//! The menu of the stage layout (stage-spec §9.6, §12.5, §14.2; PLAN task 9.2): the panel
//! with the find field, on the real stage reducer (`neil_ui::stage::event`) over fixture
//! F. The I7 fuzz over the menu is in `stage_safety.rs`; the registry tests of its scope
//! in `stage_registry.rs`.
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, Mode, ReduceCtx,
    stage::{
        Click, Confirm, Dialog, Input, Layer, LensId, Menu, ObjectRef, StageKind, event,
        menu::{self, Target},
    },
};
use stage_fixture::*;
use std::time::Instant;

/// Fixture F: session 2 is the hosted yes / no ask, session 0 a watched ask.
const ASK_YES_NO: usize = 2;
const ASK_AWAY: usize = 0;

struct H {
    fx: Fixture,
    cfg: Config,
    now_ms: i64,
    cmds: Vec<Cmd>,
}

/// One event in words: a chord as the registry writes it (`ctrl+p`, `enter`, `,`).
fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

impl H {
    fn new() -> H {
        let fx = fixture_f();
        H {
            cfg: load_str(include_str!("../../../examples/neil.toml")).unwrap(),
            now_ms: fx.now * 1000,
            cmds: vec![],
            fx,
        }
    }

    /// The hosted yes / no ask on the stage.
    fn on_ask() -> H {
        let mut h = H::new();
        let id = h.id(ASK_YES_NO);
        h.event(Input::Click(&Click::Row(id)));
        h
    }

    fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    fn event(&mut self, ev: Input) {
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
        let screen = |id: &SessionId| {
            hosted(id).map(|i| match &meta[i].ask {
                Some(a) => format!("{} (y/n)\n", a.question),
                None => "working\n".into(),
            })
        };
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &guard,
            has_decision: &has_decision,
            view: &view,
            screen: &screen,
            now: self.now_ms / 1000,
        };
        self.cmds.extend(event(state, ev, &ctx, self.now_ms));
    }

    /// Chords, separated by blanks.
    fn press(&mut self, s: &str) -> &mut H {
        for c in s.split_whitespace() {
            let chord = chord(c);
            let typed = (chord.key.chars().count() == 1 && !chord.ctrl && !chord.alt)
                .then(|| chord.key.clone());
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

    fn menu(&self) -> &Menu {
        (self.fx.state.stage_vm.menu.as_ref()).expect("the panel is open")
    }

    fn open(&self) -> bool {
        let vm = &self.fx.state.stage_vm;
        assert_eq!(vm.layer == Some(Layer::Menu), vm.menu.is_some());
        vm.menu.is_some()
    }

    fn found(&self) -> String {
        self.menu().find.as_str().to_string()
    }

    fn labels(&self) -> Vec<String> {
        self.menu().rows().map(|r| r.label.clone()).collect()
    }

    /// The open layer as the stage draws it (B38).
    fn drawn(&self) -> Option<neil_ui::stage::layers::LayerVm> {
        let views = &self.fx.views;
        let view = |id: &SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &|_| false,
            view: &view,
            screen: &|_| None,
            now: self.now_ms / 1000,
        };
        neil_ui::stage::layers::view(&self.fx.state, &ctx, 900.0)
    }

    fn layer(&self) -> Option<Layer> {
        self.fx.state.stage_vm.layer
    }

    fn object(&self) -> Option<ObjectRef> {
        self.fx.state.stage_vm.pane().map(|p| p.object.clone())
    }

    fn confirm(&self) -> Option<Confirm> {
        (self.fx.state.stage_vm.pane()).and_then(|p| p.input.confirm.clone())
    }

    fn term_focus(&self) -> Option<SessionId> {
        match &self.fx.state.mode {
            Mode::Terminal { id } => Some(id.clone()),
            _ => None,
        }
    }
}

/// §9.6: each of the three keys opens the panel; with the field empty it shows the map,
/// made from the registry, and no row.
#[test]
fn empty_field_shows_the_map() {
    for k in [",", "ctrl+p", "ctrl+shift+space"] {
        let mut h = H::on_ask();
        h.press(k);
        assert!(h.open(), "{k}");
        assert!(h.menu().shows_map(), "{k}");
        assert!(h.labels().is_empty(), "{k}");
        // `Enter` on the map opens nothing and keeps the panel.
        h.press("enter");
        assert!(h.open() && h.cmds.is_empty(), "{k}");
        assert_eq!(h.object(), Some(ObjectRef::Session(h.id(ASK_YES_NO))));
    }
    let map = menu::map();
    let names: Vec<_> = map.iter().map(|g| g.name).collect();
    assert_eq!(names, ["GO", "PANES", "NEIL"]);
    assert_eq!(map[0].rows.len(), 8);
    assert_eq!(map[0].rows[0].1, "queue");
    assert!(map[0].rows[0].0.ends_with("+G"), "{:?}", map[0].rows[0]);
    assert_eq!(
        map[1].rows.last().unwrap(),
        &("Tab".to_string(), "next pane")
    );
    assert!(map[2].rows.iter().any(|r| r.1 == "new session…"));
    // Every key on the map has a modifier or is no text key (I12).
    for (c, _) in neil_ui::stage::keys::menu_map()
        .into_iter()
        .flat_map(|g| g.1)
    {
        assert!(!neil_ui::stage::keys::is_text_key(&c), "{c:?}");
    }
}

/// Typing narrows one list of commands, pull requests and sessions; a command row shows
/// its own key; the list holds no act that only a chord may do (§14.1).
#[test]
fn typing_narrows_the_list() {
    let mut h = H::on_ask();
    h.press(",").text("ses");
    let wide = h.labels();
    assert!(wide.contains(&"sessions".to_string()), "{wide:?}");
    assert!(wide.contains(&"resume session…".to_string()), "{wide:?}");
    h.text("sions");
    let narrow = h.labels();
    assert!(narrow.len() < wide.len());
    assert_eq!(narrow[0], "sessions");
    let row = h.menu().rows().next().unwrap().clone();
    assert_eq!(row.chord, Some(chord("alt+s")));
    assert!(matches!(row.target, Target::Command(a) if a.name == "lens_sessions"));
    // Sessions and pull requests are in the list.
    let all = h.menu().entries.clone();
    let count = |f: fn(&Target) -> bool| all.iter().filter(|r| f(&r.target)).count();
    assert_eq!(count(|t| matches!(t, Target::Session(_))), 2000);
    assert!(count(|t| matches!(t, Target::Pr(_))) > 0);
    // The commands of §9.6 that have no chord.
    for name in [
        "resume session…",
        "run workflow…",
        "edit config with Claude…",
        "profile…",
        "notices",
        "artifacts",
        "what can I do",
        "only what I can answer here",
        "mute notifications",
    ] {
        assert!(all.iter().any(|r| r.label == name), "{name}");
    }
    // Not by name: what a typed word must not do, and what gives keys to a terminal.
    for name in [
        "pin",
        "mute",
        "snooze",
        "take back my last act",
        "new shell",
        "close shell",
        "type in it",
        "send",
        "select",
    ] {
        assert!(all.iter().all(|r| r.label != name), "{name}");
    }
    // A text that matches nothing has no row, and `Enter` does nothing.
    h.text("qqqq").press("enter");
    assert!(h.labels().is_empty() && h.open() && h.cmds.is_empty());
}

/// I12: in the find field a plain character is text, never an action; `,` closes the
/// panel only while the field is empty.
#[test]
fn plain_keys_are_text_and_comma_closes_only_an_empty_field() {
    let mut h = H::on_ask();
    h.press(", ,");
    assert!(!h.open(), "`,` on an empty field closes");
    h.press(",").text("yn1 ,?/.2").press(",");
    assert!(h.open());
    assert_eq!(h.found(), "yn1 ,?/.2,");
    assert!(h.cmds.is_empty());
    let pane = h.fx.state.stage_vm.pane().unwrap();
    assert_eq!(pane.input.selection, None);
    assert!(pane.input.locked.is_none());
    // A blank is text too: the field is not empty, the map stays.
    let mut h = H::on_ask();
    h.press(", space ,");
    assert_eq!(h.found(), " ,");
    // `Ctrl+Z` in the field is the field's own undo, not the stage's.
    let mut h = H::on_ask();
    h.press(",").text("ab cd").press("ctrl+z");
    assert!(h.open() && h.found().len() < 5, "{:?}", h.found());
    assert!(h.cmds.is_empty());
}

/// §9.6, I7: by name, an act with an outside effect opens its dialog. `Enter` in the
/// find field never runs one.
#[test]
fn enter_on_a_dialog_command_opens_the_dialog_only() {
    for (typed, dialog) in [
        ("resume", Dialog::ResumeSession),
        ("run workflow", Dialog::RunWorkflow),
        ("edit config", Dialog::EditConfig),
        ("new session", Dialog::NewSession),
    ] {
        let mut h = H::on_ask();
        h.press(",").text(typed).press("enter");
        assert!(h.open() && h.cmds.is_empty(), "{typed}: Enter after text");
        h.press("down enter");
        assert_eq!(h.layer(), Some(Layer::Dialog(dialog)), "{typed}");
        assert!(h.fx.state.stage_vm.menu.is_none());
        // More `Enter` is text of the dialog.
        h.press("enter enter");
        assert!(h.cmds.is_empty(), "{typed}: {:?}", h.cmds);
    }
}

/// §9.6, §10: a command that needs an object opens the confirm of the object in focus, or
/// nothing. The act itself needs `Ctrl+Enter` in that confirm.
#[test]
fn enter_on_approve_terminate_archive_never_emits_the_act() {
    for (typed, confirm) in [
        ("terminate", Some(Confirm::Terminate)),
        ("archive", Some(Confirm::Archive)),
        ("approve", None),
    ] {
        let mut h = H::on_ask();
        h.press(",").text(typed).press("down enter");
        assert!(h.cmds.is_empty(), "{typed}: {:?}", h.cmds);
        if confirm.is_some() {
            assert!(!h.open(), "{typed}");
            assert_eq!(h.confirm(), confirm, "{typed}");
            // T2: the next key closes the confirm and is used up.
            h.press("enter");
            assert_eq!(h.confirm(), None);
            assert!(h.cmds.is_empty(), "{typed}: {:?}", h.cmds);
        } else {
            // A session has no approve: no row, nothing opens.
            assert_eq!(h.confirm(), None);
            assert!(h.labels().iter().all(|l| !l.starts_with("approve")));
        }
    }
    // The way of §10 still works from the row: the confirm, then `Ctrl+Enter`.
    let mut h = H::on_ask();
    h.press(",").text("archive").press("down enter ctrl+enter");
    assert!(matches!(h.cmds[..], [Cmd::Archive(_)]), "{:?}", h.cmds);
    // On a watched session terminate… has no row: nothing opens.
    let mut h = H::new();
    let away = h.id(ASK_AWAY);
    h.event(Input::Click(&Click::Row(away)));
    h.press(",").text("terminate").press("down enter");
    assert_eq!(h.confirm(), None);
    assert!(h.cmds.is_empty(), "{:?}", h.cmds);
}

/// §12.1 †, §14.2: the `Alt` chords of the map are live in the find field, act as with
/// the panel closed, and close it.
#[test]
fn alt_chords_act_from_the_find_field() {
    let mut h = H::on_ask();
    h.press(",").text("some text").press("alt+s");
    assert!(!h.open());
    assert_eq!(h.fx.state.stage_vm.kind, StageKind::Lens);
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Sessions)));
    // `Alt+B`: the facts column of the pane under the panel.
    let mut h = H::on_ask();
    let facts = h.fx.state.stage_vm.pane().unwrap().facts;
    h.press(", alt+b");
    assert!(!h.open());
    assert_eq!(h.fx.state.stage_vm.pane().unwrap().facts, !facts);
    // By name, the same as the chord.
    let mut h = H::on_ask();
    h.press(",").text("ledger").press("down enter");
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Ledger)));
    assert!(h.cmds.is_empty());
}

/// Reading (task 9.2): `Enter` opens only a row that `Up` or `Down` chose, directly after
/// that key; after text, a focus change or with no row it is used up. A session
/// goes onto the stage; `Shift+Enter` does the same until there are panes.
#[test]
fn enter_opens_a_session_on_the_stage() {
    let last = 1999;
    for k in ["enter", "shift+enter"] {
        let mut h = H::on_ask();
        let title = h.fx.views[last].title.clone();
        h.press(",").text(&title).press(k);
        assert!(h.open(), "{k}: no row chosen");
        // A row chosen, then text: the row is not chosen any more.
        h.press("down")
            .text("x")
            .press(k)
            .press("backspace")
            .press(k);
        assert!(h.open() && h.cmds.is_empty(), "{k}");
        h.press("down").press(k);
        assert!(!h.open(), "{k}");
        assert_eq!(h.object(), Some(ObjectRef::Session(h.id(last))), "{k}");
        assert!(h.cmds.is_empty(), "{k}");
        // The way back: `Esc` is the ask again.
        h.press("esc");
        assert_eq!(h.object(), Some(ObjectRef::Session(h.id(ASK_YES_NO))));
    }
    let mut h = H::on_ask();
    h.press(",").text("task 19");
    assert_eq!(h.menu().row, None);
    h.press("up");
    assert_eq!(h.menu().row, Some(h.menu().hits.len() - 1));
    h.press("down down");
    assert_eq!(
        h.menu().row,
        Some(h.menu().hits.len() - 1),
        "it stays at the end"
    );
    h.text("9");
    assert_eq!(h.menu().row, None, "a new text chooses no row");
    h.press("down down");
    assert_eq!(h.menu().row, Some(1));
    // Another event between the choice and `Enter`: `Enter` is dropped.
    h.event(Input::FocusLoss);
    h.press("enter");
    assert!(h.open(), "Enter after a focus change");
    h.press("up down");
    let want = h.menu().rows().nth(1).unwrap().target.clone();
    h.press("enter");
    let Target::Session(id) = want else {
        panic!("{want:?}")
    };
    assert_eq!(h.object(), Some(ObjectRef::Session(id)));
    // `Alt+Enter` on a watched session: its page (go type in it), by the session's own key.
    let mut h = H::on_ask();
    let title = h.fx.views[ASK_AWAY].title.clone();
    h.press(",").text(&title);
    let at = (h.menu().rows()).position(|r| r.target == Target::Session(h.id(ASK_AWAY)));
    for _ in 0..=at.expect("the watched ask is listed") {
        h.press("down");
    }
    h.press("alt+enter");
    assert!(!h.open());
    assert!(
        matches!(h.cmds[..], [Cmd::OpenClaude { .. }]),
        "{:?}",
        h.cmds
    );
    // It is the hand-off of §7.4: the item is opened (and the stage advanced).
    assert!(h.fx.state.stage.opened.contains_key(&h.id(ASK_AWAY)));
    // On a command row it does nothing.
    let mut h = H::on_ask();
    h.press(",").text("resume").press("down alt+enter");
    assert!(h.open() && h.cmds.is_empty());
}

/// §9.6: `Esc`, `Ctrl+P`, `Ctrl+Shift+Space` close the panel and focus returns where it
/// was, a terminal included. While the panel is open the terminal does not have the keys.
#[test]
fn closing_returns_focus_where_it_was() {
    for k in ["esc", "ctrl+p", "ctrl+shift+space"] {
        // From the pane.
        let mut h = H::on_ask();
        h.press(",").text("abc").press(k);
        assert!(!h.open(), "{k}");
        assert_eq!(h.term_focus(), None);
        assert_eq!(h.object(), Some(ObjectRef::Session(h.id(ASK_YES_NO))));
        // The stage did not move, and the ask still takes its answer.
        h.press("y enter");
        assert!(
            matches!(h.cmds[..], [Cmd::Answer { .. }]),
            "{k}: {:?}",
            h.cmds
        );

        // From terminal focus: `Ctrl+Shift+Space` is Neil's there (§12.2).
        let mut h = H::on_ask();
        let id = h.id(ASK_YES_NO);
        h.fx.state.mode = Mode::Terminal { id: id.clone() };
        let route = neil_ui::termkeys::stage_route(&chord("ctrl+shift+space"));
        assert_eq!(route, neil_ui::termkeys::StageRoute::Neil);
        h.press("ctrl+shift+space");
        assert!(h.open(), "{k}");
        assert_eq!(h.term_focus(), None, "the field has the keyboard");
        assert_eq!(h.menu().from_terminal, Some(id.clone()));
        h.text("ls").press(k);
        assert!(!h.open(), "{k}");
        assert_eq!(h.term_focus(), Some(id), "{k}");
        assert!(h.cmds.is_empty(), "{k}: {:?}", h.cmds);
    }
    // `,` is a text key: it closes the panel but gives no keyboard to a terminal (I11).
    let mut h = H::on_ask();
    h.fx.state.mode = Mode::Terminal {
        id: h.id(ASK_YES_NO),
    };
    h.press("ctrl+shift+space ,");
    assert!(!h.open());
    assert_eq!(h.term_focus(), None);
    // A row that acted leaves the keyboard with Neil: its confirm must get the keys.
    let mut h = H::on_ask();
    h.fx.state.mode = Mode::Terminal {
        id: h.id(ASK_YES_NO),
    };
    h.press("ctrl+shift+space")
        .text("archive")
        .press("down enter");
    assert_eq!(h.term_focus(), None);
    assert_eq!(h.confirm(), Some(Confirm::Archive));
    // A click closes the panel like every layer.
    let mut h = H::on_ask();
    h.press(",").text("abc");
    let id = h.id(ASK_YES_NO);
    h.event(Input::Click(&Click::Row(id)));
    assert!(!h.open());
}

/// PLAN §0: no per-frame work. The list is matched once for every change of the text;
/// the clock, a focus change and a key that leaves the text alone match nothing again
/// and write nothing.
#[test]
fn results_are_not_recomputed_on_tick() {
    let mut h = H::on_ask();
    h.press(",").text("task");
    assert_eq!(h.menu().searches, 4);
    let before = h.fx.state.stage_vm.clone();
    let entries = h.menu().entries.clone();
    for i in 0..500 {
        h.now_ms += 16;
        h.event(Input::Tick);
        if i % 100 == 0 {
            h.event(Input::FocusLoss);
        }
    }
    assert!(h.fx.state.stage_vm == before, "a tick wrote the view-model");
    assert!(std::sync::Arc::ptr_eq(&entries, &h.menu().entries));
    // Row moves and a cursor move leave the text: no new match.
    h.press("down down up left right");
    assert_eq!(h.menu().searches, 4);
    h.press("backspace");
    assert_eq!(h.menu().searches, 5);
    assert_eq!(h.found(), "tas");
    assert!(h.cmds.is_empty());
}

/// "mute notifications" (the classic `notify_mute`): desktop notifications off until
/// restart, the Line says so; again turns them on.
#[test]
fn mute_notifications_by_name_toggles_and_the_line_says_so() {
    let mut h = H::on_ask();
    assert!(!h.fx.state.notify_muted);
    h.press(",").text("mute notif").press("down enter");
    assert!(h.fx.state.notify_muted);
    let line = neil_ui::stage::line::line_of(&h.fx.state);
    assert!(
        line.chips
            .iter()
            .any(|c| c.text == neil_ui::stage::line::NOTIFY_MUTED),
        "{:?}",
        line.chips
    );
    h.press(",").text("mute notif").press("down enter");
    assert!(!h.fx.state.notify_muted);
}

/// "only what I can answer here" is the `here` filter of the queue; the app ranks again.
#[test]
fn answer_here_only_toggles_the_here_filter() {
    let mut h = H::on_ask();
    assert!(!h.fx.state.stage.here_only);
    h.press(",").text("answer here").press("down enter");
    assert!(h.fx.state.stage.here_only);
    assert!(matches!(h.cmds[..], [Cmd::Refresh]), "{:?}", h.cmds);
    assert!(!h.open());
    // "what can I do" is the capabilities overlay (r4 decision 2; `?` is the key table);
    // notices and artifacts open their lenses (task 15.2).
    let mut h = H::on_ask();
    h.press(",").text("what can").press("down enter");
    assert!(
        matches!(h.cmds[..], [Cmd::OpenCapabilities]),
        "{:?}",
        h.cmds
    );
    assert_eq!(h.layer(), None);
    let mut h = H::on_ask();
    h.press(",").text("notices").press("down enter");
    assert!(h.cmds.is_empty() && h.layer().is_none());
    assert_eq!(h.object(), Some(ObjectRef::Lens(LensId::Notices)));
}

/// B38: help (`?`, `F1`), the profile list (`Shift+P`) and new session… (`Ctrl+N`) open
/// as layers and each has a view the stage draws; `Esc` closes each.
#[test]
fn help_profile_and_dialogs_open_and_are_drawn() {
    use neil_ui::stage::layers::LayerVm;
    for (keys, want) in [
        ("?", Layer::Help),
        ("f1", Layer::Help),
        ("shift+p", Layer::Profile),
    ] {
        for mut h in [H::new(), H::on_ask()] {
            h.press(keys);
            assert_eq!(h.layer(), Some(want), "{keys}");
            match (want, h.drawn()) {
                (Layer::Help, Some(LayerVm::Help(v))) => {
                    let words: Vec<String> = (v.cols.iter().flatten())
                        .map(|l| format!("{l:?}"))
                        .collect();
                    let all = words.join(" ");
                    // F1 opens the Do tab (track A), `?` the keys.
                    let words_in: &[&str] = if keys == "f1" {
                        &["Views", "Alt+G", "Sessions"]
                    } else {
                        &["GO", "Alt+G", "help"]
                    };
                    for w in words_in.iter() {
                        assert!(all.contains(w), "{w:?} not in help: {all}");
                    }
                    // The §13.3 notes are on the "What can I do" tab (r4, 383).
                    assert!(v.notes.is_empty() && !v.search);
                }
                (Layer::Profile, Some(LayerVm::Profile(p))) => {
                    assert_eq!(p.rows[0].label, "All profiles");
                    assert!(p.rows.iter().all(|r| !r.chosen));
                    h.press("down");
                    match h.drawn() {
                        Some(LayerVm::Profile(p)) => assert!(p.rows[0].chosen),
                        other => panic!("{other:?}"),
                    }
                }
                (_, other) => panic!("{keys}: not drawn: {other:?}"),
            }
            h.press("esc");
            assert_eq!(h.layer(), None, "{keys}");
            assert_eq!(h.drawn(), None);
        }
    }
    // Every dialog, by `Ctrl+N` and by name in the menu.
    let mut h = H::new();
    h.press("ctrl+n");
    assert_eq!(h.layer(), Some(Layer::Dialog(Dialog::NewSession)));
    match h.drawn() {
        Some(LayerVm::Dialog(d)) => {
            assert_eq!(d.title, "New session");
            assert!(d.ready.is_none() && d.missing.is_some());
            assert!(
                d.hints
                    .iter()
                    .any(|x| x.keys == neil_ui::stage::keys::send_key())
            );
        }
        other => panic!("not drawn: {other:?}"),
    }
    h.text("acme");
    match h.drawn() {
        Some(LayerVm::Dialog(d)) => assert_eq!(d.edit.text, "acme"),
        other => panic!("{other:?}"),
    }
    h.press("esc");
    assert_eq!(h.drawn(), None);
    for (typed, dialog, title) in [
        ("resume", Dialog::ResumeSession, "Resume session"),
        ("run workflow", Dialog::RunWorkflow, "Run workflow"),
        ("edit config", Dialog::EditConfig, "Edit config with Claude"),
    ] {
        let mut h = H::new();
        h.press(",").text(typed).press("down enter");
        assert_eq!(h.layer(), Some(Layer::Dialog(dialog)), "{typed}");
        match h.drawn() {
            Some(LayerVm::Dialog(d)) => assert_eq!(d.title, title),
            other => panic!("{typed}: not drawn: {other:?}"),
        }
    }
}

/// B38: `PgDn` pages help and `PgUp` goes back; nothing else changes.
#[test]
fn help_pages_with_page_keys() {
    let mut h = H::on_ask();
    h.press("?");
    h.press("pagedown");
    assert_eq!(h.fx.state.help_page, 1);
    h.press("pageup pageup");
    assert_eq!(h.fx.state.help_page, 0);
    assert_eq!(h.layer(), Some(Layer::Help));
}

/// B54: `,` has one label everywhere: "menu" (the key table's name and help's footer).
#[test]
fn comma_is_the_menu_in_help() {
    use neil_ui::stage::layers::LayerVm;
    let mut h = H::on_ask();
    h.press("?");
    match h.drawn() {
        Some(LayerVm::Help(v)) => {
            let comma: Vec<_> = v.hints.iter().filter(|x| x.keys == ",").collect();
            assert_eq!(comma.len(), 1, "{:?}", v.hints);
            assert_eq!(comma[0].label, "menu");
            let all = format!("{:?}", v.cols);
            assert!(!all.contains("find anything"), "{all}");
        }
        other => panic!("{other:?}"),
    }
}
