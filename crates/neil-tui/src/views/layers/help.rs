//! Help (`?`, F1) and the capabilities tab. Phase 4 (4.2); lane S4a.
//!
//! Every line is generated from neil-ui's registry (`help::sections` over the default keymap,
//! `stage::howto::sections` for the "How do I" tab): no key is typed here. Layers `Help` and
//! `Capabilities` both route their keys to this module; the capabilities state is
//! [`CapState`](crate::views::dialogs::capabilities::CapState).
use super::{Layer, Msg as LayerMsg};
use crate::rt::{Fx, RtMsg};
use crate::ui::{Node, Placement, RenderCx, Role, Widget, col};
use crate::views::dialogs::capabilities::{self, CapState};
use crate::{App, Msg as RootMsg};
use neil_core::config::Config;
use neil_ui::capabilities::CapEvent;
use neil_ui::help::{HelpTab, MAX_QUERY, filter, stage_tabs, type_text};
use neil_ui::keymap::Keymap;
use neil_ui::view::HelpSection;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::Rect;

/// Keys column width of a help line.
const KEYS_W: usize = 18;

#[derive(Default)]
pub struct State {
    pub tab: Tab,
    pub query: String,
    /// First visible line.
    pub off: usize,
    keys: Vec<HelpSection>,
    how: Vec<HelpSection>,
    pub cap: CapState,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    /// "How do I...": tasks with their live keys (F1).
    Do,
    #[default]
    Keys,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Type(String),
    Back,
    ClearQuery,
    /// PgUp / PgDn: a page of lines.
    Page(i32),
    /// Up / Down: lines.
    Line(i32),
    /// F1: the "How do I" tab with an empty search.
    HowDo,
    /// Tab: the next tab (the last one is the capabilities layer).
    NextTab,
    /// The capabilities dialog.
    Cap(CapEvent),
    CapPage(i32),
    /// Tab in the capabilities dialog: back to the keys.
    ToKeys,
}

pub fn opened(app: &mut App, _fx: &mut Fx) {
    let (km, cfg) = (Keymap::defaults(), Config::default());
    app.lu.help = State {
        keys: neil_ui::help::sections(&km, &cfg),
        how: neil_ui::stage::howto::sections(),
        ..State::default()
    };
}

/// Size of the box: (width, height) of the body inside the frame.
pub(crate) fn body_size(app: &App) -> (u16, u16) {
    (
        app.cols.saturating_sub(8).clamp(20, 64),
        app.rows.saturating_sub(8).clamp(8, 28),
    )
}

/// Lines the list shows: the body less tabs, search, rule and footer.
fn list_h(app: &App) -> usize {
    usize::from(body_size(app).1).saturating_sub(4).max(1)
}

#[derive(Clone)]
enum Ln {
    Title(String),
    Key(String, String),
    Blank,
}

fn lines(st: &State) -> Vec<Ln> {
    let all = match st.tab {
        Tab::Do => &st.how,
        Tab::Keys => &st.keys,
    };
    let mut out = vec![];
    for s in filter(all.clone(), &st.query) {
        if !out.is_empty() {
            out.push(Ln::Blank);
        }
        out.push(Ln::Title(s.title));
        out.extend(s.hints.into_iter().map(|h| Ln::Key(h.keys, h.label)));
    }
    out
}

fn max_off(app: &App) -> usize {
    lines(&app.lu.help).len().saturating_sub(list_h(app))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let page = list_h(app) as i32;
    match m {
        Msg::Type(s) => {
            if type_text(&mut app.lu.help.query, &s) {
                app.lu.help.off = 0;
            }
        }
        Msg::Back => {
            app.lu.help.query.pop();
            app.lu.help.off = 0;
        }
        Msg::ClearQuery => {
            app.lu.help.query.clear();
            app.lu.help.off = 0;
        }
        Msg::Page(d) => step(app, d * page),
        Msg::Line(d) => step(app, d),
        Msg::HowDo => {
            app.lu.help.tab = Tab::Do;
            app.lu.help.query.clear();
            app.lu.help.off = 0;
        }
        Msg::NextTab => match app.lu.help.tab {
            Tab::Keys => {
                app.lu.help.tab = Tab::Do;
                app.lu.help.off = 0;
            }
            Tab::Do => swap(app, Layer::Capabilities, fx),
        },
        Msg::ToKeys => swap(app, Layer::Help, fx),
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
    }
}

fn step(app: &mut App, d: i32) {
    let max = max_off(app) as i32;
    app.lu.help.off = (app.lu.help.off as i32 + d).clamp(0, max) as usize;
}

