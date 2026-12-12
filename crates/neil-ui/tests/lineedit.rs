use neil_ui::KeyChord;
use neil_ui::lineedit::{LineEdit, Outcome};

fn k(key: &str) -> KeyChord {
    KeyChord::plain(key)
}
fn ctrl(key: &str) -> KeyChord {
    KeyChord {
        ctrl: true,
        ..k(key)
    }
}
fn shift(key: &str) -> KeyChord {
    KeyChord {
        shift: true,
        ..k(key)
    }
}
fn le(text: &str, cursor: usize) -> LineEdit {
    let mut e = LineEdit::new(false);
    e.text = text.into();
    e.cursor = cursor;
    e
}
fn ml(text: &str, cursor: usize) -> LineEdit {
    let mut e = LineEdit::new(true);
    e.text = text.into();
    e.cursor = cursor;
    e.rows = 8;
    e
}

#[test]
fn left_and_right_move_by_grapheme() {
    let mut e = le("aé日", 0);
    assert_eq!(e.handle(&k("right")), Outcome::Moved);
    assert_eq!(e.cursor, 1);
    e.handle(&k("right"));
    assert_eq!(e.cursor, 3);
    e.handle(&k("right"));
    assert_eq!(e.cursor, 6);
    assert_eq!(e.handle(&k("right")), Outcome::Ignored);
    e.handle(&k("left"));
    assert_eq!(e.cursor, 3);
    let mut z = le("a", 0);
    assert_eq!(z.handle(&k("left")), Outcome::Ignored);
}

#[test]
fn combining_mark_is_one_grapheme() {
    let s = "e\u{301}x";
    let mut e = le(s, 3);
    e.handle(&k("left"));
    assert_eq!(e.cursor, 0, "left skips e + U+0301 together");
    let mut b = le(s, 3);
    assert_eq!(b.handle(&k("backspace")), Outcome::Edited);
    assert_eq!(b.text, "x");
    assert_eq!(b.cursor, 0);
    let mut d = le(s, 0);
    d.handle(&k("delete"));
    assert_eq!(d.text, "x");
}

#[test]
fn zwj_sequence_is_one_grapheme_both_ways() {
    let fam = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let s = format!("a{fam}b");
    let mut b = le(&s, 1 + fam.len());
    b.handle(&k("backspace"));
    assert_eq!(b.text, "ab", "backspace removes the whole family");
    let mut l = le(&s, 1 + fam.len());
    l.handle(&k("left"));
    assert_eq!(l.cursor, 1);
    let mut d = le(&s, 1);
    d.handle(&k("delete"));
    assert_eq!(d.text, "ab");
}

#[test]
fn ctrl_left_right_by_word_over_punctuation() {
    let t = "foo.bar baz";
    let mut e = le(t, 0);
    e.handle(&ctrl("right"));
    assert_eq!(e.cursor, 3, "end of foo");
    e.handle(&ctrl("right"));
    assert_eq!(e.cursor, 7, "end of bar");
    e.handle(&ctrl("right"));
    assert_eq!(e.cursor, 11);
    e.handle(&ctrl("left"));
    assert_eq!(e.cursor, 8, "start of baz");
    e.handle(&ctrl("left"));
    assert_eq!(e.cursor, 4, "start of bar");
    e.handle(&ctrl("left"));
    assert_eq!(e.cursor, 0);
}

#[test]
fn home_and_end() {
    let mut e = le("héllo", 3);
    assert_eq!(e.handle(&k("home")), Outcome::Moved);
    assert_eq!(e.cursor, 0);
    e.handle(&k("end"));
    assert_eq!(e.cursor, 6);
}

#[test]
fn backspace_and_delete() {
    let mut e = le("日本", 6);
    assert_eq!(e.handle(&k("backspace")), Outcome::Edited);
    assert_eq!(e.text, "日");
    assert_eq!(e.cursor, 3);
    assert_eq!(e.handle(&k("delete")), Outcome::Ignored);
    e.cursor = 0;
    assert_eq!(e.handle(&k("delete")), Outcome::Edited);
    assert_eq!(e.text, "");
    assert_eq!(e.handle(&k("backspace")), Outcome::Ignored);
}

