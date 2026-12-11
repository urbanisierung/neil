//! The Stage (plan E5, 1.4): the pane frame. One to three panes side by side (the reducer's
//! `stage_vm.panes`, at most as many as its width class has room for), each in a box with
//! its head on the top border; the pane in focus has the accent box. The body of a pane is
//! the view of its kind (one `match` arm per lane, [`body`]). No pane: the stage without
//! an item (`neil_ui::stage::clear`).
//!
//! Mouse: a click in a pane out of the focus is `Click::Pane(i)` and nothing else; the
//! wheel goes to the pane under the pointer; the borders between panes drag (widths in
//! [`Local`], clamped by `ui::split`, kept across a terminal resize).

pub mod drive;
pub mod other;
pub mod pr;
pub mod read;
pub mod session;
pub mod triage;
pub mod watched;

use crate::rt::Fx;
use crate::rt::hits::{self, Target};
use crate::ui::{Node, RenderCx, Role, Text, Widget, col, render, split, text};
use crate::{App, Msg as RootMsg};
use neil_ui::rail::Mark;
use neil_ui::stage::{ObjectRef, StageKind, clear, panes, queue::ItemKind};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyEvent;
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Modifier, Style};
use std::cell::RefCell;
use std::rc::Rc;

/// The focus and hit id of the Stage.
pub const ID: &str = "stage";

/// Hit id of the head and of the whole of a pane out of the focus (item: the pane).
pub const PANE: &str = "pane";

/// Hit id of the border between pane `i` and `i + 1` (item: `i`), draggable.
pub const BORDER: &str = "pane.border";

/// No pane is dragged narrower than this many cells (inside its box).
pub const MIN_PANE_COLS: u16 = 20;

#[derive(Clone, Debug)]
pub enum Msg {
    /// One event for the stage reducer, at this time of its clock (unix ms).
    In(drive::In, i64),
    /// The clock's tick (`stage::next_clock`).
    Tick(i64),
    /// A board read, made off the loop.
    Read(std::sync::Arc<read::Read>),
    /// The report of a command, at this time.
    Done(drive::Done, i64),
    /// Wheel notches (positive down) over pane `i`.
    Wheel(usize, i32),
    /// The border right of pane `at` is dragged `dx` cells from where the drag started;
    /// `end`: released.
    Border {
        at: usize,
        dx: i32,
        end: bool,
    },
    Group(usize),
    ScrollGroups(i32),
    ToggleLeft,
    ToggleFacts,
    /// Run / config change / Neil item panes (3.4).
    Other(other::Msg),
    /// 3.3: the watch pane and its reply field.
    Watched(watched::Msg),
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    if drive::update(app, &m, fx) {
        forget_widths(app);
        return;
    }
    match m {
        Msg::In(..) | Msg::Tick(_) | Msg::Read(_) | Msg::Done(..) => {}
        Msg::Wheel(at, notches) => wheel(app, at, notches),
        Msg::Border { at, dx, end } => border(&mut app.stage_local, at, dx, end),
        Msg::Group(i) => {
            app.group_sel = i.min(app.fleet.groups.len().saturating_sub(1));
            app.groups.follow();
            if let Some(r) = app.fleet.rows.iter().position(|r| r.group == app.group_sel) {
                app.selected = r;
                app.list.follow();
            }
        }
        Msg::ScrollGroups(d) => app.groups.scroll(d),
        Msg::ToggleLeft => app.left_open = !app.left_open,
        // Where a column fits `Alt+B` is the reducer's flag (`Pane::facts`); below that the
        // facts are an overlay the shell holds.
        Msg::ToggleFacts if app.fit.facts.is_some() => {
            let ev = drive::In::Key {
                chord: "alt+b".parse().expect("a chord"),
                typed: None,
                repeat: false,
            };
            drive::feed(app, ev, app.now_ms(), fx);
        }
        Msg::ToggleFacts => app.facts_open = !app.facts_open,
        Msg::Other(m) => other::update(app, m, fx),
        Msg::Watched(m) => watched::update(app, m, fx),
    }
}

/// Every chord counts as bound: the reducer decides what a key does, the chord builder
/// only names it (as the GUI hands every key-down to `stage::event`).
struct AllKeys(neil_ui::keymap::ChordFocus);

impl neil_ui::keymap::ChordScope for AllKeys {
    fn is_bound(&self, _: &neil_ui::KeyChord) -> bool {
        true
    }
    fn focus(&self) -> neil_ui::keymap::ChordFocus {
        self.0
    }
}

