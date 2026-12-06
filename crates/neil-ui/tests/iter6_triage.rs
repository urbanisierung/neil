//! Iteration 6 (inbox depth): the inbox opens on its top row, terminal context under the
//! question, skip / snooze from the list, wait-time tone, copy of the question and of a
//! search match. Safety focus: none of the new keys ever answers; every move the app makes
//! restarts the answer hold; what is shown is redacted.
mod common;
use common::*;
use neil_board::{BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_orchestrator::OverlayEdit;
use neil_runner::PtyGuard;
use neil_ui::{
    Action::*,
    inbox::{self, WaitTone},
    keymap::KeyChord,
    model::{HOLD_MS, hold_step},
    *,
};
use std::time::Instant;

const SCREEN: &str = "\
$ cargo test
   Compiling api v0.1.0

test auth::login ... ok
export GITHUB_TOKEN=ghp_abcdefghijklmnopqrstuvwxyz0123456789
────────────────────
test result: 12 passed
Run tests?
❯ 1. Yes
  2. Always
  3. No
";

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

/// a, b, c need you; w works.
fn views() -> Vec<SessionView> {
    let mut v = vec![
        view("a", Light::Red, "needs_me", None),
        view("b", Light::Red, "needs_me", None),
        view("c", Light::Red, "needs_me", None),
        view("w", Light::Green, "working", None),
    ];
    for s in v.iter_mut().take(3) {
        s.attention = vec![neil_rules::AttentionHit {
            name: "decision".into(),
            priority: 100,
            notify: vec![],
        }];
    }
    v
}

/// Inbox order: b (since 100), a (since 900), c (unknown).
fn state(v: &[SessionView]) -> UiState {
    let c = cfg();
    let mut st = UiState::default();
    set_board(&mut st, board(&c, v, BoardFilter::default()));
    st.inbox_waits.insert(sid("a"), 900);
    st.inbox_waits.insert(sid("b"), 100);
    st
}

macro_rules! ctx {
    ($c:expr, $v:expr) => {
        ReduceCtx {
            cfg: &$c,
            guard: &guard,
            has_decision: &|id| {
                $v.iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| $v.iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|_| Some(SCREEN.into()),
            now: 1000,
        }
    };
}

fn answers(cmds: &[Cmd]) -> usize {
    cmds.iter()
        .filter(|c| {
            matches!(
                c,
                Cmd::Answer { .. } | Cmd::SendLine { .. } | Cmd::Compact { .. }
            )
        })
        .count()
}

fn key(k: &str) -> KeyChord {
    KeyChord::from_key_name(k, false, false, false)
}

fn ctrl(k: &str, shift: bool) -> KeyChord {
    KeyChord::from_key_name(k, true, shift, false)
}

/// The hold as the shell runs it: true while answers are held.
fn hold_is_full(st: &UiState, seen: &mut u64, left: &mut u32) -> bool {
    !hold_step(st.jumped, st.jump_seq, seen, left, 40) && *left == HOLD_MS
}

fn view_of(st: &UiState, v: &[SessionView]) -> inbox::InboxView {
    let km = Keymap::defaults();
    inbox::inbox_view(st, v, &|_| Some(SCREEN.into()), &|_| true, &km, 1000)
}

// ---- 1. opens on the top row --------------------------------------------------------------

#[test]
fn inbox_opens_on_the_top_row_even_when_another_waiting_session_was_selected() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    // a needs you too, but b has waited longest
    st.selected = Some(sid("a"));
    st.term_back = 30;
    let (mut seen, mut left) = (st.jump_seq, 0u32);
    let cmds = reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert!(cmds.is_empty());
    assert!(matches!(st.mode, Mode::Inbox));
    assert_eq!(st.selected, Some(sid("b")), "top row = longest waiting");
    assert!(st.jumped, "app-driven move: answers are held");
    assert!(hold_is_full(&st, &mut seen, &mut left));
    assert_eq!(st.term_back, 0, "the terminal is back at live");
    // an answer inside the hold goes nowhere
    assert_eq!(answers(&reduce(&mut st, AnswerYes, &ctx!(c, v))), 0);
    let iv = view_of(&st, &v);
    assert!(iv.rows[0].selected);
    assert_eq!(
        iv.rows.iter().map(|r| r.pos).collect::<Vec<_>>(),
        [1, 2, 3],
        "rows are numbered in inbox order"
    );
    assert_eq!(iv.rows[0].id, sid("b"));
}

#[test]
fn opening_always_holds_answers_even_when_the_top_row_was_already_selected() {
    let (c, v) = (cfg(), views());
    // Shift+I over a scrolled-back terminal, the top row already selected
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    st.term_back = 5;
    let (mut seen, mut left) = (st.jump_seq, 0u32);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert_eq!((st.selected.clone(), st.term_back), (Some(sid("b")), 0));
    assert!(st.jumped);
    assert!(hold_is_full(&st, &mut seen, &mut left));
    assert_eq!(answers(&reduce(&mut st, AnswerYes, &ctx!(c, v))), 0);
    // fresh state (as after `--inbox`), one session waiting
    let mut one = views();
    for i in [0, 2] {
        one[i].facts.state = "working".into();
        one[i].attention.clear();
    }
    let mut st = UiState::default();
    set_board(&mut st, board(&c, &one, BoardFilter::default()));
    st.jumped = false;
    reduce(&mut st, ToggleInbox, &ctx!(c, one));
    assert!(matches!(st.mode, Mode::Inbox));
    assert_eq!(st.selected, Some(sid("b")));
    assert_eq!(answers(&reduce(&mut st, AnswerYes, &ctx!(c, one))), 0);
    assert_eq!(answers(&reduce(&mut st, AnswerOption(1), &ctx!(c, one))), 0);
}

#[test]
fn the_inbox_opens_only_from_the_plain_view_and_still_closes() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    st.mode = Mode::LineInput {
        buf: "half a line".into(),
        id: sid("a"),
    };
    let seq = st.jump_seq;
    assert!(reduce(&mut st, ToggleInbox, &ctx!(c, v)).is_empty());
    assert!(matches!(&st.mode, Mode::LineInput { buf, .. } if buf == "half a line"));
    assert_eq!((st.selected.clone(), st.jump_seq), (Some(sid("a")), seq));
    for m in [
        Mode::Wizard,
        Mode::Palette,
        Mode::Filter,
        Mode::Search,
        Mode::Notices,
    ] {
        st.mode = m;
        reduce(&mut st, ToggleInbox, &ctx!(c, v));
        assert!(!matches!(st.mode, Mode::Inbox | Mode::Normal));
    }
    st.mode = Mode::Normal;
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Inbox));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert!(matches!(st.mode, Mode::Normal), "closing still works");
}

