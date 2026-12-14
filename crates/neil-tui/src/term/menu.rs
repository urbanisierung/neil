//! The context menu of a terminal pane (right click, or `Shift`+right click while the
//! application has the mouse): Copy, Paste, Select all, Clear selection. It is the kit's
//! [`context_menu`](crate::ui::context_menu): arrows / `j` `k` move, Enter runs, Esc closes.
//! Neil's loop hands the kit no mouse, so [`at`] maps a click to a row from the same box.

use super::TermKey;
use crate::ui::{Command, Node};

/// One entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Copy,
    Paste,
    SelectAll,
    Clear,
}

pub const ITEMS: [Item; 4] = [Item::Copy, Item::Paste, Item::SelectAll, Item::Clear];

impl Item {
    pub fn label(self) -> &'static str {
        match self {
            Item::Copy => "Copy",
            Item::Paste => "Paste",
            Item::SelectAll => "Select all",
            Item::Clear => "Clear selection",
        }
    }
    fn hint(self) -> &'static str {
        match self {
            Item::Copy => "Ctrl+g c",
            Item::Paste => "Ctrl+Shift+V",
            Item::SelectAll | Item::Clear => "",
        }
    }
}

/// Kit id of the menu's list (it takes the keyboard while open).
pub const ID: &str = "context-menu";

/// An open menu.
#[derive(Clone, Debug)]
pub struct Menu {
    pub key: TermKey,
    /// The box's top-left cell (kept inside the screen).
    pub at: (u16, u16),
    pub sel: usize,
}

/// Messages of the menu.
#[derive(Clone, Debug)]
pub enum MenuMsg {
    Sel(usize),
    Run(Item),
    Close,
}

/// Outer width of the box: border, label, a gap, the hint.
pub fn width() -> u16 {
    let w = ITEMS
        .iter()
        .map(|i| i.label().len() + i.hint().len() + 3)
        .max()
        .unwrap_or(0);
    u16::try_from(w + 2).unwrap_or(u16::MAX)
}

/// Outer height: the rows and the border.
pub fn height() -> u16 {
    ITEMS.len() as u16 + 2
}

/// The top-left cell for a box opened at the pointer `(x, y)` on a `cols`×`rows` screen.
pub fn place(x: u16, y: u16, cols: u16, rows: u16) -> (u16, u16) {
    (
        x.min(cols.saturating_sub(width())),
        y.min(rows.saturating_sub(height())),
    )
}

/// The entry under `(x, y)`, if the cell is on one of the box's rows.
pub fn at(m: &Menu, x: u16, y: u16) -> Option<usize> {
    let (bx, by) = m.at;
    let inside = x > bx && x < bx.saturating_add(width()).saturating_sub(1);
    let i = usize::from(y.checked_sub(by.checked_add(1)?)?);
    (inside && i < ITEMS.len()).then_some(i)
}

/// The menu node (the last child of the root while open).
pub fn view<M: Clone + 'static>(m: &Menu, wrap: impl Fn(MenuMsg) -> M + 'static) -> Node<M> {
    let wrap = std::rc::Rc::new(wrap);
    let items = ITEMS
        .iter()
        .map(|&i| {
            let c = Command::new(i.label(), wrap(MenuMsg::Run(i)));
            if i.hint().is_empty() {
                c
            } else {
                c.hint(i.hint())
            }
        })
        .collect();
    let w = wrap.clone();
    crate::ui::context_menu(
        items,
        m.at,
        m.sel,
        move |i| w(MenuMsg::Sel(i)),
        wrap(MenuMsg::Close),
    )
    .class(&format!("w-{}", width()))
}