/// The lens a registry action opens (`LensId::of_action` in neil-ui, by name).
fn lens_of(action: &str) -> Option<neil_ui::stage::LensId> {
    use neil_ui::stage::LensId as L;
    Some(match action {
        "lens_queue" => L::Queue,
        "lens_sessions" => L::Sessions,
        "lens_prs" => L::PullRequests,
        "lens_workflows" | "scheduled" => L::Workflows,
        "lens_feed" => L::Feed,
        "lens_ledger" => L::Ledger,
        "lens_diary" => L::Diary,
        "settings" => L::Settings,
        "artifacts" => L::Artifacts,
        "notices" => L::Notices,
        "allow_rules" => L::AllowRules,
        _ => return None,
    })
}

/// A key-down as the reducer's event: its chord, the text it types and whether it repeats.
pub fn key_msg(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    use neil_ui::keymap::ChordOutcome;
    use ratatui::crossterm::event::{KeyCode, KeyEventKind, KeyModifiers};
    let at = app.now_ms();
    let focus = drive::scope(app, at).focus();
    let chord = match crate::rt::input::chord_of(k, &AllKeys(focus)) {
        ChordOutcome::Chord(c) => c,
        // Typed text is its own key: `+` or `ä` is not a chord to parse.
        ChordOutcome::Text(t) => neil_ui::keymap::KeyChord::plain(&t.to_ascii_lowercase()),
        ChordOutcome::Nothing => return None,
    };
    // A chord that opens a lens opens it as the lens host does (`host.open`, 3.1): the
    // lenses keep their page, selection and loads there.
    if let Some(id) = drive::scope(app, at)
        .resolve(&chord)
        .and_then(|a| lens_of(a.name))
    {
        return Some(RootMsg::Lens(crate::views::lens::Msg::Open(id)));
    }
    let typed = match k.code {
        KeyCode::Char(c)
            if !k
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER) =>
        {
            Some(c.to_string())
        }
        _ => None,
    };
    let ev = drive::In::Key {
        chord,
        typed,
        repeat: k.kind == KeyEventKind::Repeat,
    };
    Some(RootMsg::Stage(Msg::In(ev, at)))
}

// ---------------------------------------------------------------------------------------
// Widths
// ---------------------------------------------------------------------------------------

/// The stage's own view state that the reducer does not hold: pane widths after a border
/// drag.
#[derive(Clone, Debug, Default)]
pub struct Local {
    /// Widths of the panes (cells inside their boxes) as the last drag left them; they are
    /// weights, so a resize of the terminal scales them. Empty, or another pane count than
    /// the stage has: equal widths.
    pub widths: Vec<u16>,
    /// The widths when the running drag started.
    drag: Option<Vec<u16>>,
    /// Where the frame drew the panes last (x and width inside each box), written while
    /// it renders: what a drag starts from and what the wheel falls back to.
    drawn: Rc<RefCell<Vec<(u16, u16)>>>,
}

impl Local {
    /// The panes as drawn last: x and width inside each box.
    pub fn drawn(&self) -> Vec<(u16, u16)> {
        self.drawn.borrow().clone()
    }

    /// The pane drawn under column `x`, its borders included.
    pub fn pane_at(&self, x: u16) -> Option<usize> {
        let d = self.drawn.borrow();
        let starts: Vec<u16> = d.iter().map(|p| p.0.saturating_sub(1)).collect();
        let end = d.last().map(|p| p.0 + p.1 + 1)?;
        split::index_at(&starts, end, x)
    }
}

/// Another pane count than the drag was made for: equal widths again.
fn forget_widths(app: &mut App) {
    let l = &mut app.stage_local;
    if !l.widths.is_empty() && l.widths.len() != app.host.st.stage_vm.panes.len() {
        l.widths.clear();
        l.drag = None;
    }
}

fn border(l: &mut Local, at: usize, dx: i32, end: bool) {
    let base = l
        .drag
        .get_or_insert_with(|| l.drawn.borrow().iter().map(|p| p.1).collect())
        .clone();
    if at + 1 < base.len() {
        let (a, b) = split::resize(base[at], base[at + 1], dx, MIN_PANE_COLS);
        let mut w = base;
        w[at] = a;
        w[at + 1] = b;
        l.widths = w;
    }
    if end {
        l.drag = None;
    }
}