#[test]
fn a_second_snooze_inside_the_hold_is_refused_in_words() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false; // the hold after opening is over
    let mut cmds = reduce(&mut st, InboxSnooze, &ctx!(c, v));
    cmds.extend(reduce(&mut st, InboxSnooze, &ctx!(c, v)));
    match &cmds[..] {
        [Cmd::Overlay { id, .. }] => assert_eq!(id, &sid("b"), "the first row only"),
        o => panic!("{o:?}"),
    }
    assert_eq!(
        st.selected,
        Some(sid("a")),
        "the second press moved nothing"
    );
    assert!(st.toast.as_ref().unwrap().text.contains("then snooze"));
}

#[test]
fn a_secret_spanning_lines_above_the_prompt_is_redacted_whole() {
    let pem = "\
build ok
-----BEGIN RSA PRIVATE KEY-----
MIIEowIBAAKCAQEAxPEMLINEONEabcdefghijklmnopqrstuvwxyz0123456789ABCD
PEMLINETWOabcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTUV
PEMLINETHREEabcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRST
PEMLINEFOURabcdefghijklmnopqrstuvwxyz0123456789ABCDEFGHIJKLMNOPQRSTU
-----END RSA PRIVATE KEY-----
Deploy with this key? (y/n)
";
    let l = inbox::context_lines(pem, "Deploy with this key? (y/n)").join("\n");
    for part in ["PEMLINE", "MIIEow"] {
        assert!(!l.contains(part), "{l}");
    }
    assert!(l.contains("build ok"), "{l}");
}

// ---- 2. terminal context --------------------------------------------------------------------

