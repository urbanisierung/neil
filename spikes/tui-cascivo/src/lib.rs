//! Spike: what Neil needs on top of cascivo-tui 0.2.1.
//!
//! * [`VList`]: a windowed list leaf over shared rows (cascivo's `list` takes a fresh
//!   `Vec<String>` per `view`).
//! * [`TermPane`]: a `neil-vt` screen painted straight into the ratatui buffer.
//! * [`Hits`] + [`Loop`]: Neil's own event loop on cascivo's public parts (`layout::render`,
//!   `keys::dispatch`, `Focus`), with mouse, paste and an external message channel.
//!   cascivo's `Runtime` ignores every event that is not a key press or a resize.
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use cascivo_tui::prelude::*;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Color, Modifier, Style};
use termgrid::{Color as VtColor, VtEngine};

pub const COLS: u16 = 200;
pub const ROWS: u16 = 60;

/// One demo row (demo data only).
pub struct Item {
    pub title: String,
    pub repo: String,
    pub state: &'static str,
    pub age: String,
}

pub fn demo_items(n: usize) -> Arc<Vec<Item>> {
    const STATES: [&str; 4] = ["running", "waiting", "done", "failed"];
    Arc::new(
        (0..n)
            .map(|i| Item {
                title: format!("demo session {i:05}: refactor module {}", i % 97),
                repo: format!("demo/repo-{}", i % 13),
                state: STATES[i % 4],
                age: format!("{}m", i % 600),
            })
            .collect(),
    )
}

// ---------------------------------------------------------------- hit map

/// What a screen region means to the mouse.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Row(usize),
    ListArea,
    Term,
    Side(usize),
}

/// Regions recorded by Neil's widgets while they render; read by the loop on a mouse event.
/// Later entries are on top.
#[derive(Clone, Default)]
pub struct Hits(Rc<RefCell<Vec<(Rect, Target)>>>);

impl Hits {
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }
    pub fn push(&self, r: Rect, t: Target) {
        self.0.borrow_mut().push((r, t));
    }
    pub fn at(&self, x: u16, y: u16) -> Option<Target> {
        let p = ratatui::layout::Position::new(x, y);
        self.0
            .borrow()
            .iter()
            .rev()
            .find(|(r, _)| r.contains(p))
            .map(|(_, t)| t.clone())
    }
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

// ---------------------------------------------------------------- messages / model

#[derive(Clone, Debug, PartialEq)]
pub enum Msg {
    Select(usize),
    Scroll(i32),
    SideSel(usize),
    ToggleTerm,
    Feed, // external: PTY bytes arrived (demo workload)
    Paste(String),
    Quit,
}

/// Which list implementation the view uses.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ListKind {
    Cascivo,
    Virtual,
}

pub struct Model {
    pub items: Arc<Vec<Item>>,
    pub selected: usize,
    pub top: Rc<std::cell::Cell<usize>>,
    /// Set when the selection moved: the next render scrolls it into view (a wheel scroll
    /// must not be undone by the selection).
    pub follow: Rc<std::cell::Cell<bool>>,
    pub scroll: Scroll,
    pub side: usize,
    pub kind: ListKind,
    pub term: Option<Rc<RefCell<termgrid::Workload>>>,
    pub show_term: bool,
    pub hits: Hits,
    pub pasted: usize,
}

impl Model {
    pub fn new(n: usize, kind: ListKind) -> Self {
        Self {
            items: demo_items(n),
            selected: 0,
            top: Rc::default(),
            follow: Rc::default(),
            scroll: Scroll::default(),
            side: 0,
            kind,
            term: None,
            show_term: false,
            hits: Hits::default(),
            pasted: 0,
        }
    }
    pub fn with_term(mut self) -> Self {
        let mut w = termgrid::Workload::new();
        w.vt.resize(termgrid::Size {
            rows: ROWS - 4,
            cols: COLS - 32,
        });
        self.term = Some(Rc::new(RefCell::new(w)));
        self.show_term = true;
        self
    }
}

