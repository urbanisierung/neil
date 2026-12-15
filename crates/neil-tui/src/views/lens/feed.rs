//! Feed lens. Phase 3 (3.5).
//!
//! This file also holds [`Hub`], the one terminal rendering of a hub view that the Feed, Ledger
//! and Diary lenses share: it keeps a `neil_ui` `UiState` (rows, detail, footer, filter, keys
//! and charts all come from `neil_ui::views`, as the GUI's), turns keys into actions through the
//! default keymap, and paints list, detail, charts and footer in one leaf.
//!
//! Loading is the app's job (a job off the loop thread sends [`Msg::Loaded`]). Commands the
//! shared reducers ask for are not run here; only the reload request is kept ([`Hub::reload`]).

use super::artifacts::Job;
use crate::rt::cursor::{self, Shape};
use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::chart::CellChart;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, RenderCx, Role, Widget, col};
use crate::{App, Msg as RootMsg};
use neil_ui::keymap::{ChordFocus, ChordOutcome, ChordScope, KeyChord, Keymap};
use neil_ui::model::UiState;
use neil_ui::registry::ViewId;
use neil_ui::views::{DetailLine, LineStyle, Screen, ViewData};
use neil_ui::{Action, Cmd, Mode, ReduceCtx};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Paragraph, Widget as _, Wrap};
use std::rc::Rc;
use std::sync::Arc;

pub use neil_ui::views::feed::Data;

/// The focus and hit id of the Feed list.
pub const ID: &str = "lens.feed";

/// Messages of this lens.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Fresh data from a job.
    Loaded(Arc<Data>),
    Key(KeyEvent),
    /// A click on visible row `i`.
    Click(usize),
    /// Wheel: rows, positive down; the selection stays.
    Scroll(i32),
}

/// The lens's state, kept in the app (`App::lenses`).
#[derive(Debug)]
pub struct State(pub Hub);

impl Default for State {
    fn default() -> Self {
        Self(Hub::new(ViewId::Feed, ops()))
    }
}

/// Feed's own functions only: the hub does not link the other views' reducers.
fn ops() -> Ops {
    use neil_ui::views::feed as v;
    Ops {
        screen: |ui, km| {
            let p = (v::rows(ui), v::title(ui), v::lines(ui), v::inspector(ui));
            let p = (
                p.0,
                p.1,
                p.2,
                p.3,
                v::empty(ui, km),
                v::error(ui),
                v::footer(ui, km),
            );
            neil_ui::views::screen_from(ui, ViewId::Feed, p)
        },
        reduce: v::reduce,
        edit: v::edit_key,
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let h = &mut app.lenses.feed.0;
    match m {
        Msg::Loaded(d) => h.load(ViewData::Feed((*d).clone())),
        Msg::Key(k) => {
            h.key(&k);
            dispatch(app, |l| &mut l.feed.0);
        }
        Msg::Click(i) => h.click(i),
        Msg::Scroll(d) => h.list.scroll(d),
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    app.lenses
        .feed
        .0
        .view(ID, |k| RootMsg::Lens(super::Msg::Feed(Msg::Key(k))))
}

/// Maps a mouse event on the Feed list to a message (the app's `mouse` calls it).
pub fn mouse(ev: &MouseIn) -> Option<Msg> {
    mouse_of(ID, ev, Msg::Click, Msg::Scroll)
}

/// Click on a row / wheel over the list `id`.
pub fn mouse_of<M>(
    id: &str,
    ev: &MouseIn,
    click: fn(usize) -> M,
    scroll: fn(i32) -> M,
) -> Option<M> {
    let t = ev.target.as_ref().filter(|t| t.id == id)?;
    match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) => Some(click(i)),
        (MouseAct::Wheel(n), _) => Some(scroll(i32::from(*n) * 3)),
        _ => None,
    }
}

/// One view's functions: what [`Hub`] calls instead of the `neil_ui` dispatch over all views.
#[derive(Clone, Copy)]
pub struct Ops {
    pub screen: fn(&UiState, &Keymap) -> Screen,
    pub reduce: fn(&mut UiState, &Action, &ReduceCtx) -> Option<Vec<Cmd>>,
    pub edit: fn(&mut UiState, &KeyChord, Option<&str>) -> bool,
}

impl std::fmt::Debug for Ops {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Ops")
    }
}

/// One hub view's state and its terminal rendering.
#[derive(Debug)]
pub struct Hub {
    ui: Box<UiState>,
    km: Keymap,
    cfg: neil_core::config::Config,
    view: ViewId,
    ops: Ops,
    scr: Rc<Screen>,
    sel: usize,
    pub list: Rc<ListState>,
    /// A reducer asked for a reload (`r`): the app's loader runs it, then clears this.
    pub reload: bool,
    /// The other commands the last key asked for ([`dispatch`] runs them).
    cmds: Vec<Cmd>,
}

