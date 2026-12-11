//! The Workflows lens data (stage-spec §9.5): loaded on the runtime's blocking pool, never
//! on the UI thread (`HubHooks::workflows`).
use super::handle;
use crate::{UiState, views::workflows::Data};
use dioxus::prelude::*;

/// Load the workflows with their runs off the UI thread. Without the hub hook the lens
/// shows its empty state.
pub(crate) fn load(mut ui: Signal<UiState>) {
    // The ask is taken now: a second tick does not start a second read.
    ui.write().hub.workflows.want_load = false;
    let Some(f) = super::hub().and_then(|x| x.workflows.clone()) else {
        let mut w = ui.write();
        let d = Data {
            loaded: true,
            ..w.hub.data.workflows.clone()
        };
        w.hub.set_workflows(d);
        return;
    };
    let task = handle()
        .rt
        .spawn_blocking(neil_core::task::blocking(move || f()));
    spawn(async move {
        if let Ok(d) = tokio::task::unconstrained(task).await {
            ui.write().hub.set_workflows(Data { loaded: true, ..d });
        }
    });
}