impl App for Model {
    type Msg = Msg;
    fn update(&mut self, msg: Msg) -> Cmd<Msg> {
        match msg {
            Msg::Select(i) => {
                self.selected = i.min(self.items.len().saturating_sub(1));
                self.follow.set(true);
            }
            Msg::Scroll(d) => {
                let max = self.items.len().saturating_sub(1);
                let t = self.top.get().saturating_add_signed(d as isize).min(max);
                self.top.set(t);
            }
            Msg::SideSel(i) => self.side = i,
            Msg::ToggleTerm => self.show_term = !self.show_term,
            Msg::Feed => {
                if let Some(t) = &self.term {
                    t.borrow_mut().step();
                }
            }
            Msg::Paste(s) => self.pasted += s.len(),
            Msg::Quit => return Cmd::Quit,
        }
        Cmd::None
    }
    fn view(&self) -> Node<Msg> {
        let side: Vec<String> = (0..40).map(|i| format!("demo project {i}")).collect();
        let sidebar = col(
            "w-30 border",
            [
                heading("Projects"),
                Node::from(list(side, self.side, Msg::SideSel))
                    .id("side")
                    .class("grow"),
            ],
        );
        let main: Node<Msg> = if self.show_term && self.term.is_some() {
            let t = self.term.clone().expect("checked");
            Node::leaf(
                "grow",
                TermPane {
                    vt: t,
                    hits: self.hits.clone(),
                },
            )
            .id("term")
        } else {
            match self.kind {
                ListKind::Cascivo => {
                    let rows: Vec<String> = self
                        .items
                        .iter()
                        .map(|r| format!("{}  {}  {}  {}", r.state, r.title, r.repo, r.age))
                        .collect();
                    list(rows, self.selected, Msg::Select)
                        .scroll(&self.scroll)
                        .class("grow")
                        .id("list")
                }
                ListKind::Virtual => Node::leaf(
                    "grow",
                    VList {
                        items: self.items.clone(),
                        selected: self.selected,
                        top: self.top.clone(),
                        follow: self.follow.clone(),
                        hits: self.hits.clone(),
                    },
                )
                .id("list"),
            }
        };
        let detail = col(
            "w-50 border p-1 gap-1",
            [
                heading("Detail"),
                text(
                    self.items
                        .get(self.selected)
                        .map_or(String::new(), |r| r.title.clone()),
                )
                .into(),
                text("demo/repo · branch demo/topic · 3 files changed")
                    .muted()
                    .into(),
                progress(0.42, "context"),
                sparkline(&[1, 4, 2, 8, 5, 7, 3, 6, 2, 9, 4, 4]),
            ],
        );
        col(
            "",
            [
                tabs(&["Now", "Projects", "PRs", "Slack", "Workflows"], 0, |_| {
                    Msg::ToggleTerm
                }),
                row("grow", [sidebar, col("grow border", [main]), detail]),
                statusbar(format!("{} rows", self.items.len()), "demo"),
            ],
        )
    }
    fn keys(&self) -> Keymap<Msg> {
        Keymap::new()
            .bind("q", "quit", Msg::Quit)
            .bind("t", "terminal", Msg::ToggleTerm)
    }
}

// ---------------------------------------------------------------- VList

/// A windowed list: draws only the visible rows of shared data; O(viewport) per frame.
pub struct VList {
    pub items: Arc<Vec<Item>>,
    pub selected: usize,
    pub top: Rc<std::cell::Cell<usize>>,
    pub follow: Rc<std::cell::Cell<bool>>,
    pub hits: Hits,
}