/// Runs what the last key of a hub lens asked for through the app's jobs: the reload, and
/// the writes the hooks have (read mark, subscription pause, diary writes, open a PR, copy).
/// Commands without a hook here (`OpenMemory`, ...) are dropped. With no spawner nothing is
/// sent and the reload request stays.
pub fn dispatch(app: &mut App, hub: fn(&mut super::Lenses) -> &mut Hub) {
    let io = app.lenses.io.clone();
    let h = hub(&mut app.lenses);
    if h.reload && io.send(Job::Hub(h.view)) {
        h.reload = false;
    }
    for c in std::mem::take(&mut h.cmds) {
        io.send(match c {
            Cmd::HubKv(k, v) => Job::Kv(k, v),
            Cmd::SubPause(id, p) => Job::SubPause(id, p),
            Cmd::Diary(d) => Job::Diary(d, h.view),
            Cmd::OpenPr(l) => Job::OpenPr(l),
            Cmd::CopyText(t) => Job::Copy(t),
            _ => continue,
        });
    }
}

struct Scope<'a> {
    km: &'a Keymap,
    mode: &'a Mode,
    view: ViewId,
}

impl ChordScope for Scope<'_> {
    fn is_bound(&self, c: &KeyChord) -> bool {
        self.km.resolve_for(c, self.mode, self.view).is_some()
    }
    fn focus(&self) -> ChordFocus {
        match self.mode {
            Mode::ViewEdit => ChordFocus::TextField,
            _ => ChordFocus::Object,
        }
    }
}

impl Hub {
    /// Whether the filter field has the keyboard (typing, not acting).
    pub fn editing(&self) -> bool {
        matches!(self.ui.mode, Mode::ViewEdit)
    }

    pub fn new(view: ViewId, ops: Ops) -> Self {
        let mut ui = Box::<UiState>::default();
        ui.view = view;
        let km = Keymap::defaults();
        Self {
            scr: Rc::new((ops.screen)(&ui, &km)),
            ops,
            ui,
            km,
            cfg: Default::default(),
            view,
            sel: 0,
            list: ListState::new(),
            reload: false,
            cmds: Vec::new(),
        }
    }

    fn refresh(&mut self) {
        self.scr = Rc::new((self.ops.screen)(&self.ui, &self.km));
        self.sel = self.scr.rows.iter().position(|r| r.selected).unwrap_or(0);
        self.list.follow();
    }

    /// Fresh data; the selection, filter and folds stay.
    pub fn load(&mut self, d: ViewData) {
        self.ui.hub.set(d);
        self.refresh();
    }

    pub fn click(&mut self, i: usize) {
        let l = neil_ui::views::list_mut(&mut self.ui, self.view);
        (l.sel, l.insp_top) = (i, 0);
        self.refresh();
    }

    /// The screen as the GUI would show it (tests read rows and detail from it).
    pub fn screen(&self) -> &Screen {
        &self.scr
    }

    fn edit(&mut self, c: &KeyChord, typed: Option<&str>) {
        if (self.ops.edit)(&mut self.ui, c, typed) {
            self.ui.mode = Mode::Normal;
        }
    }

    /// A key: the filter field takes it while in edit, else the keymap's action of this view.
    pub fn key(&mut self, ev: &KeyEvent) {
        let editing = matches!(self.ui.mode, Mode::ViewEdit);
        let scope = Scope {
            km: &self.km,
            mode: &self.ui.mode,
            view: self.view,
        };
        let out = crate::rt::input::chord_of(ev, &scope);
        match out {
            ChordOutcome::Chord(c) if editing => {
                self.edit(&c, None);
            }
            ChordOutcome::Text(t) if editing => {
                self.edit(&KeyChord::plain(&t), Some(&t));
            }
            ChordOutcome::Chord(c) => {
                if let Some(a) = self.km.resolve_for(&c, &self.ui.mode, self.view) {
                    let ctx = ReduceCtx {
                        cfg: &self.cfg,
                        guard: &|_| None,
                        has_decision: &|_| false,
                        view: &|_| None,
                        screen: &|_| None,
                        now: 0,
                    };
                    let cmds = (self.ops.reduce)(&mut self.ui, &a, &ctx);
                    for c in cmds.into_iter().flatten() {
                        match c {
                            Cmd::ReloadView(_) => self.reload = true,
                            c => self.cmds.push(c),
                        }
                    }
                }
            }
            _ => return,
        }
        self.refresh();
    }

