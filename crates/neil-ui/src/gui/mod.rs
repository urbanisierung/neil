//! dioxus-native shell (feature `gui`). All logic lives in the feature-free modules.
mod app;
mod fleet;
mod inspector;
mod terminal;
mod widgets;

use crate::Layout;
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{EventBus, SessionId, config::Config};
use neil_orchestrator::Orchestrator;
use std::sync::{Arc, OnceLock};

pub const CSS: &str = include_str!("../../assets/neil.css");

pub type ViewsFn = dyn Fn() -> Vec<SessionView> + Send + Sync;
pub type BuildFn = dyn Fn(&[SessionView], BoardFilter) -> Board + Send + Sync;
pub type TermFn = dyn Fn(&SessionId) -> Option<String> + Send + Sync;

/// Everything the GUI needs; built by `neil-desktop::wire`.
pub struct GuiHandle {
    pub cfg: Arc<Config>,
    pub orch: Arc<Orchestrator>,
    pub bus: EventBus,
    pub rt: tokio::runtime::Handle,
    /// Session views for the current filter (DB read).
    pub views: Arc<ViewsFn>,
    pub build: Arc<BuildFn>,
    /// Terminal snapshot HTML for a session (`None` = no live terminal).
    pub term: Arc<TermFn>,
}

static HANDLE: OnceLock<GuiHandle> = OnceLock::new();

pub(crate) fn handle() -> &'static GuiHandle {
    HANDLE.get().expect("gui handle")
}

pub fn launch(h: GuiHandle) {
    let _ = HANDLE.set(h);
    let (w, hgt) = Layout::WINDOW;
    let attrs = dioxus_native::WindowAttributes::default()
        .with_title("Neil")
        .with_surface_size(dioxus_native::LogicalSize::new(w, hgt))
        .with_min_surface_size(dioxus_native::LogicalSize::new(480, 320));
    dioxus_native::launch_cfg(app::App, vec![], vec![Box::new(attrs)]);
}
