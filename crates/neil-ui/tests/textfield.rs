//! The shared text field: every text mode edits a `LineEdit` through `textfield::edit_key`
//! (caret, selection, undo, wrap), before the keymap sees the chord.
mod common;
use neil_core::config::{Config, load_outcome};
use neil_ui::{
    textfield::{self, EditResult, Piece},
    *,
};

fn guard(_: &neil_core::SessionId) -> Option<neil_runner::PtyGuard> {
    None
}

fn cfg() -> Config {
    load_outcome(&[]).unwrap().cfg
}

fn ctx(c: &Config) -> ReduceCtx<'_> {
    ReduceCtx {
        cfg: c,
        guard: &guard,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 1000,
    }
}

/// The wizard at its free-text prompt (repository and where answered).
fn at_prompt(c: &Config) -> UiState {
    let mut st = UiState {
        win_w: 1280.0,
        ..UiState::default()
    };
    reduce(&mut st, Action::OpenWizard("spawn".into()), &ctx(c));
    for t in ["acme/api", "cloud"] {
        st.input = t.into();
        reduce(&mut st, Action::Submit, &ctx(c));
    }
    assert!(st.input.multiline, "the prompt step is multi-line");
    st
}

fn chord(s: &str) -> KeyChord {
    s.parse().unwrap()
}

/// A key as the window delivers it: printable text arrives as `typed`.
fn press(st: &mut UiState, c: &Config, key: &str) -> EditResult {
    let k = chord(key);
    let r = textfield::edit_key(st, &k, None);
    if let EditResult::Do(a) = &r {
        reduce(st, a.clone(), &ctx(c));
    }
    r
}

fn text(st: &mut UiState, t: &str) {
    let r = textfield::edit_key(st, &KeyChord::plain("x"), Some(t));
    assert_eq!(r, EditResult::Handled);
}

#[test]
fn the_prompt_is_a_real_editor() {
    let c = cfg();
    let mut st = at_prompt(&c);
    text(&mut st, "hello world");
    for _ in 0..5 {
        press(&mut st, &c, "left");
    }
    text(&mut st, "X");
    assert_eq!(st.input, "hello Xworld", "typing inserts at the caret");
    // Shift+Enter breaks the line; the next line is editable too
    press(&mut st, &c, "shift+enter");
    text(&mut st, "more");
    assert_eq!(st.input, "hello X\nmoreworld");
    // Ctrl+A selects everything; typing replaces it
    press(&mut st, &c, "ctrl+a");
    assert_eq!(st.input.selected_text(), Some("hello X\nmoreworld"));
    text(&mut st, "new");
    assert_eq!(st.input, "new");
    // Ctrl+Z brings the replaced text back, Ctrl+Y redoes
    press(&mut st, &c, "ctrl+z");
    assert_eq!(st.input, "hello X\nmoreworld");
    press(&mut st, &c, "ctrl+y");
    assert_eq!(st.input, "new");
}

#[test]
fn home_end_and_word_moves_work_and_enter_submits() {
    let c = cfg();
    let mut st = at_prompt(&c);
    text(&mut st, "fix the bug");
    press(&mut st, &c, "home");
    assert_eq!(st.input.cursor, 0);
    press(&mut st, &c, "ctrl+right");
    assert_eq!(st.input.cursor, 3);
    press(&mut st, &c, "shift+end");
    assert_eq!(st.input.selected_text(), Some(" the bug"));
    press(&mut st, &c, "ctrl+backspace");
    assert_eq!(st.input, "fix", "delete the selection");
    // Enter commits through the reducer: the session starts with the typed prompt
    let k = chord("enter");
    let r = textfield::edit_key(&mut st, &k, None);
    assert_eq!(r, EditResult::Do(Action::Submit));
    let cmds = reduce(&mut st, Action::Submit, &ctx(&c));
    assert!(
        cmds.iter()
            .any(|m| matches!(m, Cmd::Spawn(r) if r.task == "fix"))
    );
}

#[test]
fn up_on_the_first_line_falls_through_to_the_choice_list() {
    let c = cfg();
    let km = Keymap::defaults();
    let mut st = at_prompt(&c);
    text(&mut st, "one");
    // first line: not the editor's, the keymap moves the highlight
    let up = chord("up");
    assert_eq!(textfield::edit_key(&mut st, &up, None), EditResult::Pass);
    assert_eq!(km.resolve(&up, &st.mode), Some(Action::ChoicePrev));
    // second line: the caret moves instead
    press(&mut st, &c, "shift+enter");
    text(&mut st, "two");
    assert_eq!(textfield::edit_key(&mut st, &up, None), EditResult::Handled);
    assert!(st.input.cursor < 4);
    // down on the last line passes again
    press(&mut st, &c, "down");
    let down = chord("down");
    assert_eq!(textfield::edit_key(&mut st, &down, None), EditResult::Pass);
}

