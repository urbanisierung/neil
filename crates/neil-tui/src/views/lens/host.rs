//! The lens host (plan 3.1): the pure reducer of `neil-ui` behind a full-Stage list, and the
//! shared plumbing the other lenses and panes reuse.
//!
//! The TUI holds no logic of its own here. A [`Host`] owns the `UiState` of `neil-ui`, the
//! last session views and the config; it turns keys and clicks into the stage reducer's
//! inputs (`neil_ui::stage::event`), keeps the made [`LensVm`] (made after an event or a
//! board read, never for a frame) and paints it.
//!
//! For siblings (3.2, 3.3, 3.4-3.6):
//! - open a lens: [`Host::open`] (`ObjectRef::Lens`); [`Host::lens`] says which is open.
//! - run an Action: [`Host::action`] (`neil_ui::reduce`); a stage key: [`Host::key`].
//! - run the Cmds: [`run`] sends them to [`Jobs::run_cmd`] (off the loop thread; the answer
//!   is a [`super::Msg::Done`]). A Cmd it cannot run yet is kept in [`Host::unrun`] and is
//!   listed in `docs/design/tui/p0-handoff.md` (never run on the loop, never blocking).
//! - feed it: [`Host::feed`] on a board read, after [`Host::set_views`].

use super::Msg as LensMsg;
use crate::App;
use crate::Msg as RootMsg;
use crate::app::Jobs;
use crate::rt::Fx;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, RenderCx, Role, Widget, col, text};
use neil_board::{Board, BoardFilter, SessionView, Surface};
use neil_core::{SessionId, config::Config};
use neil_ui::keymap::{ChordOutcome, GoMod};
use neil_ui::registry::ViewId;
use neil_ui::stage::{
    self, Click, Input, Layer, LensId, ObjectRef, StageKind,
    lens::{self, LensRowVm, LensVm, Pointer, RowKind},
};
use neil_ui::{Action, Cmd, KeyChord, ReduceCtx, Toast, UiState};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

/// The hit id of the lens list.
pub const ID: &str = "stage";

/// What a lens takes in (the messages of `queue::Msg` and `sessions::Msg`).
#[derive(Clone, Debug)]
pub enum In {
    /// A key the app did not give to a focused widget.
    Key(KeyEvent),
    /// A click on item `item` of the page (the list's row index), `x` cells from the left of
    /// the screen; `count` 2 is a double click.
    Click {
        item: usize,
        count: u8,
        shift: bool,
        x: u16,
    },
    /// The wheel over the list: rows, positive down. The selection stays.
    Wheel(i32),
}

/// The state behind a lens.
pub struct Host {
    pub st: UiState,
    pub cfg: Arc<Config>,
    pub views: Arc<Vec<SessionView>>,
    /// Unix seconds, the 10 s clock of the age texts.
    pub now: i64,
    /// Cmds that were not run (no jobs, or not wired yet); at most [`UNRUN_CAP`].
    pub unrun: Vec<Cmd>,
    /// The lens as drawn, rows of the page not in it (see [`Host::rows`]).
    pub vm: Rc<LensVm>,
    /// The rows of the page, flat.
    pub rows: Rc<Vec<LensRowVm>>,
    pub list: Rc<ListState>,
    /// The left edge of the list, set while painting (a click on the check box).
    pub list_x: Rc<Cell<u16>>,
    /// Lines of the list the page is made for.
    pub lines: u16,
    pub compact: bool,
    /// The PRs lens and the pull-request pane (3.2).
    pub prs: super::prs::Cache,
    index: HashMap<SessionId, usize>,
}

const UNRUN_CAP: usize = 64;

