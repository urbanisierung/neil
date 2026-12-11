//! New project page (skeleton: the lane fills it; keep these entry points).
use crate::rt::{Fx, MouseIn};
use crate::ui::Node;
use crate::{App, Msg as Root};
use ratatui::crossterm::event::{KeyCode, KeyEvent};

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
}

#[derive(Debug, Default)]
pub struct State {}

pub fn update(_app: &mut App, _m: Msg, _fx: &mut Fx) {}

pub fn key(_app: &App, k: &KeyEvent) -> Option<Root> {
    (k.code == KeyCode::Esc).then_some(Root::Home(super::Msg::Close))
}

pub fn mouse(_app: &App, _ev: &MouseIn) -> Option<Root> {
    None
}

pub fn paste(_app: &App, _t: String) -> Option<Root> {
    None
}

pub fn view(_app: &App) -> Node<Root> {
    super::stub("New project")
}
