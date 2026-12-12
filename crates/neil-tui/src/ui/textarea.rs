//! Multi-line text field over `neil_ui::lineedit` (plan 3.3). The editing model is
//! `LineEdit`'s (graphemes, words, soft wrap, undo); this file maps terminal keys to it and
//! paints it.
//!
//! Keys (the reply field of a watched session, plan 3.3):
//! - `Enter` (and `Shift+Enter`, `Ctrl+J`) inserts a new line. It never sends.
//! - The commit key sends (E1: `Ctrl+S`, `keys.commit`; every terminal sends it). `Alt+Enter`
//!   and, with the kitty protocol, `Ctrl+Enter` stay as silent aliases.
//! - `Esc` cancels; the other keys are `LineEdit`'s (arrows, home/end, word moves,
//!   backspace/delete, `Ctrl+U`/`Ctrl+K`/`Ctrl+W`, `Ctrl+Z` undo, `Ctrl+Y` redo).
//! - A paste inserts its text (newlines kept, control characters such as ESC dropped, at
//!   most [`MAX_CHARS`] in the field) and never sends.
//!
//! The field holds its `LineEdit` behind `Rc<RefCell<_>>`: the leaf sets the wrap width and
//! the visible rows while it paints (as `ListState` does), and asks for the hardware cursor
//! ([`crate::rt::cursor::request`]).

