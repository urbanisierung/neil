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
use crate::ui::{Node, Placement, col, text};
use crate::{App, Msg as RootMsg};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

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
    /// A key for the open dialog (its frame traps every key, Tab included).
    Key(KeyEvent),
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
            integrations::opened(app, k);
            memory::opened(app, k);
            updates::opened(app, k);
        }
        Msg::Close => app.dialogs.open = None,
        Msg::Key(k) => {
            if let Some(m) = key(app, &k) {
                crate::views::update(app, m, fx);
            }
        }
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

/// A key while a dialog is open (it is modal: keys no dialog takes go nowhere).
pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    match app.dialogs.open? {
        Kind::Integrations => integrations::key(app, k),
        Kind::Memory => memory::key(app, k),
        Kind::Updates => updates::key(app, k),
        _ => None,
    }
}

/// Pasted text while a dialog is open.
pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    match app.dialogs.open? {
        Kind::Integrations => integrations::paste(app, s),
        Kind::Attach => Some(RootMsg::Dialog(Msg::Attach(attach::Msg::Paste(s)))),
        Kind::Feedback => Some(RootMsg::Dialog(Msg::Feedback(feedback::Msg::Paste(s)))),
        Kind::Slack => Some(RootMsg::Dialog(Msg::Slack(slack::Msg::Paste(s)))),
        _ => None,
    }
}

/// The keys that open a dialog from the shell (no layer, no dialog open): `Shift+M` memory
/// (the registry default), `Shift+U` updates, `Alt+I` integrations (no registry default).
pub fn open_key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    if !app.layers.is_empty() {
        return None;
    }
    let (ctrl, alt) = (
        k.modifiers.contains(KeyModifiers::CONTROL),
        k.modifiers.contains(KeyModifiers::ALT),
    );
    let kind = match k.code {
        KeyCode::Char('M') if !ctrl && !alt => Kind::Memory,
        KeyCode::Char('U') if !ctrl && !alt => Kind::Updates,
        KeyCode::Char('i' | 'I') if alt && !ctrl => Kind::Integrations,
        _ => return None,
    };
    Some(RootMsg::Dialog(Msg::Open(kind)))
}

/// The reducer's commands that open a dialog of this area. True when `c` was taken (the
/// opening goes through the same `Open` message as the keys, so state is read the same way).
pub fn open_cmd(app: &mut App, c: &neil_ui::Cmd) -> bool {
    use neil_ui::Cmd;
    let mut fx = Fx::default();
    let kind = match c {
        Cmd::OpenFeedback => Kind::Feedback,
        Cmd::OpenFeedbackDraft(id) => {
            feedback::update(app, feedback::Msg::OpenDraft(id.clone()), &mut fx);
            return true;
        }
        Cmd::OpenOrganize => Kind::Organize,
        Cmd::OpenSlackThread(_) => Kind::Slack,
        Cmd::OpenCloudGuide => Kind::CloudGuide,
        Cmd::Attach(id, _) => {
            let label = String::new();
            attach::update(app, attach::Msg::Target(id.clone(), label), &mut fx);
            Kind::Attach
        }
        Cmd::OpenMemory(_) => Kind::Memory,
        Cmd::OpenIntegrations(_) => Kind::Integrations,
        _ => return false,
    };
    update(app, Msg::Open(kind), &mut fx);
    true
}

/// The registry actions that open one of this lane's screens (dialogs, the Settings lens,
/// the perf overlay): the action dispatcher (`layers::run_action`) asks here first. True when
/// `a` was taken.
pub fn open_action(app: &mut App, a: &neil_ui::keymap::Action, fx: &mut Fx) -> bool {
    use neil_ui::keymap::Action as A;
    let kind = match a {
        A::OpenMemory => Kind::Memory,
        A::ToggleUpdates => Kind::Updates,
        A::OpenIntegrations(_) | A::AddTool => Kind::Integrations,
        A::OpenOrganize => Kind::Organize,
        A::OpenSlackThread => Kind::Slack,
        A::SendFeedback | A::OpenFeedbackDraft(_) => Kind::Feedback,
        A::OpenCloudGuide => Kind::CloudGuide,
        A::AttachFiles | A::AttachClipboard => Kind::Attach,
        A::TogglePerf => {
            update_row(app, fx);
            return true;
        }
        A::Settings(_) => {
            crate::views::lens::settings::update(app, crate::views::lens::settings::Msg::Open, fx);
            return true;
        }
        _ => return false,
    };
    update(app, Msg::Open(kind), fx);
    true
}

fn update_row(app: &mut App, fx: &mut Fx) {
    super::toasts::update(app, super::toasts::Msg::Perf, fx);
}

/// One dialog row: a class and a text, cut at the frame's edge.
pub fn line(class: &str, s: impl Into<String>) -> Node<RootMsg> {
    Node::from(text(s).class(&format!("truncate {class}")))
}

/// A dialog frame: a modal `title` over `rows` and a muted `hints` line. The frame traps
/// every key (as `Msg::Key`, Tab and Esc included) except `Ctrl+Q` and `F12`, which stay
/// the shell's; each dialog's `key` decides what a key means (Esc steps back or closes).
pub fn frame(app: &App, title: &str, mut rows: Vec<Node<RootMsg>>, hints: &str) -> Node<RootMsg> {
    // class widths stop at 64 cells: whole screen on a small one, three quarters otherwise
    let w = if app.cols < 100 { "w-full" } else { "w-3/4" };
    rows.push(line("text-muted", hints));
    col("border rounded bg-surface2 px-1", [col(w, rows)])
        .title(title)
        .overlay(Placement::Center)
        .trap(|k| {
            let ctrl_q =
                k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('q');
            (!ctrl_q && k.code != KeyCode::F(12)).then(|| RootMsg::Dialog(Msg::Key(*k)))
        })
}

/// How many body rows fit under the frame (border, title, hints, margins).
pub fn room(app: &App) -> usize {
    usize::from(app.rows).saturating_sub(8).max(4)
}

/// The chord of a key in a dialog (objects, lists: keys act, nothing is typed).
pub fn chord(k: &KeyEvent) -> Option<neil_ui::KeyChord> {
    use crate::rt::input::{SetScope, chord_of};
    use neil_ui::keymap::{ChordFocus, ChordOutcome};
    let none = std::collections::HashSet::new();
    let scope = SetScope {
        bound: &none,
        focus: ChordFocus::Object,
    };
    match chord_of(k, &scope) {
        ChordOutcome::Chord(c) => Some(c),
        _ => None,
    }
}
