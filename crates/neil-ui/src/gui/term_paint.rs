//! The terminal surface: the cell grid painted straight into the renderer's scene, as a
//! Blitz custom widget (`<object data=…>`). No DOM, no style, no layout and no text shaping per
//! cell and frame: the DOM holds one element sized to the rows; each distinct grapheme is
//! shaped once (per style and size) and cached, and a frame is a few rectangles and one
//! glyph run per colour and font per row. The theme stays in the style sheet: the colours
//! are the `--cv-*` custom properties the element inherits.
//!
//! The component ([`super::terminal::Terminal`]) hands each snapshot over through [`Feed`]
//! and bumps a `data-g` attribute, so the renderer repaints; nothing else of the page
//! changes. Selection: a drag selects cells (painted here); the selected text is what
//! Ctrl+Shift+C copies ([`selected_text`]).

use anyrender::{AntiAliasing, Glyph, PaintScene, Scene};
use kurbo::{Affine, Rect};
use neil_vt::Color as VtColor;
use neil_vt::grid::{BOLD, CONT, Grid, INVERSE, ITALIC, UNDERLINE, WIDE};
use peniko::{Color, Fill, FontData};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};

/// The latency probe's paint hook (`NEIL_PERF=probe`): a 1 px widget the renderer paints in
/// every frame; it counts the paint and closes the output-to-paint latency.
pub struct PaintProbe;

impl dioxus_native::Widget for PaintProbe {
    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        _: &blitz_dom::node::ComputedStyles,
        _: u32,
        _: u32,
        _: f64,
    ) -> Scene {
        crate::perf::painted();
        Scene::new()
    }
}

/// Rows of a search to mark (`search::marks`): the current match row, the others, and the
/// query (cells matching it are highlighted on those rows).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowMarks {
    pub current: Option<usize>,
    pub others: Vec<usize>,
    pub query: String,
}

/// A selection: anchor and focus cells `(row, col)`, in grid rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sel {
    pub anchor: (u16, u16),
    pub focus: (u16, u16),
}

impl Sel {
    /// Start and end (inclusive) in reading order.
    pub fn ordered(&self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.focus {
            (self.anchor, self.focus)
        } else {
            (self.focus, self.anchor)
        }
    }

    /// Whether cell `(r, c)` is selected (reading order, rows between wholly).
    pub fn has(&self, r: u16, c: u16) -> bool {
        let (a, b) = self.ordered();
        (r, c) >= a && (r, c) <= b
    }
}

/// What the component hands the surface for the next paint.
#[derive(Default)]
pub struct Feed {
    pub grid: Option<Arc<Grid>>,
    pub marks: Option<RowMarks>,
    /// Bumped by the component on a new grid or marks; the paint compares it.
    pub generation: u64,
    pub sel: Option<Sel>,
    /// A drag is under way (pointer down on the surface).
    drag: bool,
    /// Cell size in CSS px at the last paint, for hit tests.
    cell_css: (f32, f32),
}

impl Feed {
    /// The cell under `(x, y)` (CSS px from the surface's corner).
    fn cell_at(&self, x: f64, y: f64) -> Option<(u16, u16)> {
        let (cw, lh) = self.cell_css;
        (cw > 0.0 && lh > 0.0).then(|| {
            let r = (y / f64::from(lh)).max(0.0) as u16;
            let c = (x / f64::from(cw)).max(0.0) as u16;
            (r, c)
        })
    }

    /// The primary button went down at `(x, y)`: a new selection starts there (the old one
    /// goes). True when the paint changes.
    pub fn press(&mut self, x: f64, y: f64) -> bool {
        let had = self.sel.is_some();
        self.sel = self.cell_at(x, y).map(|p| Sel {
            anchor: p,
            focus: p,
        });
        self.drag = self.sel.is_some();
        set_selected(None);
        had || self.sel.is_some()
    }

    /// The pointer moved to `(x, y)`: a drag moves the selection's end. True when the
    /// selection changed.
    pub fn drag_to(&mut self, x: f64, y: f64) -> bool {
        let p = self.cell_at(x, y);
        match (self.drag, self.sel.as_mut(), p) {
            (true, Some(s), Some(p)) if s.focus != p => {
                s.focus = p;
                true
            }
            _ => false,
        }
    }

    /// The button came up: the drag ends; a click (one cell) selects nothing. The selected
    /// text is kept for the copy. True when the paint changes.
    pub fn release(&mut self) -> bool {
        if !std::mem::take(&mut self.drag) {
            return false;
        }
        let click = self.sel.is_some_and(|s| s.anchor == s.focus);
        if click {
            self.sel = None;
        }
        let t = self
            .grid
            .as_ref()
            .zip(self.sel.as_ref())
            .map(|(g, s)| sel_text(g, s))
            .filter(|t| !t.is_empty());
        set_selected(t);
        click
    }

