//! Neil's multi-line editor (`ui::textarea` over `neil_ui::lineedit`) against the kit's
//! `textarea` (cascivo-tui 0.5.0), item by item (docs/design/tui/15-runtime-handoff.md, step 3).
//! The tests that assert a kit GAP are tripwires: when a kit upgrade closes the gap they fail,
//! and that field is worth migrating. The kit widget is driven the way Neil's loop would drive
//! it (a node in a `Program`, keys, paste and mouse through `Core`), so "the kit has it" means
//! "it works here".
//!
//! This file may name cascivo-tui directly (it is a comparison, not a view).

use cascivo_tui::widgets::{TextCursor, byte_counter_with, textarea};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::ui::textarea::{Edit, TextArea};
use neil_tui::ui::{Node, col};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// What a note is stored as: the escaped-JSON size of `{"text":"…"}`.
fn json_used(s: &str) -> usize {
    serde_json::json!({ "text": s }).to_string().len()
}

/// The kit field inside a `Program`, as a Neil view would hold it.
struct Kit {
    text: String,
    cur: TextCursor,
    budget: Option<usize>,
    wrap: bool,
    words: bool,
    rows: u16,
}

impl Kit {
    fn new(text: &str) -> Self {
        Self {
            text: text.into(),
            cur: TextCursor::default(),
            budget: None,
            wrap: true,
            words: false,
            rows: 4,
        }
    }
}

impl Program for Kit {
    type Msg = String;
    fn update(&mut self, m: String, _: &mut Fx) {
        self.text = m;
    }
    fn view(&self) -> Node<String> {
        let mut t = textarea(&self.text, "type here", |s| s)
            .cursor(&self.cur)
            .wrap(self.wrap)
            .word_wrap(self.words)
            .class(&format!("h-{}", self.rows));
        if let Some(n) = self.budget {
            t = t.max_bytes(n).max_by(json_used);
        }
        let _ = byte_counter_with::<String>(json_used(&self.text), self.budget);
        col("grow", [t.id("kit")])
    }
    fn typing(&self) -> bool {
        true
    }
}

fn kit_loop(k: Kit, cols: u16) -> TestLoop<Kit> {
    let mut t = TestLoop::new(k, cols, 8);
    t.core.focus.set("kit");
    t.msg(String::new()); // no-op redraw with focus set
    t
}

fn kit_with(text: &str, cols: u16) -> TestLoop<Kit> {
    let mut t = kit_loop(Kit::new(text), cols);
    t.msg(text.to_string());
    t
}

fn ev(code: KeyCode, m: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, m)
}

const CTRL: KeyModifiers = KeyModifiers::CONTROL;
const NONE: KeyModifiers = KeyModifiers::NONE;

fn neil(text: &str) -> TextArea {
    TextArea::with_text(text)
}

// ---- shared behaviour: the kit is equal -------------------------------------------------

#[test]
fn undo_redo_word_moves_and_word_delete_agree() {
    // Neil: type, Ctrl+W, undo, redo.
    let mut n = neil("");
    for c in "alpha beta".chars() {
        n.key(&ev(KeyCode::Char(c), NONE));
    }
    n.key(&ev(KeyCode::Char('w'), CTRL));
    assert_eq!(n.text(), "alpha ");
    n.key(&ev(KeyCode::Char('z'), CTRL));
    assert_eq!(n.text(), "alpha beta");
    n.key(&ev(KeyCode::Char('y'), CTRL));
    assert_eq!(n.text(), "alpha ");

    // The kit does the same through the loop.
    let mut k = kit_with("", 30);
    k.type_text("alpha beta");
    k.press("ctrl+w");
    assert_eq!(k.core.app.text, "alpha ");
    k.press("ctrl+z");
    assert_eq!(k.core.app.text, "alpha beta");
    k.press("ctrl+y");
    assert_eq!(k.core.app.text, "alpha ");

    // Word moves: Ctrl+Left twice, then insert.
    let mut n = neil("one two three");
    n.key(&ev(KeyCode::Left, CTRL));
    n.key(&ev(KeyCode::Left, CTRL));
    n.key(&ev(KeyCode::Char('X'), NONE));
    let mut k = kit_with("one two three", 30);
    k.press("ctrl+left");
    k.press("ctrl+left");
    k.type_text("X");
    assert_eq!(n.text(), "one Xtwo three");
    assert_eq!(k.core.app.text, n.text());
}

#[test]
fn grapheme_editing_agrees() {
    // A combined emoji and an accent are one step.
    let s = "a\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}e\u{301}";
    // (Neil's `prev_boundary` split the ZWJ family: fixed in neil-ui, see tests/lineedit.rs.)
    let mut n = neil(s);
    n.key(&ev(KeyCode::Backspace, NONE));
    n.key(&ev(KeyCode::Backspace, NONE));
    let mut k = kit_with(s, 30);
    k.press("backspace");
    k.press("backspace");
    assert_eq!(n.text(), "a");
    assert_eq!(k.core.app.text, "a");
}

#[test]
fn soft_wrap_at_narrow_width_agrees() {
    let text = "alpha beta gamma delta";
    let t = neil(text);
    t.edit.borrow_mut().set_layout(10, 4);
    let neil_rows: Vec<String> = t.edit.borrow().view().into_iter().map(|l| l.text).collect();
    assert_eq!(neil_rows, ["alpha ", "beta ", "gamma ", "delta"]);
    // 0.5.0 `.word_wrap(true)` breaks at word boundaries like Neil's field.
    let k = kit_loop(
        Kit {
            words: true,
            ..Kit::new(text)
        },
        10,
    );
    let mut k = k;
    k.msg(text.to_string());
    let shown = k.render();
    // Words are never split (the kit fits "alpha beta" in 10 cells; Neil keeps a spare cell
    // for the caret, so its rows are one word each: same breaking rule, one cell apart).
    let rows: Vec<&str> = shown
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(rows, ["alpha beta", "gamma", "delta"], "{shown}");
    // The default (no word wrap) still breaks between clusters, mid-word.
    let shown = kit_with("alphabetagamma", 10).render();
    assert!(shown.contains("alphabetag"), "{shown}");
}

