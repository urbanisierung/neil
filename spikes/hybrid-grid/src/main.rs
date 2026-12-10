//! ROUND-2 HYBRID spike: Blitz UI chrome + the terminal as a Blitz custom widget
//! (`blitz_dom::Widget`, attached through dioxus `object { data: CustomWidgetAttr }`).
//!
//! `HYBRID=grid` (default): the widget owns wgpu-grid's cell renderer, draws into its own
//!   `Rgba8Unorm` texture on the vello renderer's device/queue, registers the texture once
//!   (`RenderContext::try_register_custom_resource`) and paints one `Paint::Resource` rect.
//! `HYBRID=parley`: S22's model, the widget paints cached parley glyph runs (one per colour
//!   per row) into its anyrender scene.
//! Env: CHROME=0 (terminal element only, 2000x940), WORKLOAD=typing, DAMAGE=1 (grid: dirty
//!   rows only), GATE=1 (skip vdom poll + style/layout on terminal-only frames), CACHE=1
//!   (record the chrome scene once into an `anyrender::Scene` and replay it; the widget scene
//!   is appended on top each frame), SPIKE_RETAINED=1 (grid: after frame 0 skip vello entirely: draw
//!   the grid into the renderer's retained frame and present; patched renderer copy),
//!   SHOT=path (frame to stop at for a screenshot: sleeps 3 s).
//! Own winit loop like blitz-term (no blitz-shell), so each stage is timed. Renderer: copy of
//! vendor/anyrender_vello_gpu with main-thread CPU marks (`spike_marks`).
use anyrender::{PaintScene, RenderContext, Scene, WindowRenderer};
use anyrender_vello_gpu::VelloGpuWindowRenderer;
use blitz_dom::{DocumentConfig, Widget};
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::{CustomWidgetAttr, DioxusDocument};
use kurbo::Affine;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::{Duration, Instant};
use termgrid::{FRAMES, Idle, Stats, Workload};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

mod chrome;
#[cfg(feature = "grid")]
mod grid;
#[cfg(feature = "parley-widget")]
mod rows;
mod s22;
// S22's file and the two neil-ui modules it reaches (`crate::perf`, `crate::search`).
#[cfg(feature = "s22")]
#[path = "s22/term_paint.rs"]
#[allow(dead_code)] // selection, search marks, the app's probe: not driven here
mod term_paint;
#[cfg(feature = "s22")]
#[path = "s22stub/perf.rs"]
mod perf;
#[cfg(feature = "s22")]
#[path = "s22stub/search.rs"]
mod search;

const LABEL: &str = "hybrid-grid";

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Grid,
    Parley,
    /// S22's real widget (`HYBRID=s22`, src/s22.rs).
    S22,
    /// Widget paints nothing (size baseline).
    None,
}

fn env1(k: &str) -> bool {
    std::env::var(k).is_ok_and(|v| v == "1")
}
fn chrome_on() -> bool {
    std::env::var("CHROME").map_or(true, |v| v != "0")
}
fn mode() -> Mode {
    match std::env::var("HYBRID").as_deref() {
        Ok("parley") => Mode::Parley,
        Ok("s22") => Mode::S22,
        Ok("none") => Mode::None,
        _ => Mode::Grid,
    }
}

/// State shared by the main loop and the widget (the widget is a `Box<dyn Widget>` owned by
/// the DOM; it reaches the terminal through this thread-local, as an app would via an Rc).
struct Shared {
    mode: Mode,
    #[cfg(feature = "grid")]
    grid: Option<grid::Grid>,
    res: Option<anyrender::ResourceId>,
    #[cfg(feature = "parley-widget")]
    rows: Option<rows::Rows>,
    s22: Option<s22::Term>,
    /// While recording the cached chrome scene the widget paints nothing.
    blank: bool,
    paint_cpu: Duration,
}

thread_local! {
    static SH: RefCell<Shared> = RefCell::new(Shared {
        mode: mode(),
        #[cfg(feature = "grid")]
        grid: None,
        res: None,
        #[cfg(feature = "parley-widget")]
        rows: None,
        s22: None,
        blank: false,
        paint_cpu: Duration::ZERO,
    });
}