#[test]
fn ctrl_w_deletes_word_before_cursor() {
    let mut e = le("foo bar  ", 9);
    assert_eq!(e.handle(&ctrl("w")), Outcome::Edited);
    assert_eq!(e.text, "foo ");
    assert_eq!(e.cursor, 4);
    let mut p = le("foo.bar", 7);
    p.handle(&ctrl("w"));
    assert_eq!(p.text, "foo.");
}

#[test]
fn ctrl_u_deletes_to_line_start() {
    let mut e = le("hello world", 5);
    assert_eq!(e.handle(&ctrl("u")), Outcome::Edited);
    assert_eq!(e.text, " world");
    assert_eq!(e.cursor, 0);
    let mut m = ml("ab\ncde", 5);
    m.handle(&ctrl("u"));
    assert_eq!(m.text, "ab\ne");
    assert_eq!(m.cursor, 3);
}

#[test]
fn enter_commits_and_esc_cancels() {
    let mut e = le("x", 1);
    assert_eq!(e.handle(&k("enter")), Outcome::Commit);
    assert_eq!(e.handle(&k("esc")), Outcome::Cancel);
    let mut m = ml("x", 1);
    assert_eq!(m.handle(&k("esc")), Outcome::Cancel);
}

#[test]
fn insert_text_at_cursor_multibyte() {
    let mut e = le("日本", 3);
    e.insert_text("é");
    assert_eq!(e.text, "日é本");
    assert_eq!(e.cursor, 5);
}

#[test]
fn single_char_key_inserts() {
    let mut e = le("", 0);
    assert_eq!(e.handle(&k("a")), Outcome::Edited);
    assert_eq!(e.handle(&shift("B")), Outcome::Edited);
    assert_eq!(e.text, "aB");
    assert_eq!(e.handle(&ctrl("q")), Outcome::Ignored);
}

#[test]
fn paste_single_line_joins_lines_with_space() {
    let mut e = le("ab", 1);
    e.paste("one\r\ntwo\nthree");
    assert_eq!(e.text, "aone two threeb");
    assert_eq!(e.cursor, 14);
}

#[test]
fn paste_multiline_normalises_crlf() {
    let mut e = ml("", 0);
    e.paste("a\r\nb\rc\nd");
    assert_eq!(e.text, "a\nb\nc\nd");
}

#[test]
fn multiline_enter_keys() {
    let mut m = ml("a", 1);
    assert_eq!(m.handle(&k("enter")), Outcome::Commit);
    assert_eq!(m.handle(&shift("enter")), Outcome::Edited);
    assert_eq!(m.text, "a\n");
    assert_eq!(m.handle(&ctrl("enter")), Outcome::Commit);
    let mut s = le("a", 1);
    assert_eq!(s.handle(&shift("enter")), Outcome::Commit);
    assert_eq!(s.handle(&k("up")), Outcome::Ignored);
}

#[test]
fn multiline_up_down_keep_column() {
    // "héllo\nab\nwörld!"
    let mut m = ml("héllo\nab\nwörld!", 0);
    m.handle(&k("end"));
    m.handle(&k("left"));
    m.handle(&k("left")); // column 3 (after "hél")
    assert_eq!(m.cursor, 4);
    assert_eq!(m.handle(&k("down")), Outcome::Moved);
    assert_eq!(m.cursor, 7 + 2, "clamped to end of 'ab'");
    m.handle(&k("down"));
    assert_eq!(m.cursor, 10 + "wör".len(), "sticky column 3 on last line");
    assert_eq!(m.handle(&k("down")), Outcome::Ignored);
    m.handle(&k("up"));
    m.handle(&k("up"));
    assert_eq!(m.cursor, 4, "sticky column 3 on first line (h + é + l)");
    assert_eq!(m.handle(&k("up")), Outcome::Ignored);
}

fn cs(key: &str) -> KeyChord {
    KeyChord {
        ctrl: true,
        shift: true,
        ..k(key)
    }
}
fn type_str(e: &mut LineEdit, s: &str) {
    for c in s.chars() {
        e.handle(&k(&c.to_string()));
    }
}
fn wrapped(text: &str, wrap: usize, rows: usize) -> LineEdit {
    let mut e = ml(text, 0);
    e.wrap = wrap;
    e.rows = rows;
    e
}

