//! Terminal focus: `t` hands the keyboard to the selected live session's terminal; only
//! the leave key comes back to Neil, and keys never follow the selection elsewhere.
mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::{Action::*, *};
use std::time::Instant;

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "working".into(),
        generation: 3,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

fn state(c: &neil_core::config::Config) -> UiState {
    let v = vec![
        view("a", Light::Green, "working", None),
        view("b", Light::Green, "working", None),
    ];
    UiState {
        board: board(c, &v, BoardFilter::default()),
        selected: Some(sid("a")),
        ..Default::default()
    }
}

#[test]
fn t_focuses_the_live_terminal_and_only_the_leave_key_comes_back() {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let km = Keymap::defaults();
    let mut s = state(&c);
    s.term_back = 12;
    assert_eq!(km.resolve(&KeyChord::plain("t"), &s.mode), Some(TermFocus));
    assert!(reduce(&mut s, TermFocus, &ctx).is_empty());
    assert!(matches!(&s.mode, Mode::Terminal { id } if *id == sid("a")));
    assert_eq!(s.term_back, 0, "focus shows the live screen");

    // Esc, Enter, letters, Ctrl chords: all the terminal's.
    for k in [
        "esc",
        "enter",
        "y",
        "1",
        "ctrl+c",
        "ctrl+t",
        "ctrl+shift+c",
        "?",
        "up",
    ] {
        let chord: KeyChord = k.parse().unwrap();
        assert_eq!(km.resolve(&chord, &s.mode), None, "{k}");
    }
    let leave: KeyChord = TERM_LEAVE_KEY.parse().unwrap();
    assert_eq!(km.resolve(&leave, &s.mode), Some(TermLeave));
    // A stray Submit (palette click) does not end focus or send anything.
    assert!(reduce(&mut s, Submit, &ctx).is_empty());
    assert!(matches!(s.mode, Mode::Terminal { .. }));
    reduce(&mut s, TermLeave, &ctx);
    assert!(matches!(s.mode, Mode::Normal));
}

#[test]
fn not_live_is_refused() {
    let c = cfg();
    let dead = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    let mut s = state(&c);
    reduce(&mut s, TermFocus, &dead);
    assert!(matches!(s.mode, Mode::Normal));
    assert!(s.toast.is_some());
}

// --- Track A: F1 in a terminal ---

#[path = "support/stage_fixture.rs"]
mod stage_fixture;

/// F1 in terminal focus is Neil's: it opens the quick sheet on the Do tab and the keys stay
/// out of the program; `send F1 to the terminal` (found by name) writes `ESC O P` to the PTY.
#[test]
fn f1_in_the_terminal_opens_the_sheet_and_send_f1_reaches_the_pty() {
    use neil_ui::stage::{Click, Input, Layer, event, layers::DO_PAGE};
    use stage_fixture::fixture_f;
    let mut fx = fixture_f();
    let cfg = neil_core::config::load_str(include_str!("../../../examples/neil.toml")).unwrap();
    let ask = fx.views[2].facts.id.clone();
    let now_ms = fx.now * 1000;
    let cmds = std::cell::RefCell::new(Vec::<Cmd>::new());
    let mut run = |fx: &mut stage_fixture::Fixture, ev: Input| {
        let stage_fixture::Fixture { views, state, .. } = fx;
        let guard = |id: &SessionId| {
            views.iter().any(|v| &v.facts.id == id).then(|| PtyGuard {
                session_id: id.clone(),
                pid: 9,
                state: "needs_me".into(),
                generation: 3,
                fingerprint: None,
                issued_at: Instant::now(),
            })
        };
        let view = |id: &SessionId| views.iter().find(|v| &v.facts.id == id).cloned();
        let ctx = ReduceCtx {
            cfg: &cfg,
            guard: &guard,
            has_decision: &|_| true,
            view: &view,
            screen: &|_| Some("working\n".into()),
            now: now_ms / 1000,
        };
        cmds.borrow_mut().extend(event(state, ev, &ctx, now_ms));
    };
    let press = |fx: &mut stage_fixture::Fixture,
                 run: &mut dyn FnMut(&mut stage_fixture::Fixture, Input),
                 k: &str| {
        for c in k.split_whitespace() {
            let chord: KeyChord = c.parse().unwrap();
            let typed = (chord.key.chars().count() == 1 && !chord.ctrl && !chord.alt)
                .then(|| chord.key.clone());
            run(
                fx,
                Input::Key {
                    chord: &chord,
                    typed: typed.as_deref(),
                    repeat: false,
                },
            );
        }
    };
    run(&mut fx, Input::Click(&Click::Row(ask.clone())));
    // The pane shows the terminal and has the keyboard.
    press(&mut fx, &mut run, "alt+enter");
    assert!(
        matches!(&fx.state.mode, Mode::Terminal { id } if *id == ask),
        "{:?}",
        fx.state.mode
    );
    let f1: KeyChord = "f1".parse().unwrap();
    assert_eq!(
        neil_ui::termkeys::stage_route(&f1),
        neil_ui::termkeys::StageRoute::Neil
    );

    press(&mut fx, &mut run, "f1");
    assert_eq!(fx.state.stage_vm.layer, Some(Layer::Help));
    assert_eq!(fx.state.help_page, DO_PAGE, "F1 opens the Do tab");
    assert!(
        !matches!(fx.state.mode, Mode::Terminal { .. }),
        "the sheet has the keys"
    );
    assert!(cmds.borrow().is_empty(), "nothing typed");

    // By name from the sheet: `,` then the command.
    press(&mut fx, &mut run, ",");
    for c in "send F1".chars() {
        let name = if c == ' ' {
            "Space".to_string()
        } else {
            c.to_string()
        };
        let chord = KeyChord::from_key_name(&name, false, c.is_uppercase(), false);
        let t = c.to_string();
        run(
            &mut fx,
            Input::Key {
                chord: &chord,
                typed: Some(&t),
                repeat: false,
            },
        );
    }
    press(&mut fx, &mut run, "down enter");
    let cmds = cmds.borrow();
    assert!(
        matches!(&cmds[..], [Cmd::SendKeys { id, bytes }] if *id == ask && bytes == &[0x1b, b'O', b'P']),
        "{cmds:?}"
    );
}
