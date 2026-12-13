//! A collapsible tree over shared rows (plan 1.3): group headers with fold marks and counts,
//! children under them, painted windowed like [`VList`](super::vlist::VList), so a frame
//! costs O(viewport) whatever the number of rows. The widget owns nothing: the rows come
//! from a [`TreeData`] behind an `Rc` (H4), the scroll state is shared with the model, and
//! every key or pointer outcome goes out as an [`Act`] to the caller, which owns the fold
//! state.

use super::vlist::ListState;
use super::{RenderCx, Role, Widget};
use crate::rt::hits::{self, Target};
use cascivo_tui::widgets as kit;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;
use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

/// The fold state of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// No fold column at all (a flat list).
    None,
    /// A row that cannot fold, in a tree that has fold columns.
    Leaf,
    Open,
    Closed,
}

impl Fold {
    /// The mark of the fold column.
    pub fn glyph(self) -> &'static str {
        match self {
            Fold::Open => "▾",
            Fold::Closed => "▸",
            _ => " ",
        }
    }
    pub fn foldable(self) -> bool {
        matches!(self, Fold::Open | Fold::Closed)
    }
}

/// What the widget paints for one visible row. Text is borrowed from the model.
#[derive(Clone, Debug)]
pub struct Row<'a> {
    pub depth: u8,
    pub fold: Fold,
    /// A header: its label is bold.
    pub head: bool,
    /// A mark before the label (a light).
    pub lead: Option<(&'a str, Role)>,
    pub label: &'a str,
    /// The label's colour; `None` is the text colour.
    pub tone: Option<Role>,
    /// A mark after the label (pin).
    pub flag: Option<(&'a str, Role)>,
    /// Sessions that need you, shown in red before the count.
    pub alert: usize,
    /// A status column, one glyph per cell, right-aligned before the count.
    pub cells: &'a [(&'static str, super::Role)],
    pub count: Option<usize>,
}

impl<'a> Row<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            depth: 0,
            fold: Fold::None,
            head: false,
            lead: None,
            label,
            tone: None,
            flag: None,
            alert: 0,
            cells: &[],
            count: None,
        }
    }
}

/// The visible rows, in order (folded children are not in it).
pub trait TreeData {
    fn len(&self) -> usize;
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    fn row(&self, i: usize) -> Row<'_>;
}

/// What a key or click asks of the tree's owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// The cursor goes to visible row `i`.
    Move(usize),
    /// Row `i` opens (`true`) or folds (`false`).
    Fold(usize, bool),
    /// Enter or a click on row `i`: the owner decides (a header folds, a session opens).
    Activate(usize),
}

/// The act a key means at row `sel` of `data`, `None` when it is not a tree key.
pub fn key_act(key: &KeyEvent, data: &dyn TreeData, sel: usize, page: u16) -> Option<Act> {
    if key
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let len = data.len();
    if len == 0 {
        return None;
    }
    let sel = sel.min(len - 1);
    let row = data.row(sel);
    let page = usize::from(page.max(1));
    Some(match key.code {
        KeyCode::Char('j') | KeyCode::Down => Act::Move((sel + 1).min(len - 1)),
        KeyCode::Char('k') | KeyCode::Up => Act::Move(sel.saturating_sub(1)),
        KeyCode::PageDown => Act::Move((sel + page).min(len - 1)),
        KeyCode::PageUp => Act::Move(sel.saturating_sub(page)),
        KeyCode::Char('G') | KeyCode::End => Act::Move(len - 1),
        KeyCode::Char('g') | KeyCode::Home => Act::Move(0),
        // Right: open a closed row, else step into its first child.
        KeyCode::Right | KeyCode::Char('l') => match row.fold {
            Fold::Closed => Act::Fold(sel, true),
            _ if sel + 1 < len && data.row(sel + 1).depth > row.depth => Act::Move(sel + 1),
            _ => return None,
        },
        // Left: fold an open row, else step to its parent.
        KeyCode::Left | KeyCode::Char('h') => match row.fold {
            Fold::Open => Act::Fold(sel, false),
            _ => {
                let p = (0..sel).rev().find(|i| data.row(*i).depth < row.depth)?;
                Act::Move(p)
            }
        },
        KeyCode::Enter => Act::Activate(sel),
        KeyCode::Char(' ') if row.fold.foldable() => Act::Fold(sel, row.fold == Fold::Closed),
        _ => return None,
    })
}

/// The tree leaf: the kit [`cascivo_tui::widgets::Tree`] (window, selection style, per-row
/// hits) with Neil's row painter, shared [`ListState`] and hit map. Keys stay [`key_act`].
pub struct Tree<M> {
    pub id: Cow<'static, str>,
    pub data: Rc<dyn TreeData>,
    pub selected: usize,
    pub state: Rc<ListState>,
    /// The owner's answer to an [`Act`]: the message to send, if any.
    pub act: Rc<dyn Fn(Act) -> Option<M>>,
    kit: kit::Tree<()>,
}

/// The kit's view of our rows: depth and fold state only (the head the kit draws, which our
/// painter overwrites); everything else is read again by the painter.
struct KitRows(Rc<dyn TreeData>);

