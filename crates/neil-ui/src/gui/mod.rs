//! dioxus-native shell (feature `gui`). All logic lives in the feature-free modules.
mod app;
mod fleet;
mod inspector;
mod terminal;

use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{EventBus, config::Config};
use neil_orchestrator::Orchestrator;
use std::sync::{Arc, OnceLock};

pub const CSS: &str = include_str!("../../assets/neil.css");

/// Everything the GUI needs; built by `neil-desktop::wire`.
pub struct GuiHandle {
    pub cfg: Arc<Config>,
    pub orch: Arc<Orchestrator>,
    pub bus: EventBus,
    pub rt: tokio::runtime::Handle,
    /// Session views for the current filter (DB read).
    pub views: Arc<dyn Fn() -> Vec<SessionView> + Send + Sync>,
    pub build: Arc<dyn Fn(&[SessionView], BoardFilter) -> Board + Send + Sync>,
}

static HANDLE: OnceLock<GuiHandle> = OnceLock::new();

pub(crate) fn handle() -> &'static GuiHandle {
    HANDLE.get().expect("gui handle")
}

pub fn launch(h: GuiHandle) {
    let _ = HANDLE.set(h);
    dioxus_native::launch(app::App);
}
