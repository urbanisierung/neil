//! Shared paint pieces of the help sheet and the capabilities tab, and the capabilities state.
//!
//! The Stage help itself is the reducer's (`neil_ui::stage::layers::help`), drawn by
//! [`super::stage_vm`]; Capabilities is the tab after it and is not a reducer layer, so its
//! messages live here.
use super::Msg as LayerMsg;
use crate::rt::Fx;
use crate::ui::{Node, Placement, RenderCx, Role, Widget, col};
use crate::views::dialogs::capabilities::CapState;
use crate::{App, Msg as RootMsg};
use neil_ui::capabilities::CapEvent;
use neil_ui::help::{HelpTab, TabView, stage_tabs};
use neil_ui::view::{HelpSection, Hint};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;

#[derive(Default)]
pub struct State {
    pub cap: CapState,
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// The capabilities dialog.
    Cap(CapEvent),
    CapPage(i32),
    /// Tab in the capabilities dialog: back to the help sheet (its first tab, F1).
    ToKeys,
}

/// Size of the box: (width, height) of the body inside the frame.
pub(crate) fn body_size(app: &App) -> (u16, u16) {
    (
        app.cols.saturating_sub(8).clamp(20, 64),
        app.rows.saturating_sub(8).clamp(8, 28),
    )
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Cap(ev) => {
            let acts = neil_ui::capabilities::reduce(&mut app.lu.help.cap.ui, ev);
            match acts.into_iter().next() {
                Some(a) => super::update(app, LayerMsg::Run(a), fx),
                None if app.lu.help.cap.ui.closed => {
                    app.layers.pop();
                }
                None => {}
            }
        }
        Msg::CapPage(d) => {
            let ui = &mut app.lu.help.cap.ui;
            let n = ui.visible().len().saturating_sub(1);
            let c = ui.cursor as i32 + d * neil_ui::capabilities::PAGE as i32;
            ui.cursor = c.clamp(0, n as i32) as usize;
        }
        Msg::ToKeys => {
            // The sheet is the reducer's: F1 opens it on its first tab.
            app.layers.pop();
            super::update(app, LayerMsg::Chords(vec!["f1"]), fx);
        }
    }
}