/// The wheel over pane `at` (§4.3): the reducer says what takes it there
/// (`panes::wheel_target` at the middle of that pane); focus and selection stay.
fn wheel(app: &mut App, at: usize, notches: i32) {
    use panes::Wheel;
    let st = &mut app.host.st;
    let n = st.stage_vm.panes.len();
    if at >= n {
        return;
    }
    let w = panes::widths(st.win_w, n);
    let x = w[..at].iter().sum::<f32>() + panes::DIVIDER_PX * at as f32 + w[at] / 2.0;
    let rows = notches * neil_ui::view::WHEEL_ROWS;
    match panes::wheel_target(st, x, None) {
        Wheel::Lens(l) => {
            panes::wheel_lens(st, l, rows);
        }
        Wheel::Pages(i) => {
            panes::wheel_pane(st, i, rows);
        }
        // The terminal and its snapshots are the terminal pane's (phase 2).
        Wheel::Terminal | Wheel::Snapshot(_) | Wheel::None => {}
    }
}

// ---------------------------------------------------------------------------------------
// Heads
// ---------------------------------------------------------------------------------------

/// The head of a pane (§4.3): position, mark, title, `CLOUD`, repository, pull request,
/// "here because". Never a question of a session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Head {
    pub position: String,
    pub mark: Option<Mark>,
    /// `STUCK`, `PULL REQUEST`, `WORKFLOW RUN`, `CONFIG CHANGE`, `NEIL`.
    pub boxed: Option<&'static str>,
    pub title: String,
    pub cloud: bool,
    pub repo: String,
    pub pr: Option<u64>,
    pub because: String,
}

/// The head of pane `i`, read from the reducer's state (no copy of a list). Same words as
/// the GUI's `PaneHead` (`neil_ui::stage::pane`; a test compares them).
pub fn head(app: &App, i: usize) -> Option<Head> {
    let st = &app.host.st;
    let p = st.stage_vm.panes.get(i)?;
    let now = st.stage_clock;
    let items = &st.stage.queue.items;
    let at = items.iter().position(|it| p.object.is_item(&it.key));
    let item = at.map(|a| &items[a]);
    let (mut boxed, mut mark, mut repo, mut pr, mut cloud) =
        (None, None, String::new(), None, false);
    let title: String;
    match &p.object {
        ObjectRef::Session(id) => {
            let v = drive::view_of(app, id);
            cloud = v.is_some_and(|v| neil_ui::stage::reach::reach(v, false).watched());
            mark = (st.rail.get(id).map(|f| f.mark))
                .or(item.map(|i| match i.kind {
                    ItemKind::Stuck => Mark::Stuck,
                    _ => Mark::Blocked,
                }))
                .or_else(|| v.map(|v| neil_ui::rail::mark_of(neil_ui::rail::bucket(v, now))));
            if item.is_some_and(|i| i.kind == ItemKind::Stuck) {
                boxed = Some("STUCK");
            }
            title = v.map_or_else(
                || item.map_or_else(|| id.to_string(), |i| i.title.clone()),
                |v| neil_ui::rail::clean_title(&v.title),
            );
            repo = (v.and_then(|v| v.facts.repo.as_deref()))
                .map(|r| {
                    if cloud {
                        r
                    } else {
                        neil_ui::rail::short_repo(r)
                    }
                })
                .map(str::to_string)
                .or(item.map(|i| i.repo.clone()))
                .unwrap_or_default();
            pr = v.and_then(|v| v.prs.first()).map(|p| p.number);
        }
        ObjectRef::Lens(l) => title = neil_ui::stage::lens::title(*l).into(),
        ObjectRef::Pr(s)
        | ObjectRef::Run(s)
        | ObjectRef::ConfigChange(s)
        | ObjectRef::NeilItem(s) => {
            boxed = Some(match p.object {
                ObjectRef::Pr(_) => "PULL REQUEST",
                ObjectRef::Run(_) => "WORKFLOW RUN",
                ObjectRef::ConfigChange(_) => "CONFIG CHANGE",
                _ => "NEIL",
            });
            title = item.map_or_else(|| s.clone(), |i| i.title.clone());
            repo = item.map(|i| i.repo.clone()).unwrap_or_default();
        }
    }
    if p.handled.is_some() {
        boxed = Some("HANDLED");
    }
    let position = match at {
        Some(a) => neil_ui::stage::other_items::neil_position(items, a)
            .unwrap_or_else(|| format!("{} of {}", a + 1, items.len())),
        None => (i + 1).to_string(),
    };
    Some(Head {
        position,
        mark,
        boxed,
        title,
        cloud,
        repo,
        pr,
        because: item.map(|it| because(it, items, now)).unwrap_or_default(),
    })
}