impl Shared {
    fn create(&mut self, ctx: &mut dyn RenderContext) {
        #[cfg(feature = "grid")]
        if self.mode == Mode::Grid && self.grid.is_none() {
            let any = ctx.renderer_specific_context().expect("renderer active");
            let dh = any.downcast::<wgpu_context::DeviceHandle>().expect("vello_gpu DeviceHandle");
            let g = grid::Grid::new(&dh.device, &dh.queue);
            let id = ctx.try_register_custom_resource(Box::new(g.tex.clone())).expect("register texture");
            println!("[{LABEL}] grid texture {}x{} registered as {id:?}", g.size.0, g.size.1);
            self.res = Some(id);
            self.grid = Some(g);
        }
        let _ = ctx;
    }

    fn paint(&mut self, w: u32, h: u32) -> Scene {
        let c = thread_cpu();
        let mut sc = Scene::new();
        if !self.blank {
            match self.mode {
                #[cfg(feature = "grid")]
                Mode::Grid => {
                    let (id, (tw, th)) = (self.res.unwrap(), self.grid.as_ref().unwrap().size);
                    let brush: anyrender::PaintRef<'_> = anyrender::Paint::Resource(peniko::ImageBrush {
                        image: id,
                        sampler: peniko::ImageSampler { quality: peniko::ImageQuality::Low, ..Default::default() },
                    });
                    let r = kurbo::Rect::new(0.0, 0.0, tw.min(w) as f64, th.min(h) as f64);
                    sc.fill(peniko::Fill::NonZero, Affine::IDENTITY, brush, None, &r, anyrender::AntiAliasing::Enabled);
                }
                #[cfg(feature = "parley-widget")]
                Mode::Parley => self.rows.as_ref().unwrap().draw(&mut sc, w as f64, h as f64),
                _ => {}
            }
        }
        self.paint_cpu += thread_cpu() - c;
        sc
    }
}

struct TermWidget;
impl Widget for TermWidget {
    fn can_create_surfaces(&mut self, ctx: &mut dyn RenderContext) {
        SH.with(|s| {
            let mut s = s.borrow_mut();
            match s.s22.as_mut() {
                Some(t) => t.widget.can_create_surfaces(ctx),
                None => s.create(ctx),
            }
        });
    }
    fn requires_redraw(&self) -> bool {
        SH.with(|s| s.borrow().s22.as_ref().is_some_and(|t| t.widget.requires_redraw()))
    }
    fn paint(&mut self, ctx: &mut dyn RenderContext, st: &blitz_dom::node::ComputedStyles, w: u32, h: u32, sc: f64) -> Scene {
        SH.with(|s| {
            let mut s = s.borrow_mut();
            if s.blank {
                return Scene::new();
            }
            match s.s22.as_mut() {
                // S22's widget, called exactly as Blitz calls it; timed like the others.
                Some(t) => {
                    let c = thread_cpu();
                    let out = t.widget.paint(ctx, st, w, h, sc);
                    s.paint_cpu += thread_cpu() - c;
                    out
                }
                None => s.paint(w, h),
            }
        })
    }
}

fn app() -> Element {
    let w = if chrome_on() { chrome::TERM_W } else { 2000 };
    let term = rsx! {
        object { data: CustomWidgetAttr::new(TermWidget), style: "display:block;width:{w}px;height:931px" }
    };
    if chrome_on() {
        rsx! { style { "body{{margin:0;background:#1b1d23}} {chrome::CSS}" } {chrome::chrome(term)} }
    } else {
        rsx! { style { "body{{margin:0;background:#1b1d23}}" } {term} }
    }
}

struct App {
    window: Option<Arc<dyn Window>>,
    doc: Option<DioxusDocument>,
    renderer: VelloGpuWindowRenderer,
    wl: Workload,
    stats: Stats,
    frame: usize,
    idle: Option<Idle>,
    size: (u32, u32),
    cached: Option<Scene>,
}