#[test]
fn outcome_is_copy() {
    fn is_copy<T: Copy>() {}
    is_copy::<Outcome>();
}

#[test]
fn shift_arrows_extend_and_plain_move_collapses() {
    let mut e = le("abcd", 0);
    assert_eq!(e.handle(&shift("right")), Outcome::Moved);
    e.handle(&shift("right"));
    assert_eq!(e.selection(), Some((0, 2)));
    assert_eq!(e.selected_text(), Some("ab"));
    e.handle(&k("right"));
    assert_eq!((e.cursor, e.selection()), (2, None));
    e.handle(&shift("left"));
    e.handle(&shift("left"));
    assert_eq!(e.selection(), Some((0, 2)));
    e.handle(&k("left"));
    assert_eq!((e.cursor, e.anchor), (0, None), "collapse to start");
    e.cursor = 0;
    e.handle(&shift("end"));
    assert_eq!(e.selection(), Some((0, 4)));
    e.handle(&k("home"));
    assert_eq!(e.selection(), None);
}

#[test]
fn shift_at_edge_makes_no_selection() {
    let mut e = le("a", 0);
    assert_eq!(e.handle(&shift("left")), Outcome::Ignored);
    assert_eq!(e.selection(), None);
}

#[test]
fn selection_is_normalised_when_anchor_after_cursor() {
    let mut e = le("abcd", 3);
    e.handle(&shift("left"));
    e.handle(&shift("left"));
    assert_eq!(e.selection(), Some((1, 3)));
    assert_eq!(e.selected_text(), Some("bc"));
}

#[test]
fn word_selection_with_ctrl_and_alt() {
    let mut e = le("foo bar", 0);
    e.handle(&cs("right"));
    assert_eq!(e.selected_text(), Some("foo"));
    let mut a = le("foo bar", 7);
    let alt = KeyChord {
        alt: true,
        ..k("left")
    };
    assert_eq!(a.handle(&alt), Outcome::Moved);
    assert_eq!(a.cursor, 4);
}

#[test]
fn select_all_and_typing_replaces() {
    let mut e = le("abc", 1);
    assert_eq!(e.handle(&ctrl("a")), Outcome::Moved);
    assert_eq!(e.selection(), Some((0, 3)));
    assert_eq!(e.handle(&k("x")), Outcome::Edited);
    assert_eq!(e.text, "x");
    assert_eq!(e.selection(), None);
    let mut b = le("abc", 3);
    b.select_all();
    assert_eq!(b.handle(&k("backspace")), Outcome::Edited);
    assert_eq!(b.text, "");
}

#[test]
fn delete_removes_selection() {
    let mut e = le("abcd", 0);
    e.handle(&shift("right"));
    e.handle(&shift("right"));
    e.handle(&k("delete"));
    assert_eq!((e.text.as_str(), e.cursor), ("cd", 0));
}

#[test]
fn copy_sets_yank_without_editing() {
    let mut e = le("abc", 0);
    assert_eq!(e.handle(&ctrl("c")), Outcome::Ignored, "no selection");
    assert_eq!(e.yank, None);
    e.select_all();
    assert_eq!(e.handle(&ctrl("c")), Outcome::Copied);
    assert_eq!(e.yank.as_deref(), Some("abc"));
    assert_eq!(e.text, "abc");
    e.yank = None;
    assert_eq!(e.handle(&ctrl("insert")), Outcome::Copied);
    assert_eq!(e.yank.as_deref(), Some("abc"));
}

#[test]
fn cut_removes_and_yanks() {
    let mut e = le("abcd", 0);
    e.handle(&shift("right"));
    e.handle(&shift("right"));
    assert_eq!(e.handle(&ctrl("x")), Outcome::Edited);
    assert_eq!(e.text, "cd");
    assert_eq!(e.yank.as_deref(), Some("ab"));
    let mut s = le("abcd", 0);
    s.select_all();
    assert_eq!(s.handle(&shift("delete")), Outcome::Edited);
    assert_eq!((s.text.as_str(), s.yank.as_deref()), ("", Some("abcd")));
    assert_eq!(le("x", 0).handle(&ctrl("x")), Outcome::Ignored);
}

