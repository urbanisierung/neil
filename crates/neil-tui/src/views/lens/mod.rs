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

/// The lenses the shell can open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    Workflows,
    Feed,
    Ledger,
    Diary,
    Artifacts,
    Notices,
    Allow,
}

impl Which {
    /// The focus and hit id of the lens.
    pub const fn id(self) -> &'static str {
        match self {
            Self::Workflows => workflows::ID,
            Self::Feed => feed::ID,
            Self::Ledger => ledger::ID,
            Self::Diary => diary::ID,
            Self::Artifacts => artifacts::ID,
            Self::Notices => notices::ID,
            Self::Allow => allow::ID,
        }
    }
}

/// Messages of this area (one sub-enum per lens; lanes add variants to their own).
#[derive(Clone, Debug)]
pub enum Msg {
    /// Show this lens in place of the Stage and load it.
    ///
    /// S1 (Stage focus panes) may replace this opener with its own focus: the lenses stay
    /// as they are, only who shows them changes.
    Open(Which),
    /// Back to the Stage (`Esc` at the lens's top level reaches it as `RtMsg::CloseLayer`).
    Close,
    /// Nothing to do (a loader had no hook).
    Noop,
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
    /// The lens shown in place of the Stage.
    pub open: Option<Which>,
    /// Sends loader and write jobs to the app runtime for Workflows, Feed, Ledger and Diary
    /// (set on open from the app's jobs; the other lenses keep their own `io`).
    pub io: artifacts::Io,
    pub other: crate::views::stage::other::State,
    pub workflows: workflows::State,
    pub feed: feed::State,
    pub ledger: ledger::State,
    pub diary: diary::State,
    pub artifacts: artifacts::State,
    pub notices: notices::State,
    pub allow: allow::State,
}

/// Leaves the lens: the Stage is shown again and takes the focus.
pub fn close(app: &mut crate::App, fx: &mut crate::rt::Fx) {
    app.lenses.open = None;
    fx.focus = Some(crate::views::stage::ID.into());
}

fn open(app: &mut crate::App, w: Which, fx: &mut crate::rt::Fx) {
    use artifacts::{Io, Job};
    use neil_ui::registry::ViewId;
    app.lenses.open = Some(w);
    fx.focus = Some(w.id().into());
    if let Some(j) = app.jobs.clone() {
        let io = Io(Some(std::sync::Arc::new(move |job| {
            j.spawn_blocking(move |h| {
                let art = h.hub.as_ref().and_then(|x| x.artifacts.clone());
                artifacts::run(h, art.as_deref(), job)
            })
        })));
        let l = &mut app.lenses;
        (l.artifacts.io, l.notices.io, l.allow.io, l.io) = (io.clone(), io.clone(), io.clone(), io);
    }
    let io = app.lenses.io.clone();
    match w {
        Which::Workflows => {
            app.lenses.workflows.now = artifacts::now();
            io.send(Job::Workflows);
        }
        Which::Feed => drop(io.send(Job::Hub(ViewId::Feed))),
        Which::Ledger => drop(io.send(Job::Hub(ViewId::Ledger))),
        Which::Diary => drop(io.send(Job::Hub(ViewId::Diary))),
        Which::Artifacts => artifacts::update(app, artifacts::Msg::Opened, fx),
        Which::Notices => notices::update(app, notices::Msg::Opened, fx),
        Which::Allow => allow::update(app, allow::Msg::Opened, fx),
    }
}

/// Mouse events of the open lens `w`.
pub fn mouse(w: Which, ev: &crate::rt::MouseIn) -> Option<crate::Msg> {
    let l = crate::Msg::Lens;
    match w {
        Which::Workflows => workflows::mouse(ev),
        Which::Feed => feed::mouse(ev).map(|m| l(Msg::Feed(m))),
        Which::Ledger => ledger::mouse(ev).map(|m| l(Msg::Ledger(m))),
        Which::Diary => diary::mouse(ev).map(|m| l(Msg::Diary(m))),
        Which::Artifacts => artifacts::mouse(ev),
        Which::Notices => notices::mouse(ev),
        Which::Allow => allow::mouse(ev),
    }
}

/// The open lens's view (`views::view` shows it in place of the Stage).
pub fn view(app: &crate::App, w: Which) -> crate::ui::Node<crate::Msg> {
    match w {
        Which::Workflows => workflows::view(app),
        Which::Feed => feed::view(app),
        Which::Ledger => ledger::view(app),
        Which::Diary => diary::view(app),
        Which::Artifacts => artifacts::view(app),
        Which::Notices => notices::view(app),
        Which::Allow => allow::view(app),
    }
}

pub fn update(app: &mut crate::App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open(w) => open(app, w, fx),
        Msg::Close => close(app, fx),
        Msg::Noop => {}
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