/// `here because: …` of a queue item (§6). The words of `neil_ui::stage::dot::head`,
/// which neil-ui keeps to itself; the head test holds the two together.
fn because(
    item: &neil_ui::stage::queue::QueueItem,
    items: &[neil_ui::stage::queue::QueueItem],
    now: i64,
) -> String {
    let (one, many) = match item.kind {
        ItemKind::Neil => return "here because: Neil items come first, by age".into(),
        ItemKind::Ask => ("ask", "asks"),
        ItemKind::Stuck => ("stuck session", "stuck sessions"),
        ItemKind::Pr => ("pull request", "pull requests"),
        ItemKind::Run => ("workflow run", "workflow runs"),
        ItemKind::Config => ("config change", "config changes"),
    };
    let wait = neil_ui::stage::age::wait_text(item.since, now, item.wait_at_least);
    let oldest = (items.iter()).all(|i| i.kind != item.kind || i.since >= item.since);
    if oldest && wait.is_empty() {
        format!("here because: oldest {one}")
    } else if oldest {
        format!("here because: oldest {one} ({wait})")
    } else {
        let w = item.kind.weight();
        format!("here because: {one}, waited {wait} ({many} weigh {w}×)")
    }
}

fn mark_glyph(m: Mark) -> (&'static str, Role) {
    match m {
        Mark::Blocked => ("■", Role::Danger),
        Mark::Stuck => ("■", Role::Warning),
        Mark::Ready => ("●", Role::Info),
        Mark::Flowing => ("●", Role::Success),
        Mark::Rest => ("○", Role::Muted),
    }
}

// ---------------------------------------------------------------------------------------
// Bodies
// ---------------------------------------------------------------------------------------

/// The body of pane `i` by its kind. Each lane switches its own arm to its view.
fn body(app: &App, i: usize) -> Node<RootMsg> {
    let vm = &app.host.st.stage_vm;
    let Some(p) = vm.panes.get(i) else {
        return col("grow", []);
    };
    // The session's terminal, shown (`t`) or with the keyboard: the terminal pane (2.5).
    if let ObjectRef::Session(id) = &p.object {
        let typing = matches!(&app.host.st.mode, neil_ui::Mode::Terminal { id: t } if t == id);
        if (p.term || typing || vm.kind != StageKind::Triage)
            && !(drive::view_of(app, id))
                .is_some_and(|v| neil_ui::stage::reach::reach(v, false).watched())
        {
            return session::pane(app, id, false);
        }
    }
    if vm.kind == StageKind::Triage {
        return triage::view(app, i);
    }
    let what = match &p.object {
        // The watch pane: `watched::view(app, i)`.
        ObjectRef::Session(_) => "watched session",
        // Lens lanes: `lens::view(app, i)`.
        ObjectRef::Lens(_) => "lens",
        // `pr::view(app, i)`.
        ObjectRef::Pr(_) => "pull request",
        // `other::view(app, i)`.
        ObjectRef::Run(_) | ObjectRef::ConfigChange(_) | ObjectRef::NeilItem(_) => "item",
    };
    let t: Text = text(format!("{what} pane")).class("truncate text-muted px-1");
    col("grow", [Node::from(t)])
}

/// The stage without an item (§17 rows 1 to 7): its word, its line, the warn card, the keys.
fn clear_view(app: &App) -> Node<RootMsg> {
    let Some(vm) = clear::clear_vm(&app.host.st, app.host.st.stage_clock) else {
        let t: Text = text(if app.loaded { "" } else { "reading…" }).class("text-muted");
        return col("grow border px-1", [Node::from(t)]).id(ID);
    };
    let mut rows: Vec<Node<RootMsg>> = Vec::with_capacity(4);
    let line: Text = text(vm.text).class("wrap bold");
    rows.push(line.into());
    if let Some(c) = vm.card {
        let card: Text = text(c).class("wrap text-warning");
        rows.push(card.into());
    }
    if !vm.keys.is_empty() {
        let keys: Text = text(vm.keys.join("  ")).class("truncate text-muted");
        rows.push(keys.into());
    }
    col("grow border px-1", rows).title(vm.state.word()).id(ID)
}

// ---------------------------------------------------------------------------------------
// The frame
// ---------------------------------------------------------------------------------------

struct PaneDraw {
    head: Option<Head>,
    body: Node<RootMsg>,
}