#[test]
fn paste_keys_ask_caller() {
    let mut e = le("", 0);
    assert_eq!(e.handle(&ctrl("v")), Outcome::Paste);
    assert_eq!(e.handle(&shift("insert")), Outcome::Paste);
}

#[test]
fn paste_replaces_selection_as_one_undo_step() {
    let mut e = le("abcd", 0);
    e.handle(&shift("right"));
    e.paste("XY");
    assert_eq!((e.text.as_str(), e.cursor), ("XYbcd", 2));
    assert_eq!(e.handle(&ctrl("z")), Outcome::Edited);
    assert_eq!(e.text, "abcd");
}

#[test]
fn paste_sanitises() {
    let mut e = le("", 0);
    e.paste("a\tb\u{7}c\u{1b}d");
    assert_eq!(e.text, "a bcd");
    let mut m = ml("", 0);
    m.paste("a\n\tb");
    assert_eq!(m.text, "a\n b");
}

#[test]
fn typing_coalesces_into_one_undo_step() {
    let mut e = le("", 0);
    type_str(&mut e, "hello");
    assert_eq!(e.handle(&ctrl("z")), Outcome::Edited);
    assert_eq!(e.text, "");
    assert_eq!(e.handle(&ctrl("z")), Outcome::Ignored);
    assert_eq!(e.handle(&ctrl("y")), Outcome::Edited);
    assert_eq!(e.text, "hello");
    assert_eq!(e.handle(&ctrl("y")), Outcome::Ignored);
}

#[test]
fn whitespace_breaks_coalescing() {
    let mut e = le("", 0);
    type_str(&mut e, "ab cd");
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "ab ");
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "ab");
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "");
}

#[test]
fn moving_breaks_coalescing() {
    let mut e = le("", 0);
    type_str(&mut e, "ab");
    e.handle(&k("left"));
    e.handle(&k("x"));
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "ab");
}

#[test]
fn each_delete_is_its_own_step() {
    let mut e = le("abc", 3);
    e.handle(&k("backspace"));
    e.handle(&k("backspace"));
    assert_eq!(e.text, "a");
    e.handle(&ctrl("z"));
    assert_eq!((e.text.as_str(), e.cursor), ("ab", 2));
    e.handle(&ctrl("z"));
    assert_eq!((e.text.as_str(), e.cursor), ("abc", 3));
}

#[test]
fn new_edit_clears_redo_and_shift_z_redoes() {
    let mut e = le("", 0);
    e.handle(&k("a"));
    e.handle(&ctrl("z"));
    e.handle(&k("b"));
    assert_eq!(e.handle(&ctrl("y")), Outcome::Ignored);
    e.handle(&ctrl("z"));
    assert_eq!(e.handle(&cs("z")), Outcome::Edited);
    assert_eq!(e.text, "b");
    e.handle(&ctrl("z"));
    assert_eq!(e.handle(&cs("Z")), Outcome::Edited);
    assert_eq!(e.text, "b");
}

#[test]
fn undo_restores_selection() {
    let mut e = le("abc", 0);
    e.handle(&shift("right"));
    e.handle(&k("delete"));
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "abc");
    assert_eq!(e.selection(), Some((0, 1)));
}

#[test]
fn undo_stack_is_capped() {
    let mut e = le("", 0);
    for i in 0..300 {
        e.set_text(&i.to_string());
    }
    let mut n = 0;
    while e.handle(&ctrl("z")) == Outcome::Edited {
        n += 1;
    }
    assert_eq!(n, 200);
}

#[test]
fn max_chars_truncates() {
    let mut e = le("", 0);
    e.max_chars = Some(5);
    e.insert_text("abcdefg");
    assert_eq!(e.text, "abcde");
    assert_eq!(e.handle(&k("z")), Outcome::Ignored);
    e.paste("long");
    assert_eq!(e.text, "abcde");
    e.handle(&shift("left"));
    e.paste("日本");
    assert_eq!(e.text, "abcd日");
    let mut s = le("é日", 0);
    s.max_chars = Some(1);
    s.set_text("日本");
    assert_eq!(s.text, "日");
}

