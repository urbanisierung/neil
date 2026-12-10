//! Text selection in a terminal pane (plan 2.4): drag, word, line; copy via OSC 52.
//!
//! TASK 2.4a (to implement). Only this file (and its tests) is in scope.
//! Coordinates are `(line, col)`: `line` counts from the oldest history line (history
//! then the live screen), so a selection stays on its text while output scrolls. The rows
//! of a frame start at line `Frame::first_line()`.

use neil_vt::grid::Grid;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Char,
    Word,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub anchor: (usize, u16),
    pub head: (usize, u16),
    pub mode: Mode,
}

/// The text of `sel` from the rows of `grid` (its first row is line `first`).
pub fn text(sel: &Selection, grid: &Grid, first: usize) -> String {
    let _ = (sel, grid, first);
    todo!("2.4")
}

/// The OSC 52 sequence that puts `text` on the host's clipboard.
pub fn osc52(text: &str) -> Vec<u8> {
    let _ = text;
    todo!("2.4")
}
