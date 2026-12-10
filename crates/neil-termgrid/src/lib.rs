//! The terminal grid as a 2D scene: `neil_vt::grid` cells to an `anyrender` scene (rects and
//! one glyph run per colour and font per row), with the system fonts matched per char
//! (fontique) and read for glyphs and metrics (skrifa). No text layout and no UI toolkit:
//! the GUI's terminal surface (a Blitz widget) hands the scene to the renderer; another
//! host could do the same.

use anyrender::{AntiAliasing, Glyph, PaintScene, Scene};
use kurbo::{Affine, Rect};
use neil_vt::Color as VtColor;
use neil_vt::grid::{BOLD, CONT, Grid, INVERSE, ITALIC, UNDERLINE, WIDE};
use peniko::{Color, Fill, FontData};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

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
    let q: Vec<char> = marks.map(|m| needle(&m.query)).unwrap_or_default();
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
            let on = found(&t, &q);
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

/// Whether the fonts are in (taken from the loading thread) on this thread.
pub fn fonts_ready() -> bool {
    GLYPHS.with(|g| g.borrow().is_some())
}

/// Run `f` with the shared glyph source; `None` while the fonts are still loading.
pub fn with_glyphs<R>(f: impl FnOnce(&mut SysGlyphs) -> R) -> Option<R> {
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
    pub fn set(&mut self, family: &str, size: f32) {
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

/// The query as a search matches it: trimmed, lower case per char.
fn needle(query: &str) -> Vec<char> {
    query.trim().chars().map(low).collect()
}

fn low(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Where `q` is in `t` (non-overlapping, from the left), one flag per char of `t`.
fn found(t: &[char], q: &[char]) -> Vec<bool> {
    let mut on = vec![false; t.len()];
    let n = q.len();
    let mut i = 0;
    while n > 0 && i + n <= t.len() {
        if t[i..i + n].iter().zip(q).all(|(a, b)| low(*a) == *b) {
            on[i..i + n].fill(true);
            i += n;
        } else {
            i += 1;
        }
    }
    on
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
        let blob = peniko::Blob::new(std::sync::Arc::new(vec![0u8; 4]));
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

    /// Every user draws with the fonts once they are in, also one that comes after the
    /// first took them (a session or pane switch mounts a new terminal).
    #[test]
    fn surfaces_share_the_fonts() {
        warm();
        let t0 = std::time::Instant::now();
        while with_glyphs(|_| ()).is_none() {
            assert!(t0.elapsed().as_secs() < 30, "the fonts load");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // a later user (a terminal mounted after a switch) gets the same glyph source
        assert!(with_glyphs(|_| ()).is_some());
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