impl Default for Host {
    fn default() -> Self {
        Self::new(Arc::new(Config::default()))
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn typed(ev: &KeyEvent) -> Option<String> {
    let plain = !ev
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    match ev.code {
        KeyCode::Char(c) if plain => Some(c.to_string()),
        KeyCode::Enter if plain => Some("\r".into()),
        _ => None,
    }
}

impl Host {
    pub fn new(cfg: Arc<Config>) -> Self {
        Self {
            st: UiState::default(),
            cfg,
            views: Arc::default(),
            now: now_secs(),
            unrun: Vec::new(),
            vm: Rc::default(),
            rows: Rc::default(),
            list: ListState::new(),
            list_x: Rc::default(),
            lines: 10,
            compact: true,
            prs: Default::default(),
            index: HashMap::new(),
        }
    }

    /// The lens on the Stage, when one is.
    pub fn lens(&self) -> Option<LensId> {
        (self.st.stage_vm.kind == StageKind::Lens)
            .then(|| lens::lens_in_focus(&self.st))
            .flatten()
    }

    fn ctx<R>(&mut self, f: impl FnOnce(&mut UiState, &ReduceCtx) -> R) -> R {
        let Host {
            st,
            cfg,
            views,
            index,
            now,
            ..
        } = self;
        let view = |id: &SessionId| index.get(id).map(|i| views[*i].clone());
        let has_decision = |id: &SessionId| {
            index
                .get(id)
                .is_some_and(|i| views[*i].facts.state == "needs_me")
        };
        // The terminal is phase 2: no guard (so no answer or send) and no screen yet.
        let ctx = ReduceCtx {
            cfg,
            guard: &|_| None,
            has_decision: &has_decision,
            view: &view,
            screen: &|_| None,
            now: *now,
        };
        f(st, &ctx)
    }

    pub fn read<R>(&self, f: impl FnOnce(&UiState, &ReduceCtx) -> R) -> R {
        let view = |id: &SessionId| self.index.get(id).map(|i| self.views[*i].clone());
        let has = |id: &SessionId| {
            self.index
                .get(id)
                .is_some_and(|i| self.views[*i].facts.state == "needs_me")
        };
        let ctx = ReduceCtx {
            cfg: &self.cfg,
            guard: &|_| None,
            has_decision: &has,
            view: &view,
            screen: &|_| None,
            now: self.now,
        };
        f(&self.st, &ctx)
    }

    /// The session views of the last read (the board follows; [`Host::feed`]).
    pub fn set_views(&mut self, views: Arc<Vec<SessionView>>) {
        self.index = (views.iter().enumerate())
            .map(|(i, v)| (v.facts.id.clone(), i))
            .collect();
        self.views = views;
    }

    /// A board read: the model of the reducer, the rail facts, the queue, the page.
    pub fn feed(&mut self, board: &Board, now: i64) {
        self.now = now;
        let st = &mut self.st;
        neil_ui::set_board(st, board.clone());
        st.rail = Arc::new(neil_ui::rail::facts(
            &self.views,
            &st.inbox_waits,
            &Default::default(),
            now,
        ));
        st.rail_now = now;
        st.stage_clock = now;
        stage::queue::refresh(st, &self.views, now);
        self.remake();
    }

    /// [`Host::feed`] at the wall clock (a board read of the app).
    pub fn feed_now(&mut self, board: &Board) {
        self.feed(board, now_secs());
    }

    /// [`Host::feed`] over views built here (tests, demo data): no job, so no I/O.
    pub fn feed_views(&mut self, views: Vec<SessionView>, now: i64) {
        let rank = neil_core::LightRank::default_rank();
        let b = neil_board::build(&neil_board::BoardInput {
            cfg: &self.cfg,
            user_groups: &[],
            rank: &rank,
            sessions: &views,
            now,
            filter: BoardFilter::default(),
        });
        self.set_views(Arc::new(views));
        self.feed(&b, now);
    }

    /// Opens `lens` on the Stage (a lens that is open stays; the reducer's `Esc` goes back).
    pub fn open(&mut self, lens: LensId) {
        if self.lens() != Some(lens) {
            stage::open(&mut self.st, ObjectRef::Lens(lens));
        }
        self.remake();
    }

    /// Back to the stage before the lens (`Esc` of a hub lens, which has its own keys).
    pub fn back(&mut self) {
        self.ctx(stage::back);
        self.remake();
    }

    /// The size the page is made for, from the screen: the lines of the list.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.lines = rows.saturating_sub(8).max(3);
        self.compact = cols < 100;
        self.prs.cols = cols;
        // The height the pane model fits its blocks to (3.3), in its logical px.
        self.st.win_h = f32::from(rows) * 18.0;
        self.remake();
    }

    /// Makes the page and the view-model again (after an event or a read).
    pub fn remake(&mut self) {
        super::prs::remake(self);
        let Some(id) = self.lens() else { return };
        // The PRs lens is a hub lens: its page is the view's own (`lens/prs.rs`).
        if id == LensId::PullRequests {
            return;
        }
        lens::set_page(
            &mut self.st,
            id,
            u32::from(self.lines) * neil_ui::view::LENS_LINE_PX,
            1,
        );
        lens::refresh(&mut self.st);
        let compact = self.compact;
        let now = self.now;
        let mut vm = self.ctx(|st, ctx| lens::lens_vm(st, id, ctx, now, compact));
        let rows: Vec<LensRowVm> = vm.columns.drain(..).flatten().collect();
        self.rows = Rc::new(rows);
        self.vm = Rc::new(vm);
        self.list.follow();
    }

    fn settle(&mut self, cmds: Vec<Cmd>) -> Vec<Cmd> {
        // Layers the TUI has no view for yet (the dialogs, 4.7): closed again, with a word,
        // until their lane draws them. Menu, help, profile, groups and text fields are drawn
        // by `views::layers::stage_layer` (4.1-4.2).
        let drawn = |l: &Layer| !matches!(l, Layer::Dialog(_));
        if self.st.stage_vm.layer.as_ref().is_some_and(|l| !drawn(l)) {
            self.st.stage_vm.layer = None;
            self.st.toast = Some(Toast::warn("Not in the terminal UI yet"));
        }
        self.remake();
        super::prs::guard(self, cmds)
    }

    /// One stage event (`neil_ui::stage::event`); the Cmds it gave.
    pub fn event(&mut self, ev: Input) -> Vec<Cmd> {
        let now_ms = self.now * 1000;
        let cmds = self.ctx(|st, ctx| stage::event(st, ev, ctx, now_ms));
        self.settle(cmds)
    }

    /// A view or pull request link (a deep link, `neil open`): navigation only, a refusal is
    /// a toast. Session links go through the stage driver instead.
    pub fn open_nav_link(&mut self, link: &neil_core::deeplink::Link, own: Option<&str>) {
        self.ctx(|st, ctx| neil_ui::open_link::open_or_toast(st, link, own, ctx));
        self.remake();
    }

    /// One Action of the classic reducer (`neil_ui::reduce`); the Cmds it gave.
    pub fn action(&mut self, a: Action) -> Vec<Cmd> {
        let cmds = self.ctx(|st, ctx| neil_ui::reduce(st, a, ctx));
        self.settle(cmds)
    }

    /// The chord a terminal key is in the scope of the Stage, and its text; `None` when it is
    /// no key of Neil's.
    fn chord(&self, ev: &KeyEvent) -> Option<(KeyChord, Option<String>, stage::keys::Scope)> {
        let scope = self.read(stage::scope);
        let (chord, text) = match crate::rt::input::chord_of(ev, &scope.with_go(GoMod::Alt)) {
            ChordOutcome::Chord(c) => (c, typed(ev)),
            ChordOutcome::Text(t) => (
                KeyChord::from_key_name(
                    &t,
                    false,
                    ev.modifiers.contains(KeyModifiers::SHIFT),
                    false,
                ),
                Some(t),
            ),
            ChordOutcome::Nothing => return None,
        };
        Some((chord, text, scope))
    }

    /// Whether the lens takes this key: a text key of the open filter field, or a key its
    /// scope has. `Ctrl+Q`, the menu and help stay the shell's (until 4.1/4.2 draw them).
    pub fn takes(&self, ev: &KeyEvent) -> bool {
        let Some((chord, _, scope)) = self.chord(ev) else {
            return false;
        };
        if chord.ctrl && chord.key == "q" {
            return false;
        }
        if scope.focus() == neil_ui::keymap::ChordFocus::TextField {
            return true;
        }
        scope.reserves(&chord)
            && scope
                .resolve(&chord)
                .is_none_or(|a| !matches!(a.name, "menu" | "help"))
    }

    /// A terminal key as a stage key; the Cmds it gave.
    pub fn key(&mut self, ev: &KeyEvent) -> Vec<Cmd> {
        if let Some(cmds) = super::prs::key(self, ev) {
            return cmds;
        }
        let Some((chord, text, _)) = self.chord(ev) else {
            return vec![];
        };
        self.st.toast = None;
        let ev = Input::Key {
            chord: &chord,
            typed: text.as_deref(),
            repeat: false,
        };
        self.event(ev)
    }

    /// A click on item `item` of the page.
    pub fn click(&mut self, item: usize, count: u8, shift: bool, x: u16) -> Vec<Cmd> {
        if self.lens() == Some(LensId::PullRequests) {
            return super::prs::click(self, item, count);
        }
        let Some(row) = self.rows.get(item) else {
            return vec![];
        };
        let Some(id) = row.id.clone() else {
            return vec![];
        };
        let on_box = row.can_mark && x < self.list_x.get() + 4;
        let p = Pointer {
            shift,
            double: count >= 2,
            on_box,
        };
        let c = Click::Lens(id, p);
        self.event(Input::Click(&c))
    }

    /// The wheel: the page moves, the selection stays.
    pub fn wheel(&mut self, by: i32) {
        if self.lens() == Some(LensId::PullRequests) {
            self.list.scroll(by);
            return;
        }
        if let Some(id) = self.lens() {
            lens::scroll(&mut self.st, id, by);
            self.remake();
        }
    }

    /// Keeps a command that was not run (at most [`UNRUN_CAP`]).
    pub fn keep(&mut self, c: Cmd) {
        if self.unrun.len() < UNRUN_CAP {
            self.unrun.push(c);
        }
    }

    /// The index in [`Host::rows`] of the selected row.
    pub fn selected(&self) -> usize {
        self.rows.iter().position(|r| r.selected).unwrap_or(0)
    }
}

/// What the app does with the messages of a lens.
pub fn update(app: &mut App, m: In, _fx: &mut Fx) {
    let cmds = match m {
        In::Key(k) => app.host.key(&k),
        In::Click {
            item,
            count,
            shift,
            x,
        } => app.host.click(item, count, shift, x),
        In::Wheel(n) => {
            app.host.wheel(n);
            vec![]
        }
    };
    run(app, cmds);
    crate::views::stage::watched::after(app);
}

/// Runs Cmds off the loop thread; those that cannot run yet are kept in [`Host::unrun`].
pub fn run(app: &mut App, cmds: Vec<Cmd>) {
    for c in cmds {
        let kept = match &app.jobs {
            Some(j) => j.run_cmd(c),
            None => Some(c),
        };
        if let Some(c) = kept
            && app.host.unrun.len() < UNRUN_CAP
        {
            app.host.unrun.push(c);
        }
    }
}

impl Jobs {
    /// Runs one Cmd of the reducer on the app's runtime and answers with a
    /// [`LensMsg::Done`] (a toast, and one board read). Returns the Cmd when it is not
    /// wired yet (TODO in `p0-handoff.md`): archive, overlay, batches, refresh run here;
    /// opens, PR tasks, cloud check, reloads, spawn/resume/follow/clone, groups, terminate and
    /// Allow run in `cmds.rs`; answers/sends wait for the terminal guard (phase 2).
    pub fn run_cmd(&self, cmd: Cmd) -> Option<Cmd> {
        use neil_ui::bulk;
        let (h, w) = (self.h.clone(), self.wake.clone());
        let done = move |t: Option<Toast>| w.send(RootMsg::Lens(LensMsg::Done(t)));
        match cmd {
            Cmd::Refresh | Cmd::ItemOverlay { .. } => self.read_board(),
            c @ (Cmd::ApprovePrs(..) | Cmd::AutoMergePr(_) | Cmd::ReloadView(ViewId::Prs)) => {
                return self.run_pr(c);
            }
            Cmd::Archive(id) => {
                let rt = h.rt.clone();
                rt.spawn(neil_core::task::boxed(async move {
                    let r = h.orch.archive_by(&id, Surface::Local).await;
                    done(Some(one("Archived", r)));
                }));
            }
            Cmd::Unarchive(id) => {
                let rt = h.rt.clone();
                rt.spawn(neil_core::task::boxed(async move {
                    let r = h.orch.unarchive_by(&id, Surface::Local).await;
                    done(Some(one("Restored", r)));
                }));
            }
            Cmd::Overlay { id, edit } => {
                let rt = h.rt.clone();
                rt.spawn(neil_core::task::boxed(async move {
                    let r = h.orch.set_overlay(&id, edit, Surface::Local).await;
                    done(Some(one("Done", r)));
                }));
            }
            Cmd::Batch(b) => {
                let rt = h.rt.clone();
                let (verb, archive) = (bulk::verb(&b), matches!(b, bulk::Batch::Archive(_)));
                rt.spawn(neil_core::task::boxed(async move {
                    let r = bulk::run(&h.orch, b).await;
                    done(Some(bulk::toast(verb, archive, Some("Ctrl+Z"), &r)));
                }));
            }
            other => return self.run_more(other),
        }
        None
    }
}

pub(super) fn one(verb: &str, r: Result<(), impl std::fmt::Display>) -> Toast {
    match r {
        Ok(()) => Toast::ok(verb.to_string()),
        Err(e) => Toast::error(format!("Not done: {e}")),
    }
}

// -------------------------------------------------------------------------------------
// Painting
// -------------------------------------------------------------------------------------

fn glyph(m: neil_ui::rail::Mark) -> (&'static str, Role) {
    use neil_ui::rail::Mark as M;
    match m {
        M::Blocked => ("■", Role::Danger),
        M::Stuck => ("■", Role::Warning),
        M::Ready => ("●", Role::Info),
        M::Flowing => ("●", Role::Success),
        M::Rest => ("○", Role::Muted),
    }
}

/// Writes `s` at `x`, at most `max` cells; returns the next x.
fn put(b: &mut Buffer, x: u16, y: u16, s: &str, max: usize, st: ratatui::style::Style) -> u16 {
    let (nx, _) = b.set_stringn(x, y, s, max, st);
    nx
}

fn paint(r: &LensRowVm, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool) {
    let st = cx.style();
    let dim = if sel {
        st
    } else {
        st.fg(cx.theme.color(Role::Muted))
    };
    let role = |r: Role| if sel { st } else { st.fg(cx.theme.color(r)) };
    let w = usize::from(a.width);
    let end = a.x + a.width;
    let mut x = a.x + u16::from(r.indent > 0) * 2;
    let left = |x: u16| usize::from(end.saturating_sub(x));
    match r.kind {
        RowKind::Head | RowKind::Continued => {
            x = put(
                b,
                x,
                a.y,
                if r.open || r.expanded == Some(true) {
                    "▾ "
                } else {
                    "▸ "
                },
                2,
                dim,
            );
            x = put(
                b,
                x,
                a.y,
                &r.title,
                left(x),
                st.add_modifier(ratatui::style::Modifier::BOLD),
            );
            x = put(b, x + 2, a.y, &r.count, left(x), dim);
            for (m, n) in &r.states {
                let (g, ro) = glyph(*m);
                x = put(b, x + 2, a.y, g, 1, role(ro));
                x = put(b, x, a.y, &format!(" {n}"), left(x), dim);
            }
            put(b, x + 2, a.y, &r.note, left(x + 2), dim);
        }
        RowKind::Fold | RowKind::More => {
            if r.can_mark {
                x = put(b, x, a.y, if r.marked { "[x] " } else { "[ ] " }, 4, st);
            }
            x = put(b, x, a.y, "▸ ", 2, dim);
            x = put(b, x, a.y, &r.title, left(x), dim);
            put(b, x + 2, a.y, &r.note, left(x + 2), dim);
        }
        RowKind::Queued | RowKind::Handled => {
            let queued = r.kind == RowKind::Queued;
            x = put(
                b,
                x + 1,
                a.y,
                if queued { &r.pos } else { &r.act },
                if queued { 3 } else { 12 },
                dim,
            );
            x = put(
                b,
                x + 1,
                a.y,
                &format!("{:<6}", r.kind_word),
                6,
                role(Role::Info),
            );
            if r.can_mark {
                x = put(b, x, a.y, if r.marked { "[x] " } else { "[ ] " }, 4, st);
            }
            let tail = if queued {
                format!("{}  {}  {}", r.repo, r.reason, r.age)
            } else {
                format!("{}  {}", r.repo, r.age)
            };
            let tw = if w > 70 {
                tail.chars().count()
            } else {
                r.age.chars().count()
            };
            let tail = if w > 70 { tail } else { r.age.clone() };
            let title_w = left(x + 1).saturating_sub(tw + 2);
            let tx = put(b, x + 1, a.y, &r.title, title_w, st);
            let _ = tx;
            let rx = end.saturating_sub(tw as u16 + 1);
            put(b, rx, a.y, &tail, tw, dim);
        }
        _ => {
            if r.can_mark {
                x = put(b, x, a.y, if r.marked { "[x] " } else { "[ ] " }, 4, st);
            }
            let fold = match r.expanded {
                Some(true) => "▾ ",
                Some(false) => "▸ ",
                None => "",
            };
            if let Some(m) = r.mark {
                let (g, ro) = glyph(m);
                x = put(b, x, a.y, g, 1, role(ro));
                x += 1;
            }
            x = put(b, x, a.y, fold, 2, dim);
            let mut tail = String::new();
            for p in [
                r.children.as_str(),
                r.times.as_str(),
                r.place,
                r.age.as_str(),
            ] {
                if !p.is_empty() {
                    tail.push_str(p);
                    tail.push(' ');
                }
            }
            let tail = tail.trim_end().to_string();
            let tw = tail.chars().count().min(left(x) / 2);
            let title_w = left(x).saturating_sub(tw + 2);
            let title = if r.cut.is_empty() { &r.title } else { &r.cut };
            let mut ts = if r.dim { dim } else { st };
            if r.unread {
                ts = ts.add_modifier(ratatui::style::Modifier::BOLD);
            }
            let tx = put(b, x, a.y, title, title_w, ts);
            let mut hx = tx + 1;
            if !r.hint.is_empty() && usize::from(end.saturating_sub(hx)) > tw + r.hint.len() + 2 {
                hx = put(b, hx, a.y, r.hint, r.hint.len(), dim);
            }
            let _ = hx;
            put(b, end.saturating_sub(tw as u16 + 1), a.y, &tail, tw, dim);
        }
    }
}

/// The list leaf: a [`VList`] whose keys go to the app (the reducer reads them).
struct List<M>(VList<M>, Rc<Cell<u16>>);

impl<M> Widget<M> for List<M> {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        self.1.set(area.x);
        self.0.render(area, buf, cx);
    }
    fn intrinsic(&self, d: Direction) -> u16 {
        self.0.intrinsic(d)
    }
    fn focusable(&self) -> bool {
        true
    }
}

