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

use crate::rt::Fx;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};

/// Which dialog is open (at most one; it is drawn over the shell and the layers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Attach,
    CloudGuide,
    Feedback,
    Integrations,
    Memory,
    Organize,
    Slack,
    Updates,
}

/// State of every dialog, one field per dialog file (each lane fills its own `State`).
#[derive(Default)]
pub struct State {
    pub open: Option<Kind>,
    pub attach: attach::State,
    pub cloud_guide: cloud_guide::State,
    pub feedback: feedback::State,
    pub integrations: integrations::State,
    pub memory: memory::State,
    pub organize: organize::State,
    pub slack: slack::State,
    pub updates: updates::State,
}

/// Messages of this area: `Open`/`Close` plus one variant per dialog file.
#[derive(Clone, Debug)]
pub enum Msg {
    Open(Kind),
    Close,
    Attach(attach::Msg),
    CloudGuide(cloud_guide::Msg),
    Feedback(feedback::Msg),
    Integrations(integrations::Msg),
    Memory(memory::Msg),
    Organize(organize::Msg),
    Slack(slack::Msg),
    Updates(updates::Msg),
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open(k) => {
            app.dialogs.open = Some(k);
            on_open(app, k, fx);
        }
        Msg::Close => app.dialogs.open = None,
        Msg::Attach(m) => attach::update(app, m, fx),
        Msg::CloudGuide(m) => cloud_guide::update(app, m, fx),
        Msg::Feedback(m) => feedback::update(app, m, fx),
        Msg::Integrations(m) => integrations::update(app, m, fx),
        Msg::Memory(m) => memory::update(app, m, fx),
        Msg::Organize(m) => organize::update(app, m, fx),
        Msg::Slack(m) => slack::update(app, m, fx),
        Msg::Updates(m) => updates::update(app, m, fx),
    }
}

/// What a dialog does when it opens (loads, hooks): one arm per dialog that needs it.
fn on_open(app: &mut App, k: Kind, fx: &mut Fx) {
    match k {
        Kind::Attach => attach::open(app, fx),
        Kind::CloudGuide => cloud_guide::open(app, fx),
        Kind::Feedback => feedback::open(app, fx),
        Kind::Organize => organize::open(app, fx),
        Kind::Slack => slack::open(app, fx),
        _ => {}
    }
}

/// A bracketed paste goes to the open dialog's text field, if it has one.
pub fn paste(app: &App, text: String) -> Option<RootMsg> {
    Some(RootMsg::Dialog(match app.dialogs.open? {
        Kind::Attach => Msg::Attach(attach::Msg::Paste(text)),
        Kind::Feedback => Msg::Feedback(feedback::Msg::Paste(text)),
        Kind::Slack => Msg::Slack(slack::Msg::Paste(text)),
        _ => return None,
    }))
}

/// The open dialog, if any (the shell draws it after the layers).
pub fn view(app: &App) -> Option<Node<RootMsg>> {
    Some(match app.dialogs.open? {
        Kind::Attach => attach::view(app),
        Kind::CloudGuide => cloud_guide::view(app),
        Kind::Feedback => feedback::view(app),
        Kind::Integrations => integrations::view(app),
        Kind::Memory => memory::view(app),
        Kind::Organize => organize::view(app),
        Kind::Slack => slack::view(app),
        Kind::Updates => updates::view(app),
    })
}
