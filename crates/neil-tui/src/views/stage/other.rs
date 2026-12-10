//! Workflow run, config change and Neil item panes. Phase 3 (3.4).
//!
//! Slot created in phase 0 (plan sec. 3); the owning lane fills it.

use crate::rt::Fx;

/// Messages of the run / config change / Neil item panes.
#[derive(Clone, Debug)]
pub enum Msg {}

/// Their state, kept in the app (`App::lenses.other`).
#[derive(Debug, Default)]
pub struct State {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut Fx) {
    match m {}
}
