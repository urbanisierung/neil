//! Layers over the shell (plan E5): `Esc` closes the topmost. Phase 0: the stack with
//! placeholder bodies; the lanes fill menu (4.1), help (4.2), wizard (4.3), confirm (1.2)
//! and setup (4.4).

pub mod confirm;
pub mod help;
pub mod menu;
pub mod setup;
pub mod wizard;

use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Text, col, modal, text};
use crate::{App, Msg as RootMsg};

/// One open layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layer {
    Menu,
    Help,
}

#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

pub fn view(_app: &App, l: Layer) -> Node<RootMsg> {
    let (title, body) = match l {
        Layer::Menu => ("Menu", "The menu arrives in phase 4. Esc closes."),
        Layer::Help => ("Help", "Help arrives in phase 4. Esc closes; Ctrl+Q quits."),
    };
    let t: Text = text(body).class("wrap");
    modal(
        title,
        col("w-44 py-1", [Node::from(t)]),
        RootMsg::Rt(RtMsg::CloseLayer),
    )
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
