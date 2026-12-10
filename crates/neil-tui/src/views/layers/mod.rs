//! Layers over the shell (plan E5): `Esc` closes the topmost. Phase 0: the stack with
//! placeholder bodies; the lanes fill menu (4.1), help (4.2), wizard (4.3), confirm (1.2)
//! and setup (4.4).

pub mod confirm;
pub mod help;
pub mod menu;
pub mod setup;
pub mod wizard;

use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Text, col, modal, text};
use crate::{App, Msg as RootMsg};

/// One open layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Menu,
    Help,
}

#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

pub fn view(_app: &App, l: Layer) -> Node<RootMsg> {
    let (title, body) = match l {
        Layer::Menu => ("Menu", "The menu arrives in phase 4. Esc closes."),
        Layer::Help => ("Help", "Help arrives in phase 4. Esc closes; Ctrl+Q quits."),
    };
    let t: Text = text(body).class("wrap");
    modal(
        title,
        col("w-44 py-1", [Node::from(t)]),
        RootMsg::Rt(RtMsg::CloseLayer),
    )
}

/// A pointer event on a layer (`layer.*` ids; lanes 1.2 confirm, 4.x).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}
