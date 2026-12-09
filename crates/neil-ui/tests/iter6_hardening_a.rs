//! Iteration 6 hardening (holistic review): a typed line only ever goes to the session on
//! screen, with a guard issued at Enter; `/compact` and opening the line prompt are held
//! like answers; palette session commands run only for the session they were listed for;
//! inbox option labels are redacted; `y` / `n` on a numbered menu is refused, not sent.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;
use neil_ui::{Action::*, inbox, *};
use std::{cell::Cell, time::Instant};

const MENU: &str = "Run tests?\n❯ 1. Yes\n  2. Always\n  3. No\n";
const YESNO: &str = "Overwrite the file? (y/n)\n";

fn guard(id: &SessionId) -> Option<PtyGuard> {
    Some(PtyGuard {
        session_id: id.clone(),
        pid: 9,
        state: "needs_me".into(),
        generation: 1,
        fingerprint: None,
        issued_at: Instant::now(),
    })
}

fn views() -> Vec<SessionView> {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Red, "needs_me", None),
        view("w", Light::Green, "working", None),
    ];
    for s in v.iter_mut().take(2) {
        s.attention = vec![neil_rules::AttentionHit {
            name: "decision".into(),
            priority: 100,
            notify: vec![],
        }];
    }
    v
}

fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState {
        layout: neil_ui::model::LayoutKind::Classic,
        ..UiState::default()
    };
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st.inbox_waits.insert(sid("a"), 100);
    st.inbox_waits.insert(sid("b"), 900);
    st.jumped = false;
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr, $guard:expr, $screen:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: $guard,
            has_decision: &|id| {
                $v.iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| Some($screen.into()),
            now: 1000,
        }
    };
    ($c:expr, $v:expr) => {
        ctx!($c, $v, &guard, MENU)
    };
}

fn typed(cmds: &[Cmd]) -> usize {
    cmds.iter()
        .filter(|c| {
            matches!(
                c,
                Cmd::Answer { .. } | Cmd::SendLine { .. } | Cmd::Compact { .. }
            )
        })
        .count()
}

fn open_line(st: &mut UiState, c: &neil_core::config::Config, v: &[SessionView], text: &str) {
    st.selected = Some(sid("a"));
    assert!(reduce(st, LineInput, &ctx!(*c, v)).is_empty());
    assert!(matches!(&st.mode, Mode::LineInput { id, .. } if id == &sid("a")));
    type_text(st, text);
}

// ---- 1 + 2: the typed line ------------------------------------------------------------------

#[test]
fn a_line_is_sent_with_a_guard_issued_at_enter_for_the_selected_session() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    let calls = Cell::new(0u32);
    let counting = |id: &SessionId| {
        calls.set(calls.get() + 1);
        guard(id)
    };
    st.selected = Some(sid("a"));
    reduce(&mut st, LineInput, &ctx!(c, v, &counting, MENU));
    type_text(&mut st, "use the other branch");
    let before = calls.get();
    let issued = Instant::now();
    let cmds = reduce(&mut st, Submit, &ctx!(c, v, &counting, MENU));
    assert_eq!(calls.get(), before + 1, "the guard is asked for at Enter");
    match &cmds[..] {
        [Cmd::SendLine { guard, line }] => {
            assert_eq!(guard.session_id, sid("a"));
            assert_eq!(line, "use the other branch");
            assert!(guard.issued_at >= issued, "a fresh guard, not one from `i`");
        }
        o => panic!("{o:?}"),
    }
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn selecting_another_session_while_typing_drops_the_line_in_words() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "rm -rf build");
    assert!(reduce(&mut st, Select(sid("b")), &ctx!(c, v)).is_empty());
    assert_eq!(st.selected, Some(sid("b")));
    assert!(matches!(st.mode, Mode::Normal), "{:?}", st.mode);
    assert!(st.toast.as_ref().unwrap().text.contains("line not sent"));
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(typed(&cmds), 0, "{cmds:?}");
}

