//! Layers over the shell (plan E5): `Esc` closes the topmost. `app.layers` holds the layers
//! the reducer does not own: capabilities (4.2), wizard (4.3), setup (4.4). Help, menu, the
//! profile list, the group picker and the fields are the reducer's (`stage_vm.layer`, drawn
//! by [`stage_vm`]); confirm (1.2) is S1's.
//!
//! Each layer module owns a `State`, a `Msg`, `key`, `paste`, `update` and `view`; this file
//! only routes (one line per layer) and owns the seam to the action dispatcher.

pub mod confirm;
pub mod help;
pub mod reset;
pub mod scope;
pub mod setup;
pub mod stage_vm;
pub mod sync;
pub mod wizard;

use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Text, col, modal, text};
use crate::{App, Msg as RootMsg};
use neil_ui::keymap::Action;
use ratatui::crossterm::event::KeyEvent;

/// One open layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    /// The capabilities dialog (4.2).
    Capabilities,
    Wizard,
    Setup,
    Scope,
    Reset,
    /// Config sync (09-config-sync).
    Sync,
}

/// The state of every layer, one field per module (a layer's state lives while open).
#[derive(Default)]
pub struct LayerUi {
    pub help: help::State,
    pub wizard: wizard::State,
    pub setup: setup::State,
    pub scope: scope::State,
    pub reset: reset::State,
    pub sync: sync::State,
    /// The actions the dispatcher ran through the reducer, newest last (at most
    /// [`PENDING_CAP`]; tests read what a layer chose).
    pub pending: Vec<Action>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Help(help::Msg),
    Wizard(wizard::Msg),
    Setup(setup::Msg),
    Reset(reset::Msg),
    Sync(sync::Msg),
    /// Keys for the stage reducer, in order (a click on a row of a reducer layer).
    Chords(Vec<&'static str>),
    /// Pasted text for the field of the reducer's layer.
    Paste(String),
    /// Close the topmost layer and run this action as the key would.
    Run(Action),
}

/// How many dispatched actions [`LayerUi::pending`] keeps.
pub const PENDING_CAP: usize = 16;

/// The action dispatcher (S1): run `a` as the GUI's palette does. Never called from a view,
/// only from `update`.
/// - Actions that open a dialog, the Settings lens, the perf row (4.5-4.8) or one of this
///   lane's layers open it here.
/// - Every other action goes through the classic reducer (`neil_ui::reduce`, on the one
///   stage state `host.st`); the commands it gives open a dialog or a layer when they name
///   one, else they run as the stage's commands do (`drive::run`: the orchestrator, the
///   lens runner, or `host.unrun` with no live handle).
pub fn run_action(app: &mut App, a: Action, fx: &mut Fx) {
    // 4.5-4.8: dialogs, the Settings lens and the perf overlay.
    if crate::views::dialogs::open_action(app, &a, fx) {
        return;
    }
    let open = match &a {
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
        Action::OpenScopeSetup => Some(Layer::Scope),
        Action::OpenConfigSync => Some(Layer::Sync),
        _ => None,
    };
    if let Some(l) = open {
        app.rt(RtMsg::OpenLayer(l), fx);
        return;
    }
    if app.lu.pending.len() >= PENDING_CAP {
        app.lu.pending.remove(0);
    }
    app.lu.pending.push(a.clone());
    let cmds = app.host.action(a);
    let mut rest = Vec::with_capacity(cmds.len());
    for c in cmds {
        if crate::views::dialogs::open_cmd(app, &c) {
            continue;
        }
        let again = match &c {
            neil_ui::Cmd::OpenSetup(s) => Some(Action::OpenSetup(*s)),
            neil_ui::Cmd::OpenSetupPage(p) => Some(Action::OpenSetupPage(*p)),
            neil_ui::Cmd::OpenCapabilities => Some(Action::OpenCapabilities),
            neil_ui::Cmd::OpenHome(p) if crate::views::lanes::open_cmd(app, p, fx) => continue,
            neil_ui::Cmd::OpenHome(p) => crate::views::home::action_of(p),
            _ => None,
        };
        match again {
            Some(a) => run_action(app, a, fx),
            None => rest.push(c),
        }
    }
    crate::views::stage::drive::arm(app);
    crate::views::stage::drive::run(app, rest, fx);
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Help(m) => help::update(app, m, fx),
        Msg::Wizard(m) => wizard::update(app, m, fx),
        Msg::Setup(m) => setup::update(app, m, fx),
        Msg::Reset(m) => reset::update(app, m, fx),
        Msg::Sync(m) => sync::update(app, m, fx),
        Msg::Chords(cs) => {
            for c in cs {
                feed_chord(app, c.parse().expect("chord"), None, fx);
            }
        }
        Msg::Paste(t) => {
            for c in t.chars().filter(|c| !c.is_control()) {
                let s = c.to_string();
                let key = if c == ' ' {
                    "space".to_string()
                } else {
                    s.clone()
                };
                if let Ok(ch) = key.parse() {
                    feed_chord(app, ch, Some(s), fx);
                }
            }
        }
        Msg::Run(a) => {
            app.layers.pop();
            run_action(app, a, fx);
        }
    }
}