#[test]
fn ctrl_k_delete_and_backspace() {
    let mut m = ml("ab cd\nef", 1);
    assert_eq!(m.handle(&ctrl("k")), Outcome::Edited);
    assert_eq!(m.text, "a\nef");
    let mut e = le("foo bar baz", 4);
    e.handle(&ctrl("delete"));
    assert_eq!(e.text, "foo  baz");
    let mut b = le("foo bar", 7);
    b.handle(&ctrl("backspace"));
    assert_eq!(b.text, "foo ");
}

#[test]
fn misc_keys() {
    let mut m = ml("a", 1);
    assert_eq!(m.handle(&ctrl("e")), Outcome::External);
    assert_eq!(le("a", 1).handle(&ctrl("e")), Outcome::Ignored);
    assert_eq!(m.handle(&k("tab")), Outcome::Ignored);
    assert_eq!(m.handle(&ctrl("q")), Outcome::Ignored);
    let alt = KeyChord {
        alt: true,
        ..k("x")
    };
    assert_eq!(m.handle(&alt), Outcome::Ignored);
    assert_eq!(m.text, "a");
}

#[test]
fn set_text_clear_and_accessors() {
    let mut e = le("abc", 1);
    e.select_all();
    e.set_text("xy");
    assert_eq!((e.as_str(), e.cursor, e.selection()), ("xy", 2, None));
    assert!(!e.is_empty());
    e.clear();
    assert!(e.is_empty());
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "xy");
    e.handle(&ctrl("z"));
    assert_eq!(e.text, "abc");
}

#[test]
fn visual_lines_wrap_after_space() {
    let e = wrapped("hello world foo", 8, 5);
    assert_eq!(e.visual_lines(), vec![(0, 6), (6, 12), (12, 15)]);
    let h = wrapped("abcdefghij", 4, 5);
    assert_eq!(h.visual_lines(), vec![(0, 4), (4, 8), (8, 10)]);
    let n = wrapped("ab\ncd\n", 5, 5);
    assert_eq!(n.visual_lines(), vec![(0, 2), (3, 5), (6, 6)]);
    assert_eq!(wrapped("", 5, 5).visual_lines(), vec![(0, 0)]);
}

#[test]
fn wide_chars_take_two_columns() {
    let e = wrapped("日本語x", 4, 5);
    assert_eq!(e.visual_lines(), vec![(0, 6), (6, 10)]);
}

#[test]
fn combining_marks_do_not_split_when_wrapping() {
    let e = wrapped("e\u{301}e\u{301}e\u{301}", 2, 5);
    assert_eq!(e.visual_lines(), vec![(0, 6), (6, 9)]);
}

#[test]
fn single_line_never_wraps() {
    let mut e = le("abcdefg", 0);
    e.wrap = 3;
    assert_eq!(e.visual_lines(), vec![(0, 7)]);
}

#[test]
fn caret_at_wrap_point_belongs_to_next_line() {
    let mut e = wrapped("abcdefgh", 4, 5);
    e.cursor = 4;
    let v = e.view();
    assert_eq!(v[0].caret, None);
    assert_eq!(v[1].caret, Some(0));
    let mut t = wrapped("abcd", 4, 5);
    t.cursor = 4;
    let v = t.view();
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].caret, Some(4));
    let mut n = wrapped("ab\ncd", 5, 5);
    n.cursor = 2;
    assert_eq!(n.view()[0].caret, Some(2));
}

#[test]
fn view_window_follows_caret() {
    let mut e = wrapped("0\n1\n2\n3\n4", 0, 2);
    e.cursor = 0;
    let v = e.view();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].text, "0");
    assert!(e.more_below() && !e.more_above());
    e.handle(&ctrl("end"));
    assert_eq!(e.scroll, 3);
    let v = e.view();
    assert_eq!((v[0].text.as_str(), v[1].text.as_str()), ("3", "4"));
    assert_eq!(v[1].caret, Some(1));
    assert!(e.more_above() && !e.more_below());
    e.handle(&k("up"));
    assert_eq!(e.scroll, 3, "caret still visible: minimal scroll");
    e.handle(&k("up"));
    assert_eq!(e.scroll, 2);
    e.handle(&ctrl("home"));
    assert_eq!(e.scroll, 0);
}

