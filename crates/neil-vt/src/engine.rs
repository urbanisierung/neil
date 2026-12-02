#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Color {
    #[default]
    Default,
    Idx(u8),
    Rgb(u8, u8, u8),
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Cell {
    pub ch: String,
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub inverse: bool,
}

pub trait VtEngine: Send {
    fn feed(&mut self, bytes: &[u8]);
    fn resize(&mut self, size: Size);
    fn size(&self) -> Size;
    /// (row, col)
    fn cursor(&self) -> (u16, u16);
    fn cell(&self, row: u16, col: u16) -> Option<Cell>;
    fn row_text(&self, row: u16) -> String;
    /// Rows joined by `\n`, trailing blanks trimmed per row and at the end.
    fn screen_text(&self) -> String;
    fn title(&self) -> Option<String>;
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