use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::ui::{RenderCx, Role, Widget};
use neil_ui::KeyChord;
use neil_ui::lineedit::{LineEdit, Outcome};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Direction, Position, Rect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The most characters the field holds (a message to a cloud session: the GUI's cap).
pub const MAX_CHARS: usize = 16 * 1024;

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

/// The field: its model and where it was painted (for clicks).
#[derive(Clone, Debug)]
pub struct TextArea {
    pub edit: Rc<RefCell<LineEdit>>,
    /// The top left cell of the text, set while painting.
    origin: Rc<Cell<(u16, u16)>>,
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

impl TextArea {
    /// A field holding `s` (cut to [`MAX_CHARS`]), caret at the end.
    pub fn with_text(s: &str) -> Self {
        let mut e = LineEdit::new(true);
        e.max_chars = Some(MAX_CHARS);
        e.set_text(s);
        Self {
            edit: Rc::new(RefCell::new(e)),
            origin: Rc::default(),
        }
    }

    pub fn text(&self) -> String {
        self.edit.borrow().text.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.edit.borrow().text.is_empty()
    }

    /// One terminal key.
    pub fn key(&mut self, ev: &KeyEvent) -> Edit {
        if ev.kind == KeyEventKind::Release {
            return Edit::Ignored;
        }
        let m = ev.modifiers;
        let (ctrl, alt) = (
            m.contains(KeyModifiers::CONTROL),
            m.contains(KeyModifiers::ALT),
        );
        let mut e = self.edit.borrow_mut();
        let commit = is_commit(ev);
        match ev.code {
            // A repeat of the send key never sends twice.
            _ if commit && ev.kind == KeyEventKind::Repeat => Edit::Ignored,
            _ if commit => Edit::Send,
            KeyCode::Enter if (ctrl || alt) && ev.kind == KeyEventKind::Repeat => Edit::Ignored,
            KeyCode::Enter if ctrl || alt => Edit::Send,
            KeyCode::Enter => {
                e.insert_text("\n");
                Edit::Edited
            }
            // `Ctrl+Enter` of some legacy terminals (LF).
            KeyCode::Char('j') if ctrl && !alt => {
                e.insert_text("\n");
                Edit::Edited
            }
            KeyCode::Esc => Edit::Cancel,
            KeyCode::Char(c) if !ctrl && !alt && !c.is_control() => {
                let before = e.text.len();
                e.insert_text(&c.to_string());
                if e.text.len() == before {
                    Edit::Ignored
                } else {
                    Edit::Edited
                }
            }
            _ => match chord(ev).map(|c| e.handle(&c)) {
                Some(Outcome::Edited) => Edit::Edited,
                Some(Outcome::Moved | Outcome::Copied) => Edit::Moved,
                // `Commit` (a plain Enter in `LineEdit`) is handled above; `Paste` (Ctrl+V)
                // has no clipboard here: the terminal's own paste arrives as a paste.
                _ => Edit::Ignored,
            },
        }
    }

    /// A paste: its text goes in (sanitised by `LineEdit`). It never sends.
    pub fn paste(&mut self, s: &str) -> Edit {
        let mut e = self.edit.borrow_mut();
        let before = e.text.len();
        e.paste(s);
        if e.text.len() == before {
            Edit::Ignored
        } else {
            Edit::Edited
        }
    }

    /// A click at a screen cell: the caret goes there. Returns whether it was on the text.
    pub fn click(&mut self, x: u16, y: u16) -> bool {
        let (ox, oy) = self.origin.get();
        if x < ox || y < oy {
            return false;
        }
        let mut e = self.edit.borrow_mut();
        e.click(usize::from(y - oy), usize::from(x - ox), false);
        true
    }

    /// The visible row and display column of screen cell `(x, y)`; `None` above or left of
    /// the text (the origin is where the last paint put it).
    pub fn cell(&self, x: u16, y: u16) -> Option<(usize, usize)> {
        let (ox, oy) = self.origin.get();
        (x >= ox && y >= oy).then(|| (usize::from(y - oy), usize::from(x - ox)))
    }

    /// Scrolls the view by `d` visual lines (the caret stays); stops at both ends.
    pub fn scroll_by(&mut self, d: i32) {
        let mut e = self.edit.borrow_mut();
        let max = e.visual_lines().len().saturating_sub(e.rows.max(1));
        let to = (e.scroll.min(max) as i64 + i64::from(d)).clamp(0, max as i64);
        e.scroll = to as usize;
    }

    /// The leaf that paints the field. `id` is its hit id; `focused` asks for the cursor.
    pub fn view(&self, id: &'static str, placeholder: &str, focused: bool) -> TextAreaView {
        TextAreaView {
            edit: self.edit.clone(),
            origin: self.origin.clone(),
            id,
            placeholder: placeholder.to_string(),
            focused,
        }
    }
}

/// The painted field: the visible rows of the text, the caret, `↑`/`↓` when there is more.
pub struct TextAreaView {
    edit: Rc<RefCell<LineEdit>>,
    origin: Rc<Cell<(u16, u16)>>,
    id: &'static str,
    placeholder: String,
    focused: bool,
}

fn width(s: &str) -> u16 {
    u16::try_from(ratatui::text::Span::raw(s).width()).unwrap_or(u16::MAX)
}

impl<M> Widget<M> for TextAreaView {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.width < 3 || area.height == 0 {
            return;
        }
        let st = cx.style();
        let dim = st.fg(cx.theme.color(Role::Muted));
        // One column for the caret after a full line, one for the more marks.
        let w = area.width - 2;
        let mut e = self.edit.borrow_mut();
        e.set_layout(usize::from(w), usize::from(area.height));
        self.origin.set((area.x, area.y));
        hits::push(area, Target::new(self.id));
        if e.text.is_empty() {
            buf.set_stringn(area.x, area.y, &self.placeholder, usize::from(w), dim);
            if self.focused {
                cursor::request(Position::new(area.x, area.y), Shape::Bar);
            }
            return;
        }
        for (i, l) in e.view().iter().enumerate() {
            let y = area.y + i as u16;
            buf.set_stringn(area.x, y, &l.text, usize::from(w), st);
            if let Some((a, b)) = l.sel {
                let x0 = area.x + width(&l.text[..a]);
                let sw = width(&l.text[a..b]).max(1);
                let r = Rect::new(x0, y, sw.min(area.x + w - x0.min(area.x + w)), 1);
                buf.set_style(r, st.add_modifier(ratatui::style::Modifier::REVERSED));
            }
            if let (Some(c), true) = (l.caret, self.focused) {
                let x = (area.x + width(&l.text[..c])).min(area.x + w);
                cursor::request(Position::new(x, y), Shape::Bar);
            }
        }
        let edge = area.x + area.width - 1;
        if e.more_above() {
            buf.set_stringn(edge, area.y, "↑", 1, dim);
        }
        if e.more_below() {
            buf.set_stringn(edge, area.y + area.height - 1, "↓", 1, dim);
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
        assert_eq!(t.edit.borrow().cursor, 0);
        t.key(&k(KeyCode::Right, KeyModifiers::CONTROL));
        assert_eq!(t.edit.borrow().cursor, 3);
        t.key(&k(KeyCode::End, KeyModifiers::NONE));
        assert_eq!(t.edit.borrow().cursor, 7);
        t.key(&k(KeyCode::Down, KeyModifiers::NONE));
        assert_eq!(t.edit.borrow().cursor, "one two\nthree".len());
        // At the last line Down does nothing.
        assert_eq!(t.key(&k(KeyCode::Down, KeyModifiers::NONE)), Edit::Ignored);
    }

    #[test]
    fn wraps_at_the_painted_width() {
        let t = TextArea::with_text("alpha beta gamma delta");
        t.edit.borrow_mut().set_layout(10, 4);
        let lines: Vec<String> = t.edit.borrow().view().into_iter().map(|l| l.text).collect();
        assert_eq!(lines, ["alpha ", "beta ", "gamma ", "delta"]);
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

    #[test]
    fn click_places_the_caret() {
        let mut t = TextArea::with_text("abc\ndef");
        t.origin.set((10, 5));
        t.edit.borrow_mut().set_layout(20, 3);
        assert!(t.click(11, 6));
        assert_eq!(t.edit.borrow().cursor, 5);
        assert!(!t.click(2, 6));
    }
}
