//! S22 model ("term_paint.rs", not on origin yet): the Blitz custom widget paints the grid as
//! cached parley glyph runs, one run per colour per row, rows cached by content hash, plus
//! one bg rect per bg-colour run. Copied from ../vello-rows (row_spec, Shaper, draw loop).
use anyrender::PaintScene;
use kurbo::{Affine, Rect};
use parley::{FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::{Color, Fill};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use termgrid::{ROWS, VtEngine, rgb};

const PX: f32 = 14.0;
const PITCH: f64 = 19.0;
const FG: [u8; 3] = [0xd5, 0xd7, 0xde];
const BG: [u8; 3] = [0x1b, 0x1d, 0x23];
const AA: anyrender::AntiAliasing = anyrender::AntiAliasing::Enabled;
type Brush = [u8; 4];

#[derive(Default)]
struct RowSpec {
    text: String,
    runs: Vec<(std::ops::Range<usize>, [u8; 3], bool)>,
    bgs: Vec<(u16, u16, [u8; 3])>,
    hash: u64,
}

fn row_spec(vt: &dyn VtEngine, row: u16, s: &mut RowSpec) {
    s.text.clear();
    s.runs.clear();
    s.bgs.clear();
    let mut h = std::hash::DefaultHasher::new();
    vt.for_row_cells(row, &mut |col, c| {
        let (mut fg, mut bg) = (rgb(c.fg).unwrap_or(FG), rgb(c.bg).unwrap_or(BG));
        if c.inverse {
            std::mem::swap(&mut fg, &mut bg);
        }
        let start = s.text.len();
        s.text.push_str(if c.ch.is_empty() { " " } else { c.ch });
        (c.ch, fg, bg, c.bold).hash(&mut h);
        match s.runs.last_mut() {
            Some(r) if r.1 == fg && r.2 == c.bold => r.0.end = s.text.len(),
            _ => s.runs.push((start..s.text.len(), fg, c.bold)),
        }
        if bg != BG {
            match s.bgs.last_mut() {
                Some(b) if b.2 == bg && b.0 + b.1 == col => b.1 += 1,
                _ => s.bgs.push((col, 1, bg)),
            }
        }
    });
    s.hash = h.finish();
}

pub struct Rows {
    fcx: FontContext,
    lcx: LayoutContext<Brush>,
    cache: HashMap<u64, Layout<Brush>>,
    specs: Vec<RowSpec>,
    pub cell_w: f64,
    pub shaped: usize,
}

impl Rows {
    pub fn new() -> Self {
        let mut r = Rows { fcx: FontContext::new(), lcx: LayoutContext::new(), cache: HashMap::new(), specs: Vec::new(), cell_w: 0.0, shaped: 0 };
        let probe = RowSpec { text: "M".repeat(100), runs: vec![(0..100, FG, false)], ..Default::default() };
        r.cell_w = r.layout(&probe).width() as f64 / 100.0;
        r
    }

    fn layout(&mut self, s: &RowSpec) -> Layout<Brush> {
        let mut b = self.lcx.ranged_builder(&mut self.fcx, &s.text, 1.0, true);
        b.push_default(StyleProperty::FontSize(PX));
        b.push_default(StyleProperty::FontFamily(FontFamily::Source("JetBrains Mono".into())));
        for (r, fg, bold) in &s.runs {
            b.push(StyleProperty::Brush([fg[0], fg[1], fg[2], 255]), r.clone());
            if *bold {
                b.push(StyleProperty::FontWeight(FontWeight::BOLD), r.clone());
            }
        }
        let mut l = b.build(&s.text);
        l.break_all_lines(None);
        l
    }

    /// grid -> row specs, shape rows not cached (a scroll shapes only the new rows).
    pub fn update(&mut self, vt: &dyn VtEngine) {
        let mut specs = std::mem::take(&mut self.specs);
        specs.resize_with(ROWS as usize, Default::default);
        for (r, spec) in specs.iter_mut().enumerate() {
            row_spec(vt, r as u16, spec);
        }
        let mut next = HashMap::with_capacity(ROWS as usize);
        for spec in &specs {
            let l = match self.cache.remove(&spec.hash) {
                Some(l) => l,
                None => {
                    self.shaped += 1;
                    self.layout(spec)
                }
            };
            next.insert(spec.hash, l);
        }
        self.cache = next;
        self.specs = specs;
    }

    /// Encode bg + glyph runs into the widget's scene (the paint() of the custom widget).
    pub fn draw(&self, scene: &mut impl PaintScene, w: f64, h: f64) {
        let rgbc = |c: [u8; 3]| Color::from_rgb8(c[0], c[1], c[2]);
        scene.fill(Fill::NonZero, Affine::IDENTITY, rgbc(BG), None, &Rect::new(0.0, 0.0, w, h), AA);
        for (row, spec) in self.specs.iter().enumerate() {
            let y = row as f64 * PITCH;
            for &(c, n, bg) in &spec.bgs {
                let x = c as f64 * self.cell_w;
                scene.fill(Fill::NonZero, Affine::IDENTITY, rgbc(bg), None, &Rect::new(x, y, x + n as f64 * self.cell_w, y + PITCH), AA);
            }
            let layout = &self.cache[&spec.hash];
            let base = Affine::translate((0.0, y + (PITCH - layout.height() as f64) / 2.0));
            for line in layout.lines() {
                for item in line.items() {
                    let PositionedLayoutItem::GlyphRun(gr) = item else { continue };
                    let run = gr.run();
                    let b = gr.style().brush;
                    scene.draw_glyphs(
                        run.font(),
                        run.font_size(),
                        true,
                        &[],
                        kurbo::Vec2::ZERO,
                        Fill::NonZero,
                        &anyrender::Paint::from(Color::from_rgba8(b[0], b[1], b[2], b[3])),
                        1.0,
                        base,
                        None,
                        gr.positioned_glyphs().map(|g| anyrender::Glyph { id: g.id as _, x: g.x, y: g.y }),
                        AA,
                    );
                }
            }
        }
    }
}
