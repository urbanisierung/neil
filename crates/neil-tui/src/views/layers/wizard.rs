//! New session. Phase 4 (4.3); lane S4a. Stub: the owner fills it.
use crate::rt::Fx;
use crate::ui::{Node, col, modal};
use crate::{App, Msg as RootMsg};
use ratatui::crossterm::event::KeyEvent;

#[derive(Default)]
pub struct State {}

#[derive(Clone, Debug)]
pub enum Msg {}

pub fn opened(_app: &mut App, _fx: &mut Fx) {}
pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}
pub fn key(_app: &App, _k: &KeyEvent) -> Option<RootMsg> {
    None
}
pub fn paste(_app: &App, _s: String) -> Option<RootMsg> {
    None
}
pub fn view(_app: &App) -> Node<RootMsg> {
    modal(
        "New session",
        col("w-44 py-1", []),
        RootMsg::Rt(crate::rt::RtMsg::CloseLayer),
    )
}