impl kit::TreeData for KitRows {
    fn len(&self) -> usize {
        self.0.len()
    }
    fn row(&self, i: usize) -> kit::TreeRowRef<'_> {
        let r = self.0.row(i);
        let state = match r.fold {
            Fold::Open => kit::Branch::Open,
            Fold::Closed => kit::Branch::Closed,
            _ => kit::Branch::Leaf,
        };
        kit::TreeRowRef::new("", usize::from(r.depth), state)
    }
}

impl<M> Tree<M> {
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        data: Rc<dyn TreeData>,
        selected: usize,
        state: Rc<ListState>,
        act: Rc<dyn Fn(Act) -> Option<M>>,
    ) -> Self {
        let rows = data.clone();
        let kit = kit::tree_data(KitRows(data.clone()), selected, |_| ())
            .marker("")
            .selection_class("bg-selection bold")
            .scroll(&state.scroll)
            .paint(move |i, a, b, cx, sel| {
                // The kit's head (two cells per level, fold glyph) is not ours: wipe it and
                // paint the whole line.
                let r = rows.row(i);
                let head = 2 * u16::from(r.depth) + 2;
                let line = Rect::new(a.x.saturating_sub(head), a.y, a.width + head, 1);
                let base = if sel {
                    crate::ui::theme::selected(cx, cx.style())
                } else {
                    cx.style()
                };
                b.set_style(line, base);
                for x in line.x..a.x {
                    b[(x, a.y)].set_symbol(" ");
                }
                paint(&r, line, b, cx, sel);
            });
        Self {
            id: id.into(),
            data,
            selected,
            state,
            act,
            kit,
        }
    }
}

impl<M> Widget<M> for Tree<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        hits::push(area, Target::new(self.id.clone()));
        self.state.sync(area, self.data.len());
        let rows = RefCell::new(Vec::new());
        self.kit.render(area, buf, &cx.with_item_sink(&rows));
        for (line, i) in rows.into_inner() {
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
        let a = key_act(key, &*self.data, self.selected, self.state.rows())?;
        if let Act::Move(_) = a {
            self.state.follow();
        }
        (self.act)(a)
    }
}

/// A count such as ` 2/5` (a note's checklist): data, not state, so the status column never
/// cuts it; the label is cut instead. Short on purpose: `d/dd` and a space.
fn is_tally(cells: &[(&'static str, super::Role)]) -> bool {
    cells.len() <= 6
        && cells.iter().any(|c| c.0 == "/")
        && cells
            .iter()
            .all(|c| c.0 == "/" || c.0.trim().is_empty() || c.0.bytes().all(|b| b.is_ascii_digit()))
}

/// One row into its line. A selected row keeps the selection colours.
fn paint(r: &Row<'_>, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool) {
    let st = cx.style();
    let tone = |role: Role| if sel { st } else { st.fg(cx.theme.color(role)) };
    let end = a.x + a.width;
    // Right edge first: the count and the needs-me mark; the label takes what is left.
    let mut right = end.saturating_sub(1);
    if let Some(n) = r.count {
        let s = n.to_string();
        right = right.saturating_sub(s.len() as u16);
        b.set_stringn(right, a.y, &s, s.len(), tone(Role::Muted));
    }
    if r.alert > 0 {
        let s = format!("●{} ", r.alert);
        let w = s.chars().count() as u16;
        right = right.saturating_sub(w);
        b.set_stringn(right, a.y, &s, usize::from(w), tone(Role::Danger));
    }
    // The status column, but never at the label's cost: the label keeps 12 cells, the
    // column gives up its last glyphs first (the full state is in Details).
    let fixed = 1
        + u16::from(r.depth)
        + if r.fold != Fold::None { 2 } else { 0 }
        + if r.lead.is_some() { 2 } else { 0 };
    let used = end.saturating_sub(right) + 1 + fixed;
    let room = a.width.saturating_sub(used + 12);
    let room = if is_tally(r.cells) {
        r.cells.len()
    } else {
        usize::from(room.max(2))
    };
    let cells = &r.cells[..r.cells.len().min(room)];
    for (g, t) in cells.iter().rev() {
        right = right.saturating_sub(1);
        let st = if sel { st } else { st.fg(cx.theme.color(*t)) };
        b.set_stringn(right, a.y, g, 1, st);
    }
    if !cells.is_empty() {
        right = right.saturating_sub(1);
    }
    let mut x = a.x + 1 + u16::from(r.depth);
    if r.fold != Fold::None {
        b.set_stringn(x, a.y, r.fold.glyph(), 1, tone(Role::Muted));
        x += 2;
    }
    if let Some((m, role)) = r.lead {
        b.set_stringn(x, a.y, m, 1, tone(role));
        x += 2;
    }
    let mut label = match r.tone {
        Some(role) => tone(role),
        None => st,
    };
    if r.head {
        label = label.add_modifier(Modifier::BOLD);
    }
    let flag_w = if r.flag.is_some() { 2 } else { 0 };
    let room = usize::from(right.saturating_sub(x + 1 + flag_w));
    let shown = b.set_stringn(x, a.y, r.label, room, label).0;
    if let Some((m, role)) = r.flag {
        b.set_stringn(shown + 1, a.y, m, 1, tone(role));
    }
}
