//! The old chords of the stage layout (stage-spec §9.7, §12.1, §12.3, §9.6; PLAN task 9.4),
//! on the real stage reducer (`neil_ui::stage::event`) over fixture F: each free old chord
//! does its new act, the notice names the new key the first three times per chord, the
//! first page of the Stage help is the menu map, the `.` list ends with its reason line,
//! and the classic keymap is unchanged. The registry rules of the table are in
//! `stage_registry.rs`; the old chords are kept out of it on purpose (`stage/old_keys.rs`).
#[path = "support/stage_fixture.rs"]
mod stage_fixture;

use neil_core::{
    SessionId,
    config::{Config, load_str},
};
use neil_runner::PtyGuard;
use neil_ui::{
    Cmd, KeyChord, Mode, ReduceCtx, UiState,
    help::stage_first_page,
    keymap::Keymap,
    stage::{
        Click, Input, Layer, LensId, Notice, ObjectRef, StageKind, dot_closing, event,
        keys::{self, Scope, act},
        old_keys,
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

fn chord(s: &str) -> KeyChord {
    s.parse().unwrap_or_else(|_| panic!("bad chord {s:?}"))
}

/// The notice as its words (the clock is not used by these notices).
fn words(n: &Option<Notice>) -> Option<String> {
    n.as_ref().map(|n| n.text(&|_| String::new()))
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

    /// Fixture F with the hosted yes / no ask in the pane: a pane is open, so `Esc` and
    /// the lenses have something to act on.
    fn on_ask() -> H {
        let mut h = H::new();
        let id = h.id(ASK_YES_NO);
        h.event(Input::Click(&Click::Row(id)));
        h
    }

    fn id(&self, i: usize) -> SessionId {
        self.fx.views[i].facts.id.clone()
    }

    /// Runs `f` with the reducer's context of fixture F (as `stage_menu` builds it).
    fn run<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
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
        f(state, &ctx)
    }

    fn event(&mut self, ev: Input) {
        let now = self.now_ms;
        let cmds = self.run(|st, ctx| event(st, ev, ctx, now));
        self.cmds.extend(cmds);
    }

    /// One chord, a key-down as the window sends it.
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

    fn vm(&self) -> &neil_ui::stage::StageVm {
        &self.fx.state.stage_vm
    }

    /// What a key does to the stage: the kind, the layer, what each pane shows and the way
    /// back. Not `prev` (T3): an old chord that is a text key is a text event, as `shift+i`
    /// is, so its next answer key locks where the new key's would not.
    fn shape(&self) -> (StageKind, Option<Layer>, Vec<ObjectRef>, usize) {
        let vm = self.vm();
        let panes = vm.panes.iter().map(|p| p.object.clone()).collect();
        (vm.kind, vm.layer, panes, vm.back.len())
    }
}

/// Each old chord that is free does what its new chord does (§9.7), on the same stage. The
/// setup is what the stage holds first: `` ` `` goes back, so it needs a step to go back to.
#[test]
fn free_old_chords_do_the_new_act() {
    let pairs = [
        ("ctrl+1", "alt+s", ""),
        ("ctrl+2", "alt+r", ""),
        ("ctrl+3", "alt+f", ""),
        ("ctrl+4", "alt+l", ""),
        ("ctrl+5", "alt+d", ""),
        ("ctrl+6", "ctrl+,", ""),
        ("shift+i", "alt+g", ""),
        ("shift+u", "alt+o", ""),
        ("`", "esc", "alt+s"),
    ];
    for (old, new, setup) in pairs {
        let mut a = H::on_ask();
        a.press(setup).press(old);
        let mut b = H::on_ask();
        b.press(setup).press(new);
        assert_eq!(a.shape(), b.shape(), "{old} does what {new} does");
        assert_ne!(
            a.shape(),
            H::on_ask().press(setup).shape(),
            "{old} changed the stage (it is not a no-op)"
        );
    }
}

/// The lens of each old lens chord is the lens of §9.7's "Now" column.
#[test]
fn old_lens_chords_open_their_lens() {
    let lenses = [
        ("ctrl+1", LensId::Sessions),
        ("ctrl+2", LensId::PullRequests),
        ("ctrl+3", LensId::Feed),
        ("ctrl+4", LensId::Ledger),
        ("ctrl+5", LensId::Diary),
        ("ctrl+6", LensId::Settings),
        ("shift+i", LensId::Queue),
        ("shift+u", LensId::Workflows),
    ];
    for (old, lens) in lenses {
        let mut h = H::new();
        h.press(old);
        assert_eq!(
            h.vm().panes.first().map(|p| p.object.clone()),
            Some(ObjectRef::Lens(lens)),
            "{old}"
        );
    }
}

/// `Shift+N`, `Shift+W` open the menu panel (§9.6): the name is in the notice. `Shift+U`
/// opens the Scheduled group of the Workflows lens (D3).
#[test]
fn shift_letters_open_the_menu() {
    for old in ["shift+n", "shift+w"] {
        let mut h = H::on_ask();
        h.press(old);
        assert_eq!(h.vm().layer, Some(Layer::Menu), "{old}");
    }
    let mut h = H::on_ask();
    h.press("shift+u");
    assert_eq!(
        words(&h.vm().notice).as_deref(),
        Some("`Shift+U` is now `Alt+O`, Scheduled (routine runs)."),
    );
}

/// The notice names the new key the first three times for each chord (§9.7), then not.
#[test]
fn the_hint_shows_three_times_per_chord() {
    let mut h = H::new();
    let shown: Vec<bool> = (0..4)
        .map(|_| {
            h.press("ctrl+1");
            h.vm().notice.is_some()
        })
        .collect();
    assert_eq!(shown, [true, true, true, false]);
    assert_eq!(words(&h.vm().notice), None, "the fourth time has no notice");

    // The count is per chord: another old chord still hints.
    h.press("shift+i");
    assert_eq!(
        words(&h.vm().notice).as_deref(),
        Some("`Shift+I` is now `Alt+G`.")
    );
    assert_eq!(h.vm().old_hints.get("ctrl+1"), Some(&3));
}

/// The new key itself never hints, and it clears the notice of an old chord (§11).
#[test]
fn the_new_key_has_no_hint() {
    let mut h = H::new();
    h.press("ctrl+1");
    assert!(h.vm().notice.is_some());
    h.press("alt+s");
    assert_eq!(h.vm().notice, None);
    assert_eq!(h.vm().old_hints.get("alt+s"), None);
}

/// A held old chord does its act once and is no new key for the hint (F5).
#[test]
fn a_repeat_of_an_old_chord_does_nothing_more() {
    let mut h = H::on_ask();
    let before = h.shape();
    let c = chord("ctrl+1");
    h.event(Input::Key {
        chord: &c,
        typed: None,
        repeat: true,
    });
    assert_eq!(h.shape(), before);
    assert!(h.vm().old_hints.is_empty());
}

/// The free-scope rule: terminal focus, fields and the menu keep their own keys (§12.2).
#[test]
fn old_chords_are_free_only_in_the_stage_scopes() {
    let c = chord("ctrl+1");
    let t = chord("`");
    assert!(old_keys::free_in(Scope::Normal, &c));
    assert!(old_keys::free_in(Scope::Normal, &t));
    assert!(!old_keys::free_in(Scope::Terminal, &c));
    assert!(!old_keys::free_in(Scope::FindField, &c));
    assert!(!old_keys::free_in(Scope::Confirm, &c));
    // A locked pane (T5): a chord acts, a text key does not.
    assert!(old_keys::free_in(Scope::Locked, &c));
    assert!(!old_keys::free_in(Scope::Locked, &t));
}

/// The registry has no row for an old chord: the golden listing and the class rules do not
/// change (`Ctrl+1` is in no class, `` ` `` is a text key).
#[test]
fn the_registry_keeps_the_old_chords_out() {
    for o in old_keys::OLD_CHORDS {
        let c = chord(o.chord);
        assert_eq!(
            Scope::Normal.resolve(&c),
            None,
            "{} is free in the registry",
            o.chord
        );
    }
    assert!(keys::is_text_key(&chord("`")));
}

/// The classic layout keeps its own keys: `Ctrl+1` is still in the classic keymap.
#[test]
fn classic_keymap_is_unchanged() {
    let km = Keymap::defaults();
    assert!(km.resolve(&chord("ctrl+1"), &Mode::Normal).is_some());
    assert!(
        km.key_for(&neil_ui::keymap::Action::OpenCapabilities)
            .is_some()
    );
}

/// `keys::key_words` writes the chords as the screen does.
#[test]
fn chords_are_written_as_the_screen_writes_them() {
    let w = |s: &str| keys::key_words(&chord(s));
    assert_eq!(w("alt+s"), "Alt+S");
    assert_eq!(w("ctrl+,"), "Ctrl+,");
    assert_eq!(w("ctrl+shift+space"), "Ctrl+Shift+Space");
    assert_eq!(w("alt+enter"), "Alt+Enter");
    assert_eq!(w("shift+u"), "Shift+U");
    assert_eq!(w("f1"), "F1");
    assert_eq!(w("pageup"), "PgUp");
    assert_eq!(w("`"), "`");
}

/// The first page of the Stage help is the menu map (§9.6), in its groups.
#[test]
fn help_first_page_is_the_map() {
    let page = stage_first_page();
    let titles: Vec<&str> = page.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(titles, ["GO", "PANES", "NEIL"]);
    let go = &page[0].hints;
    assert_eq!(go[0].keys, "Alt+G");
    assert_eq!(go[0].label, "queue");
    assert!(
        go.iter()
            .any(|h| h.keys == "Ctrl+," && h.label == "settings")
    );
    let rows: usize = keys::menu_map().iter().map(|(_, r)| r.len()).sum();
    let hints: usize = page.iter().map(|s| s.hints.len()).sum();
    assert_eq!(hints, rows, "every chord of the map is on the first page");
    assert!(
        page.iter()
            .flat_map(|s| &s.hints)
            .any(|h| h.keys == "F1" && h.label == "how do I…")
    );
}

/// The `.` list of a watched session ends with its reason (§2.1), and a hosted session
/// with no pull request says that; the list has no answer key (§12.3).
#[test]
fn dot_list_closes_with_its_reason() {
    let mut h = H::new();
    let id = h.id(ASK_AWAY);
    h.event(Input::Click(&Click::Row(id)));
    h.press(".");
    assert_eq!(h.vm().layer, Some(Layer::DotList));
    let line = h.run(|st, ctx| dot_closing(st, ctx));
    assert_eq!(line, "No shell here: this session runs on claude.ai");

    let mut h = H::on_ask();
    h.press(".");
    let no_prs = h.fx.views[ASK_YES_NO].prs.is_empty();
    let want = if no_prs {
        "No pull request yet"
    } else {
        "Answer keys are not here: press them on the card."
    };
    assert_eq!(h.run(|st, ctx| dot_closing(st, ctx)), want);
}

/// The old lens chords are in `act` with the same name as their new chord (a guard on the
/// table: the new act is the act of the new key).
#[test]
fn the_table_uses_the_new_acts() {
    let want = [
        act::LENS_SESSIONS.name,
        act::LENS_PRS.name,
        act::LENS_FEED.name,
        act::LENS_LEDGER.name,
        act::LENS_DIARY.name,
        act::SETTINGS.name,
        act::LENS_QUEUE.name,
        act::LENS_WORKFLOWS.name,
        act::MENU.name,
        act::MENU.name,
        act::BACK.name,
    ];
    let got: Vec<&str> = old_keys::OLD_CHORDS.iter().map(|o| o.action.name).collect();
    assert_eq!(got, want);
    let hints = old_keys::HINTS;
    assert_eq!(hints, 3);
}
