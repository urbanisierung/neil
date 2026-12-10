#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Color {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Cell {
    /// The grapheme in the cell, empty when blank. Inline (no heap) up to 23 bytes.
    pub ch: smol_str::SmolStr,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

/// Which mouse events the application asked to receive (`DECSET 9 / 1000 / 1002 / 1003`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MouseMode {
    #[default]
    Off,
    /// Button presses (and the wheel) only.
    Press,
    /// Presses and releases.
    PressRelease,
    /// Plus motion while a button is held.
    ButtonMotion,
    /// Plus all motion.
    AnyMotion,
}

/// Input modes the application in the terminal switched on: how keys, pastes and the mouse
/// must be encoded for it. All off by default (and when the engine cannot tell).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct InputModes {
    /// `DECCKM` (`DECSET 1`): cursor keys send `ESC O A` instead of `ESC [ A`.
    pub app_cursor: bool,
    /// `DECSET 2004`: pastes are wrapped in `ESC [200~` … `ESC [201~`.
    pub bracketed_paste: bool,
    pub mouse: MouseMode,
    /// `DECSET 1006`: mouse reports use the SGR form (`ESC [<b;x;yM`).
    pub sgr_mouse: bool,
}

/// Where the cursor is on the screen that is shown (stage-spec §8.3: a visit is a short
/// pane over the top rows only when the terminal is on its main screen and the cursor row
/// is below the pane). Three small values, read without touching a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct CursorPlace {
    /// The alternate screen is shown (`DECSET 47 / 1047 / 1049`); `None` when the engine
    /// cannot tell.
    pub alt_screen: Option<bool>,
    /// The row of the cursor, 0 at the top.
    pub cursor_row: u16,
    /// The rows of the grid.
    pub rows: u16,
}

impl CursorPlace {
    #[must_use]
    pub fn of(vt: &dyn VtEngine) -> Self {
        CursorPlace {
            alt_screen: vt.alt_screen(),
            cursor_row: vt.cursor().0,
            rows: vt.size().rows,
        }
    }
}

/// A borrowed view of one cell (no allocation), see [`VtEngine::for_row_cells`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRef<'a> {
    pub ch: &'a str,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

impl Cell {
    #[must_use]
    pub fn as_ref(&self) -> CellRef<'_> {
        CellRef {
            ch: self.ch.as_str(),
            fg: self.fg,
            bg: self.bg,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            inverse: self.inverse,
        }
    }
}

pub trait VtEngine: Send {
    fn feed(&mut self, bytes: &[u8]);
    fn resize(&mut self, size: Size);
    fn size(&self) -> Size;
    /// (row, col)
    fn cursor(&self) -> (u16, u16);
    fn cell(&self, row: u16, col: u16) -> Option<Cell>;
    /// Call `f(col, cell)` for each cell of `row`, left to right, skipping columns for which
    /// [`Self::cell`] is `None`. Engines override this to borrow instead of allocating.
    fn for_row_cells(&self, row: u16, f: &mut dyn FnMut(u16, CellRef<'_>)) {
        for c in 0..self.size().cols {
            if let Some(cell) = self.cell(row, c) {
                f(c, cell.as_ref());
            }
        }
    }
    fn row_text(&self, row: u16) -> String;
    /// Rows joined by `\n`, trailing blanks trimmed per row and at the end.
    fn screen_text(&self) -> String;
    fn title(&self) -> Option<String>;
    /// [`Self::screen_text`] with every row the terminal wrapped ([`Self::row_wrapped`])
    /// joined to the next one instead of a `\n`: one logical line per output line, so an
    /// id or URL cut at the terminal width reads whole. Trailing blanks are trimmed per
    /// logical line and at the end. Engines that report no wrap flags give the same text
    /// as `screen_text`. For callers that scan for ids / URLs; not what probes judge.
    fn screen_text_unwrapped(&self) -> String {
        let size = self.size();
        let mut out = String::new();
        let mut line = String::new();
        for r in 0..size.rows {
            let t = self.row_text(r);
            if self.row_wrapped(r) && r + 1 < size.rows {
                // the wrapped row is full: put back the blanks `row_text` trimmed off
                let pad = usize::from(size.cols).saturating_sub(crate::decision::cells(&t));
                line.push_str(&t);
                line.extend(std::iter::repeat_n(' ', pad));
                continue;
            }
            line.push_str(&t);
            out.push_str(line.trim_end());
            out.push('\n');
            line.clear();
        }
        out.trim_end().to_string()
    }
    /// The terminal wrapped `row` onto the next row (auto-wrap: the two rows are one line of
    /// output). `false` when the engine does not know.
    fn row_wrapped(&self, _row: u16) -> bool {
        false
    }
    /// The terminal shows its cursor (`DECTCEM`). `true` when the engine does not know, so
    /// an unknown state never relaxes a rule.
    fn cursor_visible(&self) -> bool {
        true
    }
    /// The input modes the application set (see [`InputModes`]). All off when the engine
    /// does not know.
    fn input_modes(&self) -> InputModes {
        InputModes::default()
    }
    /// Whether the alternate screen is shown (`DECSET 47 / 1047 / 1049`). `None` when the
    /// engine does not know.
    fn alt_screen(&self) -> Option<bool> {
        None
    }
    /// Whether a synchronized update (`DECSET 2026`) is open: the screen is mid-frame and a
    /// painter should keep showing the last whole one. `None` when the engine does not
    /// track it (it then reports the mode unsupported).
    fn synced_update(&self) -> Option<bool> {
        None
    }
    /// Incremented on any feed that changes the screen.
    fn generation(&self) -> u64;
    /// Lines of history kept above the live screen (bounded by the engine). 0 when the
    /// engine keeps none or cannot read it.
    fn scrollback_len(&self) -> usize {
        0
    }
    /// A frozen, read-only copy of the view whose last row is `back` lines above the live
    /// bottom, plus that offset clamped to [`Self::scrollback_len`]. The engine itself is not
    /// moved, so `screen_text`, probes and fingerprints always see the live screen. The copy
    /// ignores `feed` / `resize`; its cursor is shifted with the content (off-view when it
    /// scrolled out). `None` when the engine cannot show history.
    fn scrollback_view(&self, _back: usize) -> Option<(Box<dyn VtEngine>, usize)> {
        None
    }
    /// Every line of history then the live screen, oldest first, as plain row text (line
    /// `i < scrollback_len()` is history). Read-only: one copy at most, the live screen is
    /// never scrolled. Default: the live rows only.
    fn history_lines(&self) -> Vec<String> {
        (0..self.size().rows).map(|r| self.row_text(r)).collect()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum VtError {
    #[error("not supported: {0}")]
    NotSupported(&'static str),
}

/// v0.4 GPU painter seam.
pub trait VtPainter {
    fn paint(&self, vt: &dyn VtEngine) -> Result<(), VtError>;
}

pub struct VelloPainter;
impl VtPainter for VelloPainter {
    fn paint(&self, _vt: &dyn VtEngine) -> Result<(), VtError> {
        Err(VtError::NotSupported("vello painter: v0.4"))
    }
}