fn feed_chord(app: &mut App, chord: neil_ui::keymap::KeyChord, typed: Option<String>, fx: &mut Fx) {
    let at = app.now_ms();
    let ev = crate::views::stage::drive::In::Key {
        chord,
        typed,
        repeat: false,
    };
    crate::views::stage::drive::feed(app, ev, at, fx);
}

/// Whether a paste has a field to go to: the reducer's menu or text field is open.
pub fn takes_paste(app: &App) -> bool {
    use neil_ui::stage::answer::Layer as L;
    matches!(
        app.host.st.stage_vm.layer,
        Some(L::Menu | L::GroupName | L::Text | L::Find)
    )
}

/// A key while layer `l` is on top; `None` lets the shell keys (`Esc`, `Ctrl+Q`) see it.
pub fn key(app: &App, l: Layer, k: &KeyEvent) -> Option<RootMsg> {
    match l {
        Layer::Capabilities => crate::views::dialogs::capabilities::key(app, k),
        Layer::Wizard => wizard::key(app, k),
        Layer::Setup => setup::key(app, k),
        Layer::Scope => scope::key(app, k),
        Layer::Reset => reset::key(app, k),
        Layer::Sync => sync::key(app, k),
    }
}

/// Pasted text while a layer is on top.
pub fn paste(app: &App, l: Layer, s: String) -> Option<RootMsg> {
    match l {
        Layer::Capabilities => crate::views::dialogs::capabilities::paste(app, s),
        Layer::Wizard => wizard::paste(app, s),
        Layer::Setup => setup::paste(app, s),
        Layer::Scope => scope::paste(app, s),
        Layer::Reset => reset::paste(app, s),
        Layer::Sync => sync::paste(app, s),
    }
}

pub fn view(app: &App, l: Layer) -> Node<RootMsg> {
    match l {
        Layer::Capabilities => crate::views::dialogs::capabilities::view(app),
        Layer::Wizard => wizard::view(app),
        Layer::Setup => setup::view(app),
        Layer::Scope => scope::view(app),
        Layer::Reset => reset::view(app),
        Layer::Sync => sync::view(app),
    }
}

/// Called when a layer opens (`RtMsg::OpenLayer`): resets its state; may start jobs.
pub fn opened(app: &mut App, l: Layer, fx: &mut Fx) {
    match l {
        Layer::Capabilities => crate::views::dialogs::capabilities::opened(app, fx),
        Layer::Wizard => wizard::opened(app, fx),
        Layer::Setup => setup::opened(app, fx),
        Layer::Scope => scope::opened(app, fx),
        Layer::Reset => reset::opened(app, fx),
        Layer::Sync => sync::opened(app, fx),
    }
}

/// A pointer event on a layer (`layer.*` ids; lanes 1.2 confirm, 1.6 dot list, 4.x).
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    let id = ev.target.as_ref()?.id.as_ref();
    if id.starts_with("layer.confirm") {
        return confirm::mouse(app, ev);
    }
    if id.starts_with("layer.menu") || id.starts_with("layer.list") {
        return stage_vm::mouse(app, ev);
    }
    if id.starts_with("layer.wizard") {
        return wizard::mouse(app, ev);
    }
    if id.starts_with("layer.setup") {
        return setup::mouse(app, ev);
    }
    if id.starts_with("layer.dot") {
        return crate::views::action_row::dot_mouse(app, ev);
    }
    None
}

/// The layer the stage reducer has open (`app.host.st.stage_vm.layer`), one arm per layer:
/// `.` is the action row's list (1.6); help, menu, find, profile, dialogs and fields are
/// lanes 4.x (each replaces its arm with its module's `view`).
pub fn stage_layer(app: &App) -> Option<Node<RootMsg>> {
    use neil_ui::stage::answer::Layer as L;
    let l = app.host.st.stage_vm.layer?;
    let name = match l {
        L::DotList => return Some(crate::views::action_row::dot_list(app)),
        // Drawn by their panes: the find field of a lens (3.1) and the message field of a
        // watched session (3.3).
        L::Find if app.host.lens().is_some() => return None,
        L::Text if crate::views::stage::watched::shown(app).is_some() => return None,
        L::Help => "Help",
        L::Menu => "Menu",
        L::Find => "Find",
        L::Profile => "Profiles",
        L::Dialog(_) => "Dialog",
        L::GroupPick | L::GroupName => "Group",
        L::Text => "Text",
    };
    let drawn = match l {
        L::Help => stage_vm::help(app),
        L::Menu => stage_vm::menu(app),
        L::Profile | L::GroupPick => stage_vm::list(app),
        L::GroupName | L::Text => stage_vm::field(app),
        L::DotList | L::Find | L::Dialog(_) => None,
    };
    if drawn.is_some() {
        return drawn;
    }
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