    /// Take a new snapshot. A selection follows its text when the output scrolled it up
    /// (its rows are found again, by their hashes, the same distance higher); when the text
    /// is gone, the highlight goes (the selected text stays to copy).
    pub fn set_grid(&mut self, grid: Arc<Grid>) {
        if let (Some(old), Some(s)) = (self.grid.as_ref(), self.sel) {
            let ((r0, _), (r1, _)) = s.ordered();
            let hash = |g: &Grid, r: u16| g.rows.get(usize::from(r)).map(|r| r.hash);
            let up = (0..=r0).find(|k| {
                hash(&grid, r0 - k).is_some()
                    && hash(&grid, r0 - k) == hash(old, r0)
                    && hash(&grid, r1 - k) == hash(old, r1)
            });
            self.sel = up.map(|k| Sel {
                anchor: (s.anchor.0 - k, s.anchor.1),
                focus: (s.focus.0 - k, s.focus.1),
            });
        }
        self.grid = Some(grid);
        self.generation += 1;
    }
}

pub type FeedRef = Rc<RefCell<Feed>>;

thread_local! {
    /// The text of the last selection made on a terminal surface (UI thread only).
    static SELECTED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The text selected on the terminal surface, if any (what Ctrl+Shift+C copies first).
pub fn selected_text() -> Option<String> {
    SELECTED.with(|s| s.borrow().clone())
}

fn set_selected(t: Option<String>) {
    SELECTED.with(|s| *s.borrow_mut() = t);
}

/// The text of `sel` on `grid`: rows joined by `\n`, trailing blanks of each row cut.
pub fn sel_text(grid: &Grid, sel: &Sel) -> String {
    let ((r0, c0), (r1, c1)) = sel.ordered();
    let mut out = String::new();
    for r in r0..=r1 {
        let Some(row) = grid.rows.get(usize::from(r)) else {
            break;
        };
        let (from, to) = (
            if r == r0 { c0 } else { 0 },
            if r == r1 { c1 } else { u16::MAX },
        );
        let mut line = String::new();
        for (c, cell) in row.cells.iter().enumerate() {
            let c = u16::try_from(c).unwrap_or(u16::MAX);
            if c < from || c > to || cell.flags & CONT != 0 {
                continue;
            }
            line.push_str(if cell.ch.is_empty() { " " } else { &cell.ch });
        }
        if r > r0 {
            out.push('\n');
        }
        out.push_str(line.trim_end());
    }
    out
}

/// The colours of the surface, read from the element's custom properties.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub term_fg: Color,
    pub fg: Color,
    pub bg: Color,
    pub ansi: [Color; 16],
    pub match_bg: Color,
    pub match_bar: Color,
    pub q_bg: Color,
    pub on_accent: Color,
    pub sel: Color,
}

impl Default for Palette {
    fn default() -> Self {
        let g = |v: u8| Color::from_rgb8(v, v, v);
        Self {
            term_fg: g(0xd5),
            fg: g(0xe0),
            bg: g(0x10),
            ansi: XTERM16.map(|(r, g, b)| Color::from_rgb8(r, g, b)),
            match_bg: Color::from_rgb8(0x3a, 0x30, 0x10),
            match_bar: Color::from_rgb8(0xff, 0xd8, 0x6b),
            q_bg: Color::from_rgb8(0x6a, 0x55, 0x20),
            on_accent: g(0x10),
            sel: Color::from_rgba8(0x5b, 0x8c, 0xff, 0x66),
        }
    }
}

const XTERM16: [(u8, u8, u8); 16] = [
    (0, 0, 0),
    (205, 0, 0),
    (0, 205, 0),
    (205, 205, 0),
    (0, 0, 238),
    (205, 0, 205),
    (0, 205, 205),
    (229, 229, 229),
    (127, 127, 127),
    (255, 0, 0),
    (0, 255, 0),
    (255, 255, 0),
    (92, 92, 255),
    (255, 0, 255),
    (0, 255, 255),
    (255, 255, 255),
];

/// `#rgb`, `#rrggbb` or `#rrggbbaa` (what the style sheet uses for its colours).
pub fn parse_hex(css: &str) -> Option<Color> {
    let h = css.trim().strip_prefix('#')?;
    let n = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        3 => {
            let d: Vec<u8> = h.chars().filter_map(|c| n(&format!("{c}{c}"))).collect();
            (d.len() == 3).then(|| Color::from_rgb8(d[0], d[1], d[2]))
        }
        6 | 8 => {
            let a = if h.len() == 8 { n(&h[6..8])? } else { 255 };
            Some(Color::from_rgba8(
                n(&h[..2])?,
                n(&h[2..4])?,
                n(&h[4..6])?,
                a,
            ))
        }
        _ => None,
    }
}