#[test]
fn a_board_change_that_moves_the_selection_drops_the_line() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "yes please");
    // a leaves the board: the app repairs the selection
    let rest: Vec<SessionView> = v
        .iter()
        .filter(|s| s.facts.id != sid("a"))
        .cloned()
        .collect();
    set_board(&mut st, board(&c, &rest, BoardFilter::default()));
    assert_ne!(st.selected, Some(sid("a")));
    assert!(matches!(st.mode, Mode::Normal), "{:?}", st.mode);
    assert!(st.toast.as_ref().unwrap().text.contains("line not sent"));
    assert_eq!(typed(&reduce(&mut st, Submit, &ctx!(c, rest))), 0);
}

#[test]
fn a_filter_that_moves_the_selection_drops_the_line_too() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "x");
    neil_ui::actions::set_query(&mut st, "t-w".into());
    if st.selected != Some(sid("a")) {
        assert!(matches!(st.mode, Mode::Normal));
    }
    assert_eq!(typed(&reduce(&mut st, Submit, &ctx!(c, v))), 0);
}

#[test]
fn submit_never_sends_when_the_mode_targets_a_session_that_is_not_selected() {
    // Belt and braces: a state no path should produce any more.
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    st.mode = Mode::LineInput {
        buf: "to a".into(),
        id: sid("a"),
    };
    let cmds = reduce(&mut st, Submit, &ctx!(c, v));
    assert_eq!(typed(&cmds), 0, "{cmds:?}");
    assert!(matches!(st.mode, Mode::Normal));
}

#[test]
fn a_refused_guard_at_enter_keeps_the_mode_and_the_text() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "a long, slowly typed line");
    let none = |_: &SessionId| None;
    let cmds = reduce(&mut st, Submit, &ctx!(c, v, &none, MENU));
    assert!(cmds.is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("nothing was sent"));
    match &st.mode {
        Mode::LineInput { buf, id } => {
            assert_eq!((buf.as_str(), id), ("a long, slowly typed line", &sid("a")));
        }
        m => panic!("{m:?}"),
    }
    // and it goes out once the terminal is there again
    assert_eq!(typed(&reduce(&mut st, Submit, &ctx!(c, v))), 1);
}

#[test]
fn the_line_prompt_names_its_session_even_when_a_filter_hides_it() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "");
    let label = |st: &UiState| {
        view::prompt_view(st, &c)
            .map(|p| p.label)
            .unwrap_or_default()
    };
    assert!(label(&st).contains("t-a"), "{}", label(&st));
    // the shown board no longer holds it, the full one does
    st.board = board(&c, &v[1..], BoardFilter::default());
    assert!(label(&st).contains("t-a"), "{}", label(&st));
}

// ---- 3: holds for /compact and the line prompt; palette ------------------------------------

#[test]
fn compact_and_line_input_are_held_after_an_app_move_and_over_history() {
    let (c, v) = (cfg(), views());
    for a in [Compact, LineInput] {
        let mut st = state(&v);
        st.selected = Some(sid("a"));
        st.mark_jumped();
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(cmds.is_empty(), "{a:?} inside the hold: {cmds:?}");
        assert!(matches!(st.mode, Mode::Normal), "{a:?}");
        assert!(
            st.toast
                .as_ref()
                .unwrap()
                .text
                .contains("selection just changed")
        );
        st.jumped = false;
        st.term_back = 12;
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(cmds.is_empty(), "{a:?} over history: {cmds:?}");
        assert!(matches!(st.mode, Mode::Normal), "{a:?}");
        assert!(st.toast.as_ref().unwrap().text.contains("scrolled back"));
        st.term_back = 0;
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(
            typed(&cmds) == 1 || matches!(st.mode, Mode::LineInput { .. }),
            "{a:?} works once it is safe"
        );
    }
}