/// Exact thread CPU time (CLOCK_THREAD_CPUTIME_ID). termgrid's schedstat reading (kept for the
/// `main_thread_cpu` total, comparable with round 1) only advances at ticks/context switches,
/// too coarse for sub-ms parts.
fn thread_cpu() -> Duration {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    Duration::new(t.tv_sec as u64, t.tv_nsec as u32)
}

/// Record `name` as main-thread CPU spent in `f`.
fn cpu<T>(s: &mut Stats, name: &'static str, f: impl FnOnce() -> T) -> T {
    let c = thread_cpu();
    let r = f();
    s.add_part(name, thread_cpu().saturating_sub(c));
    r
}

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let (w, h) = self.size;
        let attrs = WindowAttributes::default().with_title(LABEL).with_surface_size(winit::dpi::PhysicalSize::new(w, h));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        let vp = Viewport::new(w, h, 1.0, ColorScheme::Dark);
        #[allow(unused_mut)]
        let mut cfg = DocumentConfig { viewport: Some(vp), ..Default::default() };
        #[cfg(feature = "html")]
        {
            cfg.html_parser_provider = Some(Arc::new(blitz_html::HtmlProvider));
        }
        let mut doc = DioxusDocument::new(VirtualDom::new(app), cfg);
        doc.initial_build();
        self.renderer.resume(Arc::new(window.clone()), w, h, || {});
        assert!(self.renderer.complete_resume(), "renderer did not become active");
        self.renderer.set_size(w, h);
        if mode() == Mode::S22 {
            SH.with(|s| s.borrow_mut().s22 = Some(s22::Term::new()));
        }
        // As blitz-shell's `complete_resume`: give custom widgets the renderer context.
        doc.inner.borrow_mut().can_create_surfaces(&mut self.renderer as _);
        #[cfg(feature = "parley-widget")]
        if mode() == Mode::Parley {
            SH.with(|s| s.borrow_mut().rows = Some(rows::Rows::new()));
        }
        window.request_redraw();
        self.window = Some(window);
        self.doc = Some(doc);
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

