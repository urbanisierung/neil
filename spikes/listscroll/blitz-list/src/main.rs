//! BASELINE: the sessions lens list on the app's path. Rows are dioxus rsx elements (as
//! `LensLine` in crates/neil-ui/src/gui/lens.rs: `div.lrow` role=option with a mark span,
//! `.ltitle`, `.lc` cells, `.lud`, `.lend`; no inner-HTML strings), keyed by session id,
//! windowed by hand in neutral code (`listdata::window`, like `view::lens_window`: only the
//! visible rows exist in the DOM). Pixel scroll = the first row's negative margin.
//! Blitz (stylo + taffy + parley) -> blitz-paint -> vendored anyrender_vello_gpu, own winit
//! loop (no blitz-shell, so no AccessKit tree and no event dispatch) to time each stage.
use anyrender::WindowRenderer;
use anyrender_vello_gpu::VelloGpuWindowRenderer;
use blitz_dom::DocumentConfig;
use blitz_traits::shell::{ColorScheme, Viewport};
use dioxus::prelude::*;
use dioxus_native_dom::DioxusDocument;
use listdata::{FRAMES, H, Mark, Session, Stats, W, schedule, timed, window};
use std::cell::Cell;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowAttributes, WindowId};

const LABEL: &str = "blitz-list";

thread_local! {
    static FRAME: Cell<usize> = const { Cell::new(0) };
    static FLEET: Vec<Session> = listdata::fleet();
}

