//! The shown screen as plain cells, for a painter (the GUI's terminal surface): no markup to
//! build or parse. One pass over the used rows; each row carries a hash of its cells so a
//! painter can keep the work it did for a row that only moved (output scrolls).

use crate::engine::{Color, VtEngine};
use crate::html::used_rows;
use smol_str::SmolStr;
use std::hash::{Hash, Hasher};

/// [`GridCell::flags`] bits.
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDERLINE: u8 = 4;
pub const INVERSE: u8 = 8;
/// The cell's glyph spans this column and the next one (an East Asian wide character).
pub const WIDE: u8 = 16;
/// The right half of a [`WIDE`] cell: no glyph of its own.
pub const CONT: u8 = 32;

/// One cell: its grapheme (empty when blank), colours and [`BOLD`]… flags.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct GridCell {
    pub ch: SmolStr,
    pub fg: Color,
    pub bg: Color,
    pub flags: u8,
}

/// One row: a cell per column, and the hash of the cells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GridRow {
    pub cells: Vec<GridCell>,
    pub hash: u64,
}

impl GridRow {
    fn new(cells: Vec<GridCell>) -> Self {
        let mut h = std::hash::DefaultHasher::new();
        cells.hash(&mut h);
        Self {
            cells,
            hash: h.finish(),
        }
    }

    /// The row as text, a char per column (a wide cell's right half adds nothing, a blank
    /// cell is a space), and the column each char starts at.
    pub fn text(&self) -> (Vec<char>, Vec<u16>) {
        let (mut t, mut at) = (Vec::with_capacity(self.cells.len()), vec![]);
        for (c, cell) in self.cells.iter().enumerate() {
            if cell.flags & CONT != 0 {
                continue;
            }
            let c = u16::try_from(c).unwrap_or(u16::MAX);
            if cell.ch.is_empty() {
                t.push(' ');
                at.push(c);
            }
            for ch in cell.ch.chars() {
                t.push(ch);
                at.push(c);
            }
        }
        (t, at)
    }
}

/// The used rows of a screen (as [`crate::render_html_trimmed`] draws them) and the cursor.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Grid {
    pub cols: u16,
    pub rows: Vec<GridRow>,
    /// `(row, col)` of the cursor when it is drawn (on a used row).
    pub cursor: Option<(u16, u16)>,
}

/// The rows in use (through the last non-blank row or the cursor row) as cells.
pub fn grid_trimmed(vt: &dyn VtEngine) -> Grid {
    let size = vt.size();
    let n = used_rows(vt);
    let (cr, cc) = vt.cursor();
    let blank = GridCell::default();
    let rows = (0..n)
        .map(|r| {
            let mut cells = vec![blank.clone(); usize::from(size.cols)];
            vt.for_row_cells(r, &mut |c, cell| {
                let Some(slot) = cells.get_mut(usize::from(c)) else {
                    return;
                };
                let mut flags = 0;
                for (on, f) in [
                    (cell.bold, BOLD),
                    (cell.italic, ITALIC),
                    (cell.underline, UNDERLINE),
                    (cell.inverse, INVERSE),
                ] {
                    if on {
                        flags |= f;
                    }
                }
                *slot = GridCell {
                    ch: SmolStr::new(cell.ch),
                    fg: cell.fg,
                    bg: cell.bg,
                    flags,
                };
            });
            for c in 1..cells.len() {
                let wide = cells[c - 1].flags & (WIDE | CONT) == 0
                    && cells[c].ch.is_empty()
                    && is_wide(&cells[c - 1].ch);
                if wide {
                    cells[c - 1].flags |= WIDE;
                    cells[c].flags |= CONT;
                }
            }
            GridRow::new(cells)
        })
        .collect();
    Grid {
        cols: size.cols,
        rows,
        cursor: (cr < n).then_some((cr, cc)),
    }
}

/// A single wide (two-column) character, as the HTML renderer counts it.
fn is_wide(s: &str) -> bool {
    let mut it = s.chars();
    let (Some(c), None) = (it.next(), it.next()) else {
        return false;
    };
    let u = c as u32;
    (0x1100..=0x115F).contains(&u)
        || (0x2E80..=0xA4CF).contains(&u)
        || (0xAC00..=0xD7A3).contains(&u)
        || (0xF900..=0xFAFF).contains(&u)
        || (0xFE30..=0xFE6F).contains(&u)
        || (0xFF00..=0xFF60).contains(&u)
        || (0x1F300..=0x1FAFF).contains(&u)
}