/// Replaces the top layer by `l` (Help and Capabilities are tabs of one overlay).
fn swap(app: &mut App, l: Layer, fx: &mut Fx) {
    app.layers.pop();
    app.rt(RtMsg::OpenLayer(l), fx);
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

fn lay(m: Msg) -> Option<RootMsg> {
    Some(RootMsg::Layer(LayerMsg::Help(m)))
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    if app.layers.last() == Some(&Layer::Capabilities) {
        return capabilities::key(app, k);
    }
    let st = &app.lu.help;
    match k.code {
        KeyCode::F(1) => lay(Msg::HowDo),
        KeyCode::PageDown => lay(Msg::Page(1)),
        KeyCode::PageUp => lay(Msg::Page(-1)),
        KeyCode::Down => lay(Msg::Line(1)),
        KeyCode::Up => lay(Msg::Line(-1)),
        KeyCode::Tab | KeyCode::BackTab => lay(Msg::NextTab),
        KeyCode::Backspace => lay(Msg::Back),
        KeyCode::Esc if plain(k) && !st.query.is_empty() => lay(Msg::ClearQuery),
        // `?` again closes (a `?` typed into the search is rarely wanted).
        KeyCode::Char('?') if st.query.is_empty() && plain(k) => {
            Some(RootMsg::Rt(RtMsg::CloseLayer))
        }
        KeyCode::Char(c) if plain(k) => lay(Msg::Type(c.to_string())),
        _ => None,
    }
}

pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    if app.layers.last() == Some(&Layer::Capabilities) {
        return capabilities::paste(app, s);
    }
    let s: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_QUERY)
        .collect();
    (!s.is_empty()).then_some(RootMsg::Layer(LayerMsg::Help(Msg::Type(s))))
}

// ---- drawing -------------------------------------------------------------------------

/// One painted line: segments with a role each, and whether the row is selected.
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
    let mut v = vec![];
    for t in stage_tabs(active) {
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

/// The overlay frame. Like `ui::modal`, but `Esc` and `Tab` are this layer's (clear the
/// search, next tab) instead of the modal's close and focus-next.
pub(crate) fn frame(
    title: &str,
    app: &App,
    rows: Vec<Row>,
    esc: RootMsg,
    tab: RootMsg,
) -> Node<RootMsg> {
    let (w, h) = body_size(app);
    col(
        "border rounded bg-surface2 px-1",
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
            KeyCode::Esc => Some(esc.clone()),
            KeyCode::Tab => Some(tab.clone()),
            _ => None,
        }
    })
}

pub fn view(app: &App) -> Node<RootMsg> {
    let st = &app.lu.help;
    let (w, _) = body_size(app);
    let w = usize::from(w);
    let h = list_h(app);
    let all = lines(st);
    let off = st.off.min(all.len().saturating_sub(h));
    let tab = if st.tab == Tab::Do {
        HelpTab::Do
    } else {
        HelpTab::Keys
    };
    let mut rows = vec![tab_row(tab)];
    let q = if st.query.is_empty() {
        seg("type to search", Role::Muted)
    } else {
        seg(format!("{}▏", st.query), Role::Fg)
    };
    rows.push(row(vec![seg("Search: ", Role::Muted), q]));
    rows.push(row(vec![seg("─".repeat(w), Role::Border)]));
    if all.is_empty() {
        rows.push(row(vec![seg(
            format!("no shortcut matches '{}'", st.query.trim()),
            Role::Muted,
        )]));
    }
    for l in all.iter().skip(off).take(h) {
        rows.push(match l {
            Ln::Title(t) => row(vec![seg(t.clone(), Role::Accent)]),
            Ln::Key(k, l) => row(vec![
                seg(format!("  {:<KEYS_W$}", clip(k, KEYS_W - 1)), Role::Info),
                seg(clip(l, w.saturating_sub(KEYS_W + 3)), Role::Fg),
            ]),
            Ln::Blank => blank(),
        });
    }
    while rows.len() < h + 3 {
        rows.push(blank());
    }
    let pages = all.len().div_ceil(h).max(1);
    let page = off / h + 1;
    let hint = if st.query.is_empty() {
        "PgUp PgDn page · Tab next tab · Esc close"
    } else {
        "PgUp PgDn page · Tab next tab · Esc clear search"
    };
    rows.push(row(vec![
        seg(format!("page {page}/{pages}  "), Role::Muted),
        seg(clip(hint, w.saturating_sub(12)), Role::Muted),
    ]));
    let esc = if st.query.is_empty() {
        RootMsg::Rt(RtMsg::CloseLayer)
    } else {
        RootMsg::Layer(LayerMsg::Help(Msg::ClearQuery))
    };
    frame(
        "Help",
        app,
        rows,
        esc,
        RootMsg::Layer(LayerMsg::Help(Msg::NextTab)),
    )
}
