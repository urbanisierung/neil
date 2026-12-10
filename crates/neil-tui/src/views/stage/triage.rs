//! Triage: queue, head, answer card, confirm bar. Phase 1 (1.2).
//!
//! Contract with the pane frame (1.4, `views/stage/mod.rs`): [`view`] draws the body of
//! pane `pane` of `app.ui.stage_vm.panes` when its kind is `StageKind::Triage`; the frame
//! draws the border and the head line around it.

use crate::ui::{Node, Text, col, text};
use crate::{App, Msg as RootMsg};

/// The body of a triage pane (placeholder until 1.2).
pub fn view(app: &App, pane: usize) -> Node<RootMsg> {
    let what = app
        .ui
        .stage_vm
        .panes
        .get(pane)
        .map(|p| format!("{:?}", p.object))
        .unwrap_or_default();
    let t: Text = text(what).class("truncate text-muted");
    col("grow", [Node::from(t)])
}

/// A pointer event inside a triage body (`pane.triage*` ids). A click never answers (H7).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}