/// V2, V3, V8: the keys of what has the keyboard in the lanes (a lane, or a modal over
/// them), then the lanes' global keys and the Esc rule. Empty when the lanes are not the
/// screen. Read from the `keys::lanes` tables, as the footers are.
pub fn lanes_sections(app: &App) -> Vec<HelpSection> {
    use crate::views::lanes::{self, Lane};
    use neil_ui::stage::keys::lanes as k;
    if !lanes::on(app) {
        return vec![];
    }
    let l = &app.lanes;
    let (title, tables): (&str, Vec<&[(&str, &str)]>) = if app.term.focus.is_some() {
        ("TERMINAL", vec![k::TERMINAL])
    } else if l.local.is_some() {
        let t: Vec<&[(&str, &str)]> = vec![
            k::LOCAL_REPOS,
            k::LOCAL_CWD,
            k::LOCAL_MODEL,
            k::LOCAL_PROMPT_SAVED,
        ];
        ("NEW LOCAL SESSION", t)
    } else if l.subs.is_some() {
        ("SUBSCRIPTIONS", vec![k::SUBS_LIST, k::SUBS_FORM])
    } else if l.profiles.is_some() {
        ("SESSION PROFILES", vec![k::PROFILES])
    } else if l.picker.is_some() {
        (
            "ADD ACTIVITY",
            vec![k::PICK_TOP, k::PICK_GROUP, k::PICK_INPUT],
        )
    } else if l.menu.is_some() {
        ("ACTIONS MENU", vec![k::MENU])
    } else {
        match l.focus {
            Lane::Projects => ("PROJECTS LANE", vec![k::PROJECTS]),
            Lane::Activities => ("ACTIVITIES LANE", vec![k::ACTIVITIES]),
            Lane::Details => ("DETAILS LANE", vec![k::DETAILS]),
        }
    };
    let hints = |tables: &[&[(&str, &str)]]| {
        let mut out: Vec<Hint> = vec![];
        for (keys, label) in tables.iter().flat_map(|t| t.iter()) {
            if !out.iter().any(|h| h.keys == *keys && h.label == *label) {
                out.push(Hint {
                    keys: (*keys).into(),
                    label: (*label).into(),
                });
            }
        }
        out
    };
    vec![
        HelpSection {
            title: title.into(),
            hints: hints(&tables),
        },
        HelpSection {
            title: "LANES".into(),
            hints: hints(&[k::ALWAYS, &[("F1", "help in dialogs")], k::ESC_RULE]),
        },
    ]
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

// ---- drawing -------------------------------------------------------------------------

/// One painted line: segments with a role each, and whether the row is selected.
#[derive(Clone)]
pub(crate) struct Row {
    pub segs: Vec<(String, Role)>,
    pub sel: bool,
}

/// A leaf that paints [`Row`]s top-down.
pub(crate) struct Doc(pub Vec<Row>);

impl<M> Widget<M> for Doc {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        for (y, row) in self.0.iter().take(usize::from(area.height)).enumerate() {
            let y = area.y + y as u16;
            let base = cx.style();
            if row.sel {
                buf.set_style(
                    Rect::new(area.x, y, area.width, 1),
                    base.bg(cx.theme.color(Role::Selection)),
                );
            }
            let mut x = area.x;
            for (s, role) in &row.segs {
                let left = usize::from(area.right().saturating_sub(x));
                if left == 0 {
                    break;
                }
                let st = if row.sel {
                    base.bg(cx.theme.color(Role::Selection))
                } else {
                    base
                };
                buf.set_stringn(x, y, s, left, st.fg(cx.theme.color(*role)));
                x += s.chars().count() as u16;
            }
        }
    }
}

pub(crate) fn seg(s: impl Into<String>, r: Role) -> (String, Role) {
    (s.into(), r)
}

pub(crate) fn row(segs: Vec<(String, Role)>) -> Row {
    Row { segs, sel: false }
}

pub(crate) fn blank() -> Row {
    row(vec![])
}

pub(crate) fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(n.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// The tab strip: the active tab is bracketed (a shape, not colour alone).
pub(crate) fn tab_row(active: HelpTab) -> Row {
    tabs_row(&stage_tabs(active))
}

pub(crate) fn tabs_row(tabs: &[TabView]) -> Row {
    let mut v = vec![];
    for t in tabs {
        let (s, r) = if t.active {
            (format!("[{}]", t.label), Role::Accent)
        } else {
            (format!(" {} ", t.label), Role::Muted)
        };
        v.push(seg(s, r));
        v.push(seg(" ", Role::Fg));
    }
    row(v)
}

/// The overlay frame. Like `ui::modal`, but `Esc` and `Tab` are this layer's instead of the
/// modal's close and focus-next.
pub(crate) fn frame(
    title: &str,
    app: &App,
    rows: Vec<Row>,
    esc: RootMsg,
    tab: RootMsg,
) -> Node<RootMsg> {
    let (w, h) = body_size(app);
    col(
        &format!("bg-surface2 px-1 {}", crate::ui::theme::FOCUS),
        [col(
            &format!("w-{w} h-{h}"),
            [Node::leaf("grow", Doc(rows))],
        )],
    )
    .title(title)
    .overlay(Placement::Center)
    .trap(move |k| {
        if k.kind == KeyEventKind::Release || !plain(k) {
            return None;
        }
        match k.code {
            ratatui::crossterm::event::KeyCode::Esc => Some(esc.clone()),
            ratatui::crossterm::event::KeyCode::Tab => Some(tab.clone()),
            _ => None,
        }
    })
}
