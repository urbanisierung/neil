//! A windowed table with styled cells, group rows and marks (plan 0.8). Same window and
//! scroll state as [`super::vlist`]; the rows stay in the model behind [`TableRows`].

use super::vlist::{ListState, nav};
use super::{RenderCx, Role, Widget};
use crate::rt::hits::{self, Target};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Modifier, Style};
use std::borrow::Cow;
use std::rc::Rc;

/// Column width.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Width {
    Fixed(u16),
    /// Shares what the fixed columns leave, by weight.
    Grow(u16),
}

#[derive(Clone, Debug)]
pub struct Column {
    pub title: Cow<'static, str>,
    pub width: Width,
    /// Right-align (numbers, ages).
    pub right: bool,
}

impl Column {
    pub fn new(title: impl Into<Cow<'static, str>>, width: Width) -> Self {
        Self {
            title: title.into(),
            width,
            right: false,
        }
    }
    pub fn right(mut self) -> Self {
        self.right = true;
        self
    }
}

/// One cell: text plus an optional colour role and bold.
#[derive(Clone, Debug, Default)]
pub struct Cell<'a> {
    pub text: Cow<'a, str>,
    pub role: Option<Role>,
    pub bold: bool,
}

impl<'a> Cell<'a> {
    pub fn new(text: impl Into<Cow<'a, str>>) -> Self {
        Self {
            text: text.into(),
            role: None,
            bold: false,
        }
    }
    pub fn role(mut self, r: Role) -> Self {
        self.role = Some(r);
        self
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
}

/// The rows of a table, read in place (H4).
pub trait TableRows {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// `Some(label)` for a group header row.
    fn group(&self, _i: usize) -> Option<Cow<'_, str>> {
        None
    }
    /// A mark shown before the first column (`●`, `✓`, …).
    fn mark(&self, _i: usize) -> Option<char> {
        None
    }
    fn cell(&self, i: usize, col: usize) -> Cell<'_>;
}

/// Column widths for `total` cells: fixed first, the rest shared by weight, one cell gap.
pub fn widths(cols: &[Column], total: u16) -> Vec<u16> {
    let gaps = cols.len().saturating_sub(1) as u16;
    let fixed: u16 = cols
        .iter()
        .map(|c| match c.width {
            Width::Fixed(n) => n,
            Width::Grow(_) => 0,
        })
        .sum();
    let weights: u32 = cols
        .iter()
        .map(|c| match c.width {
            Width::Grow(w) => u32::from(w.max(1)),
            Width::Fixed(_) => 0,
        })
        .sum();
    let free = u32::from(total.saturating_sub(fixed + gaps));
    let mut left = free;
    let mut out: Vec<u16> = cols
        .iter()
        .map(|c| match c.width {
            Width::Fixed(n) => n,
            Width::Grow(w) => {
                let v = free * u32::from(w.max(1)) / weights.max(1);
                left -= v.min(left);
                v as u16
            }
        })
        .collect();
    // rounding remainder to the last growing column
    if let Some(i) = cols.iter().rposition(|c| matches!(c.width, Width::Grow(_))) {
        out[i] += left as u16;
    }
    out
}

/// The table leaf: a header row, then the window of rows.
pub struct VTable<M> {
    pub id: Cow<'static, str>,
    pub cols: Rc<[Column]>,
    pub rows: Rc<dyn TableRows>,
    pub selected: usize,
    pub state: Rc<ListState>,
    pub select: Rc<dyn Fn(usize) -> M>,
}

