//! Lenses: full-Stage lists. Phase 3 and 4.

pub mod allow;
pub mod artifacts;
pub mod cmds;
pub mod diary;
pub mod feed;
pub mod host;
pub mod ledger;
pub mod notices;
pub mod prs;
pub mod queue;
pub mod review_queue;
pub mod sessions;
pub mod settings;
pub mod workflows;

use crate::ui::Node;
use neil_board::SessionView;
use neil_ui::{Toast, stage::LensId};
use std::sync::Arc;

/// Messages of this area (its lanes add them).
#[derive(Clone, Debug)]
pub enum Msg {
    /// 3.1: input of the Queue lens.
    Queue(queue::Msg),
    /// 3.1: input of the Sessions lens.
    Sessions(sessions::Msg),
    /// 3.1: the session views of a board read (they come first, the board follows).
    Views(Arc<Vec<SessionView>>),
    /// 3.1: a job of the reducer's Cmds ended; the toast to show.
    Done(Option<Toast>),
    /// 3.1: open this lens on the Stage (the one opener; [`sync`] loads the hub lenses).
    Open(LensId),
    /// 3.2: the PRs lens and the pull-request pane (loads, details, writes).
    Prs(prs::Msg),
    /// 4b: the Settings lens.
    Settings(settings::Msg),
    /// 3.x: the text of a `Cmd::PrTask` is read; the wizard opens with it.
    PrTask {
        repo: String,
        text: String,
    },
    /// 3.x: a view loaded by `Cmd::ReloadView`.
    View(Box<neil_ui::views::ViewData>),
    /// 3.x: the answer of a `Cmd::Allow`, for the stage reducer.
    Allow(neil_ui::stage::allow_lens::AllowIn),
    /// Nothing to do (a loader had no hook).
    Noop,
    Workflows(workflows::Msg),
    Feed(feed::Msg),
    Ledger(ledger::Msg),
    Diary(diary::Msg),
    Artifacts(artifacts::Msg),
    Notices(notices::Msg),
    /// The Allow rules lens (3b); `Allow` is the reducer's answer.
    AllowRules(allow::Msg),
    ReviewQueue(review_queue::Msg),
}

/// The state of the hub lenses, kept in the app. Each lens owns its field's type. Which lens
/// is open is the Stage's (`Host::lens`).
#[derive(Debug, Default)]
pub struct Lenses {
    /// The hub lens that was seeded on open (see [`sync`]).
    pub shown: Option<LensId>,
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
    pub review_queue: review_queue::State,
}

/// The focus and hit id of a hub lens drawn by this module (not the reducer's lists).
pub const fn hub_id(l: LensId) -> Option<&'static str> {
    Some(match l {
        LensId::Workflows => workflows::ID,
        LensId::Feed => feed::ID,
        LensId::Ledger => ledger::ID,
        LensId::Diary => diary::ID,
        LensId::Artifacts => artifacts::ID,
        LensId::Notices => notices::ID,
        LensId::AllowRules => allow::ID,
        LensId::ReviewQueue => review_queue::ID,
        _ => return None,
    })
}

/// Whether `l` is a hub lens (own view, keys and mouse), not one of the reducer's lists.
pub const fn is_hub(l: LensId) -> bool {
    hub_id(l).is_some()
}

/// The hub lens open on the Stage.
pub fn open_hub(app: &crate::App) -> Option<LensId> {
    app.host.lens().filter(|l| is_hub(*l))
}

/// Leaves a hub lens: the Stage is shown again and takes the focus.
pub fn close(app: &mut crate::App, fx: &mut crate::rt::Fx) {
    app.host.back();
    fx.focus = Some(crate::views::stage::ID.into());
}

/// Seeds the hub lens the Stage now shows (once per opening), however it was opened: loads
/// its data and takes the focus. Run by the app after every message.
pub fn sync(app: &mut crate::App, fx: &mut crate::rt::Fx) {
    let now = open_hub(app);
    if now == app.lenses.shown {
        return;
    }
    let was = std::mem::replace(&mut app.lenses.shown, now);
    match now {
        Some(l) => seed(app, l, fx),
        None if was.is_some() => fx.focus = Some(crate::views::stage::ID.into()),
        None => {}
    }
}

