//! "Keep Linebender, drop Blitz" spike: no DOM, no stylo, no taffy, no dioxus. Each vt row
//! becomes one parley `Layout` (styled ranges for fg colour and bold), cached by a hash of
//! the row's cells, so a scroll re-shapes only the 1-3 new rows. The scene is the bg rects
//! plus each layout's glyph runs, drawn through the same vendored `anyrender_vello_gpu`
//! window renderer (glyph atlas on) that the app uses under Blitz.
use anyrender::{PaintScene, WindowRenderer};
use anyrender_vello_gpu::VelloGpuWindowRenderer;
use kurbo::{Affine, Rect};
use parley::{FontContext, FontFamily, FontWeight, Layout, LayoutContext, PositionedLayoutItem, StyleProperty};
use peniko::{Color, Fill};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};
use termgrid::{COLS, FRAMES, Idle, ROWS, Stats, VtEngine, Workload, rgb, timed};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

const LABEL: &str = "vello-rows";
const W: u32 = 2000;
const H: u32 = 940;
const PX: f32 = 14.0;
const PITCH: f64 = 19.0; // 14px * 1.35, rounded
const FG: [u8; 3] = [0xd5, 0xd7, 0xde];
const BG: [u8; 3] = [0x1b, 0x1d, 0x23];

type Brush = [u8; 4];
const AA: anyrender::AntiAliasing = anyrender::AntiAliasing::Enabled;

/// A row as text plus style runs; hashed to find its cached layout.
#[derive(Default)]
struct RowSpec {
    text: String,
    runs: Vec<(std::ops::Range<usize>, [u8; 3], bool)>, // fg, bold
    bgs: Vec<(u16, u16, [u8; 3])>,                     // col start, len, colour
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

struct Shaper {
    fcx: FontContext,
    lcx: LayoutContext<Brush>,
}

impl Shaper {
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
}

fn rgb_color(c: [u8; 3]) -> Color {
    Color::from_rgb8(c[0], c[1], c[2])
}

struct App {
    window: Option<Arc<dyn Window>>,
    renderer: VelloGpuWindowRenderer,
    shaper: Shaper,
    cell_w: f64,
    cache: HashMap<u64, Layout<Brush>>,
    specs: Vec<RowSpec>,
    wl: Workload,
    stats: Stats,
    frame: usize,
    shaped: usize,
    idle: Option<Idle>,
}

impl App {
    fn frame(&mut self) {
        self.stats.begin();
        let s = &mut self.stats;
        timed(s, "vt_feed", || self.wl.step());
        timed(s, "grid_to_rows", || {
            self.specs.resize_with(ROWS as usize, Default::default);
            for (r, spec) in self.specs.iter_mut().enumerate() {
                row_spec(&self.wl.vt, r as u16, spec);
            }
        });
        // Shape rows not in the cache; keep only this frame's rows afterwards.
        timed(s, "shape_new_rows", || {
            let mut next = HashMap::with_capacity(ROWS as usize);
            for spec in &self.specs {
                let l = match self.cache.remove(&spec.hash) {
                    Some(l) => l,
                    None => {
                        self.shaped += 1;
                        self.shaper.layout(spec)
                    }
                };
                next.insert(spec.hash, l);
            }
            self.cache = next;
        });
        let (specs, cache, cell_w) = (&self.specs, &self.cache, self.cell_w);
        let mut encode = Duration::ZERO;
        let (r, rc) = (Instant::now(), termgrid::thread_cpu());
        self.renderer.render(|scene| {
            let e = Instant::now();
            scene.fill(Fill::NonZero, Affine::IDENTITY, rgb_color(BG), None, &Rect::new(0.0, 0.0, W as f64, H as f64), AA);
            for (row, spec) in specs.iter().enumerate() {
                let y = row as f64 * PITCH;
                for &(c, n, bg) in &spec.bgs {
                    let x = c as f64 * cell_w;
                    scene.fill(Fill::NonZero, Affine::IDENTITY, rgb_color(bg), None, &Rect::new(x, y, x + n as f64 * cell_w, y + PITCH), AA);
                }
                let layout = &cache[&spec.hash];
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
                            &[], // static fonts: no variation coords
                            kurbo::Vec2::ZERO,
                            Fill::NonZero,
                            &anyrender::Paint::from(Color::from_rgba8(b[0], b[1], b[2], b[3])),
                            1.0,
                            base,
                            None,
                            gr.positioned_glyphs().map(|g| anyrender::Glyph { id: g.id as _, x: g.x, y: g.y }),
                            anyrender::AntiAliasing::Enabled,
                        );
                    }
                }
            }
            encode = e.elapsed();
        });
        s.add_part("scene_encode", encode);
        s.add_part("vello_render_submit_present", r.elapsed() - encode);
        s.add_part("render_main_thread_cpu_excl_encode", (termgrid::thread_cpu() - rc).saturating_sub(encode));
        s.end();
        termgrid::first_frame(LABEL);
        self.frame += 1;
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            println!("[{LABEL}] rows_shaped={} (of {} row-frames)", self.shaped, FRAMES * ROWS as usize);
            self.idle = Some(Idle::start());
        } else {
            self.window.as_ref().unwrap().request_redraw();
        }
    }
}

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let attrs = WindowAttributes::default()
            .with_title(LABEL)
            .with_surface_size(winit::dpi::PhysicalSize::new(W, H));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        self.renderer.resume(Arc::new(window.clone()), W, H, || {});
        assert!(self.renderer.complete_resume(), "renderer did not become active");
        self.renderer.set_size(W, H);
        // Cell width from the font: one row of 100 'M's.
        let probe = RowSpec { text: "M".repeat(100), runs: vec![(0..100, FG, false)], ..Default::default() };
        self.cell_w = self.shaper.layout(&probe).width() as f64 / 100.0;
        println!("[{LABEL}] cell_w={:.2} grid_px={:.0}x{:.0}", self.cell_w, self.cell_w * COLS as f64, PITCH * ROWS as f64);
        window.request_redraw();
        self.window = Some(window);
    }

    fn window_event(&mut self, el: &dyn ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::RedrawRequested if self.frame < FRAMES => self.frame(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &dyn ActiveEventLoop) {
        if let Some(idle) = &self.idle {
            if Instant::now() >= idle.due() {
                idle.finish(LABEL);
                el.exit();
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(idle.due()));
            }
        }
    }
}

fn main() {
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(App {
        window: None,
        renderer: VelloGpuWindowRenderer::new(),
        shaper: Shaper { fcx: FontContext::new(), lcx: LayoutContext::new() },
        cell_w: 8.4,
        cache: HashMap::new(),
        specs: Vec::new(),
        wl: Workload::new(),
        stats: Stats::default(),
        frame: 0,
        shaped: 0,
        idle: None,
    })
    .unwrap();
}
