//! The terminal pane (plan E2, phase 2).

pub mod find;
pub mod input;
pub mod pane;
pub mod select;

/// Messages of the terminal area (phase 2 adds them).
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut crate::rt::Fx) {
    match m {}
}
