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
    LineEdit {
        text: text.into(),
        cursor,
        multiline: false,
    }
}
fn ml(text: &str, cursor: usize) -> LineEdit {
    LineEdit {
        text: text.into(),
        cursor,
        multiline: true,
    }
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
    assert_eq!(e.handle(&ctrl("a")), Outcome::Ignored);
}

#[test]
fn paste_single_line_keeps_first_line() {
    let mut e = le("ab", 1);
    e.paste("one\r\ntwo\nthree");
    assert_eq!(e.text, "aoneb");
    assert_eq!(e.cursor, 4);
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
    assert_eq!(m.handle(&k("enter")), Outcome::Ignored);
    assert_eq!(m.handle(&shift("enter")), Outcome::Edited);
    assert_eq!(m.text, "a\n");
    assert_eq!(m.handle(&ctrl("enter")), Outcome::Commit);
    let mut s = le("a", 1);
    assert_eq!(s.handle(&shift("enter")), Outcome::Ignored);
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
    assert_eq!(m.cursor, 10 + "wö".len(), "column 2 on last line");
    assert_eq!(m.handle(&k("down")), Outcome::Ignored);
    m.handle(&k("up"));
    m.handle(&k("up"));
    assert_eq!(m.cursor, 3, "column 2 on first line (h + é)");
    assert_eq!(m.handle(&k("up")), Outcome::Ignored);
}
