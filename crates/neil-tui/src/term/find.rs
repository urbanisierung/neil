//! Find in scrollback (plan 2.4).
//!
//! TASK 2.4b (to implement). Only this file (and its tests) is in scope.

use neil_vt::grid::GridRow;

/// Case-insensitive matches of `query` in `row`, as cell column ranges `c0..c1` (a wide
/// glyph counts two columns).
pub fn matches_in_row(row: &GridRow, query: &str) -> Vec<(u16, u16)> {
    let _ = (row, query);
    todo!("2.4")
}
