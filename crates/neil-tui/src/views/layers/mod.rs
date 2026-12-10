//! Layers over the shell (plan E5): `Esc` closes the topmost. Lanes: menu (4.1), help +
//! capabilities (4.2), wizard (4.3), setup (4.4); confirm (1.2) is S1's.
//!
//! Each layer module owns a `State`, a `Msg`, `key`, `paste`, `update` and `view`; this file
//! only routes (one line per layer) and owns the seam to the action dispatcher.

pub mod confirm;
pub mod help;
pub mod menu;
pub mod setup;
pub mod wizard;

use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Text, col, modal, text};
use crate::{App, Msg as RootMsg};
use neil_ui::keymap::Action;
use ratatui::crossterm::event::KeyEvent;

/// One open layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Menu,
    Help,
    /// The capabilities dialog (4.2).
    Capabilities,
    Wizard,
    Setup,
}

/// The state of every layer, one field per module (a layer's state lives while open).
#[derive(Default)]
pub struct LayerUi {
    pub menu: menu::State,
    pub help: help::State,
    pub wizard: wizard::State,
    pub setup: setup::State,
    /// Actions layers asked for and the dispatcher (S1, 1.6) has not taken yet. Until it
    /// lands, `run_action` leaves them here so tests can see what a layer chose.
    pub pending: Vec<Action>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Menu(menu::Msg),
    Help(help::Msg),
    Wizard(wizard::Msg),
    Setup(setup::Msg),
    /// Close the topmost layer and run this action as the key would.
    Run(Action),
}

/// The seam to the action dispatcher (S1, 1.6 replaces the body): run `a` as if its key was
/// pressed. Never called from a view, only from `update`.
pub fn run_action(app: &mut App, a: Action, fx: &mut Fx) {
    // Actions that only open one of this lane's layers are handled here; the rest wait for
    // the dispatcher.
    let open = match &a {
        Action::OpenHelp => Some(Layer::Help),
        Action::OpenCapabilities => Some(Layer::Capabilities),
        Action::OpenWizard(id) => {
            app.lu.wizard.wizard_id = Some(id.clone());
            Some(Layer::Wizard)
        }
        Action::OpenSetupPage(p) => {
            setup::request(app, *p);
            Some(Layer::Setup)
        }
        Action::OpenSetup(_) => Some(Layer::Setup),
        _ => None,
    };
    if let Some(l) = open {
        app.rt(RtMsg::OpenLayer(l), fx);
        return;
    }
    app.lu.pending.push(a);
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Menu(m) => menu::update(app, m, fx),
        Msg::Help(m) => help::update(app, m, fx),
        Msg::Wizard(m) => wizard::update(app, m, fx),
        Msg::Setup(m) => setup::update(app, m, fx),
        Msg::Run(a) => {
            app.layers.pop();
            run_action(app, a, fx);
        }
    }
}

/// A key while layer `l` is on top; `None` lets the shell keys (`Esc`, `Ctrl+Q`) see it.
pub fn key(app: &App, l: Layer, k: &KeyEvent) -> Option<RootMsg> {
    match l {
        Layer::Menu => menu::key(app, k),
        Layer::Help | Layer::Capabilities => help::key(app, k),
        Layer::Wizard => wizard::key(app, k),
        Layer::Setup => setup::key(app, k),
    }
}

/// Pasted text while a layer is on top.
pub fn paste(app: &App, l: Layer, s: String) -> Option<RootMsg> {
    match l {
        Layer::Menu => menu::paste(app, s),
        Layer::Help | Layer::Capabilities => help::paste(app, s),
        Layer::Wizard => wizard::paste(app, s),
        Layer::Setup => setup::paste(app, s),
    }
}

pub fn view(app: &App, l: Layer) -> Node<RootMsg> {
    match l {
        Layer::Menu => menu::view(app),
        Layer::Help => help::view(app),
        Layer::Capabilities => crate::views::dialogs::capabilities::view(app),
        Layer::Wizard => wizard::view(app),
        Layer::Setup => setup::view(app),
    }
}

/// Called when a layer opens (`RtMsg::OpenLayer`): resets its state; may start jobs.
pub fn opened(app: &mut App, l: Layer, fx: &mut Fx) {
    match l {
        Layer::Menu => menu::opened(app, fx),
        Layer::Help => help::opened(app, fx),
        Layer::Capabilities => crate::views::dialogs::capabilities::opened(app, fx),
        Layer::Wizard => wizard::opened(app, fx),
        Layer::Setup => setup::opened(app, fx),
    }
}

/// A pointer event on a layer (`layer.*` ids; lanes 1.2 confirm, 1.6 dot list, 4.x).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    let id = ev.target.as_ref()?.id.as_ref();
    if id.starts_with("layer.confirm") {
        return confirm::mouse(app, ev);
    }
    if id.starts_with("layer.dot") {
        return crate::views::action_row::dot_mouse(app, ev);
    }
    None
}

/// The layer the stage reducer has open (`app.ui.stage_vm.layer`), one arm per layer:
/// `.` is the action row's list (1.6); help, menu, find, profile, dialogs and fields are
/// lanes 4.x (each replaces its arm with its module's `view`).
pub fn stage_layer(app: &App) -> Option<Node<RootMsg>> {
    use neil_ui::stage::answer::Layer as L;
    let l = app.ui.stage_vm.layer?;
    let name = match l {
        L::DotList => return Some(crate::views::action_row::dot_list(app)),
        L::Help => "Help",
        L::Menu => "Menu",
        L::Find => "Find",
        L::Profile => "Profiles",
        L::Dialog(_) => "Dialog",
        L::GroupPick | L::GroupName => "Group",
        L::Text => "Text",
    };
    let t: Text = text(format!("{name} arrives with its lane. Esc closes.")).class("wrap");
    Some(modal(
        name,
        col("w-44 py-1", [Node::from(t)]),
        RootMsg::Stage(crate::views::stage::Msg::In(
            crate::views::stage::drive::In::Key {
                chord: "esc".parse().expect("esc"),
                typed: None,
                repeat: false,
            },
            app.now_ms(),
        )),
    ))
}