#[test]
fn the_stored_size_budget_is_exact_in_the_kit_and_a_char_cap_in_neil() {
    // 600 quotes cost 1 + 1 byte each in the JSON spec (`\"`), 1 char each.
    let quotes = "\"".repeat(600);
    let budget = json_used("") + 400; // room for 200 quotes
    let mut k = kit_loop(
        Kit {
            budget: Some(budget),
            ..Kit::new("")
        },
        40,
    );
    for _ in 0..300 {
        k.type_text("\"");
    }
    assert_eq!(k.core.app.text.len(), 200);
    assert_eq!(json_used(&k.core.app.text), budget);

    // Neil's field caps characters, not stored bytes: the budget is checked on save.
    let mut a = neil("");
    a.edit.borrow_mut().max_chars = Some(budget);
    a.paste(&quotes);
    assert_eq!(a.text().chars().count(), budget);
    assert!(json_used(&a.text()) > budget);
}

// ---- Neil has it, the kit does not -------------------------------------------------------

// ---- closed in 0.5.0: the kit is equal ---------------------------------------------------

#[test]
fn ctrl_u_and_ctrl_k_kill_to_line_ends_in_both() {
    let mut n = neil("first\nsecond line");
    n.edit.borrow_mut().cursor = "first\nsecond".len();
    assert_eq!(n.key(&ev(KeyCode::Char('u'), CTRL)), Edit::Edited);
    assert_eq!(n.text(), "first\n line");
    assert_eq!(n.key(&ev(KeyCode::Char('k'), CTRL)), Edit::Edited);
    assert_eq!(n.text(), "first\n");

    let mut k = kit_with("first\nsecond line", 30);
    k.core.app.cur.set("first\nsecond".len());
    k.msg("first\nsecond line".to_string());
    k.press("ctrl+u");
    assert_eq!(k.core.app.text, "first\n line");
    k.press("ctrl+k");
    assert_eq!(k.core.app.text, "first\n");
}

#[test]
fn selection_and_clipboard_keys_agree() {
    let mut n = neil("hello world");
    n.key(&ev(KeyCode::Left, KeyModifiers::SHIFT));
    n.key(&ev(KeyCode::Left, KeyModifiers::SHIFT));
    assert_eq!(n.edit.borrow().selected_text(), Some("ld"));
    n.key(&ev(KeyCode::Char('x'), NONE));
    assert_eq!(n.text(), "hello worx");

    // Kit: typing replaces the selection too.
    let mut k = kit_with("hello world", 30);
    k.press("shift+left");
    k.press("shift+left");
    assert_eq!(
        k.core
            .app
            .cur
            .selection()
            .map(|(a, b)| (a.min(b), a.max(b))),
        Some((9, 11))
    );
    k.type_text("x");
    assert_eq!(k.core.app.text, "hello worx");
}

// ---- still Neil only: Neil's loop does not route to a kit leaf ---------------------------

#[test]
fn paste_keeps_newlines_in_neil_but_not_through_neils_loop_for_a_kit_field() {
    let mut n = neil("");
    n.paste("a\r\nb");
    assert_eq!(n.text(), "a\nb");
    // The kit's `on_paste` keeps newlines, but Neil's loop only calls `Program::paste` and
    // else types the paste as one line (newline -> space): the kit hook is never reached.
    let mut k = kit_with("", 30);
    k.paste("a\nb");
    assert_eq!(k.core.app.text, "a b");
}

#[test]
fn a_click_places_the_caret_in_neil_but_neils_loop_never_routes_it_to_a_kit_leaf() {
    // Neil's click: the caret goes to the cell (the unit test in ui::textarea paints first).
    let mut k = kit_with("abcdef", 30);
    k.press("home");
    // Click far right of the text; if the kit saw it the caret would go to the end.
    k.click(10, 0);
    k.type_text("X");
    assert_eq!(
        k.core.app.text, "Xabcdef",
        "the kit leaf got the click: migrate"
    );
}

/// Neil's field only paints a `Program` view through its own leaf; this holds one.
struct Neil(TextArea);

impl Program for Neil {
    type Msg = ();
    fn update(&mut self, _: (), _: &mut Fx) {}
    fn view(&self) -> Node<()> {
        col("grow", [Node::leaf("h-4", self.0.view("neil", "", true))])
    }
}

#[test]
fn the_hardware_cursor_follows_the_caret_in_neil_and_is_not_forwarded_for_a_kit_leaf() {
    let mut t = TestLoop::new(Neil(neil("abc\ndef")), 30, 8);
    let end = t.core.cursor().expect("Neil's leaf asks for the cursor").at;
    t.core.app.0.key(&ev(KeyCode::Left, NONE));
    t.msg(());
    let left = t.core.cursor().unwrap().at;
    assert_eq!((left.x + 1, left.y), (end.x, end.y));
    t.core.app.0.key(&ev(KeyCode::Up, NONE));
    t.msg(());
    assert_eq!(t.core.cursor().unwrap().at.y + 1, end.y);

    // The kit leaf calls `RenderCx::set_cursor`, which Neil's loop does not read (it takes
    // `rt::cursor::request` only): the caret is a reversed cell, the terminal cursor hidden.
    let k = kit_with("abc", 30);
    assert!(k.core.cursor().is_none());
}
