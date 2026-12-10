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
    /// 3.1: open this lens on the Stage.
    Open(LensId),
    /// 3.2: the PRs lens and the pull-request pane (loads, details, writes).
    Prs(prs::Msg),
    /// 4b: the Settings lens.
    Settings(settings::Msg),
    /// 3.x: the text of a `Cmd::PrTask` is read; the wizard opens with it.
    PrTask { repo: String, text: String },
    /// 3.x: a view loaded by `Cmd::ReloadView`.
    View(Box<neil_ui::views::ViewData>),
    /// 3.x: the answer of a `Cmd::Allow`, for the stage reducer.
    Allow(neil_ui::stage::allow_lens::AllowIn),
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
    }
    prs::pump(app);
}

/// The lens on the Stage, drawn; `None` while no lens is open.
pub fn view(app: &crate::App) -> Option<Node<crate::Msg>> {
    match app.host.lens()? {
        LensId::Queue => Some(queue::view(app)),
        LensId::Sessions => Some(sessions::view(app)),
        LensId::PullRequests => Some(prs::view(app)),
        _ => None,
    }
}