impl App {
    fn frame(&mut self) {
        let (w, h) = self.size;
        let (gate, damage) = (env1("GATE"), env1("DAMAGE"));
        let retained = env1("SPIKE_RETAINED") && self.frame > 0;
        self.stats.begin();
        let c0 = thread_cpu();
        let s = &mut self.stats;
        let doc = self.doc.as_mut().unwrap();
        let wl = &mut self.wl;
        cpu(s, "vt_feed", || wl.step_env());
        SH.with(|sh| {
            let mut sh = sh.borrow_mut();
            let sh = &mut *sh;
            match sh.mode {
                #[cfg(feature = "grid")]
                Mode::Grid => {
                    let g = sh.grid.as_mut().unwrap();
                    cpu(s, "grid_build", || g.build(&wl.vt));
                    if !(retained && self.frame > 0) {
                        cpu(s, "grid_upload_draw", || g.upload_draw(damage));
                    }
                }
                #[cfg(feature = "parley-widget")]
                Mode::Parley => cpu(s, "rows_spec_shape", || sh.rows.as_mut().unwrap().update(&wl.vt)),
                Mode::S22 => cpu(s, "s22_update", || sh.s22.as_mut().unwrap().update(&wl.vt)),
                _ => {}
            }
            sh.paint_cpu = Duration::ZERO;
        });
        // Every frame in the real shell: resolve_and_settle (vdom poll + style/layout).
        if !gate || self.frame == 0 {
            cpu(s, "vdom_poll", || blitz_dom::Document::poll(doc, None));
            cpu(s, "style_layout", || doc.inner.borrow_mut().resolve(0.0));
        }
        let mut inner = doc.inner.borrow_mut();
        let cached = &self.cached;
        #[cfg(feature = "grid")]
        if retained {
            let origin = if chrome_on() { (chrome::TERM_X as f32, chrome::TERM_Y as f32) } else { (0.0, 0.0) };
            let c = thread_cpu();
            self.renderer.render_retained(|_, _, view| {
                SH.with(|sh| sh.borrow_mut().grid.as_mut().unwrap().upload_draw_to(damage, Some((view, origin))))
            });
            let m = anyrender_vello_gpu::spike_marks();
            let d = |a: u64, b: u64| Duration::from_nanos(b.saturating_sub(a));
            s.add_part("grid_upload_draw", d(m[0], m[1]));
            s.add_part("present", d(m[2], m[3]));
            s.add_part("gpu_wait", d(m[3], m[4]));
            s.add_part("retained_total", thread_cpu() - c);
            s.add_part("main_thread_cpu_exact", thread_cpu() - c0);
            s.end();
            drop(inner);
            return self.after_frame();
        }
        self.renderer.render(|scene| match cached {
            Some(chrome) => {
                chrome.replay(scene, Affine::IDENTITY);
                let (tx, ty) = if chrome_on() { (chrome::TERM_X, chrome::TERM_Y) } else { (0.0, 0.0) };
                let tw = if chrome_on() { chrome::TERM_W } else { 2000 };
                let ws = SH.with(|sh| sh.borrow_mut().paint(tw, 931));
                scene.append_scene(ws, Affine::translate((tx, ty)));
            }
            None => blitz_paint::paint_scene(scene, &mut inner, 1.0, w, h, 0, 0),
        });
        let m = anyrender_vello_gpu::spike_marks();
        let d = |a: u64, b: u64| Duration::from_nanos(b.saturating_sub(a));
        let widget = SH.with(|sh| sh.borrow().paint_cpu);
        s.add_part("widget_paint", widget);
        s.add_part(if cached.is_some() { "cached_replay_encode" } else { "blitz_paint_encode" }, d(m[0], m[1]).saturating_sub(widget));
        s.add_part("vello_render_submit", d(m[1], m[2]));
        s.add_part("present", d(m[2], m[3]));
        s.add_part("gpu_wait", d(m[3], m[4]));
        s.add_part("main_thread_cpu_exact", thread_cpu() - c0);
        s.end();
        if self.frame == 0 {
            println!("[{LABEL}] mode={:?} s22={} chrome={} workload={} gate={gate} cache={} damage={damage} dom_nodes={} window={w}x{h} retained={}",
                mode(), s22::LABEL, chrome_on(), if termgrid::typing() { "typing" } else { "flood" }, env1("CACHE"), inner.tree().len(), env1("SPIKE_RETAINED"));
            if env1("CACHE") {
                // Record the chrome once (widget blank); later frames replay it + the widget scene.
                SH.with(|sh| sh.borrow_mut().blank = true);
                let mut rec = Scene::new();
                blitz_paint::paint_scene(&mut rec, &mut inner, 1.0, w, h, 0, 0);
                SH.with(|sh| sh.borrow_mut().blank = false);
                self.cached = Some(rec);
            }
        }
        drop(inner);
        self.after_frame();
    }

    fn after_frame(&mut self) {
        termgrid::first_frame(LABEL);
        self.frame += 1;
        if let Ok(p) = std::env::var("SHOT") {
            if self.frame == 120 {
                let st = std::process::Command::new("import").args(["-window", "root", &p]).status();
                println!("[{LABEL}] screenshot {p}: {st:?}");
            }
        }
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            SH.with(|sh| {
                let sh = sh.borrow();
                #[cfg(feature = "grid")]
                if let Some(g) = &sh.grid {
                    println!("[{LABEL}] dirty_rows_per_frame={:.2}", g.dirty_rows as f64 / FRAMES as f64);
                }
                #[cfg(feature = "parley-widget")]
                if let Some(r) = &sh.rows {
                    println!("[{LABEL}] rows_shaped={} cell_w={:.2}", r.shaped, r.cell_w);
                }
                let _ = &sh;
            });
            self.idle = Some(Idle::start());
        } else {
            self.window.as_ref().unwrap().request_redraw();
        }
    }
}

fn main() {
    let size = if chrome_on() { (chrome::W, chrome::H) } else { (2000, 940) };
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(App {
        window: None,
        doc: None,
        renderer: VelloGpuWindowRenderer::new(),
        wl: Workload::new(),
        stats: Stats::default(),
        frame: 0,
        idle: None,
        size,
        cached: None,
    })
    .unwrap();
}