impl Widget<Msg> for VList {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let rows = usize::from(area.height);
        let len = self.items.len();
        let mut top = self.top.get().min(len.saturating_sub(rows));
        if self.follow.replace(false) {
            if self.selected < top {
                top = self.selected;
            } else if self.selected >= top + rows {
                top = self.selected + 1 - rows;
            }
        }
        self.top.set(top);
        self.hits.push(area, Target::ListArea);
        let base = cx.style();
        let muted = base.fg(cx.theme.color(Role::Muted));
        for (y, i) in (top..len.min(top + rows)).enumerate() {
            let Some(it) = self.items.get(i) else { break };
            let y = area.y + y as u16;
            let line = Rect::new(area.x, y, area.width, 1);
            let st = if i == self.selected {
                let s = base
                    .bg(cx.theme.color(Role::Selection))
                    .add_modifier(Modifier::BOLD);
                buf.set_style(line, s);
                s
            } else {
                base
            };
            let w = usize::from(area.width);
            let state_fg = match it.state {
                "running" => Role::Success,
                "failed" => Role::Danger,
                "waiting" => Role::Warning,
                _ => Role::Muted,
            };
            buf.set_stringn(area.x, y, it.state, 8, st.fg(cx.theme.color(state_fg)));
            buf.set_stringn(area.x + 9, y, &it.title, w.saturating_sub(9 + 24), st);
            if w > 40 {
                let x = area.x + area.width - 23;
                buf.set_stringn(
                    x,
                    y,
                    &it.repo,
                    16,
                    if i == self.selected { st } else { muted },
                );
                buf.set_stringn(
                    x + 17,
                    y,
                    &it.age,
                    6,
                    if i == self.selected { st } else { muted },
                );
            }
            self.hits.push(line, Target::Row(i));
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<Msg> {
        let last = self.items.len().saturating_sub(1);
        let s = self.selected;
        Some(Msg::Select(match key.code {
            KeyCode::Char('j') | KeyCode::Down => (s + 1).min(last),
            KeyCode::Char('k') | KeyCode::Up => s.saturating_sub(1),
            KeyCode::PageDown => (s + 20).min(last),
            KeyCode::PageUp => s.saturating_sub(20),
            KeyCode::Char('G') | KeyCode::End => last,
            KeyCode::Char('g') | KeyCode::Home => 0,
            _ => return None,
        }))
    }
}

// ---------------------------------------------------------------- TermPane

fn vt_color(c: VtColor) -> Option<Color> {
    match c {
        VtColor::Default => None,
        VtColor::Idx(i) => Some(Color::Indexed(i)),
        VtColor::Rgb(r, g, b) => Some(Color::Rgb(r, g, b)),
    }
}

/// Paints a `neil-vt` screen cell by cell into the buffer. ratatui's diff then sends only the
/// cells that changed since the last frame, so no damage tracking is needed here.
pub struct TermPane {
    pub vt: Rc<RefCell<termgrid::Workload>>,
    pub hits: Hits,
}

impl Widget<Msg> for TermPane {
    fn render(&self, area: Rect, buf: &mut Buffer, _: &RenderCx<'_>) {
        self.hits.push(area, Target::Term);
        let w = self.vt.borrow();
        let vt = &w.vt;
        let size = vt.size();
        for r in 0..size.rows.min(area.height) {
            let y = area.y + r;
            vt.for_row_cells(r, &mut |c, cell| {
                if c >= area.width {
                    return;
                }
                let Some(out) = buf.cell_mut((area.x + c, y)) else {
                    return;
                };
                let mut st = Style::new();
                if let Some(fg) = vt_color(cell.fg) {
                    st = st.fg(fg);
                }
                if let Some(bg) = vt_color(cell.bg) {
                    st = st.bg(bg);
                }
                let mut m = Modifier::empty();
                m.set(Modifier::BOLD, cell.bold);
                m.set(Modifier::ITALIC, cell.italic);
                m.set(Modifier::UNDERLINED, cell.underline);
                m.set(Modifier::REVERSED, cell.inverse);
                out.set_symbol(if cell.ch.is_empty() { " " } else { cell.ch });
                out.set_style(st.add_modifier(m));
            });
        }
    }
    fn focusable(&self) -> bool {
        true
    }
}

// ---------------------------------------------------------------- Neil's own loop core

/// Neil-owned replacement for cascivo's `Runtime`: one `view` per state change (kept between
/// the draw and the next event), mouse and paste routing, external messages via [`Loop::msg`].
pub struct Loop {
    pub app: Model,
    pub theme: Theme,
    pub focus: Focus,
    ring: Vec<(String, Rect)>,
    view: Option<Node<Msg>>,
    pub quit: bool,
    pub views_built: u64,
}

impl Loop {
    pub fn new(app: Model) -> Self {
        Self {
            app,
            theme: Theme::default(),
            focus: Focus::default(),
            ring: Vec::new(),
            view: None,
            quit: false,
            views_built: 0,
        }
    }
    /// Applies one message; the cached view is dropped (state changed).
    pub fn msg(&mut self, m: Msg) {
        if matches!(self.app.update(m), Cmd::Quit) {
            self.quit = true;
        }
        self.view = None;
    }
    fn view(&mut self) -> &Node<Msg> {
        if self.view.is_none() {
            self.views_built += 1;
            self.view = Some(self.app.view());
        }
        self.view.as_ref().expect("just set")
    }
    /// Feeds one terminal event; returns whether to redraw.
    pub fn event(&mut self, ev: Event) -> bool {
        match ev {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let keymap = self.app.keys();
                let focused = self.focus.current().map(str::to_owned);
                let view = self.view();
                let node = focused.as_deref().and_then(|id| view.find(id));
                let d = dispatch(&k, view.active_modal(), node, &keymap);
                let ids: Vec<String> = self.ring.iter().map(|(i, _)| i.clone()).collect();
                match d {
                    Dispatch::Msg(m) => self.msg(m),
                    Dispatch::FocusNext => {
                        self.focus.next(&ids);
                    }
                    Dispatch::FocusPrev => {
                        self.focus.prev(&ids);
                    }
                    Dispatch::Unhandled => return false,
                }
                true
            }
            Event::Mouse(m) => self.mouse(m),
            Event::Paste(s) => {
                self.msg(Msg::Paste(s));
                true
            }
            Event::Resize(..) => true,
            _ => false,
        }
    }
    fn mouse(&mut self, m: MouseEvent) -> bool {
        let pos = ratatui::layout::Position::new(m.column, m.row);
        let target = self.app.hits.at(m.column, m.row);
        match m.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                // click-to-focus for any id'd node (cascivo built-ins included): innermost rect
                if let Some((id, _)) = self
                    .ring
                    .iter()
                    .filter(|(_, r)| r.contains(pos))
                    .min_by_key(|(_, r)| r.area())
                {
                    self.focus.set(id);
                }
                match target {
                    Some(Target::Row(i)) => self.msg(Msg::Select(i)),
                    Some(Target::Side(i)) => self.msg(Msg::SideSel(i)),
                    _ => {}
                }
                true
            }
            MouseEventKind::ScrollDown | MouseEventKind::ScrollUp => {
                if matches!(target, Some(Target::Row(_) | Target::ListArea)) {
                    let d = if m.kind == MouseEventKind::ScrollDown {
                        3
                    } else {
                        -3
                    };
                    self.msg(Msg::Scroll(d));
                    return true;
                }
                false
            }
            _ => false, // moves/drags: not routed in the spike
        }
    }
    pub fn draw(&mut self, area: Rect, buf: &mut Buffer) {
        self.app.hits.clear();
        let theme = self.theme.clone();
        let focused = self.focus.current().map(str::to_owned);
        let view = self.view();
        let out = render(view, area, buf, &theme, focused.as_deref()).expect("classes valid");
        self.ring = out.focus;
        let ids: Vec<String> = self.ring.iter().map(|(i, _)| i.clone()).collect();
        self.focus.sync(&ids);
    }
}

