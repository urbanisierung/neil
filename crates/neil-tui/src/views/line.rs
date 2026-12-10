//! The Line: row 0 (plan E5). Phase 0: a frame with the fleet counts; segments, chips and
//! the drop order arrive in phase 1 (1.1).

use crate::rt::Fx;
use crate::ui::{Node, Text, row, text};
use crate::{App, Msg as RootMsg};

#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

pub fn view(app: &App) -> Node<RootMsg> {
    let f = &app.fleet;
    let counts = if app.loaded {
        format!("{} sessions · {} need you", f.rows.len(), f.needs)
    } else {
        "reading…".to_string()
    };
    let name: Text = text(" Neil ").class("bold text-accent shrink-0");
    let rest: Text = text(format!("│ {counts}")).class("grow truncate");
    row("h-1 bg-surface", [Node::from(name), Node::from(rest)])
}

/// A pointer event on the Line (1.1 maps its segments).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}