fn line(s: String, class: &str) -> Node<RootMsg> {
    Node::from(text(s).class(class))
}

fn head(vm: &LensVm) -> Vec<Node<RootMsg>> {
    let h = &vm.head;
    let f = &vm.filter;
    let field = if f.text.is_empty() && !f.open {
        format!("/ {}", h.field.placeholder)
    } else {
        format!("/ {}{}", f.text, if f.open { "▏" } else { "" })
    };
    let mut l2 = format!("{field}  {}", h.order);
    if !h.rows.is_empty() {
        l2.push_str(&format!("  {}  {}", h.rows, h.page));
    }
    vec![
        line(format!(" {}", h.summary), "truncate"),
        line(
            format!(" {l2}"),
            if f.open {
                "truncate"
            } else {
                "truncate text-muted"
            },
        ),
    ]
}

fn foot(host: &Host) -> String {
    let vm = &host.vm;
    if let Some(c) = &vm.confirm {
        let caps: Vec<&str> = c.caps.iter().map(|a| a.label.as_str()).collect();
        return format!(" {} · {}", c.text, caps.join(" · "));
    }
    if let Some(t) = &host.st.toast {
        return format!(" {}", t.text);
    }
    if let Some(l) = &vm.lock {
        return format!(" {}", l.text);
    }
    let keys: Vec<String> = (vm.actions.iter())
        .map(|a| format!("{} {}", a.caps.join("/"), a.label))
        .collect();
    format!(" {}", keys.join(" · "))
}