#[test]
fn highlighted_row_shows_the_last_lines_above_the_prompt_redacted_and_cut() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    let iv = view_of(&st, &v);
    let ctx_lines = &iv.rows[0].context;
    assert_eq!(ctx_lines.len(), inbox::CONTEXT_LINES);
    assert_eq!(ctx_lines.last().unwrap(), "test result: 12 passed");
    assert_eq!(
        ctx_lines[0], "   Compiling api v0.1.0",
        "blank / border lines skipped"
    );
    let all = ctx_lines.join("\n");
    assert!(
        !all.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "{all}"
    );
    assert!(!all.contains("Run tests?") && !all.contains("Always"));
    // only the highlighted row carries context
    assert!(iv.rows[1..].iter().all(|r| r.context.is_empty()));
}

#[test]
fn context_lines_are_cut_in_the_view_model_and_survive_odd_screens() {
    let long = format!("{}\nQ?\n", "x".repeat(400));
    let l = inbox::context_lines(&long, "Q?");
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].chars().count(), inbox::CONTEXT_COLS);
    assert!(l[0].ends_with('…'));
    assert!(inbox::context_lines("", "Q?").is_empty());
    assert!(inbox::context_lines("Q?\n", "Q?").is_empty());
    // question not on screen: the tail of the screen
    assert_eq!(
        inbox::context_lines("one\n\ntwo\n", "elsewhere"),
        ["one", "two"]
    );
    // multi-byte text is cut on characters
    let wide = format!("{}\nQ?", "é漢".repeat(200));
    assert_eq!(
        inbox::context_lines(&wide, "Q?")[0].chars().count(),
        inbox::CONTEXT_COLS
    );
}

// ---- 3. skip ----------------------------------------------------------------------------------

#[test]
fn skip_moves_to_the_next_waiting_row_wraps_and_never_answers() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let mut st = state(&v);
    st.selected = Some(sid("b"));
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false; // the hold after opening is over
    assert_eq!(km.resolve_in(&key("s"), &st, false), Some(InboxSkip));
    let (mut seen, mut left) = (st.jump_seq, 0u32);
    let mut seq = st.jump_seq;
    for want in ["a", "c", "b"] {
        st.term_back = 12;
        let cmds = reduce(&mut st, InboxSkip, &ctx!(c, v));
        assert!(cmds.is_empty(), "skip issues no command at all: {cmds:?}");
        assert_eq!(st.selected, Some(sid(want)));
        assert!(st.jumped);
        assert_ne!(st.jump_seq, seq, "every skip restarts the hold");
        seq = st.jump_seq;
        assert!(hold_is_full(&st, &mut seen, &mut left));
        assert_eq!(st.term_back, 0);
        assert_eq!(answers(&reduce(&mut st, AnswerYes, &ctx!(c, v))), 0);
        assert_eq!(answers(&reduce(&mut st, AnswerOption(1), &ctx!(c, v))), 0);
        assert_eq!(
            st.selected,
            Some(sid(want)),
            "the held answer moved nothing"
        );
    }
    assert!(matches!(st.mode, Mode::Inbox));
}

#[test]
fn skip_with_one_waiting_session_says_so_and_outside_the_inbox_s_is_stable_order() {
    let (c, mut v) = (cfg(), views());
    for i in [0, 2] {
        v[i].facts.state = "working".into();
        v[i].attention.clear();
    }
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    assert!(reduce(&mut st, InboxSkip, &ctx!(c, v)).is_empty());
    assert_eq!(st.selected, Some(sid("b")));
    assert!(!st.jumped);
    assert!(st.toast.as_ref().unwrap().text.contains("Nothing else"));
    // outside the inbox
    let km = Keymap::defaults();
    assert_eq!(km.resolve(&key("s"), &Mode::Normal), Some(ToggleStable));
    let mut st = state(&v);
    st.selected = Some(sid("w"));
    assert!(reduce(&mut st, InboxSkip, &ctx!(c, v)).is_empty());
    assert_eq!(
        st.selected,
        Some(sid("w")),
        "InboxSkip is inert outside the inbox"
    );
    assert!(reduce(&mut st, InboxSnooze, &ctx!(c, v)).is_empty());
    assert!(reduce(&mut st, CopyQuestion, &ctx!(c, v)).is_empty());
}

// ---- 4. snooze --------------------------------------------------------------------------------

