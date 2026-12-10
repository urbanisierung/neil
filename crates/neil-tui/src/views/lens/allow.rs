//! Allow-rules lens. Phase 3 (3.6).
//!
//! Slot created in phase 0 (plan sec. 3); the owning lane fills it.

use crate::rt::Fx;

/// Messages of this lens.
#[derive(Clone, Debug)]
pub enum Msg {}

/// The lens's state, kept in the app (`App::lenses`).
#[derive(Debug, Default)]
pub struct State {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut Fx) {
    match m {}
}
