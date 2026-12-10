//! P0.3 (docs/design/native/03-plan.md): S22's real terminal widget in this harness,
//! `HYBRID=s22`, timed exactly like the grid and the parley model.
//!
//! The seam is the `blitz_dom::Widget` trait: `TermWidget` (main.rs) hands
//! `can_create_surfaces` and `paint` straight to [`Term::widget`], as Blitz would. Only two
//! things are S22's own: how the widget is made and how a new screen reaches it
//! ([`Term::update`], timed as `s22_update`).
//!
//! - Feature `s22` (default): `src/s22/term_paint.rs` is S22's file, byte-equal to
//!   `crates/neil-ui/src/gui/term_paint.rs` (`./fetch-s22.sh` copies it; the copy is not
//!   committed). `src/s22stub/{perf,search}.rs` stand in for the two neil-ui modules it
//!   calls (`crate::perf`, `crate::search`).
//! - `--no-default-features --features grid,parley-widget`: the parley-run model
//!   (`rows.rs`) behind the same seam, labelled `s22=model`, for a check of the seam alone.
use blitz_dom::Widget;
use termgrid::Vt100Engine;

pub struct Term {
    pub widget: Box<dyn Widget>,
    feed: Box<dyn FnMut(&Vt100Engine)>,
}

impl Term {
    pub fn new() -> Self {
        let (widget, feed) = imp::make();
        Self { widget, feed }
    }

    /// The screen changed (once per frame).
    pub fn update(&mut self, vt: &Vt100Engine) {
        (self.feed)(vt);
    }
}

pub const LABEL: &str = imp::LABEL;

#[cfg(feature = "s22")]
mod imp {
    use super::*;
    use crate::term_paint::{FeedRef, Surface};
    use std::sync::Arc;

    pub const LABEL: &str = "real";

    pub fn make() -> (Box<dyn Widget>, Box<dyn FnMut(&Vt100Engine)>) {
        let feed: FeedRef = Default::default();
        let widget = Box::new(Surface::new(feed.clone()));
        // As neil-ui: every live read hands the surface a fresh grid of the screen.
        let update = move |vt: &Vt100Engine| {
            let grid = neil_vt::grid::grid_trimmed(vt);
            feed.borrow_mut().set_grid(Arc::new(grid));
        };
        (widget, Box::new(update))
    }
}

#[cfg(not(feature = "s22"))]
mod imp {
    use super::*;
    use crate::rows::Rows;
    use anyrender::Scene;
    use std::cell::RefCell;
    use std::rc::Rc;

    pub const LABEL: &str = "model";

    struct Model(Rc<RefCell<Rows>>);

    impl Widget for Model {
        fn paint(
            &mut self,
            _: &mut dyn anyrender::RenderContext,
            _: &blitz_dom::node::ComputedStyles,
            w: u32,
            h: u32,
            _: f64,
        ) -> Scene {
            let mut sc = Scene::new();
            self.0.borrow().draw(&mut sc, f64::from(w), f64::from(h));
            sc
        }
    }

    pub fn make() -> (Box<dyn Widget>, Box<dyn FnMut(&Vt100Engine)>) {
        let rows = Rc::new(RefCell::new(Rows::new()));
        let r = rows.clone();
        (Box::new(Model(rows)), Box::new(move |vt| r.borrow_mut().update(vt)))
    }
}