#[test]
fn snooze_in_the_inbox_is_the_gated_overlay_verb_then_advances_with_a_hold() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    assert_eq!(km.resolve_in(&key("z"), &st, false), Some(InboxSnooze));
    let (mut seen, mut left) = (st.jump_seq, 0u32);
    let cmds = reduce(&mut st, InboxSnooze, &ctx!(c, v));
    match &cmds[..] {
        [Cmd::Overlay { id, edit }] => {
            assert_eq!(id, &sid("b"), "the highlighted session");
            assert_eq!(*edit, OverlayEdit::Snooze(Some(3600)));
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(answers(&cmds), 0);
    assert_eq!(st.selected, Some(sid("a")), "on to the next one");
    assert!(st.jumped);
    assert!(hold_is_full(&st, &mut seen, &mut left));
    assert_eq!(answers(&reduce(&mut st, AnswerYes, &ctx!(c, v))), 0);
    // the same command `z` issues outside the inbox
    let mut n = state(&v);
    n.selected = Some(sid("b"));
    assert!(matches!(
        &reduce(&mut n, Snooze, &ctx!(c, v))[..],
        [Cmd::Overlay {
            edit: OverlayEdit::Snooze(Some(3600)),
            ..
        }]
    ));
}

#[test]
fn snooze_in_the_inbox_respects_overlay_allow_in_words_and_stays_put() {
    let (mut c, v) = (cfg(), views());
    c.overlay.allow.retain(|k| k != "snooze");
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    let seq = st.jump_seq;
    assert!(reduce(&mut st, InboxSnooze, &ctx!(c, v)).is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("switched off"));
    assert_eq!(st.selected, Some(sid("b")), "refused: nothing moved");
    assert_eq!(st.jump_seq, seq);
}

#[test]
fn snooze_ignores_marks_and_a_selection_that_is_not_a_listed_row() {
    let (c, v) = (cfg(), views());
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    st.jumped = false;
    st.marked.insert(sid("w"));
    match &reduce(&mut st, InboxSnooze, &ctx!(c, v))[..] {
        [Cmd::Overlay { id, .. }] => assert_eq!(id, &sid("b")),
        o => panic!("only the highlighted row: {o:?}"),
    }
    st.selected = Some(sid("w"));
    assert!(reduce(&mut st, InboxSnooze, &ctx!(c, v)).is_empty());
    assert!(reduce(&mut st, CopyQuestion, &ctx!(c, v)).is_empty());
}

// ---- 5. wait tone -----------------------------------------------------------------------------

#[test]
fn wait_tone_thresholds_and_rows_carry_it() {
    assert_eq!(inbox::wait_tone(0), WaitTone::Normal);
    assert_eq!(inbox::wait_tone(299), WaitTone::Normal);
    assert_eq!(inbox::wait_tone(300), WaitTone::Warn);
    assert_eq!(inbox::wait_tone(899), WaitTone::Warn);
    assert_eq!(inbox::wait_tone(900), WaitTone::Hot);
    assert_eq!(inbox::wait_tone(u64::MAX), WaitTone::Hot);
    let v = views();
    let mut st = state(&v);
    st.mode = Mode::Inbox;
    st.selected = Some(sid("b"));
    // at 1000: b waits 900 s (hot), a 100 s (normal), c unknown (normal)
    let iv = view_of(&st, &v);
    let tones: Vec<_> = iv.rows.iter().map(|r| r.wait_tone).collect();
    assert_eq!(tones, [WaitTone::Hot, WaitTone::Normal, WaitTone::Normal]);
    st.inbox_waits.insert(sid("a"), 600);
    assert_eq!(view_of(&st, &v).rows[1].wait_tone, WaitTone::Warn);
    assert_eq!(WaitTone::Hot.class(), "inbox-wait hot");
}

#[test]
fn wait_tone_colours_exist_and_read_on_the_inbox_surfaces_in_both_themes() {
    use neil_ui::contrast::{parse_hex, ratio, tokens};
    let css = include_str!("../assets/neil.css");
    for class in [
        ".inbox-wait.warn",
        ".inbox-wait.hot",
        ".inbox-ctx-line",
        ".inbox-pos",
    ] {
        assert!(css.contains(class), "{class}");
    }
    for light in [false, true] {
        let t = tokens(css, light);
        let hex = |k: &str| parse_hex(&t[k]).unwrap_or_else(|| panic!("{k}"));
        for fg in ["warn-fg", "red-fg", "fg-dim"] {
            for bg in ["bg-raised", "sel", "bg-hover"] {
                let r = ratio(hex(fg), hex(bg));
                assert!(r >= 4.5, "light={light} {fg} on {bg}: {r:.2}");
            }
        }
    }
}

// ---- 6. copy ----------------------------------------------------------------------------------

#[test]
fn copy_question_is_read_only_and_the_text_is_redacted_as_displayed() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    assert_eq!(
        km.resolve_in(&ctrl("y", false), &st, false),
        Some(CopyQuestion)
    );
    let seq = st.jump_seq;
    let cmds = reduce(&mut st, CopyQuestion, &ctx!(c, v));
    assert!(matches!(&cmds[..], [Cmd::CopyQuestion(id)] if id == &sid("b")));
    assert_eq!(answers(&cmds), 0);
    assert_eq!((st.selected.clone(), st.jump_seq), (Some(sid("b")), seq));
    assert!(matches!(st.mode, Mode::Inbox));
    // the command carries no text; a copy command has no "sent" label and types nothing
    assert!(!format!("{cmds:?}").contains("Run tests"));
    assert!(view::cmd_label(&cmds[0], &st.all).is_none());
    assert!(!view::cmd_types(&cmds[0]));
    assert_eq!(inbox::question_text(SCREEN).as_deref(), Some("Run tests?"));
    assert_eq!(inbox::question_text(""), None);
    let secret = "Use token ghp_abcdefghijklmnopqrstuvwxyz0123456789 now? (y/n)";
    let q = inbox::question_text(secret).unwrap_or_default();
    assert!(
        !q.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "{q}"
    );
}

