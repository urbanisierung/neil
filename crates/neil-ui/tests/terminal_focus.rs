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
        layout: neil_ui::model::LayoutKind::Classic,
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
    assert_eq!(view::mode_label(&s), "TERMINAL");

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
fn not_live_is_refused_and_a_selection_change_leaves_focus() {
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

    let live = ReduceCtx {
        guard: &guard,
        ..dead
    };
    let mut s = state(&c);
    reduce(&mut s, TermFocus, &live);
    reduce(&mut s, Select(sid("b")), &live);
    assert!(matches!(s.mode, Mode::Normal));
    assert!(s.toast.unwrap().text.contains("left the terminal"));
}
