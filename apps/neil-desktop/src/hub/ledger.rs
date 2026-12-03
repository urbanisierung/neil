//! Ledger view: data and background task (stub of the view shell; S6 fills it in).
use super::HubCtx;
use neil_ui::views::ledger::Data;
use std::sync::Arc;

/// The view's background task. A task that changes what [`load`] returns publishes
/// `ViewId::...` on `ctx.changed`.
pub fn spawn(_ctx: &Arc<HubCtx>) {}

/// The view's data now. Called on a blocking thread.
pub fn load(_ctx: &HubCtx) -> Data {
    Data::default()
}
