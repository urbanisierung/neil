//! Memory overlay; edit suspends to `$EDITOR`. Phase 4 (4.6).
//!
//! Slot created in phase 0 (plan sec. 3); the owning lane fills it.

use crate::rt::Fx;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};

/// This dialog's state (a field of `dialogs::State`).
#[derive(Default)]
pub struct State {}

/// Messages of this dialog.
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

pub fn view(_app: &App) -> Node<RootMsg> {
    crate::ui::col("", [])
}