    /// The lens's node: one focusable leaf in a bordered column.
    pub fn view<M: 'static>(&self, id: &'static str, key: fn(KeyEvent) -> M) -> Node<M> {
        let pane = Pane {
            id,
            scr: self.scr.clone(),
            sel: self.sel,
            list: self.list.clone(),
            key,
        };
        col("grow border", [Node::leaf("grow", pane).id(id)]).title(self.scr.label)
    }
}

struct Pane<M> {
    id: &'static str,
    scr: Rc<Screen>,
    sel: usize,
    list: Rc<ListState>,
    key: fn(KeyEvent) -> M,
}

fn put(buf: &mut Buffer, a: Rect, dy: u16, s: &str, st: ratatui::style::Style) {
    if dy < a.height {
        buf.set_stringn(a.x, a.y + dy, s, usize::from(a.width), st);
    }
}

fn width(s: &str) -> u16 {
    Span::raw(s).width() as u16
}

impl<M> Widget<M> for Pane<M> {
    fn render(&self, a: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let s = &*self.scr;
        let role = |r: Role| cx.style().fg(cx.theme.color(r));
        let (muted, bold) = (role(Role::Muted), cx.style().add_modifier(Modifier::BOLD));
        let hints: Vec<Span> = s
            .footer
            .iter()
            .flat_map(|h| {
                [
                    Span::styled(h.keys.clone(), bold),
                    Span::styled(format!(" {}  ", h.label), muted),
                ]
            })
            .collect();
        let body = Rect::new(a.x, a.y, a.width, a.height.saturating_sub(1));
        Line::from(hints).render(Rect::new(a.x, a.y + body.height, a.width, 1), buf);
        let wide = a.width >= 100;
        let (list, detail) = if wide {
            let lw = (a.width * 11 / 20).clamp(40, 90);
            let x = a.x + lw + 1;
            for y in 0..body.height {
                put(
                    buf,
                    Rect::new(a.x + lw, a.y, 1, body.height),
                    y,
                    "│",
                    role(Role::Border),
                );
            }
            (
                Rect::new(a.x, a.y, lw, body.height),
                Rect::new(x, a.y, a.width - lw - 1, body.height),
            )
        } else {
            let lh = (body.height * 9 / 20).max(3).min(body.height);
            put(
                buf,
                Rect::new(a.x, a.y + lh, a.width, 1),
                0,
                &"─".repeat(a.width.into()),
                role(Role::Border),
            );
            (
                Rect::new(a.x, a.y, a.width, lh),
                Rect::new(
                    a.x,
                    a.y + lh + 1,
                    a.width,
                    body.height.saturating_sub(lh + 1),
                ),
            )
        };
        self.list(list, buf, cx);
        self.detail(detail, buf, cx);
    }

    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }

    fn focusable(&self) -> bool {
        true
    }

    fn on_key(&self, k: &KeyEvent) -> Option<M> {
        let shell = matches!(k.code, KeyCode::Char('q' | '?' | '0'))
            && !self.scr.editing
            && !k.modifiers.contains(KeyModifiers::CONTROL);
        let owned = k
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::SUPER)
            || matches!(k.code, KeyCode::Tab | KeyCode::BackTab)
            || (k.modifiers.contains(KeyModifiers::CONTROL) && !self.scr.editing);
        // `Esc` with nothing to peel is the shell's (it leaves the lens).
        let idle = k.code == KeyCode::Esc
            && !self.scr.editing
            && self.scr.filter.is_none()
            && self.scr.prompt.is_none();
        (!shell && !owned && !idle).then(|| (self.key)(*k))
    }
}

