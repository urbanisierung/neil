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
use cascivo_tui::widgets::NavKeys;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Direction, Rect};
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
    /// Whether the tree has a fold column: the rows carry a fold state (`Fold::None` is a flat
    /// list). Read each frame by the kit's `FoldColumn::Auto`, so it must be O(1): the default
    /// looks at row 0 only (a tree's rows all share the kind).
    fn has_branches(&self) -> bool {
        !self.is_empty() && self.row(0).fold != Fold::None
    }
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

/// The kit's view of our rows: the kit draws the whole row (head, fold column, label, flag,
/// right-hand columns); keys read depth and fold state only.
struct KitRows<P>(P);

impl<P: std::ops::Deref> kit::TreeData for KitRows<P>
where
    P::Target: TreeData,
{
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
        let mut k = kit::TreeRowRef::new(r.label, usize::from(r.depth), state)
            .header(r.head)
            .min_label(LABEL_MIN);
        if let Some((m, role)) = r.lead {
            k = k.lead(m, role);
        }
        if let Some(role) = r.tone {
            k = k.label_role(role);
        }
        if let Some((m, role)) = r.flag {
            k = k.flag(m, role);
        }
        k
    }
    fn columns(&self, i: usize) -> Vec<kit::TreeCol> {
        columns(&self.0.row(i))
    }
    fn has_branches(&self) -> bool {
        self.0.has_branches()
    }
}

/// Cells the label keeps before the status glyphs give way (the old painter kept 12 with its gap).
const LABEL_MIN: usize = 11;

/// The right-hand side of a row as kit columns, left to right: the status glyphs (one column
/// each, so each keeps its colour), the needs-me count, the count, and a one-cell margin. The
/// label is kept off the block by one cell (two before a status column). The status column gives up its last glyphs first,
/// never below two (a short tally never); the rest never drops.
fn columns(r: &Row<'_>) -> Vec<kit::TreeCol> {
    let mut v: Vec<kit::TreeCol> = Vec::with_capacity(r.cells.len() + 3);
    let tally = is_tally(r.cells);
    // A status column sits two cells from the label (the blank cell before it, then the cell
    // the label never takes); the other columns one.
    let gap = |v: &Vec<kit::TreeCol>| u16::from(v.is_empty());
    for (k, (g, role)) in r.cells.iter().enumerate() {
        let c = kit::TreeCol::new(*g).role(*role).gap(2 * gap(&v));
        v.push(c.keep(tally || k < 2));
    }
    if r.alert > 0 {
        let c = kit::TreeCol::new(format!("●{} ", r.alert)).role(Role::Danger);
        v.push(c.gap(gap(&v)).keep(true));
    }
    if let Some(n) = r.count {
        v.push(kit::TreeCol::muted(n.to_string()).gap(gap(&v)).keep(true));
    }
    v.push(kit::TreeCol::new(" ").gap(gap(&v)).keep(true));
    v
}

/// The act a key means at row `sel` of `data`, `None` when it is not a tree key. The keys
/// are the kit's ([`kit::tree_key_with`], every optional key on, directed fold).
pub fn key_act(key: &KeyEvent, data: &dyn TreeData, sel: usize, page: u16) -> Option<Act> {
    let a = kit::tree_key_with(
        key,
        &KitRows(data),
        sel,
        usize::from(page),
        NavKeys::all(),
        true,
    )?;
    Some(match a {
        kit::Act::Move(i) => Act::Move(i),
        kit::Act::Expand(i) => Act::Fold(i, true),
        kit::Act::Collapse(i) => Act::Fold(i, false),
        kit::Act::Activate(i) => Act::Activate(i),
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

impl<M> Tree<M> {
    pub fn new(
        id: impl Into<Cow<'static, str>>,
        data: Rc<dyn TreeData>,
        selected: usize,
        state: Rc<ListState>,
        act: Rc<dyn Fn(Act) -> Option<M>>,
    ) -> Self {
        let kit = kit::tree_data(KitRows(data.clone()), selected, |_| ())
            .marker(" ")
            .indent(1)
            .fold_column(kit::FoldColumn::Auto)
            .fold_role(Role::Muted)
            .plain_selection(true)
            .selection_class("bg-selection bold")
            .selection_mono("reverse")
            .scroll(&state.scroll);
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
