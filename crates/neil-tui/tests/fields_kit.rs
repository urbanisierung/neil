//! The text fields are the kit's `textarea` (cascivo-tui 0.7) behind `ui::textarea::TextArea`
//! (docs/design/tui/20-fields-handoff.md). Painted through Neil's loop, as a view holds them.

use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, Program};
use neil_tui::ui::textarea::{Edit, MAX_CHARS, TextArea};
use neil_tui::ui::{Node, col};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

struct Field(TextArea);

impl Program for Field {
    type Msg = ();
    fn update(&mut self, _: (), _: &mut Fx) {}
    fn view(&self) -> Node<()> {
        col(
            "grow",
            [Node::leaf("h-4", self.0.view("f", "type here", true))],
        )
    }
}

fn field(text: &str, cols: u16) -> TestLoop<Field> {
    TestLoop::new(Field(TextArea::with_text(text)), cols, 8)
}

fn key(code: KeyCode, m: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, m)
}

#[test]
fn placeholder_shows_and_wrap_keeps_a_caret_cell() {
    let t = field("", 30);
    assert!(t.render().contains("type here"));
    // Word wrap, one spare cell for the caret at a row's end: rows of "alpha beta gamma delta".
    let t = field("alpha beta gamma delta", 10);
    let rows: Vec<String> = t.render().lines().map(|l| l.trim().to_string()).collect();
    let rows: Vec<&str> = rows
        .iter()
        .map(String::as_str)
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(rows, ["alpha", "beta", "gamma", "delta"], "{rows:?}");
}

#[test]
fn row_starts_follow_the_paint_and_the_caret_is_the_hardware_cursor() {
    let mut t = field("abc\ndef", 30);
    assert_eq!(t.core.app.0.row_starts(), vec![0, 4]);
    let end = t.core.cursor().expect("the field asks for the cursor").at;
    t.core.app.0.key(&key(KeyCode::Left, KeyModifiers::NONE));
    t.msg(());
    assert_eq!(t.core.cursor().unwrap().at.x + 1, end.x);
}

#[test]
fn a_held_send_key_sends_once_and_enter_never_sends() {
    let mut f = TextArea::with_text("ab");
    let rep = KeyEvent::new_with_kind(KeyCode::Enter, KeyModifiers::ALT, KeyEventKind::Repeat);
    assert_eq!(f.key(&rep), Edit::Ignored);
    assert_eq!(f.key(&key(KeyCode::Enter, KeyModifiers::ALT)), Edit::Send);
    assert_eq!(
        f.key(&key(KeyCode::Enter, KeyModifiers::NONE)),
        Edit::Edited
    );
}

#[test]
fn a_click_places_the_caret_and_paste_is_capped() {
    let mut t = field("abcdef", 30);
    assert!(t.core.app.0.click(2, 0));
    t.core
        .app
        .0
        .key(&key(KeyCode::Char('Y'), KeyModifiers::NONE));
    assert_eq!(t.core.app.0.text(), "abYcdef");
    let mut f = TextArea::default();
    f.paste(&"x".repeat(MAX_CHARS * 2));
    assert_eq!(f.text().chars().count(), MAX_CHARS);
}
