use crate::engine::{Cell, Color, Size, VtEngine};
use std::num::NonZeroU16;

#[derive(Default)]
struct Cb {
    title: Option<String>,
}
impl vt100::Callbacks for Cb {
    fn set_window_title(&mut self, _: &mut vt100::Screen, t: &[u8]) {
        self.title = Some(String::from_utf8_lossy(t).into_owned());
    }
}

pub struct Vt100Engine {
    p: vt100::Parser<Cb>,
    gen_: u64,
    last: u64,
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap_or(NonZeroU16::MIN)
}
fn col(c: vt100::Color) -> Color {
    match c {
        vt100::Color::Default => Color::Default,
        vt100::Color::Idx(i) => Color::Idx(i),
        vt100::Color::Rgb(r, g, b) => Color::Rgb(r, g, b),
    }
}

impl Vt100Engine {
    pub fn new(size: Size) -> Self {
        Self {
            p: vt100::Parser::new_with_callbacks(nz(size.rows), nz(size.cols), 0, Cb::default()),
            gen_: 0,
            last: 0,
        }
    }
    fn digest(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let s = self.p.screen();
        s.contents_formatted().hash(&mut h);
        s.cursor_position().hash(&mut h);
        h.finish()
    }
    fn bump(&mut self) {
        let d = self.digest();
        if d != self.last {
            self.last = d;
            self.gen_ += 1;
        }
    }
}

impl VtEngine for Vt100Engine {
    fn feed(&mut self, bytes: &[u8]) {
        self.p.process(bytes);
        self.bump();
    }
    fn resize(&mut self, size: Size) {
        self.p.set_size(nz(size.rows), nz(size.cols));
        self.bump();
    }
    fn size(&self) -> Size {
        let (r, c) = self.p.screen().size();
        Size {
            rows: r.get(),
            cols: c.get(),
        }
    }
    fn cursor(&self) -> (u16, u16) {
        self.p.screen().cursor_position()
    }
    fn cell(&self, row: u16, c: u16) -> Option<Cell> {
        let x = self.p.screen().cell(row, c)?;
        Some(Cell {
            ch: x.contents().to_string(),
            fg: col(x.fgcolor()),
            bg: col(x.bgcolor()),
            bold: x.bold(),
            italic: x.italic(),
            underline: x.underline(),
            inverse: x.inverse(),
        })
    }
    fn row_text(&self, row: u16) -> String {
        let s = self.p.screen();
        let mut out = String::new();
        for c in 0..self.size().cols {
            if let Some(x) = s.cell(row, c)
                && !x.is_wide_continuation()
            {
                if x.has_contents() {
                    out.push_str(x.contents());
                } else {
                    out.push(' ');
                }
            }
        }
        out.trim_end().to_string()
    }
    fn screen_text(&self) -> String {
        let rows: Vec<String> = (0..self.size().rows).map(|r| self.row_text(r)).collect();
        rows.join("\n").trim_end().to_string()
    }
    fn title(&self) -> Option<String> {
        self.p.callbacks().title.clone()
    }
    fn generation(&self) -> u64 {
        self.gen_
    }
}