/// The leaf that lays the panes out: cascivo's widths stop at 64 cells (H8: Neil builds
/// what it lacks), so the frame places the boxes and renders each body into its box.
struct Frame {
    panes: Vec<PaneDraw>,
    focus: usize,
    widths: Vec<u16>,
    drawn: Rc<RefCell<Vec<(u16, u16)>>>,
}

impl Frame {
    fn sizes(&self, area: Rect) -> Vec<u16> {
        let n = self.panes.len();
        let weights = if self.widths.len() == n {
            self.widths.clone()
        } else {
            vec![1; n]
        };
        split::sizes(area.width.saturating_sub(2), &weights, MIN_PANE_COLS)
    }
}

/// Writes `s` at (`x`, `y`), at most up to `end`; returns the column after it.
fn put(buf: &mut Buffer, x: u16, y: u16, end: u16, s: &str, st: Style) -> u16 {
    if x >= end {
        return x;
    }
    let room = usize::from(end - x);
    if ratatui::text::Span::raw(s).width() > room && room > 1 {
        let (nx, _) = buf.set_stringn(x, y, s, room - 1, st);
        let (nx, _) = buf.set_stringn(nx, y, "…", 1, st);
        return nx.min(end);
    }
    let (nx, _) = buf.set_stringn(x, y, s, room, st);
    nx.min(end)
}

impl Frame {
    fn draw_head(&self, i: usize, x: u16, w: u16, y: u16, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let Some(h) = &self.panes[i].head else {
            return;
        };
        let focused = i == self.focus && self.panes.len() > 1;
        let base = cx.style();
        let c = |r: Role| base.fg(cx.theme.color(r));
        let end = x + w;
        let mut at = x + 1;
        let pos_st = if focused {
            c(Role::Accent).add_modifier(Modifier::BOLD)
        } else {
            c(Role::Muted)
        };
        at = put(buf, at, y, end, &format!(" {} ", h.position), pos_st);
        if let Some(m) = h.mark {
            let (g, r) = mark_glyph(m);
            at = put(buf, at, y, end, g, c(r));
            at = put(buf, at, y, end, " ", base);
        }
        if let Some(b) = h.boxed {
            at = put(buf, at, y, end, b, base.add_modifier(Modifier::REVERSED));
            at = put(buf, at, y, end, " ", base);
        }
        at = put(buf, at, y, end, &h.title, base.add_modifier(Modifier::BOLD));
        if h.cloud {
            at = put(buf, at, y, end, " ", base);
            at = put(
                buf,
                at,
                y,
                end,
                "CLOUD",
                base.add_modifier(Modifier::REVERSED),
            );
        }
        let muted = c(Role::Muted);
        if !h.repo.is_empty() {
            at = put(buf, at, y, end, &format!(" · {}", h.repo), muted);
        }
        if let Some(n) = h.pr {
            at = put(buf, at, y, end, &format!(" · #{n}"), muted);
        }
        if !h.because.is_empty() {
            at = put(buf, at, y, end, &format!(" · {}", h.because), muted);
        }
        if at < end {
            put(buf, at, y, end, " ", base);
        }
    }
}

