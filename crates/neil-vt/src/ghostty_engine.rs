//! libghostty-vt engine. Written from docs.rs 0.2.2; not buildable here (needs Zig).
//! Verified only by the CI `features` job (allowed to fail).
use crate::engine::{Cell, Size, VtEngine};
use libghostty_vt::Terminal;

pub struct GhosttyEngine {
    term: Terminal,
    size: Size,
    gen_: u64,
    last: String,
}

impl GhosttyEngine {
    pub fn new(size: Size) -> Self {
        Self {
            term: Terminal::new(size.cols, size.rows),
            size,
            gen_: 0,
            last: String::new(),
        }
    }
    fn bump(&mut self) {
        let t = self.screen_text();
        if t != self.last {
            self.last = t;
            self.gen_ += 1;
        }
    }
}

impl VtEngine for GhosttyEngine {
    fn feed(&mut self, bytes: &[u8]) {
        self.term.vt_write(bytes);
        self.bump();
    }
    fn resize(&mut self, size: Size) {
        self.term.resize(size.cols, size.rows);
        self.size = size;
        self.bump();
    }
    fn size(&self) -> Size {
        self.size
    }
    fn cursor(&self) -> (u16, u16) {
        let (c, r) = self.term.cursor_position();
        (r, c)
    }
    fn cell(&self, _row: u16, _col: u16) -> Option<Cell> {
        None // TODO(v0.4): map grid refs once API is verified locally
    }
    fn row_text(&self, row: u16) -> String {
        self.term.row_text(row).trim_end().to_string()
    }
    fn screen_text(&self) -> String {
        let rows: Vec<String> = (0..self.size.rows).map(|r| self.row_text(r)).collect();
        rows.join("\n").trim_end().to_string()
    }
    fn title(&self) -> Option<String> {
        self.term.title()
    }
    fn generation(&self) -> u64 {
        self.gen_
    }
}