/// A 256-colour index as xterm draws it; 0..16 from the palette.
pub fn idx_color(n: u8, pal: &Palette) -> Color {
    match n {
        0..16 => pal.ansi[usize::from(n)],
        16..232 => {
            let i = n - 16;
            let v = |x: u8| if x == 0 { 0 } else { 55 + x * 40 };
            Color::from_rgb8(v(i / 36), v(i / 6 % 6), v(i % 6))
        }
        _ => {
            let v = 8 + (n - 232) * 10;
            Color::from_rgb8(v, v, v)
        }
    }
}

fn vt_color(c: VtColor, pal: &Palette) -> Option<Color> {
    match c {
        VtColor::Default => None,
        VtColor::Idx(n) => Some(idx_color(n, pal)),
        VtColor::Rgb(r, g, b) => Some(Color::from_rgb8(r, g, b)),
    }
}

/// Text and background colour of a cell, as the HTML renderer's classes draw it: inverse and
/// the cursor are the page colours swapped (`.vt-inv`, `.vt-cursor`), a search hit
/// (`.vt-q`) is drawn over everything.
pub fn cell_colors(
    fg: VtColor,
    bg: VtColor,
    flags: u8,
    cursor: bool,
    q: Option<bool>,
    pal: &Palette,
) -> (Color, Option<Color>) {
    match q {
        Some(true) => (pal.on_accent, Some(pal.match_bar)),
        Some(false) => (pal.fg, Some(pal.q_bg)),
        None if cursor || flags & INVERSE != 0 => (pal.bg, Some(pal.fg)),
        None => (vt_color(fg, pal).unwrap_or(pal.term_fg), vt_color(bg, pal)),
    }
}

/// One shaped glyph of a grapheme: its face, id and offset from the cell's origin on the
/// baseline.
#[derive(Clone, Copy, Debug)]
pub struct PGlyph {
    pub face: u16,
    pub id: u32,
    pub x: f32,
    pub y: f32,
}

/// A font face as a run draws it.
pub struct Face {
    pub font: FontData,
    pub coords: Vec<i16>,
    pub skew: Option<f32>,
}

/// Cell metrics at one size (device px).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub size: f32,
    pub cell_w: f32,
    pub ascent: f32,
    pub descent: f32,
}

/// Where the glyphs come from (the system fonts in the window, a fake in tests).
pub trait Glyphs {
    fn metrics(&mut self) -> Metrics;
    /// The glyphs of `text` in style `bold`/`italic` (a cache hit after the first call).
    fn glyphs(&mut self, text: &str, style: u8) -> &[PGlyph];
    fn face(&self, i: u16) -> Option<&Face>;
}

