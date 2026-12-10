#![cfg_attr(not(feature = "ghostty"), forbid(unsafe_code))]
//! Terminal emulation behind one trait, HTML snapshot renderer, screen probes.
pub mod context;
pub mod decision;
mod engine;
#[cfg(feature = "ghostty")]
mod ghostty_engine;
pub mod grid;
pub mod html;
mod modes;
pub mod probe;
pub mod queries;
pub mod screen;
pub mod search;
pub mod shellmarks;
mod vt100_engine;

pub use engine::{
    Cell, CellRef, Color, CursorPlace, InputModes, MouseMode, Size, VelloPainter, VtEngine,
    VtError, VtPainter,
};
#[cfg(feature = "ghostty")]
pub use ghostty_engine::GhosttyEngine;
pub use html::{HtmlOpts, render_html, render_html_trimmed, used_rows};
pub use modes::ModeTracker;
pub use probe::{DecisionKind, DecisionPrompt, Probe, ProbePatterns, probe};
pub use queries::{Palette, Query, QueryScanner, ReplyState, Responder};
pub use screen::{Blocked, BlockedKind, ScreenState, screen_state};
pub use vt100_engine::Vt100Engine;

/// Ghostty engine if the feature is on, else vt100.
pub fn new_engine(size: Size) -> Box<dyn VtEngine> {
    #[cfg(feature = "ghostty")]
    {
        Box::new(GhosttyEngine::new(size))
    }
    #[cfg(not(feature = "ghostty"))]
    {
        Box::new(Vt100Engine::new(size))
    }
}
