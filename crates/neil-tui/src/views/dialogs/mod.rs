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
use crate::rt::hits::{self, Target};
use crate::ui::{Node, Placement, RenderCx, Role, Widget, col, text};
use crate::{App, Msg as RootMsg};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;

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
    /// A click on item `i` of the open dialog (`true`: a double click, which also acts).
    Pick(usize, bool),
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
        Msg::Pick(i, act) => pick(app, i, act, fx),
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

/// The keys of the open dialog, for the action row (one line, as that row shows keys).
pub fn hints(app: &App) -> Option<std::borrow::Cow<'static, str>> {
    // E1: the commit key is configurable, so these hints are built.
    let commit = neil_ui::stage::keys::commit::words();
    match app.dialogs.open? {
        Kind::Feedback => {
            return Some(
                format!("Tab next field · Ctrl+G draft with AI · {commit} open · Esc cancel")
                    .into(),
            );
        }
        Kind::Slack => {
            return Some(
                format!("Tab next field · Enter/{commit} post · Alt+Enter new line · Esc cancel")
                    .into(),
            );
        }
        _ => {}
    }
    if app.dialogs.open? == Kind::Integrations
        && let Some(h) = integrations::hints(app)
    {
        return Some(h.into());
    }
    Some(
        match app.dialogs.open? {
            Kind::Attach => "Enter attach · Tab staged · Esc close",
            Kind::CloudGuide => {
                "j/k move · Enter act · r recheck · c copy · n new session · Esc close"
            }
            Kind::Integrations => "j/k move · Enter open · Tab field · Esc back",
            Kind::Memory => "j/k move · Enter view · e edit · Esc back",
            Kind::Organize => "j/k move · Enter accept · a all · d dismiss · Esc close",
            Kind::Updates => "j/k move · Enter select · o open · f filter · r read · Esc close",
            Kind::Feedback | Kind::Slack => "",
        }
        .into(),
    )
}

/// A pointer event on a dialog (`dlg.*`): a click on a row picks it (a double click acts),
/// `[x]` closes, the wheel moves a list. The mouse is never required: every key still works.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    use crate::rt::MouseAct as A;
    let t = ev.target.as_ref()?;
    match (t.id.as_ref(), &ev.act, t.item) {
        ("dlg.close", A::Click { .. }, _) => Some(RootMsg::Dialog(Msg::Close)),
        ("dlg.row", A::Click { count }, Some(i)) => Some(RootMsg::Dialog(Msg::Pick(i, *count > 1))),
        (_, A::Wheel(n), _) if *n != 0 => {
            press(app, if *n > 0 { KeyCode::Down } else { KeyCode::Up })
        }
        _ => None,
    }
}

/// The message of a plain key in a list dialog (none for a form: a wheel must not edit it).
fn press(app: &App, code: KeyCode) -> Option<RootMsg> {
    let k = KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Press);
    match app.dialogs.open? {
        Kind::Integrations | Kind::Memory | Kind::Updates => key(app, &k),
        Kind::CloudGuide => Some(RootMsg::Dialog(Msg::CloudGuide(cloud_guide::Msg::Key(k)))),
        Kind::Organize => Some(RootMsg::Dialog(Msg::Organize(organize::Msg::Key(k)))),
        _ => None,
    }
}

