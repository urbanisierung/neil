//! Schema-driven form leaves (4.5): the control each config field kind gets, a one-line text
//! editor that owns the hardware cursor, and a windowed list of fixed-height items that
//! never takes focus (the owner routes keys). Renderer-free parts are plain data.

use super::vlist::ListState;
use super::{RenderCx, Widget};
use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use neil_core::config::docs::FieldKind;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Position, Rect};
use ratatui::style::{Modifier, Style};
use std::rc::Rc;

/// How a field is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// `Space`/`Enter` flips it.
    Toggle,
    /// A whole number in `min..=max` (`+`/`-` step it).
    Int {
        min: i64,
        max: i64,
    },
    /// Seconds, 0 or more (`+`/`-` step it).
    Seconds,
    Float,
    Text,
    /// Several lines, edited on one line with `\n`.
    MultiText,
    Path,
    /// `HH:MM`.
    Time,
    /// One of fixed values: `Space` cycles, `Enter` picks.
    Cycle,
    /// The id of another entry: `Enter` picks.
    Pick,
    /// A set of fixed values or ids: `Enter` opens ticks.
    Ticks,
    /// A list of free values: `Enter` opens the list editor.
    List,
    /// No form: the structured read-only view; `e` edits the value as TOML.
    Toml,
}

/// The control of a schema kind (every kind has one; see the coverage test).
pub fn control(kind: FieldKind) -> Control {
    match kind {
        FieldKind::Bool => Control::Toggle,
        FieldKind::Int { min, max } => Control::Int { min, max },
        FieldKind::Duration => Control::Seconds,
        FieldKind::Float => Control::Float,
        FieldKind::Text => Control::Text,
        FieldKind::MultiText => Control::MultiText,
        FieldKind::Path => Control::Path,
        FieldKind::Time => Control::Time,
        FieldKind::Enum(_) => Control::Cycle,
        FieldKind::Ref(_) => Control::Pick,
        FieldKind::List(FieldKind::Enum(_) | FieldKind::Ref(_)) => Control::Ticks,
        FieldKind::List(_) => Control::List,
        FieldKind::Opaque => Control::Toml,
    }
}

impl Control {
    /// The keys of a selected field of this control (action row).
    pub fn hint(self) -> &'static str {
        match self {
            Control::Toggle => "Space toggle",
            Control::Int { .. } | Control::Seconds => "Enter edit · +/- step",
            Control::Cycle => "Space next · Enter pick",
            Control::Pick => "Enter pick",
            Control::Ticks => "Enter choose",
            Control::List => "Enter edit list",
            Control::Toml => "Enter view · e edit TOML",
            _ => "Enter edit",
        }
    }
}

/// What a key did to a [`Line`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ed {
    Changed,
    Moved,
    Submit,
    Cancel,
    Ignored,
}

/// A one-line text editor (byte cursor on a char boundary). Keys work in legacy terminals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub cur: usize,
}

impl Line {
    pub fn new(s: impl Into<String>) -> Self {
        let text = s.into();
        Self {
            cur: text.len(),
            text,
        }
    }

    pub fn insert(&mut self, s: &str) {
        let s: String = s.chars().filter(|c| !c.is_control()).collect();
        self.text.insert_str(self.cur, &s);
        self.cur += s.len();
    }