#[test]
fn right_at_the_end_still_descends_and_empty_backspace_steps_back() {
    let c = cfg();
    let km = Keymap::defaults();
    let mut st = at_prompt(&c);
    let right = chord("right");
    assert_eq!(textfield::edit_key(&mut st, &right, None), EditResult::Pass);
    assert_eq!(km.resolve(&right, &st.mode), Some(Action::WizardDescend));
    // the prompt is empty: backspace goes back one field
    let step = st.wizard.as_ref().unwrap().step;
    press(&mut st, &c, "backspace");
    assert!(st.wizard.as_ref().unwrap().step < step);
}

#[test]
fn editing_chords_never_reach_a_global_shortcut() {
    let c = cfg();
    let mut st = at_prompt(&c);
    for k in [
        "ctrl+a",
        "ctrl+c",
        "ctrl+x",
        "ctrl+z",
        "ctrl+y",
        "ctrl+w",
        "ctrl+u",
        "ctrl+k",
        "ctrl+left",
        "ctrl+right",
        "ctrl+backspace",
        "ctrl+delete",
        "alt+left",
        "alt+right",
        "shift+left",
        "shift+home",
        "home",
        "end",
        "left",
        "delete",
    ] {
        assert!(textfield::is_edit_chord(&chord(k)), "{k}");
        st.input = "abc def".into();
        assert_ne!(
            press(&mut st, &c, k),
            EditResult::Pass,
            "{k} is the field's"
        );
    }
    assert!(matches!(st.mode, Mode::Wizard), "still in the form");
    // plain letters are text, not shortcuts (`q`, `j`, `?` …)
    for t in ["q", "j", "?", "n"] {
        text(&mut st, t);
    }
    assert!(matches!(st.mode, Mode::Wizard));
    assert!(st.input.as_str().ends_with("qj?n"));
    // paste is asked for, not guessed
    assert_eq!(press(&mut st, &c, "ctrl+v"), EditResult::Paste);
    assert_eq!(press(&mut st, &c, "shift+insert"), EditResult::Paste);
    textfield::paste(&mut st, "PASTED");
    assert!(st.input.as_str().ends_with("PASTED"));
}

#[test]
fn ctrl_enter_still_starts_and_esc_cancels() {
    let c = cfg();
    let mut st = at_prompt(&c);
    assert_eq!(
        textfield::edit_key(&mut st, &chord("ctrl+enter"), None),
        EditResult::Do(Action::WizardStart)
    );
    assert_eq!(
        textfield::edit_key(&mut st, &chord("esc"), None),
        EditResult::Do(Action::Cancel)
    );
}

#[test]
fn the_prompt_wraps_at_the_window_width_and_scrolls() {
    let c = cfg();
    let mut st = at_prompt(&c);
    let cols = textfield::cols(&st);
    assert!((30..120).contains(&cols), "{cols}");
    assert_eq!(st.input.wrap, cols);
    text(&mut st, &"word ".repeat(200));
    let lines = st.input.view();
    assert_eq!(
        lines.len(),
        textfield::PROMPT_ROWS,
        "only the window is drawn"
    );
    assert!(lines.iter().all(|l| l.text.chars().count() <= cols));
    assert!(st.input.more_above(), "the caret is at the end");
    // a narrower window wraps narrower
    st.win_w = 700.0;
    textfield::sync(&mut st, &c);
    assert!(st.input.wrap < cols);
}