fn seed(app: &mut crate::App, l: LensId, fx: &mut crate::rt::Fx) {
    use artifacts::{Io, Job};
    use neil_ui::registry::ViewId;
    fx.focus = hub_id(l).map(Into::into);
    if let Some(j) = app.jobs.clone() {
        let io = Io(Some(Arc::new(move |job| {
            j.spawn_blocking(move |h| {
                let art = h.hub.as_ref().and_then(|x| x.artifacts.clone());
                artifacts::run(h, art.as_deref(), job)
            })
        })));
        let s = &mut app.lenses;
        (s.artifacts.io, s.notices.io, s.allow.io, s.io) = (io.clone(), io.clone(), io.clone(), io);
    }
    let io = app.lenses.io.clone();
    match l {
        LensId::Workflows => {
            app.lenses.workflows.now = artifacts::now();
            io.send(Job::Workflows);
        }
        LensId::Feed => drop(io.send(Job::Hub(ViewId::Feed))),
        LensId::Ledger => drop(io.send(Job::Hub(ViewId::Ledger))),
        LensId::Diary => drop(io.send(Job::Hub(ViewId::Diary))),
        LensId::Artifacts => artifacts::update(app, artifacts::Msg::Opened, fx),
        LensId::Notices => notices::update(app, notices::Msg::Opened, fx),
        LensId::AllowRules => allow::update(app, allow::Msg::Opened, fx),
        LensId::ReviewQueue => review_queue::open(app),
        _ => {}
    }
}

/// Mouse events of the open hub lens `l`.
pub fn mouse(l: LensId, ev: &crate::rt::MouseIn) -> Option<crate::Msg> {
    let m = crate::Msg::Lens;
    match l {
        LensId::Workflows => workflows::mouse(ev),
        LensId::Feed => feed::mouse(ev).map(|x| m(Msg::Feed(x))),
        LensId::Ledger => ledger::mouse(ev).map(|x| m(Msg::Ledger(x))),
        LensId::Diary => diary::mouse(ev).map(|x| m(Msg::Diary(x))),
        LensId::Artifacts => artifacts::mouse(ev),
        LensId::Notices => notices::mouse(ev),
        LensId::AllowRules => allow::mouse(ev),
        LensId::ReviewQueue => review_queue::mouse(ev),
        _ => None,
    }
}

pub fn update(app: &mut crate::App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Queue(m) | Msg::Sessions(m) => host::update(app, m, fx),
        Msg::Views(v) => {
            app.host.set_views(v);
            crate::views::stage::watched::reread(app);
        }
        Msg::Done(t) => {
            app.host.st.toast = t;
            app.host.remake();
        }
        Msg::Open(l) => app.host.open(l),
        Msg::Prs(m) => prs::update(app, m),
        Msg::Settings(m) => settings::update(app, m, fx),
        Msg::PrTask { repo, text } => {
            let cfg = app.host.cfg.clone();
            neil_ui::pr_task_ready(&mut app.host.st, &cfg, &repo, text);
            app.host.remake();
        }
        Msg::View(d) => cmds::view_loaded(app, *d),
        Msg::Allow(a) => {
            let cmds = app.host.event(neil_ui::stage::Input::Allow(&a));
            host::run(app, cmds);
        }
        Msg::Noop => {}
        Msg::Workflows(m) => workflows::update(app, m, fx),
        Msg::Feed(m) => feed::update(app, m, fx),
        Msg::Ledger(m) => ledger::update(app, m, fx),
        Msg::Diary(m) => diary::update(app, m, fx),
        Msg::Artifacts(m) => artifacts::update(app, m, fx),
        Msg::Notices(m) => notices::update(app, m, fx),
        Msg::AllowRules(m) => allow::update(app, m, fx),
        Msg::ReviewQueue(m) => review_queue::update(app, m, fx),
    }
    prs::pump(app);
}

/// The lens on the Stage, drawn; `None` while no lens is open.
pub fn view(app: &crate::App) -> Option<Node<crate::Msg>> {
    match app.host.lens()? {
        LensId::Queue => Some(queue::view(app)),
        LensId::Sessions => Some(sessions::view(app)),
        LensId::PullRequests => Some(prs::view(app)),
        LensId::Workflows => Some(workflows::view(app)),
        LensId::Feed => Some(feed::view(app)),
        LensId::Ledger => Some(ledger::view(app)),
        LensId::Diary => Some(diary::view(app)),
        LensId::Artifacts => Some(artifacts::view(app)),
        LensId::Notices => Some(notices::view(app)),
        LensId::AllowRules => Some(allow::view(app)),
        LensId::ReviewQueue => Some(review_queue::view(app)),
        LensId::Settings => None,
    }
}