    fn prev(&self) -> usize {
        self.text[..self.cur]
            .char_indices()
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next(&self) -> usize {
        self.text[self.cur..]
            .chars()
            .next()
            .map_or(self.cur, |c| self.cur + c.len_utf8())
    }

    pub fn key(&mut self, k: &KeyEvent) -> Ed {
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        match k.code {
            KeyCode::Enter => Ed::Submit,
            KeyCode::Esc => Ed::Cancel,
            KeyCode::Char('a') if ctrl => self.go(0),
            KeyCode::Home => self.go(0),
            KeyCode::Char('e') if ctrl => self.go(self.text.len()),
            KeyCode::End => self.go(self.text.len()),
            KeyCode::Char('b') if ctrl => self.go(self.prev()),
            KeyCode::Left => self.go(self.prev()),
            KeyCode::Char('f') if ctrl => self.go(self.next()),
            KeyCode::Right => self.go(self.next()),
            KeyCode::Char('u') if ctrl => {
                self.text.drain(..self.cur);
                self.cur = 0;
                Ed::Changed
            }
            KeyCode::Char('k') if ctrl => {
                self.text.truncate(self.cur);
                Ed::Changed
            }
            KeyCode::Char('w') if ctrl => {
                let head = self.text[..self.cur].trim_end();
                let start = head.rfind([' ', ',', '/']).map_or(0, |i| i + 1);
                self.text.drain(start..self.cur);
                self.cur = start;
                Ed::Changed
            }
            KeyCode::Char('h') if ctrl => self.back(),
            KeyCode::Char('d') if ctrl => self.del(),
            KeyCode::Backspace => self.back(),
            KeyCode::Delete => self.del(),
            KeyCode::Char(c) if !ctrl && !alt => {
                self.insert(c.encode_utf8(&mut [0; 4]));
                Ed::Changed
            }
            _ => Ed::Ignored,
        }
    }

    fn go(&mut self, to: usize) -> Ed {
        self.cur = to;
        Ed::Moved
    }

    fn del(&mut self) -> Ed {
        let n = self.next();
        self.text.drain(self.cur..n);
        Ed::Changed
    }

    fn back(&mut self) -> Ed {
        let p = self.prev();
        self.text.drain(p..self.cur);
        self.cur = p;
        Ed::Changed
    }
}

/// Writes `s` into one row from `x`, at most `w` cells; returns the cells used.
pub fn put(buf: &mut Buffer, x: u16, y: u16, w: u16, s: &str, st: Style) -> u16 {
    if w == 0 {
        return 0;
    }
    let (end, _) = buf.set_stringn(x, y, s, usize::from(w), st);
    end.saturating_sub(x)
}

/// Paints a [`Line`] into `area` (one row), scrolled so the cursor shows, and asks for the
/// hardware cursor there.
pub fn paint_line(buf: &mut Buffer, area: Rect, l: &Line, st: Style) {
    let w = usize::from(area.width.max(1));
    let before = l.text[..l.cur].chars().count();
    let skip = (before + 1).saturating_sub(w);
    buf.set_style(Rect::new(area.x, area.y, area.width, 1), st);
    let shown: String = l.text.chars().skip(skip).take(w).collect();
    buf.set_stringn(area.x, area.y, &shown, w, st);
    let at = (before - skip).min(w - 1) as u16;
    cursor::request(Position::new(area.x + at, area.y), Shape::Bar);
}

/// Paints item `i` into its rect; `selected` tells it to use the selection style.
pub type ItemFn = dyn Fn(usize, Rect, &mut Buffer, &RenderCx<'_>, bool);

/// A windowed list of `len` items of `h` rows each. Paints only what shows and pushes a hit
/// target per item (`id`, item `i`). Never focusable: its owner maps keys.
pub struct Items {
    pub id: &'static str,
    pub len: usize,
    pub h: u16,
    /// Cells per row (1 = a plain list); items fill a row left to right, so a dense rail
    /// shows `cols` times as many items per screen. `len`/`selected` stay item counts.
    pub cols: u16,
    pub selected: usize,
    /// Highlight the selection (the pane has the keys).
    pub active: bool,
    pub state: Rc<ListState>,
    pub paint: Rc<ItemFn>,
}

impl<M> Widget<M> for Items {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id));
        let h = self.h.max(1);
        let sel = if self.active {
            crate::ui::theme::selected(cx, cx.style())
        } else {
            cx.style().add_modifier(Modifier::REVERSED)
        };
        let cols = usize::from(self.cols.max(1));
        let cw = area.width / cols as u16;
        let rows = self.len.div_ceil(cols);
        for (n, r) in self
            .state
            .window(rows, area.height / h, self.selected / cols)
            .enumerate()
        {
            for c in 0..cols {
                let i = r * cols + c;
                if i >= self.len {
                    break;
                }
                // The last cell takes the remainder of the width.
                let w = if c + 1 == cols {
                    area.width - cw * c as u16
                } else {
                    cw
                };
                let rect = Rect::new(area.x + cw * c as u16, area.y + n as u16 * h, w, h);
                let is_sel = i == self.selected;
                if is_sel {
                    buf.set_style(Rect::new(rect.x, rect.y, rect.width, 1), sel);
                }
                (self.paint)(i, rect, buf, cx, is_sel);
                hits::push(rect, Target::new(self.id).item(i));
            }
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(c: KeyCode, m: KeyModifiers) -> KeyEvent {
        KeyEvent::new(c, m)
    }

    #[test]
    fn line_edits_like_a_shell_line() {
        let mut l = Line::new("héllo");
        assert_eq!(l.key(&k(KeyCode::Left, KeyModifiers::NONE)), Ed::Moved);
        l.key(&k(KeyCode::Char('X'), KeyModifiers::SHIFT));
        assert_eq!(l.text, "héllXo");
        l.key(&k(KeyCode::Char('a'), KeyModifiers::CONTROL));
        l.key(&k(KeyCode::Right, KeyModifiers::NONE));
        l.key(&k(KeyCode::Right, KeyModifiers::NONE));
        l.key(&k(KeyCode::Backspace, KeyModifiers::NONE));
        assert_eq!(l.text, "hllXo");
        l.key(&k(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert_eq!((l.text.as_str(), l.cur), ("llXo", 0));
        l.key(&k(KeyCode::Char('k'), KeyModifiers::CONTROL));
        assert!(l.text.is_empty());
        let mut l = Line::new("a, b/c");
        l.key(&k(KeyCode::Char('w'), KeyModifiers::CONTROL));
        assert_eq!(l.text, "a, b/");
        assert_eq!(l.key(&k(KeyCode::Enter, KeyModifiers::NONE)), Ed::Submit);
        assert_eq!(l.key(&k(KeyCode::Esc, KeyModifiers::NONE)), Ed::Cancel);
    }

    #[test]
    fn every_kind_has_a_control() {
        for d in neil_core::config::docs::FIELDS {
            let c = control(d.kind);
            assert_eq!(
                c == Control::Toml,
                d.kind == FieldKind::Opaque,
                "{}",
                d.path
            );
        }
    }
}
