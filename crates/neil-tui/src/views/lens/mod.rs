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

/// Messages of this area (one sub-enum per lens; lanes add variants to their own).
#[derive(Clone, Debug)]
pub enum Msg {
    Settings(settings::Msg),
    Workflows(workflows::Msg),
    Feed(feed::Msg),
    Ledger(ledger::Msg),
    Diary(diary::Msg),
    Artifacts(artifacts::Msg),
    Notices(notices::Msg),
    Allow(allow::Msg),
}

/// The state of every lens, kept in the app. Each lens owns its field's type.
#[derive(Debug, Default)]
pub struct Lenses {
    pub other: crate::views::stage::other::State,
    pub workflows: workflows::State,
    pub feed: feed::State,
    pub ledger: ledger::State,
    pub diary: diary::State,
    pub artifacts: artifacts::State,
    pub notices: notices::State,
    pub allow: allow::State,
}

pub fn update(app: &mut crate::App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Settings(m) => settings::update(app, m, fx),
        Msg::Workflows(m) => workflows::update(app, m, fx),
        Msg::Feed(m) => feed::update(app, m, fx),
        Msg::Ledger(m) => ledger::update(app, m, fx),
        Msg::Diary(m) => diary::update(app, m, fx),
        Msg::Artifacts(m) => artifacts::update(app, m, fx),
        Msg::Notices(m) => notices::update(app, m, fx),
        Msg::Allow(m) => allow::update(app, m, fx),
    }
}