/// Paint `grid` into a new scene `w` device px wide, `line_h` per row.
pub fn build_scene(
    grid: &Grid,
    marks: Option<&RowMarks>,
    sel: Option<&Sel>,
    pal: &Palette,
    line_h: f32,
    scale: f32,
    g: &mut impl Glyphs,
) -> Scene {
    let mut scene = Scene::new();
    let m = g.metrics();
    let cw = m.cell_w;
    let baseline = ((line_h - (m.ascent + m.descent)) / 2.0 + m.ascent).round();
    let full_w = f64::from(cw) * f64::from(grid.cols);
    let paint = |c: Color| anyrender::Paint::from(c);
    let fill = |scene: &mut Scene, c: Color, r: Rect| {
        scene.fill(
            Fill::NonZero,
            Affine::IDENTITY,
            &paint(c),
            None,
            &r,
            AntiAliasing::Enabled,
        );
    };
    // Rows are whole device pixels tall where they can be: no seams between backgrounds.
    let y_of = |r: usize| (r as f32 * line_h).round() as f64;
    let x_of = |c: usize| (c as f32 * cw).round() as f64;
    let q: Vec<char> = marks
        .map(|m| crate::search::needle_chars(&m.query))
        .unwrap_or_default();
    // Glyph runs of a row: (face, colour) -> glyphs.
    let mut runs: Vec<(u16, Color, Vec<Glyph>)> = vec![];
    let mut lines: Vec<(Rect, Color)> = vec![];
    for (r, row) in grid.rows.iter().enumerate() {
        let (y0, y1) = (y_of(r), y_of(r + 1));
        let ru = u16::try_from(r).unwrap_or(u16::MAX);
        let current = marks.is_some_and(|m| m.current == Some(r));
        let marked = current || marks.is_some_and(|m| m.others.contains(&r));
        if current {
            fill(&mut scene, pal.match_bg, Rect::new(0.0, y0, full_w, y1));
            let bar = (3.0 * f64::from(scale)).round().max(1.0);
            fill(&mut scene, pal.match_bar, Rect::new(0.0, y0, bar, y1));
        }
        // Query hits by column (a row of a search only).
        let hits: Vec<bool> = if marked && !q.is_empty() {
            let (t, at) = row.text();
            let on = crate::search::found_chars(&t, &q);
            let mut by_col = vec![false; row.cells.len()];
            for (i, hit) in on.into_iter().enumerate() {
                if hit && let Some(c) = at.get(i).and_then(|c| by_col.get_mut(usize::from(*c))) {
                    *c = true;
                }
            }
            by_col
        } else {
            vec![]
        };
        // Backgrounds: runs of one colour.
        let mut bg_run: Option<(usize, Color)> = None;
        let n = row.cells.len();
        for c in 0..=n {
            let bg = row.cells.get(c).and_then(|cell| {
                let cur = grid.cursor == Some((ru, c as u16));
                let qh = hits.get(c).copied().filter(|h| *h).map(|_| current);
                cell_colors(cell.fg, cell.bg, cell.flags, cur, qh, pal).1
            });
            if bg_run.map(|(_, col)| Some(col)) != Some(bg) {
                if let Some((c0, col)) = bg_run {
                    fill(&mut scene, col, Rect::new(x_of(c0), y0, x_of(c), y1));
                }
                bg_run = bg.map(|col| (c, col));
            }
        }
        // Glyphs.
        runs.iter_mut().for_each(|r| r.2.clear());
        let by = y0 as f32 + baseline;
        for (c, cell) in row.cells.iter().enumerate() {
            if cell.flags & CONT != 0 || cell.ch.is_empty() || cell.ch == " " {
                continue;
            }
            let cur = grid.cursor == Some((ru, c as u16));
            let qh = hits.get(c).copied().filter(|h| *h).map(|_| current);
            let (fg, _) = cell_colors(cell.fg, cell.bg, cell.flags, cur, qh, pal);
            let x = c as f32 * cw;
            for pg in g.glyphs(&cell.ch, cell.flags & (BOLD | ITALIC)) {
                let gl = Glyph {
                    id: pg.id,
                    x: x + pg.x,
                    y: by + pg.y,
                };
                match runs.iter_mut().find(|r| r.0 == pg.face && r.1 == fg) {
                    Some(r) => r.2.push(gl),
                    None => runs.push((pg.face, fg, vec![gl])),
                }
            }
            if cell.flags & UNDERLINE != 0 {
                let w = if cell.flags & WIDE != 0 { 2 } else { 1 };
                let t = (m.size / 14.0).max(1.0).round() as f64;
                let uy = f64::from(by + (m.descent / 2.0).max(1.0)).round();
                lines.push((Rect::new(x_of(c), uy, x_of(c + w), uy + t), fg));
            }
        }
        for (face, fg, glyphs) in runs.iter().filter(|r| !r.2.is_empty()) {
            let Some(f) = g.face(*face) else { continue };
            let skew = f
                .skew
                .map(|a| Affine::skew(-f64::from(a).to_radians().tan(), 0.0));
            scene.draw_glyphs(
                &f.font,
                m.size,
                true,
                &f.coords,
                kurbo::Vec2::ZERO,
                Fill::NonZero,
                &paint(*fg),
                1.0,
                Affine::IDENTITY,
                skew,
                glyphs.iter().copied(),
                AntiAliasing::Enabled,
            );
        }
        for (rect, col) in lines.drain(..) {
            fill(&mut scene, col, rect);
        }
        if let Some(s) = sel {
            let cols: Vec<usize> = (0..n).filter(|c| s.has(ru, *c as u16)).collect();
            if let (Some(a), Some(b)) = (cols.first(), cols.last()) {
                fill(
                    &mut scene,
                    pal.sel,
                    Rect::new(x_of(*a), y0, x_of(b + 1), y1),
                );
            }
        }
    }
    scene
}

/// The system fonts: each char is matched to a font of the family list (then generic
/// fallbacks) that has it, through fontique and the font's own tables (skrifa). No text
/// layout: a terminal places every glyph on its cell.
pub struct SysGlyphs {
    fonts: Fonts,
    /// The CSS `font-family` list, and its families.
    family: String,
    stack: Vec<Fam>,
    size: f32,
    metrics: Option<Metrics>,
    faces: Vec<Face>,
    cache: HashMap<(smol_str::SmolStr, u8), Vec<PGlyph>>,
}

enum Fam {
    Named(String),
    Generic(fontique::GenericFamily),
}

type Fonts = (fontique::Collection, fontique::SourceCache);

static FONTS: OnceLock<Mutex<Option<Fonts>>> = OnceLock::new();

/// Start loading the system fonts on a thread of their own (once).
pub fn warm() {
    FONTS.get_or_init(|| {
        let _ = std::thread::Builder::new()
            .name("neil-term-fonts".into())
            .spawn(|| {
                let c = fontique::Collection::new(fontique::CollectionOptions {
                    shared: false,
                    system_fonts: true,
                });
                if let Some(m) = FONTS.get() {
                    *m.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
                        Some((c, fontique::SourceCache::new_shared()));
                }
            });
        Mutex::new(None)
    });
}

/// The loaded fonts, taken once from the loading thread.
fn take_fonts() -> Option<Fonts> {
    FONTS.get()?.try_lock().ok()?.take()
}

