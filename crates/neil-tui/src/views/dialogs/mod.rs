//! Dialogs. Phase 4 (4.2, 4.6, 4.7).

pub mod attach;
pub mod capabilities;
pub mod cloud_guide;
pub mod feedback;
pub mod integrations;
pub mod memory;
pub mod organize;
pub mod slack;
pub mod updates;

/// Messages of this area (its lane adds them).
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut crate::rt::Fx) {
    match m {}
}