#[test]
fn a_palette_session_command_runs_only_for_the_session_it_was_listed_for() {
    let (c, v) = (cfg(), views());
    let pick = |st: &UiState, a: &Action| {
        st.palette
            .iter()
            .position(|i| &i.action == a && i.detail == "session")
            .unwrap_or_else(|| panic!("{a:?} not listed"))
    };
    for a in [Compact, LineInput, TogglePin] {
        // unchanged selection: runs
        let mut st = state(&v);
        st.selected = Some(sid("a"));
        reduce(&mut st, Palette, &ctx!(c, v));
        assert_eq!(st.palette_for, Some(sid("a")));
        let i = pick(&st, &a);
        let cmds = reduce(&mut st, PickHit(i), &ctx!(c, v));
        assert!(
            !cmds.is_empty() || matches!(st.mode, Mode::LineInput { .. }),
            "{a:?} runs for the listed session"
        );
        // the selection moved while the palette was open (board repair): refused in words
        let mut st = state(&v);
        st.selected = Some(sid("a"));
        reduce(&mut st, Palette, &ctx!(c, v));
        let i = pick(&st, &a);
        st.selected = Some(sid("b"));
        st.jumped = false;
        let cmds = reduce(&mut st, PickHit(i), &ctx!(c, v));
        assert!(cmds.is_empty(), "{a:?}: {cmds:?}");
        assert!(matches!(st.mode, Mode::Normal), "{a:?}");
        assert!(st.toast.as_ref().unwrap().text.contains("nothing was done"));
    }
    // jumping to a session from the palette is not a session command: still works
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    reduce(&mut st, Palette, &ctx!(c, v));
    let i = st
        .palette
        .iter()
        .position(|i| i.action == Select(sid("w")))
        .unwrap();
    st.selected = Some(sid("b"));
    reduce(&mut st, PickHit(i), &ctx!(c, v));
    assert_eq!(st.selected, Some(sid("w")));
}

// ---- 4: redaction of option labels ----------------------------------------------------------

#[test]
fn inbox_option_labels_and_the_confirm_button_are_redacted() {
    let v = views();
    let mut st = state(&v);
    st.mode = Mode::Inbox;
    st.selected = Some(sid("b"));
    let km = Keymap::defaults();
    let secret = "ghp_abcdefghijklmnopqrstuvwxyz0123456789";
    let screen = format!("Which token?\n❯ 1. Use {secret}\n  2. Use {secret} always\n  3. No\n");
    let iv = inbox::inbox_view(&st, &v, &|_| Some(screen.clone()), &|_| true, &km, 1000);
    assert_eq!(iv.rows.len(), 2);
    let card = iv
        .rows
        .iter()
        .find_map(|r| r.card.as_ref())
        .expect("highlighted card");
    assert_eq!(card.options.len(), 3);
    assert!(card.choices.iter().any(|c| c.label.starts_with("confirm")));
    assert!(iv.rows.iter().all(|r| r.options.len() == 3));
    for r in &iv.rows {
        let shown = format!("{:?}", r);
        assert!(!shown.contains(secret), "{shown}");
    }
}

// ---- 5: y / n on a numbered menu --------------------------------------------------------------

#[test]
fn yes_no_on_a_numbered_menu_is_refused_in_words_and_does_not_advance() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    let top = st.selected.clone();
    let seq = st.jump_seq;
    for a in [AnswerYes, AnswerNo] {
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(cmds.is_empty(), "{a:?}: {cmds:?}");
        assert_eq!(st.selected, top, "{a:?} must not advance");
        assert_eq!(st.jump_seq, seq);
        assert!(st.toast.as_ref().unwrap().text.contains("numbered menu"));
    }
    // the menu's own answers still go out and advance
    reduce(&mut st, AnswerOption(1), &ctx!(c, v)); // D1: select
    let cmds = reduce(&mut st, AnswerEnter, &ctx!(c, v));
    assert_eq!(typed(&cmds), 1);
    assert_ne!(st.selected, top);
    // outside the inbox, with auto-advance: the same refusal
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    st.advance = true;
    assert!(reduce(&mut st, AnswerYes, &ctx!(c, v)).is_empty());
    assert_eq!(st.selected, Some(sid("a")));
    // a yes / no prompt takes y as before
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    assert_eq!(
        typed(&reduce(&mut st, AnswerYes, &ctx!(c, v, &guard, YESNO))),
        1
    );
}

