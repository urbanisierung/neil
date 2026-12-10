//! Confirm bar for outward acts. Phase 1 (1.2).
//!
//! Drawn over the shell while the stage reducer holds a confirm (`neil_ui::stage::Confirm`).

use crate::ui::Node;
use crate::{App, Msg as RootMsg};

/// The confirm bar, when the stage holds a confirm (1.2 fills it).
pub fn view(_app: &App) -> Option<Node<RootMsg>> {
    None
}

/// A pointer event on the bar (`layer.confirm*` ids).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}