// The lens rules of neil.css (dark), trimmed to what a session row uses.
const CSS: &str = r#"
:root { --cv-bg:#0c0d10; --cv-fg:#e7e8ec; --cv-dim:#a9acb8; --cv-faint:#9194a0; --cv-acc:#8aa6ff;
  --cv-st-sel:#1c2333; --cv-st-panel:#121318; --cv-bd:#23252e; --cv-bg-hover:#1e2029;
  --cv-font:"Inter","DejaVu Sans",system-ui,sans-serif; --cv-mono:"JetBrains Mono","DejaVu Sans Mono",monospace;
  --cv-fs:13px; --cv-fs-sm:12px; --cv-fs-xs:11px;
  --cv-red:#f2555a; --cv-yel:#f2c037; --cv-teal:#5b8cff; --cv-green:#3fb97f; --cv-grey:#676a75; }
html, body { margin:0; height:100%; background:var(--cv-bg); color:var(--cv-fg); font-family:var(--cv-font); font-size:var(--cv-fs); line-height:1.4; }
.lens { display:flex; flex-direction:column; height:100vh; background:var(--cv-st-panel); }
.lens-head { display:flex; flex-direction:row; align-items:center; gap:10px; height:36px; flex:none; padding:0 14px; box-sizing:border-box; border-bottom:1px solid var(--cv-bd); }
.lens-title { font-weight:600; } .lens-count { color:var(--cv-dim); font-size:var(--cv-fs-sm); }
.lens-body { display:flex; flex-direction:column; flex:1; min-height:0; overflow:hidden; }
.lrow { display:flex; flex-direction:row; align-items:center; gap:8px; height:28px; flex:none; padding:0 10px 0 14px; border-left:3px solid transparent; box-sizing:border-box; white-space:nowrap; overflow:hidden; cursor:pointer; font-size:var(--cv-fs-sm); color:var(--cv-fg); }
.lrow.sel { background:var(--cv-st-sel); border-left-color:var(--cv-acc); }
.lrow.sel .ltitle { font-weight:600; }
.lm { display:block; flex:none; width:10px; height:10px; box-sizing:border-box; }
.lm.m-blocked { background:var(--cv-red); border-radius:1px; }
.lm.m-stuck { border:2px solid var(--cv-yel); border-radius:1px; }
.lm.m-flow { background:var(--cv-green); border-radius:5px; }
.lm.m-ready { border-top:3px solid var(--cv-teal); border-bottom:3px solid var(--cv-teal); }
.lm.m-rest { border:2px solid var(--cv-grey); border-radius:5px; }
.ltitle { flex:1; min-width:0; overflow:hidden; white-space:nowrap; }
.lc { flex:none; overflow:hidden; white-space:nowrap; font-size:var(--cv-fs-xs); color:var(--cv-dim); }
.lc1 { width:110px; } .lc2 { width:190px; font-family:var(--cv-mono); color:var(--cv-faint); } .lc4 { width:150px; }
.lc3 { width:110px; } .badge { display:inline-block; line-height:16px; padding:0 6px; border-radius:8px; background:#243050; color:var(--cv-acc); }
.lud { display:block; flex:none; width:6px; height:6px; border-radius:3px; background:var(--cv-acc); }
.lud.off { background:transparent; }
.lend { flex:none; width:72px; white-space:pre; text-align:right; font-family:var(--cv-mono); font-size:var(--cv-fs-xs); color:var(--cv-dim); }
"#;

fn mark_class(m: Mark) -> &'static str {
    match m {
        Mark::Blocked => "lm m-blocked",
        Mark::Stuck => "lm m-stuck",
        Mark::Ready => "lm m-ready",
        Mark::Flowing => "lm m-flow",
        Mark::Rest => "lm m-rest",
    }
}

#[component]
fn Row(s: Session, selected: bool, top: i32) -> Element {
    let label = format!("{}, {}, {}", s.title, s.repo, s.age);
    rsx! {
        div {
            class: if selected { "lrow sel" } else { "lrow" },
            style: if top != 0 { "margin-top: {top}px" } else { "" },
            role: "option",
            aria_label: "{label}",
            aria_selected: "{selected}",
            span { class: mark_class(s.mark) }
            span { class: "ltitle", "{s.title}" }
            span { class: "lc lc1", "{s.repo}" }
            span { class: "lc lc2", "{s.branch}" }
            span { class: "lc lc3",
                if !s.pr.is_empty() { span { class: "badge", "{s.pr}" } }
            }
            span { class: "lc lc4", "{s.reason}" }
            span { class: if s.unread { "lud" } else { "lud off" } }
            span { class: "lend", "{s.age}" }
        }
    }
}

fn app() -> Element {
    let f = FRAME.with(|c| c.get());
    let (scroll, sel) = schedule(f);
    let w = window(scroll);
    let rows: Vec<Session> = FLEET.with(|fl| fl[w.first..w.first + w.count].to_vec());
    rsx! {
        style { {CSS} }
        div { class: "lens",
            div { class: "lens-head",
                span { class: "lens-title", "Sessions" }
                span { class: "lens-count", "{listdata::N} · row {sel + 1}" }
            }
            div { class: "lens-body", role: "listbox", aria_label: "Sessions",
                for (i , s) in rows.into_iter().enumerate() {
                    Row {
                        key: "{s.id}",
                        selected: s.id as usize == sel,
                        top: if i == 0 { -(w.y_off as i32) } else { 0 },
                        s,
                    }
                }
            }
        }
    }
}

struct App {
    window: Option<Arc<dyn Window>>,
    doc: Option<DioxusDocument>,
    renderer: VelloGpuWindowRenderer,
    stats: Stats,
    frame: usize,
    hold: Option<Instant>,
}

impl ApplicationHandler for App {
    fn can_create_surfaces(&mut self, el: &dyn ActiveEventLoop) {
        let attrs = WindowAttributes::default()
            .with_title(LABEL)
            .with_surface_size(winit::dpi::PhysicalSize::new(W, H));
        let window: Arc<dyn Window> = Arc::from(el.create_window(attrs).unwrap());
        let vp = Viewport::new(W, H, 1.0, ColorScheme::Dark);
        let cfg = DocumentConfig {
            viewport: Some(vp),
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
        if let Some(t) = self.hold {
            if Instant::now() >= t {
                el.exit();
            } else {
                el.set_control_flow(ControlFlow::WaitUntil(t));
            }
        }
    }
}

impl App {
    fn frame(&mut self) {
        self.stats.begin();
        let s = &mut self.stats;
        let doc = self.doc.as_mut().unwrap();
        FRAME.with(|c| c.set(self.frame));
        // Row build = app() re-run (window + rsx) + vdom diff + DOM mutations.
        timed(s, "rows_vdom_diff_apply", || {
            doc.vdom.mark_dirty(ScopeId::APP);
            blitz_dom::Document::poll(doc, None);
        });
        let mut inner = doc.inner.borrow_mut();
        timed(s, "style_layout_shape", || inner.resolve(0.0));
        let mut encode = std::time::Duration::ZERO;
        let (r, rc) = (Instant::now(), listdata::thread_cpu());
        self.renderer.render(|scene| {
            let e = Instant::now();
            blitz_paint::paint_scene(scene, &mut inner, 1.0, W, H, 0, 0);
            encode = e.elapsed();
        });
        let render = r.elapsed();
        s.add_part("paint_scene_encode", encode);
        s.add_part("vello_render_submit_present", render - encode);
        s.add_part("render_main_thread_cpu_excl_encode", (listdata::thread_cpu() - rc).saturating_sub(encode));
        s.end();
        if self.frame == 0 || self.frame == FRAMES - 1 {
            println!("[{LABEL}] dom_nodes@{}={}", self.frame, inner.tree().len());
        }
        drop(inner);
        listdata::first_frame(LABEL);
        self.frame += 1;
        if self.frame == FRAMES {
            self.stats.report(LABEL);
            self.hold = Some(Instant::now() + hold());
        } else {
            self.window.as_ref().unwrap().request_redraw();
        }
    }
}

fn hold() -> std::time::Duration {
    std::time::Duration::from_millis(std::env::var("HOLD_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0))
}

fn main() {
    let el = EventLoop::new().unwrap();
    el.set_control_flow(ControlFlow::Wait);
    el.run_app(App {
        window: None,
        doc: None,
        renderer: VelloGpuWindowRenderer::new(),
        stats: Stats::default(),
        frame: 0,
        hold: None,
    })
    .unwrap();
}
