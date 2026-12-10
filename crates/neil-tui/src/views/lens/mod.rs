//! Lenses: full-Stage lists. Phase 3 and 4.

pub mod allow;
pub mod artifacts;
pub mod diary;
pub mod feed;
pub mod ledger;
pub mod notices;
pub mod prs;
pub mod queue;
pub mod sessions;
pub mod settings;
pub mod workflows;

/// Messages of this area (its lane adds them).
#[derive(Clone, Debug)]
pub enum Msg {
    Settings(settings::Msg),
}

pub fn update(app: &mut crate::App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Settings(m) => settings::update(app, m, fx),
    }
}