/// The lens as a Stage content: head, list (or its empty words), the `.` list when open, the
/// foot. `title` names the Stage frame.
pub fn view(app: &App, title: &'static str) -> Node<RootMsg> {
    let host = &app.host;
    let vm = &host.vm;
    let mut kids = head(vm);
    if host.rows.is_empty() {
        let mut t = vm.empty.clone();
        if t.is_empty() {
            t = vm.needs_none.to_string();
        }
        kids.push(line(format!(" {t}"), "grow text-muted"));
    } else {
        let rows = host.rows.clone();
        let paint_row = Rc::new(
            move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
                paint(&rows[i], a, b, cx, sel);
            },
        );
        let list = VList::new(
            ID,
            host.rows.len(),
            host.selected(),
            host.list.clone(),
            paint_row,
            Rc::new(|i| {
                RootMsg::Lens(LensMsg::Sessions(In::Click {
                    item: i,
                    count: 1,
                    shift: false,
                    x: 0,
                }))
            }),
        );
        kids.push(Node::leaf("grow", List(list, host.list_x.clone())).id(ID));
    }
    if host.st.stage_vm.layer == Some(Layer::DotList) {
        let (n, chosen) = (vm.marked, host.st.stage_vm.dot_row);
        let list = dot_lines(host, n, chosen);
        let h = list.len().min(8) + 2;
        kids.push(
            col(
                &format!("border h-{h}"),
                list.into_iter()
                    .take(8)
                    .map(|s| line(s, "truncate"))
                    .collect::<Vec<_>>(),
            )
            .title("Keys"),
        );
    }
    kids.push(line(foot(host), "truncate text-muted"));
    col("grow border", kids).title(title)
}

