use crate::engine::{Cell, Color, InputModes, MouseMode, Size, VtEngine};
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
    /// Lines of history kept above the live screen.
    pub const SCROLLBACK: usize = 2000;

    pub fn new(size: Size) -> Self {
        Self {
            p: vt100::Parser::new_with_callbacks(
                nz(size.rows),
                nz(size.cols),
                Self::SCROLLBACK,
                Cb::default(),
            ),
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

fn size_of(s: &vt100::Screen) -> Size {
    let (r, c) = s.size();
    Size {
        rows: r.get(),
        cols: c.get(),
    }
}
fn cell_of(s: &vt100::Screen, row: u16, c: u16) -> Option<Cell> {
    let x = s.cell(row, c)?;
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
fn row_text_of(s: &vt100::Screen, row: u16) -> String {
    let mut out = String::new();
    for c in 0..size_of(s).cols {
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
/// History then live rows from ONE copy of the screen, stepping its view offset.
fn history_of(s: &vt100::Screen) -> Vec<String> {
    let mut c = s.clone();
    c.set_scrollback(usize::MAX);
    let n = c.scrollback();
    let rows = usize::from(size_of(&c).rows).max(1);
    let mut out = Vec::with_capacity(n + rows);
    let mut start = 0;
    while start < n {
        // the view `n - start` back starts with history line `start`
        c.set_scrollback(n - start);
        if c.scrollback() != n - start {
            break;
        }
        let take = rows.min(n - start);
        for r in 0..take {
            out.push(row_text_of(&c, u16::try_from(r).unwrap_or(u16::MAX)));
        }
        start += take;
    }
    out.truncate(start.min(n));
    c.set_scrollback(0);
    for r in 0..size_of(&c).rows {
        out.push(row_text_of(&c, r));
    }
    out
}
fn screen_text_of(s: &vt100::Screen) -> String {
    let rows: Vec<String> = (0..size_of(s).rows).map(|r| row_text_of(s, r)).collect();
    rows.join("\n").trim_end().to_string()
}

/// The input modes `s` has switched on.
pub(crate) fn modes_of(s: &vt100::Screen) -> InputModes {
    use vt100::{MouseProtocolEncoding as E, MouseProtocolMode as M};
    InputModes {
        app_cursor: s.application_cursor(),
        bracketed_paste: s.bracketed_paste(),
        mouse: match s.mouse_protocol_mode() {
            M::None => MouseMode::Off,
            M::Press => MouseMode::Press,
            M::PressRelease => MouseMode::PressRelease,
            M::ButtonMotion => MouseMode::ButtonMotion,
            M::AnyMotion => MouseMode::AnyMotion,
        },
        sgr_mouse: s.mouse_protocol_encoding() == E::Sgr,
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
        size_of(self.p.screen())
    }
    fn cursor(&self) -> (u16, u16) {
        self.p.screen().cursor_position()
    }
    fn cell(&self, row: u16, c: u16) -> Option<Cell> {
        cell_of(self.p.screen(), row, c)
    }
    fn row_text(&self, row: u16) -> String {
        row_text_of(self.p.screen(), row)
    }
    fn screen_text(&self) -> String {
        screen_text_of(self.p.screen())
    }
    fn title(&self) -> Option<String> {
        self.p.callbacks().title.clone()
    }
    fn row_wrapped(&self, row: u16) -> bool {
        self.p.screen().row_wrapped(row)
    }
    fn cursor_visible(&self) -> bool {
        !self.p.screen().hide_cursor()
    }
    fn input_modes(&self) -> InputModes {
        modes_of(self.p.screen())
    }
    fn generation(&self) -> u64 {
        self.gen_
    }
    fn scrollback_len(&self) -> usize {
        self.p.screen().scrollback_len()
    }
    fn history_lines(&self) -> Vec<String> {
        history_of(self.p.screen())
    }
    fn scrollback_view(&self, back: usize) -> Option<(Box<dyn VtEngine>, usize)> {
        // A copy is scrolled, never the live screen (nothing to restore, nothing to forget).
        let mut s = self.p.screen().clone();
        s.set_scrollback(back);
        let n = s.scrollback();
        let (r, c) = s.cursor_position();
        let shifted = usize::from(r).saturating_add(n);
        let view = Frozen {
            cursor: (u16::try_from(shifted).unwrap_or(u16::MAX), c),
            title: self.title(),
            generation: self.gen_,
            s,
        };
        Some((Box::new(view), n))
    }
}

/// Read-only copy of a (possibly scrolled) screen; `feed` / `resize` do nothing.
struct Frozen {
    s: vt100::Screen,
    cursor: (u16, u16),
    title: Option<String>,
    generation: u64,
}

impl VtEngine for Frozen {
    fn feed(&mut self, _bytes: &[u8]) {}
    fn resize(&mut self, _size: Size) {}
    fn size(&self) -> Size {
        size_of(&self.s)
    }
    fn cursor(&self) -> (u16, u16) {
        self.cursor
    }
    fn cell(&self, row: u16, c: u16) -> Option<Cell> {
        cell_of(&self.s, row, c)
    }
    fn row_text(&self, row: u16) -> String {
        row_text_of(&self.s, row)
    }
    fn screen_text(&self) -> String {
        screen_text_of(&self.s)
    }
    fn title(&self) -> Option<String> {
        self.title.clone()
    }
    fn row_wrapped(&self, row: u16) -> bool {
        self.s.row_wrapped(row)
    }
    fn cursor_visible(&self) -> bool {
        !self.s.hide_cursor()
    }
    fn generation(&self) -> u64 {
        self.generation
    }
}
