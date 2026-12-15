use crate::engine::{Cell as VtCell, CellRef, Color, InputModes, MouseMode, Size, VtEngine};
use smol_str::SmolStr;
use std::cell::{Cell, Ref, RefCell};
use std::num::NonZeroU16;

#[derive(Default)]
struct Cb {
    title: Option<String>,
}
impl vt100::Callbacks for Cb {
    fn set_window_title(&mut self, _: &mut vt100::Screen, t: &[u8]) {
        // Bounded: the title is shown in the UI and sent on.
        self.title = Some(String::from_utf8_lossy(t).chars().take(256).collect());
    }
}

pub struct Vt100Engine {
    // `RefCell`: the read-only history views scroll the live grid for the length of one call
    // and put it back, instead of cloning the screen and its whole scrollback.
    p: RefCell<vt100::Parser<Cb>>,
    gen_: Cell<u64>,
    last: Cell<u64>,
    // A feed happened since the digest was taken. The digest (a hash of the whole formatted
    // screen) is computed when the generation is read, once per frame, not once per chunk.
    dirty: Cell<bool>,
    /// `DECSET 2026` (vt100 does not parse it): read off the output stream.
    modes: crate::modes::ModeTracker,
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
            p: RefCell::new(vt100::Parser::new_with_callbacks(
                nz(size.rows),
                nz(size.cols),
                Self::SCROLLBACK,
                Cb::default(),
            )),
            gen_: Cell::new(0),
            last: Cell::new(0),
            dirty: Cell::new(false),
            modes: crate::modes::ModeTracker::default(),
        }
    }
    fn screen(&self) -> Ref<'_, vt100::Screen> {
        Ref::map(self.p.borrow(), vt100::Parser::screen)
    }
    fn digest(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        let s = self.screen();
        s.contents_formatted().hash(&mut h);
        s.cursor_position().hash(&mut h);
        h.finish()
    }
    fn settle(&self) {
        if self.dirty.replace(false) {
            let d = self.digest();
            if d != self.last.get() {
                self.last.set(d);
                self.gen_.set(self.gen_.get() + 1);
            }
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
fn cell_of(s: &vt100::Screen, row: u16, c: u16) -> Option<VtCell> {
    let x = s.cell(row, c)?;
    Some(VtCell {
        ch: SmolStr::new(x.contents()),
        fg: col(x.fgcolor()),
        bg: col(x.bgcolor()),
        bold: x.bold(),
        italic: x.italic(),
        underline: x.underline(),
        inverse: x.inverse(),
    })
}
fn for_row_cells_of(s: &vt100::Screen, row: u16, f: &mut dyn FnMut(u16, CellRef<'_>)) {
    for c in 0..size_of(s).cols {
        if let Some(x) = s.cell(row, c) {
            f(
                c,
                CellRef {
                    ch: x.contents(),
                    fg: col(x.fgcolor()),
                    bg: col(x.bgcolor()),
                    bold: x.bold(),
                    italic: x.italic(),
                    underline: x.underline(),
                    inverse: x.inverse(),
                },
            );
        }
    }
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
    out.truncate(out.trim_end().len());
    out
}
/// The visible rows as text, trailing blanks trimmed, in one pass over the grid (`cell` looks
/// each row up again from the top, which dominates at 200 columns).
fn rows_of(s: &vt100::Screen) -> impl Iterator<Item = String> + '_ {
    s.rows(0, size_of(s).cols).map(|mut r| {
        r.truncate(r.trim_end().len());
        r
    })
}
/// History then live rows, stepping the view offset of the live screen and restoring it.
fn history_of(s: &mut vt100::Screen) -> Vec<String> {
    let was = s.scrollback();
    s.set_scrollback(usize::MAX);
    let n = s.scrollback();
    let rows = usize::from(size_of(s).rows).max(1);
    let mut out = Vec::with_capacity(n + rows);
    let mut start = 0;
    while start < n {
        // the view `n - start` back starts with history line `start`
        s.set_scrollback(n - start);
        if s.scrollback() != n - start {
            break;
        }
        let take = rows.min(n - start);
        out.extend(rows_of(s).take(take));
        start += take;
    }
    out.truncate(start.min(n));
    s.set_scrollback(0);
    out.extend(rows_of(s));
    s.set_scrollback(was);
    out
}
fn screen_text_of(s: &vt100::Screen) -> String {
    let mut out = String::new();
    for (i, r) in rows_of(s).enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(&r);
    }
    out.truncate(out.trim_end().len());
    out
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
        if bytes.is_empty() {
            return;
        }
        self.p.get_mut().process(bytes);
        self.modes.feed(bytes);
        self.dirty.set(true);
    }
    fn resize(&mut self, size: Size) {
        self.p.get_mut().set_size(nz(size.rows), nz(size.cols));
        self.dirty.set(true);
    }
    fn size(&self) -> Size {
        size_of(&self.screen())
    }
    fn cursor(&self) -> (u16, u16) {
        self.screen().cursor_position()
    }
    fn cell(&self, row: u16, c: u16) -> Option<VtCell> {
        cell_of(&self.screen(), row, c)
    }
    fn for_row_cells(&self, row: u16, f: &mut dyn FnMut(u16, CellRef<'_>)) {
        for_row_cells_of(&self.screen(), row, f);
    }
    fn row_text(&self, row: u16) -> String {
        row_text_of(&self.screen(), row)
    }
    fn screen_text(&self) -> String {
        screen_text_of(&self.screen())
    }
    fn title(&self) -> Option<String> {
        self.p.borrow().callbacks().title.clone()
    }
    fn row_wrapped(&self, row: u16) -> bool {
        self.screen().row_wrapped(row)
    }
    fn cursor_visible(&self) -> bool {
        !self.screen().hide_cursor()
    }
    fn input_modes(&self) -> InputModes {
        modes_of(&self.screen())
    }
    fn alt_screen(&self) -> Option<bool> {
        Some(self.screen().alternate_screen())
    }
    fn synced_update(&self) -> Option<bool> {
        Some(self.modes.synced_update())
    }
    fn generation(&self) -> u64 {
        self.settle();
        self.gen_.get()
    }
    fn scrollback_len(&self) -> usize {
        self.screen().scrollback_len()
    }
    fn history_lines(&self) -> Vec<String> {
        history_of(self.p.borrow_mut().screen_mut())
    }
    fn scrollback_view(&self, back: usize) -> Option<(Box<dyn VtEngine>, usize)> {
        let generation = self.generation();
        let title = self.title();
        let mut p = self.p.borrow_mut();
        let s = p.screen_mut();
        let was = s.scrollback();
        s.set_scrollback(back);
        let n = s.scrollback();
        // Copy only the visible cells of the scrolled view, then put the view back: the live
        // screen is never left moved, and the history is not cloned.
        let size = size_of(s);
        let mut cells = Vec::with_capacity(usize::from(size.rows) * usize::from(size.cols));
        let mut text = Vec::with_capacity(usize::from(size.rows));
        let mut wrapped = Vec::with_capacity(usize::from(size.rows));
        for r in 0..size.rows {
            for c in 0..size.cols {
                cells.push(cell_of(s, r, c).unwrap_or_default());
            }
            wrapped.push(s.row_wrapped(r));
        }
        text.extend(rows_of(s));
        let hidden = s.hide_cursor();
        let (r, c) = s.cursor_position();
        s.set_scrollback(was);
        let shifted = usize::from(r).saturating_add(n);
        let view = Frozen {
            size,
            cells,
            text,
            wrapped,
            hidden,
            cursor: (u16::try_from(shifted).unwrap_or(u16::MAX), c),
            title,
            generation,
        };
        Some((Box::new(view), n))
    }
}

/// Read-only copy of a (possibly scrolled) view's cells; `feed` / `resize` do nothing.
struct Frozen {
    size: Size,
    cells: Vec<VtCell>,
    text: Vec<String>,
    wrapped: Vec<bool>,
    hidden: bool,
    cursor: (u16, u16),
    title: Option<String>,
    generation: u64,
}

impl VtEngine for Frozen {
    fn feed(&mut self, _bytes: &[u8]) {}
    fn resize(&mut self, _size: Size) {}
    fn size(&self) -> Size {
        self.size
    }
    fn cursor(&self) -> (u16, u16) {
        self.cursor
    }
    fn cell(&self, row: u16, c: u16) -> Option<VtCell> {
        if row >= self.size.rows || c >= self.size.cols {
            return None;
        }
        let i = usize::from(row) * usize::from(self.size.cols) + usize::from(c);
        self.cells.get(i).cloned()
    }
    fn for_row_cells(&self, row: u16, f: &mut dyn FnMut(u16, CellRef<'_>)) {
        if row >= self.size.rows {
            return;
        }
        let w = usize::from(self.size.cols);
        let start = usize::from(row) * w;
        for (c, cell) in self.cells.iter().skip(start).take(w).enumerate() {
            f(u16::try_from(c).unwrap_or(u16::MAX), cell.as_ref());
        }
    }
    fn row_text(&self, row: u16) -> String {
        self.text.get(usize::from(row)).cloned().unwrap_or_default()
    }
    fn screen_text(&self) -> String {
        let mut out = self.text.join("\n");
        out.truncate(out.trim_end().len());
        out
    }
    fn title(&self) -> Option<String> {
        self.title.clone()
    }
    fn row_wrapped(&self, row: u16) -> bool {
        self.wrapped.get(usize::from(row)).copied().unwrap_or(false)
    }
    fn cursor_visible(&self) -> bool {
        !self.hidden
    }
    fn generation(&self) -> u64 {
        self.generation
    }
}