/// The same screen with plain ratatui and no view tree (floor for the comparison).
pub fn raw_draw(items: &[Item], selected: usize, top: usize, area: Rect, buf: &mut Buffer) {
    use ratatui::layout::{Constraint, Layout};
    use ratatui::widgets::{Block, Widget as _};
    let [tabs, body, status] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Fill(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let [side, main, detail] = Layout::horizontal([
        Constraint::Length(30),
        Constraint::Fill(1),
        Constraint::Length(50),
    ])
    .areas(body);
    buf.set_string(
        tabs.x,
        tabs.y,
        " Now   Projects   PRs   Slack   Workflows",
        Style::new(),
    );
    for (a, t) in [(side, "Projects"), (main, ""), (detail, "Detail")] {
        Block::bordered().title(t).render(a, buf);
    }
    for i in 0..40u16.min(side.height.saturating_sub(2)) {
        buf.set_string(
            side.x + 1,
            side.y + 1 + i,
            format!("  demo project {i}"),
            Style::new(),
        );
    }
    let inner = Rect::new(main.x + 1, main.y + 1, main.width - 2, main.height - 2);
    for (y, i) in (top..items.len().min(top + usize::from(inner.height))).enumerate() {
        let it = &items[i];
        let y = inner.y + y as u16;
        let st = if i == selected {
            Style::new().bg(Color::DarkGray)
        } else {
            Style::new()
        };
        buf.set_style(Rect::new(inner.x, y, inner.width, 1), st);
        buf.set_stringn(inner.x, y, it.state, 8, st);
        buf.set_stringn(
            inner.x + 9,
            y,
            &it.title,
            usize::from(inner.width).saturating_sub(33),
            st,
        );
        buf.set_stringn(inner.x + inner.width - 23, y, &it.repo, 16, st);
        buf.set_stringn(inner.x + inner.width - 6, y, &it.age, 6, st);
    }
    buf.set_string(
        status.x,
        status.y,
        format!("{} rows", items.len()),
        Style::new(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::KeyModifiers;

    fn mouse(kind: MouseEventKind, x: u16, y: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        })
    }
    fn drawn(l: &mut Loop) -> Buffer {
        let area = Rect::new(0, 0, COLS, ROWS);
        let mut buf = Buffer::empty(area);
        l.draw(area, &mut buf);
        buf
    }
    fn row_text(b: &Buffer, y: u16) -> String {
        (0..COLS).map(|x| b[(x, y)].symbol().to_owned()).collect()
    }

    #[test]
    fn click_selects_row_and_focuses_list() {
        let mut l = Loop::new(Model::new(10_000, ListKind::Virtual));
        drawn(&mut l);
        // list inner area starts at x=31,y=2 (tabs row, border); row 5 is y=7
        assert!(l.event(mouse(MouseEventKind::Down(MouseButton::Left), 60, 7)));
        assert_eq!(l.app.selected, 5);
        assert_eq!(l.focus.current(), Some("list"));
        let b = drawn(&mut l);
        assert!(row_text(&b, 7).contains("demo session 00005"));
    }

    #[test]
    fn click_focuses_a_cascivo_builtin_by_its_layout_rect() {
        let mut l = Loop::new(Model::new(100, ListKind::Virtual));
        drawn(&mut l);
        l.event(mouse(MouseEventKind::Down(MouseButton::Left), 60, 7));
        assert_eq!(l.focus.current(), Some("list"));
        l.event(mouse(MouseEventKind::Down(MouseButton::Left), 5, 10));
        assert_eq!(l.focus.current(), Some("side"));
    }

    #[test]
    fn wheel_scrolls_without_moving_selection() {
        let mut l = Loop::new(Model::new(10_000, ListKind::Virtual));
        drawn(&mut l);
        for _ in 0..4 {
            l.event(mouse(MouseEventKind::ScrollDown, 60, 20));
        }
        let b = drawn(&mut l);
        assert_eq!(l.app.selected, 0);
        assert!(row_text(&b, 2).contains("demo session 00012"));
        // wheel over the sidebar does nothing to the list
        assert!(!l.event(mouse(MouseEventKind::ScrollDown, 5, 20)));
    }

    #[test]
    fn keys_reach_the_focused_vlist_and_view_is_built_once_per_change() {
        let mut l = Loop::new(Model::new(10_000, ListKind::Virtual));
        drawn(&mut l);
        l.focus.set("list");
        let before = l.views_built;
        let j = Event::Key(KeyEvent::new(KeyCode::Char('j'), KeyModifiers::NONE));
        for _ in 0..10 {
            l.event(j.clone());
            drawn(&mut l);
        }
        assert_eq!(l.app.selected, 10);
        assert_eq!(l.views_built - before, 10);
    }

    #[test]
    fn paste_and_external_messages_arrive() {
        let mut l = Loop::new(Model::new(10, ListKind::Virtual).with_term());
        l.event(Event::Paste("demo prompt".into()));
        assert_eq!(l.app.pasted, 11);
        let g0 = l.app.term.as_ref().unwrap().borrow().vt.generation();
        l.msg(Msg::Feed);
        assert_ne!(l.app.term.as_ref().unwrap().borrow().vt.generation(), g0);
        let b = drawn(&mut l);
        assert!(!row_text(&b, 5).trim().is_empty());
        assert_eq!(l.app.hits.at(100, 30), Some(Target::Term));
    }
}