#[test]
fn inbox_questions_on_display_are_redacted() {
    let v = views();
    let mut st = state(&v);
    st.mode = Mode::Inbox;
    st.selected = Some(sid("b"));
    let km = Keymap::defaults();
    let secret = "Use token ghp_abcdefghijklmnopqrstuvwxyz0123456789 now? (y/n)\n";
    let iv = inbox::inbox_view(&st, &v, &|_| Some(secret.into()), &|_| true, &km, 1000);
    for r in &iv.rows {
        let shown = format!("{} {:?} {:?}", r.question, r.card, r.context);
        assert!(
            !shown.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            "{shown}"
        );
    }
}

#[test]
fn copy_match_copies_the_matched_line_only_when_a_search_has_a_match() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let mut st = state(&v);
    st.selected = Some(sid("a"));
    assert_eq!(km.resolve(&ctrl("Y", true), &Mode::Normal), Some(CopyMatch));
    assert_eq!(km.resolve(&ctrl("Y", true), &Mode::Search), Some(CopyMatch));
    assert_eq!(km.key_for(&CopyMatch).as_deref(), Some("Ctrl+Shift+Y"));
    // no search: nothing, in words
    assert!(reduce(&mut st, CopyMatch, &ctx!(c, v)).is_empty());
    assert!(st.toast.as_ref().unwrap().text.contains("No search match"));
    st.search = "err".into();
    assert!(
        reduce(&mut st, CopyMatch, &ctx!(c, v)).is_empty(),
        "query without a match"
    );
    st.search_matches = vec![3, 40, 77];
    st.search_hit = 1;
    st.term_back = 40;
    let cmds = reduce(&mut st, CopyMatch, &ctx!(c, v));
    match &cmds[..] {
        [Cmd::CopyMatch { id, back }] => assert_eq!((id, *back), (&sid("a"), 40)),
        o => panic!("{o:?}"),
    }
    assert_eq!(answers(&cmds), 0);
    assert_eq!(st.term_back, 40, "copying does not scroll");
    assert!(view::cmd_label(&cmds[0], &st.all).is_none());
    // the pure part: the match is the top row of the page read at its offset
    assert_eq!(
        clip::matched_line("  error: boom   \nnext\n").as_deref(),
        Some("  error: boom")
    );
    assert_eq!(clip::matched_line("\nnext"), None);
    assert_eq!(clip::matched_line(""), None);
    // the copy chord is not available in the inbox, and a custom bind cannot smuggle an
    // answer into search through it
    assert_eq!(km.resolve(&ctrl("Y", true), &Mode::Inbox), None);
    let b = |key: &str, action: &str| neil_core::config::Bind {
        key: key.into(),
        action: action.into(),
        view: None,
    };
    let custom = Keymap::defaults()
        .with_config(
            &[b("ctrl+shift+y", "answer_yes"), b("ctrl+y", "answer_yes")],
            &[],
        )
        .unwrap();
    assert_eq!(custom.resolve(&ctrl("Y", true), &Mode::Search), None);
    assert_eq!(custom.resolve(&ctrl("y", false), &Mode::Search), None);
}

