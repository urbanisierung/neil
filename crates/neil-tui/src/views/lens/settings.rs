//! Settings lens: schema-driven form. Phase 4 (4.5).
//!
//! Slot created in phase 0 (plan sec. 3); the owning lane fills it.

use crate::rt::Fx;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};

/// The Settings lens state (`App::settings`).
#[derive(Default)]
pub struct State {}

/// Messages of the Settings lens.
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

pub fn view(_app: &App) -> Node<RootMsg> {
    crate::ui::col("", [])
}