impl<M> Pane<M> {
    fn list(&self, mut a: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let s = &*self.scr;
        let role = |r: Role| cx.style().fg(cx.theme.color(r));
        if let Some(e) = &s.error {
            put(buf, a, 0, e, role(Role::Warning));
            (a.y, a.height) = (a.y + 1, a.height.saturating_sub(1));
        }
        if let Some(f) = &s.filter {
            let line = format!("/ {}", f.text);
            if s.editing {
                let x = a.x + width(&line).min(a.width.saturating_sub(1));
                cursor::request(Position::new(x, a.y), Shape::Bar);
            }
            put(buf, a, 0, &line, role(Role::Accent));
            (a.y, a.height) = (a.y + 1, a.height.saturating_sub(1));
        }
        if a.height == 0 {
            return;
        }
        if let Some(e) = s.empty.as_ref().filter(|_| s.rows.is_empty()) {
            let bold = cx.style().add_modifier(Modifier::BOLD);
            put(buf, a, 0, &e.title, bold);
            put(buf, a, 1, &e.body, role(Role::Muted));
            for (i, h) in e.hints.iter().enumerate() {
                put(
                    buf,
                    a,
                    3 + i as u16,
                    &format!("{}  {}", h.keys, h.label),
                    role(Role::Muted),
                );
            }
            return;
        }
        let scr = self.scr.clone();
        let (muted, accent, info) = (role(Role::Muted), role(Role::Accent), role(Role::Info));
        let row = Rc::new(
            move |i: usize, l: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
                let rv = &scr.rows[i];
                let r = &rv.row;
                let base = cx.style();
                let dim = if sel { base } else { muted };
                let dw = width(&r.detail).min(l.width / 2);
                if dw > 0 {
                    b.set_stringn(l.x + l.width - dw - 1, l.y, &r.detail, usize::from(dw), dim);
                }
                let room = usize::from(l.width.saturating_sub(dw + 3));
                let (ind, text) = match (r.header, r.group.is_some()) {
                    (true, _) => (
                        0,
                        format!("{} {}", if rv.folded { '▸' } else { '▾' }, r.text),
                    ),
                    (false, true) => (2, r.text.clone()),
                    _ => (0, r.text.clone()),
                };
                let st = match (sel, r.header) {
                    (true, _) => base,
                    (false, true) => info.add_modifier(Modifier::BOLD),
                    _ => base,
                };
                let x = l.x + 1 + ind;
                b.set_stringn(x, l.y, &text, room.saturating_sub(usize::from(ind)), st);
                if !sel && text.starts_with('●') {
                    b.set_stringn(x, l.y, "●", 1, accent);
                }
            },
        );
        let n = s.rows.len();
        VList::new(
            self.id,
            n,
            self.sel,
            self.list.clone(),
            row,
            Rc::new(|_| ()),
        )
        .render(a, buf, cx);
    }

    fn detail(&self, mut a: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let s = &*self.scr;
        if a.width < 8 || a.height == 0 {
            return;
        }
        let role = |r: Role| cx.style().fg(cx.theme.color(r));
        if a.height >= 20 && !s.charts.is_empty() && a.width >= 36 {
            let n = s.charts.len().min(3).min(usize::from(a.width / 36));
            let w = a.width / n as u16;
            let y = a.y + a.height - 8;
            for (i, c) in s.charts.iter().take(n).enumerate() {
                let r = Rect::new(a.x + i as u16 * w, y, w.saturating_sub(1), 8);
                Widget::<M>::render(
                    &CellChart {
                        chart: Arc::new(c.clone()),
                    },
                    r,
                    buf,
                    cx,
                );
            }
            a.height -= 9;
        }
        let bold = cx.style().add_modifier(Modifier::BOLD);
        put(buf, a, 0, &s.title, bold);
        let mut lines: Vec<Line> = s.lines.iter().map(|l| line_of(l, cx)).collect();
        if !s.inspector.is_empty() {
            lines.push(Line::raw(""));
        }
        for (k, v) in &s.inspector {
            let mut v = v.as_str();
            let key = k.to_lowercase();
            if key == "event" || key == "sub" || key == "topic" {
                v = v.trim();
            }
            lines.push(Line::from(vec![
                Span::styled(format!("{k:<14} "), role(Role::Muted)),
                Span::raw(v.to_string()),
            ]));
        }
        let body = Rect::new(a.x, a.y + 1, a.width, a.height.saturating_sub(1));
        Paragraph::new(Text::from(lines))
            .wrap(Wrap { trim: false })
            .render(body, buf);
    }
}

fn line_of<'a>(l: &DetailLine, cx: &RenderCx<'_>) -> Line<'a> {
    let role = |r: Role| cx.style().fg(cx.theme.color(r));
    let ind = " ".repeat(usize::from(l.indent) * 2);
    let spans = match l.style {
        LineStyle::Title => vec![Span::styled(
            l.text.clone(),
            cx.style().add_modifier(Modifier::BOLD),
        )],
        LineStyle::Meta | LineStyle::Note => vec![Span::styled(l.text.clone(), role(Role::Muted))],
        LineStyle::Quote => vec![Span::styled(
            format!("▎ {}", l.text),
            role(Role::Accent).add_modifier(Modifier::ITALIC),
        )],
        LineStyle::Field => vec![
            Span::styled(format!("{:<14} ", l.label), role(Role::Muted)),
            Span::raw(l.text.clone()),
        ],
        LineStyle::Plain => vec![Span::raw(l.text.clone())],
    };
    Line::from([vec![Span::raw(ind)], spans].concat())
}
