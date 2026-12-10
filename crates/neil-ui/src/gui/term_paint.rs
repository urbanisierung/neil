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

use anyrender::Scene;
use neil_termgrid::{Glyphs as _, build_scene, parse_hex, sel_text, warm, with_glyphs};
pub use neil_termgrid::{Palette, RowMarks, Sel};
use neil_vt::grid::Grid;
use peniko::Color;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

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
        self.feed.borrow().grid.is_some() && !neil_termgrid::fonts_ready()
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

    fn grid(b: &[u8]) -> Grid {
        let mut e = Vt100Engine::new(Size { rows: 4, cols: 8 });
        e.feed(b);
        grid_trimmed(&e)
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
