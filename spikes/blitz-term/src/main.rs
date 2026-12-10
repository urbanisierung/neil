//! BASELINE spike: the app's terminal path on Blitz, one frame per workload step.
//!
//! Same code path as `crates/neil-ui/src/gui/terminal.rs`: `neil_vt::render_html` ->
//! `term_rows` (rows keyed by content hash) -> a dioxus `pre.vt` of `div.vt-row` with
//! `dangerous_inner_html` -> Blitz (stylo + taffy + parley) -> blitz-paint -> the vendored
//! `anyrender_vello_gpu` window renderer (glyph caching on, as shipped). Driven by our own
//! winit loop (not blitz-shell) so each stage can be timed. Present mode is the renderer's
//! own (`AutoVsync`, not configurable without patching vendor code).
use anyrender::WindowRenderer;
use anyrender_vello_gpu::VelloGpuWindowRenderer;
use blitz_dom::DocumentConfig;
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::DioxusDocument;
use std::cell::RefCell;
use std::sync::Arc;
use std::time::Instant;
use termgrid::{FRAMES, Idle, Stats, Workload, timed};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

// Round 2: `CHROME=1` wraps the terminal in the hybrid spike's chrome (../hybrid-grid/src/chrome.rs)
// in a 2720x1000 window; unset = the round-1 run (terminal only, 2000x940).
#[path = "../../hybrid-grid/src/chrome.rs"]
mod chrome;
fn size() -> (u32, u32) {
    if chrome::enabled() { (chrome::W, chrome::H) } else { (2000, 940) }
}
const LABEL: &str = "blitz-term";

thread_local! { static HTML: RefCell<String> = const { RefCell::new(String::new()) }; }

fn css() -> String {
    // neil.css's .vt rules at 14px, dark; classes for all 256 indexed colours.
    let mut s = String::from(
        "body{margin:0;background:#1b1d23} .vt{margin:0;font-family:\"JetBrains Mono\",monospace;\
         font-size:14px;line-height:1.35;color:#d5d7de} .vt-row{white-space:pre;min-height:1.35em}\
         .vt-b{font-weight:bold}\n",
    );
    for i in 0..=255u8 {
        let [r, g, b] = termgrid::rgb(termgrid::Color::Idx(i)).unwrap();
        s += &format!(".vt-fg-{i}{{color:#{r:02x}{g:02x}{b:02x}}} .vt-bg-{i}{{background-color:#{r:02x}{g:02x}{b:02x}}}\n");
    }
    s
}

/// Copy of `term_rows` in crates/neil-ui/src/gui/terminal.rs (rows keyed by content).
fn term_rows(html: &str) -> Option<Vec<(String, &str)>> {
    use std::hash::{Hash, Hasher};
    let mut rest = html.strip_prefix("<pre class=\"vt\">")?.strip_suffix("</pre>")?;
    let mut out = Vec::with_capacity(64);
    let mut seen = std::collections::HashMap::<u64, u32>::new();
    while !rest.is_empty() {
        rest = rest.strip_prefix("<div class=\"vt-row\">")?;
        let end = rest.find("</div>")?;
        let inner = &rest[..end];
        rest = &rest[end + 6..];
        let mut h = std::hash::DefaultHasher::new();
        inner.hash(&mut h);
        let h = h.finish();
        let n = seen.entry(h).or_default();
        out.push((format!("{h:x}.{n}"), inner));
        *n += 1;
    }
    Some(out)
}

fn app() -> Element {
    let html = HTML.with(|h| h.borrow().clone());
    let rows = term_rows(&html).unwrap_or_default();
    let css = use_hook(css);
    let term = rsx! {
        div { class: "term",
            pre { class: "vt",
                for (k , r) in rows {
                    div { key: "{k}", class: "vt-row", dangerous_inner_html: "{r}" }
                }
            }
        }
    };
    if chrome::enabled() {
        rsx! { style { "{css} {chrome::CSS}" } {chrome::chrome(term)} }
    } else {
        rsx! { style { "{css}" } {term} }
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
}

impl ApplicationHandler for App {
    #[allow(non_snake_case)]
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let (W, H) = size();
        let attrs = WindowAttributes::default()
            .with_title("blitz-term")
            .with_surface_size(winit::dpi::PhysicalSize::new(W, H));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        let vp = Viewport::new(W, H, 1.0, ColorScheme::Dark);
        let cfg = DocumentConfig {
            viewport: Some(vp),
            // As dioxus-native's `html` feature: rows arrive as inner HTML.
            html_parser_provider: Some(Arc::new(blitz_html::HtmlProvider)),
            ..Default::default()
        };
        let mut doc = DioxusDocument::new(VirtualDom::new(app), cfg);
        doc.initial_build();
        self.renderer.resume(Arc::new(window.clone()), W, H, || {});
        assert!(self.renderer.complete_resume(), "renderer did not become active");
        self.renderer.set_size(W, H);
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
    #[allow(non_snake_case)]
    fn frame(&mut self) {
        let (W, H) = size();
        self.stats.begin();
        let s = &mut self.stats;
        let doc = self.doc.as_mut().unwrap();
        timed(s, "vt_feed", || self.wl.step_env());
        let html = timed(s, "vt_html", || {
            neil_vt::render_html(&self.wl.vt, &neil_vt::HtmlOpts::default())
        });
        HTML.with(|h| *h.borrow_mut() = html);
        timed(s, "vdom_diff_apply", || {
            doc.vdom.mark_dirty(ScopeId::APP);
            blitz_dom::Document::poll(doc, None);
        });
        let mut inner = doc.inner.borrow_mut();
        timed(s, "style_layout_shape", || inner.resolve(0.0));
        let mut encode = std::time::Duration::ZERO;
        let (r, rc) = (Instant::now(), termgrid::thread_cpu());
        self.renderer.render(|scene| {
            let e = Instant::now();
            blitz_paint::paint_scene(scene, &mut inner, 1.0, W, H, 0, 0);
            encode = e.elapsed();
        });
        let render = r.elapsed();
        s.add_part("paint_scene_encode", encode);
        s.add_part("vello_render_submit_present", render - encode);
        s.add_part("render_main_thread_cpu_excl_encode", (termgrid::thread_cpu() - rc).saturating_sub(encode));
        s.end();
        if self.frame == 0 {
            println!("[{LABEL}] dom_nodes={}", inner.tree().len());
        }
        drop(inner);
        termgrid::first_frame(LABEL);
        self.frame += 1;
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            self.idle = Some(Idle::start());
        } else {
            self.window.as_ref().unwrap().request_redraw();
        }
    }
}

fn main() {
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
    })
    .unwrap();
}
