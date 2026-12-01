mod common;
use common::*;
use neil_board::BoardFilter;
use neil_core::{Light, SessionId};
use neil_runner::{Answer, PtyGuard};
use neil_ui::{Action::*, *};
use std::time::Instant;

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "needs_me".into(),
        generation: 3,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

fn st(c: &neil_core::config::Config) -> UiState {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Green, "working", None),
        view("c", Light::Red, "needs_me", Some("b")),
    ];
    for i in [0, 2] {
        v[i].attention = vec![neil_rules::AttentionHit {
            name: "decision".into(),
            priority: 100,
            notify: vec![],
        }];
    }
    UiState {
        board: board(c, &v, BoardFilter::default()),
        ..Default::default()
    }
}

#[test]
fn reducer() {
    let c = cfg();
    let decision = |id: &SessionId| id.as_str() == "a";
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &decision,
    };
    let mut s = st(&c);

    // g cycles needs_me
    let mut seen = vec![];
    for _ in 0..3 {
        reduce(&mut s, NextNeedsMe, &ctx);
        seen.push(s.selected.clone().unwrap());
    }
    assert_eq!(seen[0], seen[2]);
    assert_ne!(seen[0], seen[1]);

    // y without prompt → toast, no cmd
    s.selected = Some(sid("b"));
    assert!(reduce(&mut s, AnswerYes, &ctx).is_empty());
    assert!(s.toast.is_some());
    // y with prompt → Answer with fresh guard
    s.selected = Some(sid("a"));
    match reduce(&mut s, AnswerYes, &ctx).as_slice() {
        [
            Cmd::Answer {
                guard,
                a: Answer::Yes,
            },
        ] => assert_eq!((guard.pid, guard.generation), (9, 3)),
        o => panic!("{o:?}"),
    }
    // toggles
    assert!(matches!(
        reduce(&mut s, ToggleArchived, &ctx)[..],
        [Cmd::Refresh]
    ));
    assert!(s.filter.show_archived);
    reduce(&mut s, ToggleUnread, &ctx);
    assert!(s.filter.unread_only);
    // select down walks the tree (a, b, c)
    s.selected = Some(sid("a"));
    reduce(&mut s, SelectDown, &ctx);
    reduce(&mut s, SelectDown, &ctx);
    reduce(&mut s, SelectDown, &ctx);
    assert_eq!(s.selected, Some(sid("c")));
    reduce(&mut s, SelectUp, &ctx);
    assert_eq!(s.selected, Some(sid("b")));
}

#[test]
fn line_input_and_wizard() {
    let c = cfg();
    let none = |_: &SessionId| false;
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &none,
    };
    let mut s = st(&c);
    s.selected = Some(sid("a"));
    reduce(&mut s, LineInput, &ctx);
    type_text(&mut s, "hello");
    backspace(&mut s);
    match reduce(&mut s, Submit, &ctx).as_slice() {
        [Cmd::SendLine { line, .. }] => assert_eq!(line, "hell"),
        o => panic!("{o:?}"),
    }
    assert!(matches!(s.mode, Mode::Normal));

    reduce(&mut s, OpenWizard("spawn".into()), &ctx);
    assert!(matches!(s.mode, Mode::Wizard));
    type_text(&mut s, "bad");
    assert!(reduce(&mut s, Submit, &ctx).is_empty());
    assert!(s.toast.is_some() && matches!(s.mode, Mode::Wizard));
    type_text(&mut s, "acme/api");
    reduce(&mut s, Submit, &ctx);
    type_text(&mut s, "do it");
    assert!(matches!(&reduce(&mut s, Submit, &ctx)[..], [Cmd::Spawn(r)] if r.task == "do it"));
    assert!(matches!(s.mode, Mode::Normal) && s.wizard.is_none());
    reduce(&mut s, OpenWizard("spawn".into()), &ctx);
    reduce(&mut s, Cancel, &ctx);
    assert!(matches!(s.mode, Mode::Normal));
}

#[test]
fn select_help_and_cancel() {
    use neil_ui::{Action, ReduceCtx, UiState, reduce};
    let c = cfg();
    let v = vec![view("a", Light::Green, "working", None)];
    let mut st = UiState {
        board: board(&c, &v, Default::default()),
        ..Default::default()
    };
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
    };
    assert!(reduce(&mut st, Action::Select(sid("a")), &ctx).is_empty());
    assert_eq!(st.selected, Some(sid("a")));
    // unknown ids (stale click) never become the selection
    reduce(&mut st, Action::Select(sid("ghost")), &ctx);
    assert_eq!(st.selected, Some(sid("a")));
    reduce(&mut st, Action::ToggleHelp, &ctx);
    assert!(st.help);
    reduce(&mut st, Action::Cancel, &ctx);
    assert!(!st.help);
}

#[test]
fn pill_click_cycles_sessions_with_that_light() {
    let c = cfg();
    let v = vec![
        view("a", Light::Green, "working", None),
        view("b", Light::Red, "needs_me", None),
        view("c", Light::Green, "working", None),
    ];
    let mut s = UiState {
        board: board(&c, &v, Default::default()),
        ..Default::default()
    };
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
    };
    let jump = |s: &mut UiState| {
        reduce(s, JumpLight(Light::Green), &ctx);
        s.selected.clone().unwrap()
    };
    let first = jump(&mut s);
    let second = jump(&mut s);
    assert_ne!(first, second);
    assert_eq!(jump(&mut s), first); // wraps
    assert!([sid("a"), sid("c")].contains(&first));
    reduce(&mut s, JumpLight(Light::Blue), &ctx);
    assert_eq!(s.toast.as_ref().unwrap().kind, ToastKind::Warn);
    assert_eq!(s.selected, Some(first)); // unchanged
}

#[test]
fn refusals_are_warnings_and_say_nothing_was_sent() {
    let c = cfg();
    let v = vec![view("b", Light::Red, "needs_me", None)];
    let mut s = UiState {
        board: board(&c, &v, Default::default()),
        selected: Some(sid("b")),
        ..Default::default()
    };
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None, // terminal not hosted here
        has_decision: &|_| true,
    };
    for a in [AnswerYes, LineInput, Compact] {
        assert!(reduce(&mut s, a, &ctx).is_empty());
        let t = s.toast.clone().unwrap();
        assert_eq!(t.kind, ToastKind::Warn);
        assert!(t.text.contains("nothing was sent"), "{}", t.text);
        assert!(matches!(s.mode, Mode::Normal));
    }
}