thread_local! {
    /// The glyph source of every surface (UI thread): taken from the loading thread by the
    /// first paint that finds the fonts in, then shared (a terminal mounted later, after a
    /// session or pane switch, draws with the same one).
    static GLYPHS: RefCell<Option<SysGlyphs>> = const { RefCell::new(None) };
}

/// Run `f` with the shared glyph source; `None` while the fonts are still loading.
fn with_glyphs<R>(f: impl FnOnce(&mut SysGlyphs) -> R) -> Option<R> {
    GLYPHS.with(|g| {
        let mut g = g.borrow_mut();
        if g.is_none() {
            *g = take_fonts().map(SysGlyphs::new);
        }
        g.as_mut().map(f)
    })
}

/// A CSS `font-family` list as families (quotes dropped, the common generic names known).
fn families(css: &str) -> Vec<Fam> {
    use fontique::GenericFamily as G;
    css.split(',')
        .map(|f| f.trim())
        .filter(|f| !f.is_empty())
        .map(|f| match f {
            "monospace" | "ui-monospace" => Fam::Generic(G::Monospace),
            "sans-serif" => Fam::Generic(G::SansSerif),
            "serif" => Fam::Generic(G::Serif),
            "system-ui" => Fam::Generic(G::SystemUi),
            "emoji" => Fam::Generic(G::Emoji),
            f => Fam::Named(f.trim_matches(|c| c == '"' || c == '\'').to_string()),
        })
        .collect()
}

impl SysGlyphs {
    fn new(fonts: Fonts) -> Self {
        Self {
            fonts,
            family: String::new(),
            stack: vec![],
            size: 0.0,
            metrics: None,
            faces: vec![],
            cache: HashMap::new(),
        }
    }

    /// Set family (a CSS `font-family` list) and size (device px); clears the cache on change.
    fn set(&mut self, family: &str, size: f32) {
        if self.family != family || self.size != size {
            self.family = family.to_string();
            self.stack = families(family);
            self.size = size;
            self.metrics = None;
            self.cache.clear();
            self.faces.clear();
        }
    }

