//! Home: projects and activities. Phase 6 views (6.8-6.10).

pub mod accounts;
pub mod plan;
pub mod project;
pub mod projects;
pub mod prompts;

/// Messages of this area (its lane adds them).
#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut crate::App, m: Msg, _fx: &mut crate::rt::Fx) {
    match m {}
}