fn dot_lines(host: &Host, marked: usize, chosen: Option<usize>) -> Vec<String> {
    let rows = host.read(stage::dot_rows);
    rows.iter()
        .enumerate()
        .map(|(i, r)| {
            let words = if marked > 0 {
                lens::marked_words(r.action, marked)
            } else {
                r.action.label.to_string()
            };
            format!(
                "{} {:<12} {words}",
                if chosen == Some(i) { "▸" } else { " " },
                r.chord.label()
            )
        })
        .collect()
}

/// A pointer event on the list, as the lens's message. `None`: not for the lens.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<LensMsg> {
    use crate::rt::MouseAct;
    app.host.lens().filter(|l| !super::is_hub(*l))?;
    let t = ev.target.as_ref()?;
    if t.id != ID {
        return None;
    }
    let m = |i| match app.host.lens() {
        Some(LensId::Queue) => LensMsg::Queue(i),
        _ => LensMsg::Sessions(i),
    };
    match (&ev.act, t.item) {
        // A click selects (and marks on the box, opens on a double click). It never
        // answers: the reducer's click only moves the selection, the marks and opens.
        (MouseAct::Click { count }, Some(item)) => Some(m(In::Click {
            item,
            count: *count,
            shift: ev.mods.contains(KeyModifiers::SHIFT),
            x: ev.x,
        })),
        (MouseAct::Wheel(n), _) => Some(m(In::Wheel(i32::from(*n) * 3))),
        _ => None,
    }
}

/// The key of the app for an open lens: the keys the lens's scope has go to it.
pub fn key(app: &App, k: &KeyEvent) -> Option<LensMsg> {
    let lens = app.host.lens();
    if lens.is_some_and(super::is_hub) {
        return None;
    }
    if lens.is_none() && app.host.pr_id().is_none() {
        return None;
    }
    let k = super::prs::legacy_accept(&app.host, k);
    if !app.host.takes(&k) && !super::prs::own_key(&app.host, &k) {
        return None;
    }
    let i = In::Key(k);
    Some(match lens {
        Some(LensId::Queue) => LensMsg::Queue(i),
        _ => LensMsg::Sessions(i),
    })
}