#[test]
fn other_modes_share_the_editor_and_their_side_effects() {
    let c = cfg();
    let mut st = UiState::default();
    // palette: typing resets the highlight; caret keys edit mid-text
    reduce(&mut st, Action::Palette, &ctx(&c));
    st.choice = 3;
    text(&mut st, "abc");
    assert_eq!(st.choice, 0);
    press(&mut st, &c, "left");
    text(&mut st, "X");
    assert_eq!(st.input, "abXc");
    // up / down are the list's
    assert_eq!(press(&mut st, &c, "up"), EditResult::Pass);
    reduce(&mut st, Action::Cancel, &ctx(&c));
    // fleet filter: every edit re-filters (set_query semantics)
    let mut st = UiState {
        mode: Mode::Filter,
        ..UiState::default()
    };
    text(&mut st, "zzz");
    assert_eq!(st.query, "zzz");
    press(&mut st, &c, "ctrl+a");
    text(&mut st, "q");
    assert_eq!(st.query, "q");
    // search: limited, edits restart the hit
    let mut st = UiState {
        mode: Mode::Search,
        search_hit: 4,
        ..UiState::default()
    };
    text(&mut st, "abc");
    assert_eq!(st.search_hit, 0);
    text(&mut st, &"y".repeat(200));
    reduce(&mut st, Action::Cancel, &ctx(&c));
    assert!(st.search.is_empty());
    // search keeps ctrl+g / ctrl+y for the keymap
    let mut st = UiState {
        mode: Mode::Search,
        ..UiState::default()
    };
    assert_eq!(press(&mut st, &c, "ctrl+g"), EditResult::Pass);
    assert_eq!(press(&mut st, &c, "ctrl+y"), EditResult::Pass);
}

#[test]
fn normal_mode_has_no_field() {
    let c = cfg();
    let mut st = UiState::default();
    assert!(!textfield::is_active(&st));
    assert_eq!(press(&mut st, &c, "ctrl+a"), EditResult::Pass);
    st.help = true;
    assert!(textfield::is_active(&st), "the help search is a field");
}

#[test]
fn cmd_chords_map_to_the_editing_ones_on_mac() {
    let m = |k: &str, shift: bool, alt: bool| textfield::cmd_chord(k, shift, alt);
    let ch = |ctrl: bool, shift: bool, key: &str| KeyChord {
        ctrl,
        shift,
        alt: false,
        meta: false,
        key: key.into(),
    };
    for k in ["a", "c", "x", "v", "z"] {
        assert_eq!(m(k, false, false), Some(ch(true, false, k)));
    }
    assert_eq!(m("z", true, false), Some(ch(true, true, "z")), "redo");
    assert_eq!(m("left", false, false), Some(ch(false, false, "home")));
    assert_eq!(m("right", true, false), Some(ch(false, true, "end")));
    assert_eq!(m("up", false, false), Some(ch(true, false, "home")));
    assert_eq!(m("down", false, false), Some(ch(true, false, "end")));
    assert_eq!(m("backspace", false, false), Some(ch(true, false, "u")));
    // everything else is the system's (Cmd+Q, Cmd+T …), and Option+arrows are the field's own
    assert_eq!(m("q", false, false), None);
    assert_eq!(m("t", false, false), None);
    assert_eq!(m("left", false, true), None);
}

#[test]
fn pieces_place_the_selection_and_the_caret() {
    use neil_ui::lineedit::LineEdit;
    let mut e = LineEdit::with_text("hello world", false);
    e.cursor = 5;
    let v = e.view();
    assert_eq!(
        textfield::pieces(&v[0]),
        [
            Piece::Text("hello".into()),
            Piece::Caret,
            Piece::Text(" world".into())
        ]
    );
    e.select_all();
    let v = e.view();
    assert_eq!(
        textfield::pieces(&v[0]),
        [Piece::Sel("hello world".into()), Piece::Caret]
    );
    // an empty field is just the caret
    let e = LineEdit::new(false);
    assert_eq!(textfield::pieces(&e.view()[0]), [Piece::Caret]);
}

#[test]
fn masking_keeps_caret_and_selection_on_the_same_chars() {
    use neil_ui::lineedit::LineEdit;
    let mut e = LineEdit::with_text("sécret", false);
    e.cursor = 4; // after "séc"
    e.anchor = Some(1);
    let v = e.view();
    let m = textfield::mask_line(&v[0]);
    assert_eq!(m.text, "••••••");
    let p = textfield::pieces(&m);
    assert_eq!(
        p,
        [
            Piece::Text("•".into()),
            Piece::Sel("••".into()),
            Piece::Caret,
            Piece::Text("•••".into())
        ]
    );
}

#[test]
fn a_long_one_line_field_shows_the_part_around_the_caret() {
    use neil_ui::lineedit::LineEdit;
    let e = LineEdit::with_text(&"abcdefghij".repeat(10), false);
    let l = textfield::crop_line(&e.view()[0], 20);
    assert_eq!(l.text.chars().count(), 20);
    assert_eq!(
        l.caret,
        Some(l.text.len()),
        "the caret at the end stays visible"
    );
    let mut e = e;
    e.cursor = 3;
    let l = textfield::crop_line(&e.view()[0], 20);
    assert!(l.text.starts_with("abcdef"));
    assert_eq!(l.caret, Some(3));
}