impl<M> Widget<M> for VTable<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id.clone()));
        let base = cx.style();
        let muted = base.fg(cx.theme.color(Role::Muted));
        let mark_w: u16 = 2;
        let ws = widths(&self.cols, area.width.saturating_sub(mark_w));
        let put = |buf: &mut Buffer, y: u16, i: usize, text: &str, st: Style, right: bool| {
            let mut x = area.x + mark_w;
            for w in ws.iter().take(i) {
                x += w + 1;
            }
            let w = ws[i];
            let tw = ratatui::text::Span::raw(text).width().min(usize::from(w)) as u16;
            let x = if right { x + w - tw } else { x };
            buf.set_stringn(x, y, text, usize::from(w), st);
        };
        for (i, c) in self.cols.iter().enumerate() {
            put(
                buf,
                area.y,
                i,
                &c.title,
                muted.add_modifier(Modifier::BOLD),
                c.right,
            );
        }
        let body = Rect::new(
            area.x,
            area.y + 1,
            area.width,
            area.height.saturating_sub(1),
        );
        let sel = base
            .bg(cx.theme.color(Role::Selection))
            .add_modifier(Modifier::BOLD);
        for (y, i) in self
            .state
            .window(self.rows.len(), body.height, self.selected)
            .enumerate()
        {
            let y = body.y + y as u16;
            let line = Rect::new(body.x, y, body.width, 1);
            if let Some(g) = self.rows.group(i) {
                buf.set_stringn(
                    area.x,
                    y,
                    g.as_ref(),
                    usize::from(area.width),
                    muted.add_modifier(Modifier::BOLD),
                );
                hits::push(line, Target::new(self.id.clone()).item(i));
                continue;
            }
            let row_st = if i == self.selected {
                buf.set_style(line, sel);
                sel
            } else {
                base
            };
            if let Some(m) = self.rows.mark(i) {
                buf.set_stringn(
                    area.x,
                    y,
                    m.encode_utf8(&mut [0; 4]),
                    1,
                    row_st.fg(cx.theme.color(Role::Accent)),
                );
            }
            for (c, col) in self.cols.iter().enumerate() {
                let cell = self.rows.cell(i, c);
                let mut st = row_st;
                if let Some(r) = cell.role {
                    st = st.fg(cx.theme.color(r));
                }
                if cell.bold {
                    st = st.add_modifier(Modifier::BOLD);
                }
                put(buf, y, c, &cell.text, st, col.right);
            }
            hits::push(line, Target::new(self.id.clone()).item(i));
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<M> {
        let mut i = nav(key, self.selected, self.rows.len(), self.state.rows())?;
        // skip group rows in the direction of travel
        let down = i >= self.selected;
        while self.rows.group(i).is_some() {
            match (down, i) {
                (true, i2) if i2 + 1 < self.rows.len() => i += 1,
                (false, i2) if i2 > 0 => i -= 1,
                _ => return None,
            }
        }
        self.state.follow();
        Some((self.select)(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::test::text_of;
    use crate::ui::{Node, Theme, render};
    use ratatui::crossterm::event::{KeyCode, KeyModifiers};

    struct Demo(usize);
    impl TableRows for Demo {
        fn len(&self) -> usize {
            self.0
        }
        fn group(&self, i: usize) -> Option<Cow<'_, str>> {
            i.is_multiple_of(10)
                .then(|| Cow::Owned(format!("group demo-{}", i / 10)))
        }
        fn mark(&self, i: usize) -> Option<char> {
            i.is_multiple_of(3).then_some('●')
        }
        fn cell(&self, i: usize, c: usize) -> Cell<'_> {
            match c {
                0 => Cell::new(format!("session {i}")),
                _ => Cell::new(format!("{}m", i % 60)).role(Role::Muted),
            }
        }
    }

    fn table(sel: usize, st: Rc<ListState>) -> VTable<usize> {
        VTable {
            id: "t".into(),
            cols: Rc::from(vec![
                Column::new("Session", Width::Grow(1)),
                Column::new("Age", Width::Fixed(4)).right(),
            ]),
            rows: Rc::new(Demo(1000)),
            selected: sel,
            state: st,
            select: Rc::new(|i| i),
        }
    }

    #[test]
    fn widths_fill_the_row() {
        let cols = [
            Column::new("a", Width::Fixed(4)),
            Column::new("b", Width::Grow(1)),
            Column::new("c", Width::Grow(2)),
        ];
        let w = widths(&cols, 40);
        assert_eq!(w.iter().sum::<u16>() + 2, 40);
        assert_eq!(w[0], 4);
    }

    #[test]
    fn header_groups_marks_and_right_aligned_cells() {
        let area = Rect::new(0, 0, 30, 6);
        let mut b = Buffer::empty(area);
        let n: Node<usize> = Node::leaf("grow", table(1, ListState::new()));
        render(&n, area, &mut b, &Theme::default(), None).unwrap();
        let t = text_of(&b);
        let lines: Vec<&str> = t.lines().collect();
        assert!(lines[0].contains("Session") && lines[0].ends_with("Age"));
        assert!(lines[1].starts_with("group demo-0"));
        assert!(lines[2].contains("session 1") && lines[2].ends_with("1m"));
        assert!(lines[4].starts_with("● session 3"));
    }

    #[test]
    fn keys_skip_group_rows() {
        let t = table(9, ListState::new());
        let down = KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE);
        assert_eq!(
            <VTable<usize> as Widget<usize>>::on_key(&t, &down),
            Some(11)
        );
        let t = table(11, ListState::new());
        let up = KeyEvent::new(KeyCode::Char('k'), KeyModifiers::NONE);
        assert_eq!(<VTable<usize> as Widget<usize>>::on_key(&t, &up), Some(9));
    }
}