impl Widget<RootMsg> for Frame {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let n = self.panes.len();
        if n == 0 || area.width < 3 || area.height < 3 {
            return;
        }
        let sizes = self.sizes(area);
        let (top, bottom) = (area.y, area.bottom() - 1);
        let border = cx.style().fg(cx.theme.color(Role::Border));
        let accent = cx.style().fg(cx.theme.color(Role::Accent));
        let multi = n > 1;
        // Edges: x of the left border of each pane, then the right border of the last.
        let mut edges = Vec::with_capacity(n + 1);
        let mut x = area.x;
        for s in &sizes {
            edges.push(x);
            x += s + 1;
        }
        edges.push(x.min(area.right() - 1));
        let mut drawn = Vec::with_capacity(n);
        for (i, s) in sizes.iter().enumerate() {
            let (l, r) = (edges[i], edges[i + 1]);
            let st = if multi && i == self.focus {
                accent
            } else {
                border
            };
            for cx_ in l + 1..r {
                buf[(cx_, top)].set_symbol("─").set_style(st);
                buf[(cx_, bottom)].set_symbol("─").set_style(st);
            }
            drawn.push((l + 1, *s));
            self.draw_head(i, l + 1, r - l - 1, top, buf, cx);
        }
        // Verticals: the pane in focus owns both of its edges.
        for (k, &ex) in edges.iter().enumerate() {
            let owner = multi && (k == self.focus || k == self.focus + 1);
            let st = if owner { accent } else { border };
            let (t, b) = match k {
                0 => ("┌", "└"),
                k if k == n => ("┐", "┘"),
                _ => ("┬", "┴"),
            };
            buf[(ex, top)].set_symbol(t).set_style(st);
            buf[(ex, bottom)].set_symbol(b).set_style(st);
            for y in top + 1..bottom {
                buf[(ex, y)].set_symbol("│").set_style(st);
            }
            if k > 0 && k < n {
                hits::push(
                    Rect::new(ex, top, 1, area.height),
                    Target::new(BORDER).item(k - 1).draggable(),
                );
            }
        }
        *self.drawn.borrow_mut() = drawn;
        for (i, p) in self.panes.iter().enumerate() {
            let (l, r) = (edges[i], edges[i + 1]);
            let head = Rect::new(l + 1, top, r - l - 1, 1);
            let inner = Rect::new(l + 1, top + 1, r - l - 1, bottom - top - 1);
            hits::push(head, Target::new(PANE).item(i));
            if i == self.focus {
                // Under the body's own targets: what they leave is the pane's (wheel).
                hits::push(inner, Target::new(PANE).item(i));
            }
            if !inner.is_empty() {
                let _ = render(&p.body, inner, buf, cx.theme, None);
            }
            if i != self.focus {
                // Over the body: a click on a pane out of the focus only focuses it.
                hits::push(
                    Rect::new(l + 1, top, r - l - 1, area.height),
                    Target::new(PANE).item(i),
                );
            }
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
}

fn focusable(n: Node<RootMsg>) -> Node<RootMsg> {
    if n.find(ID).is_some() { n } else { n.id(ID) }
}

pub fn view(app: &App) -> Node<RootMsg> {
    if let Some(page) = crate::views::home::view(app) {
        return page;
    }
    if let Some(lens) = crate::views::lens::view(app) {
        return lens;
    }
    // The stage keeps the focus id `stage` whatever it shows, so the focus does not drift
    // to the Left column (which takes keys of its own).
    if let Some(pane) = pr::view(app) {
        return focusable(pane);
    }
    if let Some(w) = watched::view(app) {
        return focusable(w);
    }
    // A session opened as a pane of its own (`session::SMsg::Open`).
    if let Some(p) = session::view(app) {
        return focusable(p);
    }
    let vm = &app.host.st.stage_vm;
    if vm.panes.is_empty() {
        return clear_view(app);
    }
    let panes = (0..vm.panes.len())
        .map(|i| PaneDraw {
            head: head(app, i),
            body: body(app, i),
        })
        .collect();
    let l = &app.stage_local;
    Node::leaf(
        "grow",
        Frame {
            panes,
            focus: vm.focus.min(vm.panes.len() - 1),
            widths: l.widths.clone(),
            drawn: l.drawn.clone(),
        },
    )
    .id(ID)
}

/// A pointer event on the stage (`stage`, `pane`, `pane.border`, `pane.triage*` ids).
/// Targets inside a triage body are the triage's ([`triage::mouse`]); a wheel it leaves
/// goes to the pane under the pointer.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    use crate::rt::MouseAct;
    let t = ev.target.as_ref()?;
    let wheel = |at: usize, n: i16| Some(RootMsg::Stage(Msg::Wheel(at, i32::from(n))));
    if t.id.starts_with("pane.triage") {
        return triage::mouse(app, ev).or_else(|| match ev.act {
            MouseAct::Wheel(n) => wheel(app.stage_local.pane_at(ev.x)?, n),
            _ => None,
        });
    }
    let focus = app.host.st.stage_vm.focus;
    let b = |at, from: (u16, u16), end| {
        let dx = i32::from(ev.x) - i32::from(from.0);
        Some(RootMsg::Stage(Msg::Border { at, dx, end }))
    };
    match (t.id.as_ref(), &ev.act, t.item) {
        (PANE, MouseAct::Click { .. }, Some(i)) if i != focus => {
            let c = drive::In::Click(neil_ui::stage::Click::Pane(i));
            Some(RootMsg::Stage(Msg::In(c, app.now_ms())))
        }
        (PANE, MouseAct::Wheel(n), Some(i)) => wheel(i, *n),
        (BORDER, MouseAct::DragStart, Some(i)) => b(i, (ev.x, ev.y), false),
        (BORDER, MouseAct::Drag { from }, Some(i)) => b(i, *from, false),
        (BORDER, MouseAct::DragEnd { from }, Some(i)) => b(i, *from, true),
        _ => None,
    }
}
