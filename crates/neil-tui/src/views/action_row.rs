//! The action row: the keys that work now (plan E5). Phase 0: fixed hints; phase 1 (1.6)
//! reads them from the live registry. "Ctrl+Q quit" is always shown (the probe waits for
//! it as the end of the first frame).

use crate::ui::{Node, Text, row, text};
use crate::{App, Msg};

pub fn view(app: &App) -> Node<Msg> {
    let hints = if app.layers.is_empty() {
        " j/k move · Tab focus · Ctrl+K menu · ? help · Ctrl+Q quit"
    } else {
        " Esc close · Ctrl+Q quit"
    };
    let t: Text = text(hints).class("truncate text-muted");
    row("h-1", [Node::from(t)])
}

/// A pointer event on the action row (1.6: a chip is the stage's `drive::In::Chip`).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<Msg> {
    None
}