#[test]
fn scroll_follows_insert_and_paste() {
    let mut e = wrapped("", 0, 2);
    e.insert_text("a\nb\nc");
    assert_eq!(e.scroll, 1);
    e.paste("\nd\ne");
    assert_eq!(e.scroll, 3);
}

#[test]
fn view_marks_selection_including_empty_lines() {
    let mut e = wrapped("abc\n\ndef", 0, 5);
    e.select_all();
    let v = e.view();
    assert_eq!(v[0].sel, Some((0, 3)));
    assert_eq!(v[1].sel, Some((0, 0)), "selected newline on an empty line");
    assert_eq!(v[2].sel, Some((0, 3)));
    assert_eq!(v[2].caret, Some(3));
    let mut p = wrapped("abcdef", 0, 5);
    p.cursor = 1;
    p.handle(&shift("right"));
    p.handle(&shift("right"));
    assert_eq!(p.view()[0].sel, Some((1, 3)));
}

#[test]
fn up_down_walk_visual_lines() {
    let mut e = wrapped("abcdefgh", 4, 5);
    e.cursor = 1;
    assert_eq!(e.handle(&k("down")), Outcome::Moved);
    assert_eq!(e.cursor, 5);
    assert_eq!(e.handle(&k("down")), Outcome::Ignored);
    assert_eq!(e.cursor, 5);
    assert_eq!(e.handle(&shift("down")), Outcome::Ignored);
    assert_eq!(e.selection(), None);
    assert_eq!(e.handle(&k("up")), Outcome::Moved);
    assert_eq!(e.cursor, 1);
    assert_eq!(e.handle(&k("up")), Outcome::Ignored);
}

#[test]
fn goal_column_is_sticky() {
    let mut m = ml("abcdef\nab\nabcdef", 5);
    m.handle(&k("down"));
    assert_eq!(m.cursor, 9);
    m.handle(&k("down"));
    assert_eq!(m.cursor, 10 + 5);
    m.handle(&k("left"));
    m.handle(&k("up"));
    assert_eq!(
        m.cursor,
        7 + 2,
        "goal reset by horizontal move: col 4 -> clamped"
    );
}

#[test]
fn shift_down_extends_selection() {
    let mut m = ml("ab\ncd", 1);
    m.handle(&shift("down"));
    assert_eq!(m.selection(), Some((1, 4)));
}

#[test]
fn home_end_use_visual_lines() {
    let mut e = wrapped("abcdefgh", 4, 5);
    e.cursor = 5;
    e.handle(&k("home"));
    assert_eq!(e.cursor, 4);
    e.handle(&k("end"));
    assert_eq!(e.cursor, 8);
    e.cursor = 1;
    e.handle(&k("end"));
    assert_eq!(e.cursor, 3, "soft break: stay on this line");
    e.handle(&ctrl("end"));
    assert_eq!(e.cursor, 8);
    e.handle(&ctrl("home"));
    assert_eq!(e.cursor, 0);
    let mut s = le("héllo", 2);
    s.handle(&ctrl("end"));
    assert_eq!(s.cursor, 6);
}

#[test]
fn click_places_caret_and_extends() {
    let mut e = wrapped("abcdefgh\nij", 4, 5);
    e.click(1, 2, false);
    assert_eq!(e.cursor, 6);
    e.click(2, 9, false);
    assert_eq!(e.cursor, 11);
    e.click(9, 0, false);
    assert_eq!(e.cursor, 9, "row clamped to last line");
    e.click(0, 99, false);
    assert_eq!(e.cursor, 3);
    e.click(1, 1, true);
    assert_eq!(e.selection(), Some((3, 5)));
}

#[test]
fn click_accounts_for_scroll() {
    let mut e = wrapped("0\n1\n2\n3\n4", 0, 2);
    e.handle(&ctrl("end"));
    e.click(0, 0, false);
    assert_eq!(e.cursor, 6, "visible row 0 is logical line 3");
}
