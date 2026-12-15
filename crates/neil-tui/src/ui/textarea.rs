//! Multi-line text field: a thin holder around the kit's `textarea` (cascivo-tui 0.7).
//!
//! The kit does the editing, wrapping, selection, undo, scrolling, caret and painting. This
//! file keeps what the kit cannot know: the text and a [`TextCursor`] in the app's state (the
//! reducers edit from `Update`), the commit key of the config (`keys.commit`, any chord),
//! the field's cap, and the keys the field maps to [`Edit`].
//!
//! Keys (the reply field of a watched session, plan 3.3):
//! - `Enter` (and `Shift+Enter`, `Ctrl+J`) inserts a new line. It never sends.
//! - The commit key sends (E1: `Ctrl+S`, `keys.commit`; every terminal sends it). `Alt+Enter`
//!   and, with the kitty protocol, `Ctrl+Enter` stay as silent aliases. A held key sends once.
//! - `Esc` cancels; the other keys are the kit's.
//! - A paste inserts its text (newlines kept, control characters such as ESC dropped, at
//!   most [`MAX_CHARS`] in the field) and never sends.

use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::ui::{Node, RenderCx, Widget};
use cascivo_tui::events::Mouse;
use cascivo_tui::keys::Chord;
use cascivo_tui::widgets::{TextCursor, textarea};
use neil_ui::KeyChord;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::{Direction, Position, Rect};
use std::cell::Cell;
use std::rc::Rc;

/// The most characters the field holds (a message to a cloud session: the GUI's cap).
pub const MAX_CHARS: usize = 16 * 1024;

/// The kit node's focus id, inside the field's own tiny tree.
const INNER: &str = "f";

/// The keys of the field, for its hint line: the commit key works in every terminal.
pub fn hint() -> String {
    format!(
        "{} send · Enter new line · Esc cancel",
        neil_ui::stage::keys::commit::words()
    )
}

/// Whether the key event is the commit key (E1).
pub fn is_commit(ev: &KeyEvent) -> bool {
    chord(ev).is_some_and(|c| neil_ui::stage::keys::commit::is(&c.normalized()))
}

/// What a key or a paste did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// The text changed.
    Edited,
    /// The caret or the selection moved.
    Moved,
    /// The commit key (or its aliases): the caller sends the text.
    Send,
    /// `Esc`.
    Cancel,
    /// Not a key of the field.
    Ignored,
}

/// What the kit node says.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Out {
    Text(String),
    Send,
}

/// The field: its text, caret (kit state) and where it was painted (for clicks).
#[derive(Clone, Debug)]
pub struct TextArea {
    text: String,
    cur: TextCursor,
    max: usize,
    /// The outer rect of the field, set while painting.
    rect: Rc<Cell<Rect>>,
}

impl Default for TextArea {
    fn default() -> Self {
        Self::with_text("")
    }
}

fn chord(ev: &KeyEvent) -> Option<KeyChord> {
    let m = ev.modifiers;
    let key = match ev.code {
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".into(),
        KeyCode::Up => "up".into(),
        KeyCode::Down => "down".into(),
        KeyCode::Home => "home".into(),
        KeyCode::End => "end".into(),
        KeyCode::Backspace => "backspace".into(),
        KeyCode::Delete => "delete".into(),
        KeyCode::Insert => "insert".into(),
        KeyCode::Char(c) => c.to_lowercase().collect(),
        _ => return None,
    };
    Some(KeyChord {
        ctrl: m.contains(KeyModifiers::CONTROL),
        shift: m.contains(KeyModifiers::SHIFT),
        alt: m.contains(KeyModifiers::ALT),
        meta: m.contains(KeyModifiers::SUPER),
        key,
    })
}

fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl TextArea {
    /// A field holding `s` (cut to [`MAX_CHARS`]), caret at the end.
    pub fn with_text(s: &str) -> Self {
        Self {
            text: clip(s, MAX_CHARS),
            cur: TextCursor::default(),
            max: MAX_CHARS,
            rect: Rc::default(),
        }
    }

    /// The same field with another cap (characters).
    #[must_use]
    pub fn with_max(mut self, max: usize) -> Self {
        self.max = max;
        self.text = clip(&self.text, max);
        self
    }

    pub fn text(&self) -> String {
        self.text.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// The caret, in chars from the start (the end when the kit has not moved it).
    pub fn caret(&self) -> usize {
        self.cur
            .get()
            .unwrap_or_else(|| self.text.chars().count())
            .min(self.text.chars().count())
    }

    /// Puts the caret before the `pos`-th char.
    pub fn set_caret(&self, pos: usize) {
        self.cur.set(pos);
    }

    /// The first visible row as of the last paint.
    pub fn top(&self) -> usize {
        self.cur.top()
    }

    /// The char offset each displayed row starts at, as of the last paint.
    pub fn row_starts(&self) -> Vec<usize> {
        self.cur.row_starts()
    }

    /// The displayed rows (wrapped lines count several): the last paint's, or the number of
    /// lines before the first paint.
    pub fn rows(&self) -> usize {
        match self.cur.rows() {
            0 => self.text.split('\n').count(),
            n => n,
        }
    }

    /// Replaces the char at `idx` with `c` as one undo step (the kit's own edit of a
    /// selection).
    pub fn replace_char(&mut self, idx: usize, c: char) {
        self.cur.select(idx, idx + 1);
        self.key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }

    /// The kit node for this state, `rows` high. It is the same node for editing and painting.
    fn node(&self, placeholder: &str, rows: u16) -> Node<Out> {
        let alt = Chord::parse("alt+enter");
        let ctrl = Chord::parse("ctrl+enter");
        let mut t = textarea(&self.text, placeholder, Out::Text)
            .cursor(&self.cur)
            .word_wrap(true)
            .caret_cell(true)
            .max_bytes(self.max)
            .max_by(|s| s.chars().count())
            .on_submit(Out::Send);
        for c in [alt, ctrl].into_iter().flatten() {
            t = t.submit_key(c);
        }
        t.class(&format!("h-{}", rows.max(1))).id(INNER)
    }

    fn take(&mut self, out: Option<Out>) -> Edit {
        match out {
            Some(Out::Send) => Edit::Send,
            Some(Out::Text(s)) if s != self.text => {
                self.text = s;
                Edit::Edited
            }
            Some(Out::Text(_)) => Edit::Moved,
            None => Edit::Ignored,
        }
    }

    /// One terminal key.
    pub fn key(&mut self, ev: &KeyEvent) -> Edit {
        if ev.kind == KeyEventKind::Release {
            return Edit::Ignored;
        }
        // The commit key is any configured chord: the kit knows only its fixed ones.
        if is_commit(ev) {
            return if ev.kind == KeyEventKind::Repeat {
                Edit::Ignored
            } else {
                Edit::Send
            };
        }
        let m = ev.modifiers;
        let ev = match ev.code {
            KeyCode::Esc => return Edit::Cancel,
            // `Ctrl+Enter` of some legacy terminals (LF).
            KeyCode::Char('j')
                if m.contains(KeyModifiers::CONTROL) && !m.contains(KeyModifiers::ALT) =>
            {
                KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)
            }
            _ => *ev,
        };
        let out = self.node("", 1).on_key(&ev);
        self.take(out)
    }

    /// A paste: its text goes in (sanitised by the kit). It never sends.
    pub fn paste(&mut self, s: &str) -> Edit {
        let out = self.node("", 1).on_paste(s);
        match self.take(out) {
            Edit::Moved => Edit::Ignored,
            e => e,
        }
    }

    fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16) -> bool {
        let r = self.rect.get();
        if r.is_empty() {
            return false;
        }
        let out = self
            .node("", r.height)
            .handle_mouse_in(Mouse::new(kind, x, y, Rect::default()), r);
        self.take(out);
        true
    }

    /// A click at a screen cell: the caret goes there. Returns whether it was on the text.
    pub fn click(&mut self, x: u16, y: u16) -> bool {
        let r = self.rect.get();
        r.contains(Position::new(x, y)) && self.mouse(MouseEventKind::Down(MouseButton::Left), x, y)
    }

    /// The visible row and display column of screen cell `(x, y)`; `None` above or left of
    /// the text (the origin is where the last paint put it).
    pub fn cell(&self, x: u16, y: u16) -> Option<(usize, usize)> {
        let r = self.rect.get();
        (x >= r.x && y >= r.y).then(|| (usize::from(y - r.y), usize::from(x - r.x)))
    }

    /// Scrolls the view by `d` rows (the caret stays): three rows a wheel notch.
    pub fn scroll_by(&mut self, d: i32) {
        let r = self.rect.get();
        let kind = if d < 0 {
            MouseEventKind::ScrollUp
        } else {
            MouseEventKind::ScrollDown
        };
        for _ in 0..(d.unsigned_abs().div_ceil(3)) {
            self.mouse(kind, r.x, r.y);
        }
    }

    /// The leaf that paints the field. `id` is its hit id; `focused` asks for the cursor.
    pub fn view(&self, id: &'static str, placeholder: &str, focused: bool) -> TextAreaView {
        TextAreaView {
            field: self.clone(),
            id,
            placeholder: placeholder.to_string(),
            focused,
        }
    }
}

/// The painted field: the kit's `textarea`, drawn into the leaf's rect.
pub struct TextAreaView {
    field: TextArea,
    id: &'static str,
    placeholder: String,
    focused: bool,
}