fn pick(app: &mut App, i: usize, act: bool, fx: &mut Fx) {
    match app.dialogs.open {
        Some(Kind::Updates) => updates::pick(app, i),
        Some(Kind::Memory) => match app.dialogs.memory.ui.as_mut() {
            Some(u) if u.viewing.is_none() => u.cursor = i.min(u.lines().len().saturating_sub(1)),
            _ => return,
        },
        Some(Kind::Slack) => return slack::click(app, i, fx),
        Some(Kind::Feedback) => return feedback::click(app, i, fx),
        Some(Kind::Attach) => return attach::click(app, i),
        Some(Kind::Organize) => return organize::click(app, i, act, fx),
        Some(Kind::Integrations) => return integrations::pick(app, i, act, fx),
        Some(Kind::CloudGuide) => match app.dialogs.cloud_guide.guide.as_mut() {
            Some(g) => g.cursor = i.min(5),
            None => return,
        },
        _ => return,
    }
    if act
        && matches!(app.dialogs.open, Some(Kind::Updates | Kind::Memory))
        && let Some(m) = press(app, KeyCode::Enter)
    {
        crate::views::update(app, m, fx);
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
        Cmd::OpenSlackThread(p) => {
            app.dialogs.slack.prefill = Some(p.clone());
            Kind::Slack
        }
        Cmd::OpenCloudGuide => Kind::CloudGuide,
        Cmd::Attach(id, _) => {
            let label = String::new();
            attach::update(app, attach::Msg::Target(id.clone(), label), &mut fx);
            Kind::Attach
        }
        Cmd::OpenMemory(id) => {
            app.dialogs.memory.session = Some(id.clone());
            Kind::Memory
        }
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
    if crate::views::home::open_action(app, a, fx) {
        return true;
    }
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
pub fn frame(app: &App, title: &str, rows: Vec<Node<RootMsg>>, hints: &str) -> Node<RootMsg> {
    frame_hits(app, title, rows, hints, vec![])
}

/// [`frame`] whose row `i` answers a click as item `hit[i]` (`None`: no click).
pub fn frame_hits(
    app: &App,
    title: &str,
    mut rows: Vec<Node<RootMsg>>,
    hints: &str,
    hit: Vec<Option<usize>>,
) -> Node<RootMsg> {
    // class widths stop at 64 cells: whole screen on a small one, three quarters otherwise
    let w = if app.cols < 100 { "w-full" } else { "w-3/4" };
    let mut hit = hit;
    hit.resize(rows.len(), None);
    let marks = Marks {
        hint: hints.into(),
        hit,
    };
    rows.push(Node::leaf("h-1", marks));
    col(
        &format!("bg-surface2 px-1 {}", crate::ui::theme::FOCUS),
        [col(w, rows)],
    )
    .title(title)
    .overlay(Placement::Center)
    .trap(|k| {
        let ctrl_q = k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('q');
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

/// The last row of a [`frame`] (the hints) and its pointer map: it blocks the pointer over
/// the screen, takes a click on a row as `dlg.row` and draws the `[x]` button. Every row is
/// one cell high, so row `i` lies `rows - i` cells above this one.
struct Marks {
    hint: String,
    hit: Vec<Option<usize>>,
}

impl<M> Widget<M> for Marks {
    fn render(&self, a: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let st = cx.style().fg(cx.theme.color(Role::Muted));
        let w = usize::from(a.width);
        let cut = if self.hint.chars().count() > w {
            let h: String = self.hint.chars().take(w.saturating_sub(1)).collect();
            format!("{h}\u{2026}")
        } else {
            self.hint.clone()
        };
        buf.set_stringn(a.x, a.y, &cut, w, st);
        let n = self.hit.len() as u16;
        let (x, w) = (a.x.saturating_sub(2), a.width + 4);
        let top = a.y.saturating_sub(n + 1);
        let old = hits::set_layer(8);
        hits::push(buf.area, Target::block());
        hits::push(Rect::new(x, top, w, n + 3), Target::new("dlg"));
        for (i, h) in self.hit.iter().enumerate() {
            if let Some(h) = h {
                let r = Rect::new(x, top + 1 + i as u16, w, 1);
                hits::push(r, Target::new("dlg.row").item(*h));
            }
        }
        close_button(Rect::new(x, top, w, 1), buf, cx);
        hits::set_layer(old);
    }
    fn intrinsic(&self, _: ratatui::layout::Direction) -> u16 {
        1
    }
}

/// `[x]` on the top border of a dialog at `r` and its click target.
pub fn close_button(r: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
    if r.width < 12 {
        return;
    }
    let b = Rect::new(r.right() - 5, r.y, 3, 1);
    let st = cx
        .style()
        .bg(cx.theme.color(Role::Surface2))
        .fg(cx.theme.color(Role::Muted));
    buf.set_stringn(b.x, b.y, "[x]", 3, st);
    hits::push(b, Target::new("dlg.close"));
}