// ---- verification pass ------------------------------------------------------------------------

#[test]
fn reply_and_compact_behind_the_inbox_need_a_listed_row() {
    let (c, v) = (cfg(), views());
    for a in [LineInput, Compact] {
        let mut st = state(&v);
        st.mode = Mode::Inbox;
        st.selected = Some(sid("w")); // not a waiting row
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(cmds.is_empty(), "{a:?}: {cmds:?}");
        assert!(matches!(st.mode, Mode::Inbox), "{a:?}");
        assert!(st.toast.as_ref().unwrap().text.contains("Pick a session"));
        st.selected = Some(sid("a"));
        let cmds = reduce(&mut st, a.clone(), &ctx!(c, v));
        assert!(
            typed(&cmds) == 1 || matches!(st.mode, Mode::LineInput { .. }),
            "{a:?} works on the highlighted row"
        );
    }
}

#[test]
fn submit_of_a_line_is_held_like_an_answer_and_keeps_the_text() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    open_line(&mut st, &c, &v, "keep me");
    let kept = |st: &UiState| matches!(&st.mode, Mode::LineInput { buf, id } if buf == "keep me" && id == &sid("a"));
    st.mark_jumped();
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(kept(&st), "{:?}", st.mode);
    assert!(
        st.toast
            .as_ref()
            .unwrap()
            .text
            .contains("selection just changed")
    );
    st.jumped = false;
    st.term_back = 3;
    assert!(reduce(&mut st, Submit, &ctx!(c, v)).is_empty());
    assert!(kept(&st), "{:?}", st.mode);
    assert!(st.toast.as_ref().unwrap().text.contains("scrolled back"));
    st.term_back = 0;
    assert_eq!(typed(&reduce(&mut st, Submit, &ctx!(c, v))), 1);
}

#[test]
fn yes_no_without_a_readable_screen_sends_nothing() {
    let (c, v) = (cfg(), views());
    let no_screen = ReduceCtx {
        cfg: &c,
        guard: &guard,
        has_decision: &|_| true,
        view: &|id| v.iter().find(|v| &v.facts.id == id).cloned(),
        screen: &|_| None,
        now: 1000,
    };
    for a in [AnswerYes, AnswerNo] {
        let mut st = state(&v);
        st.selected = Some(sid("a"));
        st.advance = true;
        let cmds = reduce(&mut st, a.clone(), &no_screen);
        assert!(cmds.is_empty(), "{a:?}: {cmds:?}");
        assert_eq!(st.selected, Some(sid("a")));
        assert!(st.toast.as_ref().unwrap().text.contains("nothing was sent"));
    }
}

#[test]
fn a_board_repair_of_the_selection_clears_the_search_too() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    st.search = "error".into();
    st.search_matches = vec![4, 9];
    st.search_hit = 1;
    st.search_jump = true;
    st.term_back = 9;
    let rest: Vec<SessionView> = v
        .iter()
        .filter(|s| s.facts.id != sid("a"))
        .cloned()
        .collect();
    set_board(&mut st, board(&c, &rest, BoardFilter::default()));
    assert_ne!(st.selected, Some(sid("a")));
    assert!(st.search.is_empty() && st.search_matches.is_empty());
    assert_eq!((st.search_hit, st.search_jump, st.term_back), (0, false, 0));
    // a board change that leaves the selection alone leaves the search alone
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    st.search = "error".into();
    st.search_matches = vec![4];
    set_board(&mut st, board(&c, &v[..2], BoardFilter::default()));
    assert_eq!(st.selected, Some(sid("a")));
    assert_eq!((st.search.as_str(), st.search_matches.len()), ("error", 1));
}