impl<M> Widget<M> for TextAreaView {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.field.rect.set(area);
        if area.is_empty() {
            return;
        }
        hits::push(area, Target::new(self.id));
        let node = self.field.node(&self.placeholder, area.height);
        let focus = self.focused.then_some(INNER);
        let Ok(out) = crate::ui::render(&node, area, buf, cx.theme, focus) else {
            return;
        };
        if let (true, Some((x, y))) = (self.focused, out.cursor) {
            cursor::request(Position::new(x, y), Shape::Bar);
        }
    }

    fn intrinsic(&self, d: Direction) -> u16 {
        match d {
            Direction::Vertical => 1,
            Direction::Horizontal => 0,
        }
    }

    fn focusable(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(code: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, m)
    }

    fn typed(t: &mut TextArea, s: &str) {
        for c in s.chars() {
            assert_ne!(t.key(&k(KeyCode::Char(c), KeyModifiers::NONE)), Edit::Send);
        }
    }

    #[test]
    fn insert_and_newline_and_delete() {
        let mut t = TextArea::default();
        typed(&mut t, "hello");
        assert_eq!(t.key(&k(KeyCode::Enter, KeyModifiers::NONE)), Edit::Edited);
        assert_eq!(t.key(&k(KeyCode::Enter, KeyModifiers::SHIFT)), Edit::Edited);
        typed(&mut t, "world");
        assert_eq!(t.text(), "hello\n\nworld");
        assert_eq!(
            t.key(&k(KeyCode::Backspace, KeyModifiers::NONE)),
            Edit::Edited
        );
        t.key(&k(KeyCode::Left, KeyModifiers::NONE));
        t.key(&k(KeyCode::Delete, KeyModifiers::NONE));
        assert_eq!(t.text(), "hello\n\nwor");
        // Ctrl+W deletes a word, Ctrl+Z undoes it.
        t.key(&k(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(t.text(), "hello\n\n");
        t.key(&k(KeyCode::Char('z'), KeyModifiers::CONTROL));
        assert_eq!(t.text(), "hello\n\nwor");
    }

    #[test]
    fn cursor_moves_by_lines_and_words() {
        let mut t = TextArea::with_text("one two\nthree");
        assert_eq!(t.key(&k(KeyCode::Up, KeyModifiers::NONE)), Edit::Moved);
        assert_eq!(t.key(&k(KeyCode::Home, KeyModifiers::NONE)), Edit::Moved);
        assert_eq!(t.caret(), 0);
        t.key(&k(KeyCode::Right, KeyModifiers::CONTROL));
        assert_eq!(t.caret(), 3);
        t.key(&k(KeyCode::End, KeyModifiers::NONE));
        assert_eq!(t.caret(), 7);
        t.key(&k(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(t.caret(), "one two\nthree".len());
    }

    #[test]
    fn send_keys_send_and_enter_does_not() {
        let mut t = TextArea::with_text("hi");
        assert_eq!(t.key(&k(KeyCode::Enter, KeyModifiers::ALT)), Edit::Send);
        assert_eq!(t.key(&k(KeyCode::Enter, KeyModifiers::CONTROL)), Edit::Send);
        let mut rep = k(KeyCode::Enter, KeyModifiers::ALT);
        rep.kind = KeyEventKind::Repeat;
        assert_eq!(t.key(&rep), Edit::Ignored);
        let mut rel = k(KeyCode::Enter, KeyModifiers::ALT);
        rel.kind = KeyEventKind::Release;
        assert_eq!(t.key(&rel), Edit::Ignored);
        assert_eq!(t.key(&k(KeyCode::Enter, KeyModifiers::NONE)), Edit::Edited);
        assert_eq!(
            t.key(&k(KeyCode::Char('j'), KeyModifiers::CONTROL)),
            Edit::Edited
        );
        assert_eq!(t.key(&k(KeyCode::Esc, KeyModifiers::NONE)), Edit::Cancel);
        assert_eq!(t.text(), "hi\n\n");
    }

    #[test]
    fn paste_inserts_and_never_sends() {
        let mut t = TextArea::default();
        assert_eq!(t.paste("line 1\r\nline 2\n\u{1b}[201~x\u{7}"), Edit::Edited);
        assert_eq!(t.text(), "line 1\nline 2\n[201~x");
        // A huge paste is cut to the cap; still no send.
        let huge = "x".repeat(MAX_CHARS * 4);
        assert_eq!(t.paste(&huge), Edit::Edited);
        assert_eq!(t.text().chars().count(), MAX_CHARS);
        assert_eq!(t.paste("more"), Edit::Ignored);
        // Pasted send keys are text.
        let mut t = TextArea::default();
        t.paste("\u{1b}\r");
        assert_eq!(t.text(), "\n");
    }
}