    /// The face and glyph for `c` in `style`, and the glyph's advance.
    fn find(&mut self, c: char, style: u8) -> Option<(u16, u32, f32)> {
        use fontique::{Attributes, FontStyle, FontWeight, FontWidth, QueryFamily, QueryStatus};
        use skrifa::MetadataProvider as _;
        let attrs = Attributes::new(
            FontWidth::NORMAL,
            if style & ITALIC != 0 {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            if style & BOLD != 0 {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
        );
        let fallbacks = [
            fontique::GenericFamily::Monospace,
            fontique::GenericFamily::SansSerif,
            fontique::GenericFamily::Emoji,
            fontique::GenericFamily::SystemUi,
        ];
        let (coll, cache) = &mut self.fonts;
        let mut q = coll.query(cache);
        q.set_families(
            self.stack
                .iter()
                .map(|f| match f {
                    Fam::Named(n) => QueryFamily::Named(n),
                    Fam::Generic(g) => QueryFamily::Generic(*g),
                })
                .chain(fallbacks.map(QueryFamily::Generic)),
        );
        q.set_attributes(attrs);
        let mut hit = None;
        q.matches_with(|f| match f.charmap().and_then(|m| m.map(c)) {
            Some(g) if g != 0 => {
                hit = Some((f.blob.clone(), f.index, f.synthesis, g));
                QueryStatus::Stop
            }
            _ => QueryStatus::Continue,
        });
        drop(q);
        let (blob, index, syn, gid) = hit?;
        let font = skrifa::FontRef::from_index(blob.as_ref(), index).ok()?;
        let loc = font
            .axes()
            .location(syn.variation_settings().iter().copied());
        let coords: Vec<i16> = loc.coords().iter().map(|c| c.to_bits()).collect();
        let size = skrifa::instance::Size::new(self.size);
        let adv = font
            .glyph_metrics(size, &loc)
            .advance_width(skrifa::GlyphId::new(gid))
            .unwrap_or(0.0);
        let skew = syn.skew();
        let face = match self.faces.iter().position(|f| {
            f.font.data.id() == blob.id()
                && f.font.index == index
                && f.coords == coords
                && f.skew == skew
        }) {
            Some(i) => i,
            None => {
                if self.metrics.is_none() {
                    // The first face found (the family's own, for '0') sets the line.
                    let m = font.metrics(size, &loc);
                    self.metrics = Some(Metrics {
                        size: self.size,
                        cell_w: adv,
                        ascent: m.ascent,
                        descent: -m.descent,
                    });
                }
                self.faces.push(Face {
                    font: FontData::new(blob, index),
                    coords,
                    skew,
                });
                self.faces.len() - 1
            }
        };
        Some((u16::try_from(face).unwrap_or(u16::MAX), gid, adv))
    }
}

impl Glyphs for SysGlyphs {
    fn metrics(&mut self) -> Metrics {
        if self.metrics.is_none() && self.faces.is_empty() {
            let _ = self.find('0', 0);
        }
        self.metrics.unwrap_or(Metrics {
            size: self.size,
            cell_w: self.size * 0.6,
            ascent: self.size * 0.8,
            descent: self.size * 0.2,
        })
    }

    fn glyphs(&mut self, text: &str, style: u8) -> &[PGlyph] {
        let key = (smol_str::SmolStr::new(text), style);
        if !self.cache.contains_key(&key) {
            // A cell's chars (a base and its combining marks) on one origin.
            let g = text
                .chars()
                .filter_map(|c| self.find(c, style))
                .map(|(face, id, _)| PGlyph {
                    face,
                    id,
                    x: 0.0,
                    y: 0.0,
                })
                .collect();
            self.cache.insert(key.clone(), g);
        }
        self.cache.get(&key).map_or(&[], Vec::as_slice)
    }

    fn face(&self, i: u16) -> Option<&Face> {
        self.faces.get(usize::from(i))
    }
}

/// The widget: paints the grid in [`Feed`]; keeps its last scene for frames where nothing of
/// it changed.
pub struct Surface {
    feed: FeedRef,
    last: Option<(u64, u32, u32, u64, Palette, Option<Sel>)>,
    scene: Scene,
}

impl Surface {
    pub fn new(feed: FeedRef) -> Self {
        warm();
        Self {
            feed,
            last: None,
            scene: Scene::new(),
        }
    }
}

/// A custom property of `styles` (`name` without the leading `--`), as its CSS text.
fn var(styles: &blitz_dom::node::ComputedStyles, name: &str) -> Option<String> {
    let v = styles
        .custom_properties()
        .get_for_cssom(&blitz_dom::Atom::from(name))?;
    Some(v.as_universal()?.css.clone())
}

fn palette(styles: &blitz_dom::node::ComputedStyles) -> Palette {
    let d = Palette::default();
    let c = |name: &str, or: Color| var(styles, name).and_then(|v| parse_hex(&v)).unwrap_or(or);
    let mut ansi = d.ansi;
    for (i, a) in ansi.iter_mut().enumerate() {
        *a = c(&format!("cv-ansi-{i}"), *a);
    }
    let sel = c("cv-accent", d.sel);
    Palette {
        term_fg: c("cv-term-fg", d.term_fg),
        fg: c("cv-fg", d.fg),
        bg: c("cv-bg", d.bg),
        ansi,
        match_bg: c("cv-warn-bg", d.match_bg),
        match_bar: c("cv-light-yellow", d.match_bar),
        q_bg: c("cv-warn-border", d.q_bg),
        on_accent: c("cv-on-accent", d.on_accent),
        sel: sel.with_alpha(0.35),
    }
}

impl dioxus_native::Widget for Surface {
    fn requires_redraw(&self) -> bool {
        // Until the fonts are in.
        self.feed.borrow().grid.is_some() && GLYPHS.with(|g| g.borrow().is_none())
    }

    fn paint(
        &mut self,
        _: &mut dyn anyrender::RenderContext,
        styles: &blitz_dom::node::ComputedStyles,
        width: u32,
        height: u32,
        scale: f64,
    ) -> Scene {
        let feed = self.feed.clone();
        let mut f = feed.borrow_mut();
        let Some(grid) = f.grid.clone() else {
            return Scene::new();
        };
        let pal = palette(styles);
        let key = (
            f.generation,
            width,
            height,
            scale.to_bits(),
            pal.clone(),
            f.sel,
        );
        if self.last.as_ref() == Some(&key) {
            crate::perf::count(5);
            return self.scene.clone();
        }
        let rows = grid.rows.len().max(1) as f32;
        let line_h = height as f32 / rows;
        let size = styles.get_font().font_size.used_size.0.px() * scale as f32;
        let family =
            var(styles, "cv-mono").unwrap_or_else(|| "\"DejaVu Sans Mono\", monospace".into());
        let built = with_glyphs(|glyphs| {
            glyphs.set(&family, size);
            let cw = glyphs.metrics().cell_w;
            f.cell_css = (cw / scale as f32, line_h / scale as f32);
            build_scene(
                &grid,
                f.marks.as_ref(),
                f.sel.as_ref(),
                &pal,
                line_h,
                scale as f32,
                glyphs,
            )
        });
        let Some(scene) = built else {
            // The fonts are still loading (`requires_redraw` asks again).
            return Scene::new();
        };
        crate::perf::count(4);
        self.scene = scene;
        self.last = Some(key);
        self.scene.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_vt::{Size, Vt100Engine, VtEngine, grid::grid_trimmed};

    struct Fake(Vec<Face>, Vec<PGlyph>);
    impl Glyphs for Fake {
        fn metrics(&mut self) -> Metrics {
            Metrics {
                size: 10.0,
                cell_w: 6.0,
                ascent: 8.0,
                descent: 2.0,
            }
        }
        fn glyphs(&mut self, _: &str, _: u8) -> &[PGlyph] {
            &self.1
        }
        fn face(&self, i: u16) -> Option<&Face> {
            self.0.get(usize::from(i))
        }
    }

    fn fake() -> Fake {
        let blob = peniko::Blob::new(Arc::new(vec![0u8; 4]));
        Fake(
            vec![Face {
                font: FontData::new(blob, 0),
                coords: vec![],
                skew: None,
            }],
            vec![PGlyph {
                face: 0,
                id: 7,
                x: 0.0,
                y: 0.0,
            }],
        )
    }

    fn grid(b: &[u8]) -> Grid {
        let mut e = Vt100Engine::new(Size { rows: 4, cols: 8 });
        e.feed(b);
        grid_trimmed(&e)
    }

    /// (fills, glyph runs with their glyph count)
    fn shape(s: &Scene) -> (usize, Vec<usize>) {
        use anyrender::recording::RenderCommand as C;
        let mut fills = 0;
        let mut runs = vec![];
        for c in &s.commands {
            match c {
                C::Fill(_) => fills += 1,
                C::GlyphRun(g) => runs.push(g.glyphs.len()),
                _ => {}
            }
        }
        (fills, runs)
    }

    #[test]
    fn one_run_per_colour_and_backgrounds_merged() {
        // red "ab", default "cd" on a blue background, cursor after it
        let g = grid(b"\x1b[31mab\x1b[0;44mcd\x1b[0m");
        let s = build_scene(&g, None, None, &Palette::default(), 12.0, 1.0, &mut fake());
        let (fills, runs) = shape(&s);
        // the blue run and the cursor cell
        assert_eq!(fills, 2);
        assert_eq!(runs, vec![2, 2]);
    }

    #[test]
    fn blanks_draw_nothing() {
        let g = grid(b"   \r\n");
        let s = build_scene(&g, None, None, &Palette::default(), 12.0, 1.0, &mut fake());
        assert_eq!(shape(&s), (1, vec![])); // the cursor
    }

    #[test]
    fn search_marks_rows_and_hits() {
        let g = grid(b"xx foo\r\nfoo\r\n");
        let m = RowMarks {
            current: Some(0),
            others: vec![1],
            query: "foo".into(),
        };
        let s = build_scene(
            &g,
            Some(&m),
            None,
            &Palette::default(),
            12.0,
            1.0,
            &mut fake(),
        );
        // row 0: match bg, bar, hit run; row 1: hit run; the cursor
        assert_eq!(shape(&s).0, 5);
    }

    #[test]
    fn selection_text_and_cells() {
        let g = grid(b"hello\r\nworld  x\r\n");
        let s = Sel {
            anchor: (1, 2),
            focus: (0, 3),
        };
        assert_eq!(sel_text(&g, &s), "lo\nwor");
        assert!(s.has(0, 4) && s.has(1, 0) && !s.has(1, 3) && !s.has(0, 2));
        let sc = build_scene(
            &g,
            None,
            Some(&s),
            &Palette::default(),
            12.0,
            1.0,
            &mut fake(),
        );
        // two selection bands and the cursor
        assert_eq!(shape(&sc).0, 3);
    }

    #[test]
    fn selection_follows_scrolled_text() {
        let mut f = Feed::default();
        f.set_grid(Arc::new(grid(b"a\r\nb\r\nc")));
        f.sel = Some(Sel {
            anchor: (1, 0),
            focus: (2, 0),
        });
        // two lines more: everything moved up by one row (4 rows on screen)
        f.set_grid(Arc::new(grid(b"a\r\nb\r\nc\r\nd")));
        assert_eq!(f.sel.map(|s| s.ordered()), Some(((1, 0), (2, 0))));
        f.set_grid(Arc::new(grid(b"a\r\nb\r\nc\r\nd\r\ne")));
        assert_eq!(f.sel.map(|s| s.ordered()), Some(((0, 0), (1, 0))));
        // cleared screen: the text is gone
        f.set_grid(Arc::new(grid(b"x")));
        assert_eq!(f.sel, None);
    }

    #[test]
    fn press_drag_release() {
        let mut f = Feed::default();
        f.set_grid(Arc::new(grid(b"hello\r\nworld")));
        // no paint yet: no cell size, nothing selected
        assert!(!f.press(5.0, 5.0));
        f.cell_css = (10.0, 20.0);
        assert!(f.press(15.0, 5.0));
        assert!(!f.drag_to(18.0, 6.0), "same cell");
        assert!(f.drag_to(35.0, 25.0));
        assert!(!f.release());
        assert_eq!(f.sel.map(|s| s.ordered()), Some(((0, 1), (1, 3))));
        assert_eq!(selected_text().as_deref(), Some("ello\nworl"));
        // a click clears it
        assert!(f.press(15.0, 5.0));
        assert!(f.release());
        assert_eq!((f.sel, selected_text()), (None, None));
        // a move without a press selects nothing
        assert!(!f.drag_to(35.0, 25.0));
    }

    /// Every surface draws with the fonts once they are in, also one mounted after the first
    /// took them (a session or pane switch mounts a new terminal).
    #[test]
    fn surfaces_share_the_fonts() {
        warm();
        let t0 = std::time::Instant::now();
        while with_glyphs(|_| ()).is_none() {
            assert!(t0.elapsed().as_secs() < 30, "the fonts load");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let a = Surface::new(Rc::default());
        let b = Surface::new(Rc::default());
        for s in [&a, &b] {
            s.feed.borrow_mut().set_grid(Arc::new(grid(b"x")));
            assert!(!dioxus_native::Widget::requires_redraw(s));
        }
        assert!(with_glyphs(|g| g.metrics().cell_w > 0.0).is_some());
    }

    #[test]
    fn colours() {
        let p = Palette::default();
        assert_eq!(parse_hex("#ff8000"), Some(Color::from_rgb8(255, 128, 0)));
        assert_eq!(parse_hex(" #fff"), Some(Color::from_rgb8(255, 255, 255)));
        assert_eq!(parse_hex("red"), None);
        assert_eq!(idx_color(1, &p), p.ansi[1]);
        assert_eq!(idx_color(196, &p), Color::from_rgb8(255, 0, 0));
        assert_eq!(idx_color(232, &p), Color::from_rgb8(8, 8, 8));
        // inverse and the cursor swap to the page colours; a hit wins
        assert_eq!(
            cell_colors(VtColor::Idx(1), VtColor::Default, INVERSE, false, None, &p),
            (p.bg, Some(p.fg))
        );
        assert_eq!(
            cell_colors(VtColor::Default, VtColor::Default, 0, false, None, &p),
            (p.term_fg, None)
        );
        assert_eq!(
            cell_colors(VtColor::Default, VtColor::Default, 0, true, Some(true), &p).1,
            Some(p.match_bar)
        );
    }
}

/// Blitz does not dispatch a pointer press on a custom widget's element (neither to its
/// listeners nor to the widget), so the surface takes no pointer events itself
/// (`pointer-events: none` in the style sheet) and its wrapper, the same box, listens.
#[cfg(test)]
mod pointer_events {
    use blitz_dom::Document as _;
    use blitz_traits::events::{
        BlitzPointerEvent, BlitzPointerId, MouseEventButton, MouseEventButtons, PointerCoords,
        PointerDetails, UiEvent,
    };
    use dioxus::prelude::*;
    use dioxus_native::{DioxusDocument, DocumentConfig};
    use std::cell::RefCell;

    thread_local! {
        static GOT: RefCell<Vec<(&'static str, f64, f64)>> = const { RefCell::new(vec![]) };
    }

    #[component]
    fn Host() -> Element {
        let attr = use_hook(|| dioxus_native::CustomWidgetAttr::new(super::PaintProbe));
        let got = |k: &'static str, e: Event<PointerData>| {
            let p = e.data().element_coordinates();
            GOT.with(|g| g.borrow_mut().push((k, p.x, p.y)));
        };
        rsx! {
            div { style: "padding: 10px",
                div { style: "width: 200px",
                    onpointerdown: move |e| got("down", e),
                    onpointerup: move |e| got("up", e),
                    object { data: attr, style: "display:block; width: 200px; height: 60px; pointer-events: none" }
                }
            }
        }
    }

    fn ev(x: f32, y: f32, down: bool) -> BlitzPointerEvent {
        BlitzPointerEvent {
            id: BlitzPointerId::MOUSE,
            is_primary: true,
            coords: PointerCoords {
                page_x: x,
                page_y: y,
                screen_x: x,
                screen_y: y,
                client_x: x,
                client_y: y,
            },
            button: MouseEventButton::Main,
            buttons: if down {
                MouseEventButtons::Primary
            } else {
                MouseEventButtons::None
            },
            mods: Default::default(),
            details: PointerDetails::default(),
            element: Default::default(),
            active_pointers: Default::default(),
        }
    }

    #[test]
    fn the_wrapper_gets_the_press_in_surface_coordinates() {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        doc.inner.borrow_mut().resolve(0.0);
        for e in [
            UiEvent::PointerMove(ev(25.0, 25.0, false)),
            UiEvent::PointerDown(ev(25.0, 25.0, true)),
            UiEvent::PointerUp(ev(40.0, 35.0, false)),
        ] {
            doc.handle_ui_event(e);
            doc.poll(None);
        }
        // the body's margin (8) and the padding (10) put the surface at (18, 18)
        let got = GOT.with(|g| g.borrow().clone());
        assert_eq!(got, vec![("down", 7.0, 7.0), ("up", 22.0, 17.0)]);
    }
}