// ---- key hygiene for the new keys ---------------------------------------------------------

#[test]
fn new_inbox_keys_do_not_auto_repeat_and_mean_nothing_with_super_held() {
    let (c, v) = (cfg(), views());
    let km = Keymap::defaults();
    let mut st = state(&v);
    reduce(&mut st, ToggleInbox, &ctx!(c, v));
    let chords = [key("s"), key("z"), ctrl("y", false), ctrl("Y", true)];
    for ch in &chords {
        assert_eq!(km.resolve_in(ch, &st, true), None, "repeat {ch:?}");
        assert_eq!(km.resolve_meta(ch, &st, false, true), None, "super {ch:?}");
    }
    st.mode = Mode::Search;
    assert_eq!(km.resolve_in(&ctrl("Y", true), &st, true), None);
    assert_eq!(km.resolve_meta(&ctrl("Y", true), &st, false, true), None);
}

#[test]
fn the_inbox_still_resolves_only_its_own_small_set_of_actions() {
    let km = Keymap::defaults();
    let m = Mode::Inbox;
    let mut seen = vec![];
    let mut all: Vec<KeyChord> = vec![];
    let names = [
        "Enter",
        "Escape",
        "ArrowUp",
        "ArrowDown",
        "ArrowLeft",
        "ArrowRight",
        "Tab",
        "Backspace",
        "Space",
        "PageUp",
        "PageDown",
        "End",
        "?",
        "/",
        "[",
        "]",
        "=",
        "-",
    ];
    let chars: Vec<String> = ('a'..='z').chain('0'..='9').map(String::from).collect();
    for k in names.iter().map(|s| s.to_string()).chain(chars) {
        for (ct, sh, al) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, false),
            (false, false, true),
        ] {
            all.push(KeyChord::from_key_name(&k, ct, sh, al));
        }
    }
    for ch in all {
        if let Some(a) = km.resolve(&ch, &m) {
            assert!(
                matches!(
                    a,
                    AnswerYes
                        | AnswerNo
                        | AnswerEnter
                        | AnswerOption(_)
                        | InboxMove(_)
                        | Cancel
                        | InboxSkip
                        | InboxSnooze
                        // Go to a view works in every mode (plan 3 §3.1).
                        | GoView(_)
                        | CopyQuestion
                ),
                "{ch:?} -> {a:?}"
            );
            seen.push(a);
        }
    }
    for a in [InboxSkip, InboxSnooze, CopyQuestion] {
        assert!(seen.contains(&a), "{a:?}");
    }
    // a custom bind cannot turn the skip / snooze / copy keys into anything else there
    let b = |key: &str, action: &str| neil_core::config::Bind {
        key: key.into(),
        action: action.into(),
        view: None,
    };
    let custom = Keymap::defaults()
        .with_config(&[b("s", "archive"), b("z", "terminate")], &[])
        .unwrap();
    assert_eq!(custom.resolve(&key("s"), &m), None);
    assert_eq!(custom.resolve(&key("z"), &m), None);
}

#[test]
fn new_keys_are_in_the_inbox_footer_and_the_help() {
    let km = Keymap::defaults();
    let foot: Vec<String> = inbox::footer_hints(&km)
        .into_iter()
        .map(|h| format!("{} {}", h.keys, h.label))
        .collect();
    for want in ["s skip", "z snooze 1h", "Ctrl+Y copy question"] {
        assert!(foot.iter().any(|f| f == want), "{want}: {foot:?}");
    }
    assert_eq!(foot.last().map(String::as_str), Some("Shift+I close"));
    assert_eq!(Action::parse("copy_match"), Some(CopyMatch));
    for inert in ["inbox_skip", "inbox_snooze", "copy_question"] {
        assert_eq!(Action::parse(inert), None, "not bindable: {inert}");
    }
}
