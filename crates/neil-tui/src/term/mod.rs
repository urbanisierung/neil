//! The terminal pane (plan E2, phase 2): a `neil-vt` grid painted in a leaf, keys and the
//! mouse into the PTY, selection, find, scrollback, resize and flood pacing.
//!
//! - [`host`]: one terminal behind a trait (a session's agent PTY, a local shell, a test
//!   engine). Only the feed thread calls it: the loop never touches a terminal (H3).
//! - [`feed`]: the feed thread. Reads a terminal when its screen changed, at most one frame
//!   in flight per terminal ([`Frame`] messages: flood pacing), debounces resizes.
//! - [`pane`], [`input`], [`select`], [`find`]: the leaf and the pure parts.

pub mod feed;
pub mod find;
pub mod host;
pub mod input;
pub mod menu;
pub mod pane;
pub mod persist;
pub mod select;

use crate::rt::Fx;
use crate::rt::hits::Target;
use crate::ui::Node;
use crate::{App, Msg as RootMsg};
use feed::{Cmd, Feed, Out};
use neil_core::SessionId;
use neil_vt::grid::Grid;
use neil_vt::{InputModes, MouseMode};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Which terminal of a session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Tab {
    /// The agent's own terminal.
    #[default]
    Agent,
    /// Local shell `n` (`sh n`).
    Shell(u8),
}

/// One terminal: a session and its tab.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TermKey {
    pub session: SessionId,
    pub tab: Tab,
}

/// One read of a terminal, made off the loop.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    /// The used rows of the view `back` lines into history.
    pub grid: Arc<Grid>,
    /// Lines the view is scrolled back, and how far it can go.
    pub back: usize,
    pub max_back: usize,
    pub modes: InputModes,
    /// The application shows its cursor (`DECTCEM`).
    pub cursor_visible: bool,
    /// The program in the terminal ended (the last screen stays readable).
    pub ended: bool,
    /// Probe clock (`activity::probe_ns`) of the oldest output in this frame; 0: unknown.
    pub fed_ns: u64,
}

impl Frame {
    /// The history line of the frame's first row (lines count from the oldest kept line).
    pub fn first_line(&self) -> usize {
        self.max_back.saturating_sub(self.back)
    }
}

/// The oldest output (probe clock) in a frame applied since the last draw; 0: none.
static OUT_NS: AtomicU64 = AtomicU64::new(0);

/// The probe's output-to-frame start: the stamp of the oldest output a frame applied since
/// the last call carried (0: none), cleared.
pub fn take_out_stamp() -> u64 {
    OUT_NS.swap(0, Relaxed)
}

/// A small map in insertion order: a handful of terminals at most, so a linear search
/// beats a tree in code size and time.
#[derive(Debug)]
pub struct Map<K, V>(Vec<(K, V)>);

impl<K, V> Default for Map<K, V> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq, V> Map<K, V> {
    pub fn get(&self, k: &K) -> Option<&V> {
        self.0.iter().find(|e| &e.0 == k).map(|e| &e.1)
    }
    pub fn get_mut(&mut self, k: &K) -> Option<&mut V> {
        self.0.iter_mut().find(|e| &e.0 == k).map(|e| &mut e.1)
    }
    pub fn contains_key(&self, k: &K) -> bool {
        self.get(k).is_some()
    }
    pub fn insert(&mut self, k: K, v: V) {
        match self.get_mut(&k) {
            Some(x) => *x = v,
            None => self.0.push((k, v)),
        }
    }
    pub fn remove(&mut self, k: &K) -> Option<V> {
        let i = self.0.iter().position(|e| &e.0 == k)?;
        Some(self.0.remove(i).1)
    }
    pub fn entry_or_default(&mut self, k: K) -> &mut V
    where
        V: Default,
    {
        let i = match self.0.iter().position(|e| e.0 == k) {
            Some(i) => i,
            None => {
                self.0.push((k, V::default()));
                self.0.len() - 1
            }
        };
        &mut self.0[i].1
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.iter().map(|e| (&e.0, &e.1))
    }
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (&K, &mut V)> {
        self.0.iter_mut().map(|e| (&e.0, &mut e.1))
    }
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.0.iter().map(|e| &e.1)
    }
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.0.iter_mut().map(|e| &mut e.1)
    }
}

impl<K: PartialEq, V> std::ops::Index<&K> for Map<K, V> {
    type Output = V;
    fn index(&self, k: &K) -> &V {
        self.get(k).expect("no such key")
    }
}

/// A [`host::Host`] in a message.
#[derive(Clone)]
pub struct HostRef(pub Arc<dyn host::Host>);

impl std::fmt::Debug for HostRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("HostRef")
    }
}

/// Messages of the terminal area.
#[derive(Clone, Debug)]
pub enum Msg {
    /// From the feed thread.
    Out(Out),
    /// Show this terminal (start reading it).
    Watch(TermKey, HostRef),
    Unwatch(TermKey),
    /// Terminal focus: keys go to the PTY.
    Enter(TermKey),
    Leave,
    /// A key on a terminal pane (routed by [`input::route`] in terminal focus).
    Key(TermKey, KeyEvent),
    Paste(String),
    Mouse(TermKey, MouseEvent, Instant),
    /// Lines further into history (negative: towards the live end).
    Scroll(TermKey, i32),
    Live(TermKey),
    Copy(TermKey),
    /// The right-click menu of a pane (open at a screen cell, or act on it).
    OpenMenu(TermKey, (u16, u16)),
    Menu(menu::MenuMsg),
    /// Paste the system clipboard into the pane (read off the loop).
    PasteClip(TermKey),
    /// The clipboard text read for `PasteClip`.
    PasteTo(TermKey, String),
    Find(TermKey),
    /// The terminal takes the whole screen (`Ctrl+g z`), or gives it back (`None`).
    Full(Option<TermKey>),
    /// The session pane (tabs, shells).
    Session(crate::views::stage::session::SMsg),
}

/// What the model keeps per shown terminal.
pub struct View {
    pub frame: Frame,
    pub pane: Rc<pane::PaneState>,
    /// The scrollback asked for (the frame follows).
    pub back: usize,
    pub sel: Option<select::Selection>,
    pub find: Option<find::Find>,
    /// Hit id of the pane (`term.<n>`).
    pub hit: Rc<str>,
    /// The grid size last asked of the PTY.
    sized: SizeCell,
}

/// A press in a terminal pane, for multi-clicks and drags.
#[derive(Clone, Debug)]
struct Press {
    key: TermKey,
    at: (u16, u16),
    when: Instant,
    count: u8,
    /// The press went to the application (it asked for the mouse).
    app: bool,
}

/// The terminal area's model.
#[derive(Default)]
pub struct Terms {
    /// `None` without a live app (tests deliver frames as messages).
    pub feed: Option<Feed>,
    pub views: Map<TermKey, View>,
    /// Terminal focus.
    pub focus: Option<TermKey>,
    pub prefix: input::Prefix,
    pub full: Option<TermKey>,
    /// The last Neil act asked for from terminal focus that the Stage acts on (look, not
    /// now, tabs): it reads and clears it.
    pub act: Option<(TermKey, input::Act)>,
    /// A short line for the pane's strip ("copied 12 characters").
    pub note: Option<String>,
    pub sessions: crate::views::stage::session::Sessions,
    /// The session of the reducer's `Mode::Terminal` at the last sync.
    reducer_focus: Option<SessionId>,
    /// Local shells started here: ended when Neil quits (as the GUI, D3).
    pub shells: Vec<HostRef>,
    press: Option<Press>,
    next_hit: u32,
    /// The open right-click menu.
    pub menu: Option<menu::Menu>,
}

/// Lines a wheel notch scrolls.
pub const WHEEL_LINES: i32 = 3;
const MULTI_CLICK: Duration = Duration::from_millis(400);

impl Terms {
    fn send(&self, c: Cmd) {
        if let Some(f) = &self.feed {
            f.send(c);
        }
    }

    /// Ends every local shell (quit). A signal each, no waiting.
    pub fn stop_shells(&mut self) {
        for h in self.shells.drain(..) {
            h.0.stop();
        }
    }

    /// Whether `key` has terminal focus.
    pub fn live(&self, key: &TermKey) -> bool {
        self.focus.as_ref() == Some(key)
    }

    fn watch(&mut self, key: TermKey, host: Option<Arc<dyn host::Host>>) {
        if !self.views.contains_key(&key) {
            self.next_hit += 1;
            self.views.insert(
                key.clone(),
                View {
                    frame: Frame::default(),
                    pane: Rc::default(),
                    back: 0,
                    sel: None,
                    find: None,
                    hit: format!("term.{}", self.next_hit).into(),
                    sized: Rc::default(),
                },
            );
        }
        if let Some(h) = host {
            self.send(Cmd::Watch(key, h));
        }
    }

    fn set_back(&mut self, key: &TermKey, back: usize) {
        let Some(v) = self.views.get_mut(key) else {
            return;
        };
        let back = back.min(v.frame.max_back);
        if v.back != back {
            v.back = back;
            if let Some(f) = &self.feed {
                f.send(Cmd::Back(key.clone(), back));
            }
        }
    }

    fn write(&mut self, key: &TermKey, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        // Typing goes back to the live end and drops a selection.
        self.set_back(key, 0);
        if let Some(v) = self.views.get_mut(key) {
            v.sel = None;
        }
        self.send(Cmd::Write(key.clone(), bytes));
    }

    /// The key whose pane has hit id `id`.
    fn by_hit(&self, id: &str) -> Option<&TermKey> {
        self.views
            .iter()
            .find(|(_, v)| &*v.hit == id)
            .map(|(k, _)| k)
    }
}

/// The grid row painted at screen row `y` of `area` (rows sit at the top, or are pinned to
/// the bottom when the grid is taller than the pane, as [`pane::paint`] draws them).
pub fn row_at(grid: &Grid, area: Rect, y: u16) -> Option<usize> {
    let skip = grid.rows.len().saturating_sub(usize::from(area.height));
    let r = usize::from(y.checked_sub(area.y)?) + skip;
    (y < area.bottom()).then_some(r)
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let t = &mut app.term;
    match m {
        Msg::Out(Out::Frame(k, f)) => {
            if let Some(feed) = &t.feed {
                feed.acked(&k);
            }
            if f.fed_ns > 0 {
                let _ = OUT_NS.compare_exchange(0, f.fed_ns, Relaxed, Relaxed);
            }
            if let Some(v) = t.views.get_mut(&k) {
                v.frame = f;
            }
        }
        Msg::Out(Out::Hits(k, q, hits)) => {
            let Some(v) = t.views.get_mut(&k) else { return };
            let Some(f) = v.find.as_mut().filter(|f| f.query == q) else {
                return;
            };
            f.set_hits(hits);
            let b = f.current();
            if let Some(b) = b {
                t.set_back(&k, b);
            }
        }
        Msg::Out(Out::Tail(_, text)) => copy(app, fx, &text),
        Msg::Watch(k, h) => t.watch(k, Some(h.0)),
        Msg::Unwatch(k) => {
            t.views.remove(&k);
            if t.focus.as_ref() == Some(&k) {
                t.focus = None;
            }
            if t.full.as_ref() == Some(&k) {
                t.full = None;
            }
            t.send(Cmd::Unwatch(k));
        }
        Msg::Enter(k) => {
            if let Some(v) = t.views.get(&k) {
                fx.focus = Some(v.hit.to_string());
                t.focus = Some(k);
                t.prefix = input::Prefix::default();
            }
        }
        Msg::Leave => {
            t.focus = None;
            t.prefix = input::Prefix::default();
            // The reducer leaves its terminal mode too (it would hold keys otherwise).
            if matches!(app.host.st.mode, neil_ui::Mode::Terminal { .. }) {
                app.host.st.mode = neil_ui::Mode::Normal;
            }
            app.term.reducer_focus = None;
        }
        Msg::Key(k, ev) => key(app, k, &ev, fx),
        Msg::Paste(s) => {
            if let Some(k) = t.focus.clone() {
                let modes = t.views.get(&k).map(|v| v.frame.modes).unwrap_or_default();
                t.write(&k, input::paste(&s, modes));
            }
        }
        Msg::Mouse(k, ev, now) => mouse(app, k, &ev, now, fx),
        Msg::Scroll(k, d) => {
            let b = t.views.get(&k).map_or(0, |v| v.back);
            t.set_back(&k, b.saturating_add_signed(d as isize));
        }
        Msg::Live(k) => t.set_back(&k, 0),
        Msg::Copy(k) => {
            let Some(v) = t.views.get(&k) else { return };
            let first = v.frame.first_line();
            let text = match &v.sel {
                // A selection that starts above the frame (Select all) reads the host's
                // history off the loop; its answer comes back as `Out::Tail`.
                Some(s) if s.ordered().0.0 < first && t.feed.is_some() => {
                    let last = first + v.frame.grid.rows.len();
                    t.send(Cmd::Tail(k, last.saturating_sub(s.ordered().0.0)));
                    return;
                }
                Some(s) => select::text(s, &v.frame.grid, first),
                None => screen_text(&v.frame.grid),
            };
            copy(app, fx, &text);
        }
        Msg::OpenMenu(k, (x, y)) => {
            if t.views.contains_key(&k) {
                let at = menu::place(x, y, app.cols, app.rows);
                t.menu = Some(menu::Menu { key: k, at, sel: 0 });
                fx.focus = Some(menu::ID.into());
            }
        }
        Msg::Menu(m) => menu_update(app, m, fx),
        Msg::PasteClip(k) => match &app.jobs {
            Some(j) => j.run(move |out| {
                out(match neil_ui::clip::paste() {
                    Ok(s) => RootMsg::Term(Msg::PasteTo(k, s.to_string())),
                    Err(e) => RootMsg::Rt(crate::rt::RtMsg::Row(crate::views::toasts::Msg::Toast(
                        crate::ui::Kind::Warning,
                        format!("Nothing pasted: {e}"),
                    ))),
                })
            }),
            None => t.note = Some("Paste with your terminal's paste key".into()),
        },
        Msg::PasteTo(k, s) => {
            let modes = t.views.get(&k).map(|v| v.frame.modes).unwrap_or_default();
            t.write(&k, input::paste(&s, modes));
        }
        Msg::Find(k) => {
            if let Some(v) = t.views.get_mut(&k) {
                let f = v.find.get_or_insert_with(find::Find::default);
                f.editing = true;
            }
        }
        Msg::Full(k) => t.full = k,
        Msg::Session(m) => crate::views::stage::session::update(app, m, fx),
    }
}

/// Shows `key` without a host (tests deliver its frames as messages).
pub fn watch_only(app: &mut App, key: TermKey) {
    app.term.watch(key, None);
}

/// Ends the program of `key` (a shell tab closed); off the loop.
pub fn stop(app: &App, key: &TermKey) {
    app.term.send(Cmd::Stop(key.clone()));
}

fn screen_text(g: &Grid) -> String {
    let mut s = String::new();
    for r in &g.rows {
        s.extend(r.text().0);
        let n = s.trim_end_matches(' ').len();
        s.truncate(n);
        s.push('\n');
    }
    s.truncate(s.trim_end().len());
    s
}

/// Copies `text`: OSC 52 to the outer terminal (works over SSH and in tmux with
/// `set-clipboard on`), plus the system clipboard helper (wl-copy, xclip, pbcopy) as a
/// fallback on a local desktop, run off the loop. A strip note and a toast say how much.
fn copy(app: &mut App, fx: &mut Fx, text: &str) {
    if text.is_empty() {
        app.term.note = Some("Nothing to copy".into());
        return;
    }
    fx.emit.extend(select::osc52(text));
    let remote = ["SSH_CONNECTION", "SSH_TTY"]
        .iter()
        .any(|v| std::env::var_os(v).is_some());
    if let (Some(j), false) = (&app.jobs, remote) {
        let s = text.to_string();
        // Best effort: OSC 52 already went out; a missing helper is not an error here.
        j.run(move |_| {
            let _ = neil_ui::clip::copy_wait(&s);
        });
    }
    let n = text.chars().count();
    app.term.note = Some(format!("Copied {n} characters"));
    crate::views::toasts::toast(app, crate::ui::Kind::Success, &format!("Copied {n} chars"));
}

/// A message of the right-click menu.
fn menu_update(app: &mut App, m: menu::MenuMsg, fx: &mut Fx) {
    let Some(open) = app.term.menu.as_mut() else {
        return;
    };
    let k = open.key.clone();
    let item = match m {
        menu::MenuMsg::Sel(i) => {
            open.sel = i.min(menu::ITEMS.len() - 1);
            return;
        }
        menu::MenuMsg::Close => None,
        menu::MenuMsg::Run(i) => Some(i),
    };
    app.term.menu = None;
    if let Some(v) = app.term.views.get(&k) {
        fx.focus = Some(v.hit.to_string());
    }
    match item {
        Some(menu::Item::Copy) => update(app, Msg::Copy(k), fx),
        Some(menu::Item::Paste) => update(app, Msg::PasteClip(k), fx),
        Some(menu::Item::SelectAll) => {
            if let Some(v) = app.term.views.get_mut(&k) {
                let last = v.frame.first_line() + v.frame.grid.rows.len().saturating_sub(1);
                let mut s = select::Selection::start((0, 0), select::Mode::Line, &v.frame.grid, 0);
                s.extend((last, 0), &v.frame.grid, v.frame.first_line());
                v.sel = Some(s);
            }
            update(app, Msg::Copy(k), fx);
        }
        Some(menu::Item::Clear) => {
            if let Some(v) = app.term.views.get_mut(&k) {
                v.sel = None;
            }
            app.term.note = None;
        }
        None => {}
    }
}

/// A key on a pane: in terminal focus it is routed to the PTY or to Neil, else it is a
/// pane key (enter, scroll, find).
fn key(app: &mut App, k: TermKey, ev: &KeyEvent, fx: &mut Fx) {
    let t = &mut app.term;
    let live = t.live(&k);
    let Some(v) = t.views.get_mut(&k) else { return };
    if let Some(f) = v.find.as_mut().filter(|f| f.editing) {
        let r = find::key(f, ev);
        let (q, cur) = (f.query.clone(), f.current());
        match r {
            find::FindKey::Edit | find::FindKey::Run => t.send(Cmd::Search(k, q)),
            find::FindKey::Older | find::FindKey::Newer => {
                if let Some(b) = cur {
                    t.set_back(&k, b);
                }
            }
            find::FindKey::Close => {
                v.find = None;
                t.set_back(&k, 0);
            }
            find::FindKey::Leave | find::FindKey::Ignore => {}
        }
        return;
    }
    let (modes, page) = (
        v.frame.modes,
        i32::from(v.pane.area.get().height.max(2) - 1),
    );
    if !live {
        let shift = ev.modifiers.contains(KeyModifiers::SHIFT);
        match ev.code {
            KeyCode::Enter => update(app, Msg::Enter(k), fx),
            KeyCode::PageUp if shift => update(app, Msg::Scroll(k, page), fx),
            KeyCode::PageDown if shift => update(app, Msg::Scroll(k, -page), fx),
            KeyCode::End => update(app, Msg::Live(k), fx),
            KeyCode::Char('/') => update(app, Msg::Find(k), fx),
            _ => {}
        }
        return;
    }
    match input::route(&mut t.prefix, ev, modes) {
        input::Route::Bytes(b) => {
            // Attachments staged for the session (`dialogs::attach`) go onto the prompt
            // line just before the user's own Enter: the user's key sends them.
            if b == b"\r" && k.tab == Tab::Agent {
                let staged = crate::views::dialogs::attach::take_for_send(app, &k.session);
                if !staged.is_empty() {
                    app.term.write(&k, input::paste(&staged, modes));
                }
            }
            app.term.write(&k, b);
        }
        input::Route::Armed => t.note = Some(PREFIX_HINT.into()),
        input::Route::Neil | input::Route::Drop => {}
        input::Route::Act(a) => {
            t.note = None;
            match a {
                input::Act::Leave => update(app, Msg::Leave, fx),
                input::Act::Copy => update(app, Msg::Copy(k), fx),
                input::Act::Find => update(app, Msg::Find(k), fx),
                input::Act::PageUp => update(app, Msg::Scroll(k, page), fx),
                input::Act::PageDown => update(app, Msg::Scroll(k, -page), fx),
                input::Act::FullScreen => {
                    let full = (t.full.as_ref() != Some(&k)).then_some(k);
                    update(app, Msg::Full(full), fx);
                }
                input::Act::Attach | input::Act::AttachClip => {
                    let clip = a == input::Act::AttachClip;
                    let id = k.session.clone();
                    let title = (app.home.snap.acts.iter().find(|x| x.key == id.as_str()))
                        .map(|x| x.title.clone())
                        .unwrap_or_default();
                    if k.tab != Tab::Agent {
                        app.term.note = Some("Attach works in the session's own tab".into());
                    } else {
                        if !clip {
                            update(app, Msg::Leave, fx);
                        }
                        crate::views::dialogs::attach::from_lane(app, id, title, clip, fx);
                    }
                }
                input::Act::Paste => update(app, Msg::PasteClip(k), fx),
                input::Act::Menu => {
                    // The menu is the reducer's (`Ctrl+K`); the terminal gives up the keys.
                    update(app, Msg::Leave, fx);
                    if let Ok(chord) = "ctrl+k".parse() {
                        let at = app.now_ms();
                        let ev = crate::views::stage::drive::In::Key {
                            chord,
                            typed: None,
                            repeat: false,
                        };
                        crate::views::stage::drive::feed(app, ev, at, fx);
                    }
                }
                a => {
                    if !crate::views::stage::session::act(app, k.clone(), a, fx) {
                        app.term.act = Some((k, a));
                    }
                }
            }
        }
    }
}

/// The keys a pane takes outside terminal focus (see [`key`]).
fn pane_key(ev: &KeyEvent) -> bool {
    let shift = ev.modifiers.contains(KeyModifiers::SHIFT);
    let plain = !ev
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER);
    plain
        && match ev.code {
            KeyCode::Enter | KeyCode::End | KeyCode::Char('/') => true,
            KeyCode::PageUp | KeyCode::PageDown => shift,
            _ => false,
        }
}

/// What the strip shows while a selection is up (it was copied when the drag ended).
pub const SEL_HINT: &str =
    "Selected · Ctrl+Shift+C or Ctrl+g c copy · right-click menu · Shift+drag over mouse apps";

/// What the strip shows while `Ctrl+g` waits for its key.
pub const PREFIX_HINT: &str =
    "Ctrl+g: Esc leave · g send Ctrl+g · c copy · / find · z full screen · [ ] tabs · s shell";

/// The cell of `ev` in the pane: (column, grid row).
fn cell(v: &View, ev: &MouseEvent) -> Option<(u16, usize)> {
    let a = v.pane.area.get();
    let x = ev.column.clamp(a.x, a.right().saturating_sub(1)) - a.x;
    let y = ev.row.clamp(a.y, a.bottom().saturating_sub(1));
    Some((x, row_at(&v.frame.grid, a, y)?))
}

fn mouse(app: &mut App, k: TermKey, ev: &MouseEvent, now: Instant, fx: &mut Fx) {
    if let Some(m) = app.term.menu.as_ref() {
        // The open menu takes the pointer: a row runs, hover selects, a press elsewhere closes.
        let i = menu::at(m, ev.column, ev.row);
        let msg = match (ev.kind, i) {
            (MouseEventKind::Down(MouseButton::Left), Some(i)) => {
                menu::MenuMsg::Run(menu::ITEMS[i])
            }
            (MouseEventKind::Moved | MouseEventKind::Drag(_), Some(i)) => menu::MenuMsg::Sel(i),
            (MouseEventKind::Down(_), None) => menu::MenuMsg::Close,
            _ => return,
        };
        return menu_update(app, msg, fx);
    }
    let t = &mut app.term;
    let Some(v) = t.views.get_mut(&k) else { return };
    let Some((col, row)) = cell(v, ev) else {
        return;
    };
    let shift = ev.modifiers.contains(KeyModifiers::SHIFT);
    let app_mouse = v.frame.modes.mouse != MouseMode::Off && v.back == 0 && !shift;
    let wheel = match ev.kind {
        MouseEventKind::ScrollUp => Some(WHEEL_LINES),
        MouseEventKind::ScrollDown => Some(-WHEEL_LINES),
        _ => None,
    };
    if let Some(d) = wheel {
        if app_mouse && t.focus.as_ref() == Some(&k) {
            let r = u16::try_from(row).unwrap_or(u16::MAX);
            if let Some(b) = input::mouse(ev, col, r, v.frame.modes) {
                t.write(&k, b);
            }
            return;
        }
        let b = v.back.saturating_add_signed(d as isize);
        t.set_back(&k, b);
        return;
    }
    let line = v.frame.first_line() + row;
    match ev.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            // A click gives the pane the keyboard (E4: click enters terminal focus).
            fx.focus = Some(v.hit.to_string());
            let count = match &t.press {
                Some(p)
                    if p.key == k
                        && p.at == (col, u16::try_from(row).unwrap_or(0))
                        && now.duration_since(p.when) <= MULTI_CLICK =>
                {
                    p.count % 3 + 1
                }
                _ => 1,
            };
            t.press = Some(Press {
                key: k.clone(),
                at: (col, u16::try_from(row).unwrap_or(0)),
                when: now,
                count,
                app: app_mouse,
            });
            if app_mouse {
                let r = u16::try_from(row).unwrap_or(u16::MAX);
                if let Some(b) = input::mouse(ev, col, r, v.frame.modes) {
                    t.focus = Some(k.clone());
                    t.write(&k, b);
                }
                return;
            }
            let mode = match count {
                2 => select::Mode::Word,
                3 => select::Mode::Line,
                _ => select::Mode::Char,
            };
            v.sel = Some(select::Selection::start(
                (line, col),
                mode,
                &v.frame.grid,
                v.frame.first_line(),
            ));
            t.focus = Some(k);
        }
        MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left) => {
            let up = matches!(ev.kind, MouseEventKind::Up(_));
            let Some(p) = t.press.as_ref().filter(|p| p.key == k) else {
                return;
            };
            let mut done = false;
            if p.app {
                let r = u16::try_from(row).unwrap_or(u16::MAX);
                if let Some(b) = input::mouse(ev, col, r, v.frame.modes) {
                    t.write(&k, b);
                }
            } else if let Some(s) = v.sel.as_mut() {
                s.extend((line, col), &v.frame.grid, v.frame.first_line());
                if up && s.is_empty() && p.count == 1 {
                    v.sel = None;
                }
                // The end of a selection copies it (as xterm's select-to-copy).
                done = up && v.sel.is_some();
            }
            if up {
                // Keep the press for a double click; only the drag ends.
                if let Some(p) = t.press.as_mut() {
                    p.app = false;
                }
            }
            if done {
                update(app, Msg::Copy(k), fx);
            }
        }
        MouseEventKind::Down(MouseButton::Right) if !app_mouse => {
            fx.focus = Some(v.hit.to_string());
            t.focus = Some(k.clone());
            update(app, Msg::OpenMenu(k, (ev.column, ev.row)), fx);
        }
        _ => {
            if app_mouse && t.focus.as_ref() == Some(&k) {
                let r = u16::try_from(row).unwrap_or(u16::MAX);
                if let Some(b) = input::mouse(ev, col, r, v.frame.modes) {
                    t.write(&k, b);
                }
            }
        }
    }
}

/// A raw mouse event for a terminal pane (before Neil's own click and drag handling): on
/// a pane, or anywhere while a press in a pane is held.
pub fn raw_mouse(
    app: &App,
    ev: &MouseEvent,
    under: Option<&Target>,
    now: Instant,
) -> Option<RootMsg> {
    let t = &app.term;
    let held = matches!(
        ev.kind,
        MouseEventKind::Drag(MouseButton::Left) | MouseEventKind::Up(MouseButton::Left)
    );
    let k = match (&t.press, held, &t.menu) {
        (_, _, Some(m)) => m.key.clone(),
        (Some(p), true, _) => p.key.clone(),
        _ => t.by_hit(&under?.id)?.clone(),
    };
    Some(RootMsg::Term(Msg::Mouse(k, *ev, now)))
}

/// Keys before the stage reducer (`Program::intercept`): in terminal focus every key is the
/// terminal's (routed by [`input::route`]); a full-screen terminal leaves with `Esc`.
pub fn intercept(app: &App, ev: &KeyEvent) -> Option<RootMsg> {
    let t = &app.term;
    let Some(k) = t.focus.as_ref() else {
        let esc = ev.modifiers.is_empty() && ev.code == KeyCode::Esc;
        if esc && t.full.is_some() {
            return Some(RootMsg::Term(Msg::Full(None)));
        }
        // The lanes route their Details pane's keys themselves (`lanes::details_key`): only
        // a find being typed is the pane's.
        if crate::views::lanes::on(app) {
            let k = crate::views::lanes::shown_term(app)?;
            let editing = (t.views.get(&k))
                .and_then(|v| v.find.as_ref())
                .is_some_and(|f| f.editing);
            return editing.then_some(RootMsg::Term(Msg::Key(k, *ev)));
        }
        // The pane of an open session (`SMsg::Open`) takes its own keys and `Esc`.
        let k = crate::views::stage::session::shown(app)?;
        let editing = (t.views.get(&k))
            .and_then(|v| v.find.as_ref())
            .is_some_and(|f| f.editing);
        if esc && !editing {
            let m = crate::views::stage::session::SMsg::Close;
            return Some(RootMsg::Term(Msg::Session(m)));
        }
        return (editing || pane_key(ev)).then_some(RootMsg::Term(Msg::Key(k, *ev)));
    };
    let v = t.views.get(k)?;
    let editing = v.find.as_ref().is_some_and(|f| f.editing);
    if !editing && input::route(&mut t.prefix.clone(), ev, v.frame.modes) == input::Route::Neil {
        return None;
    }
    Some(RootMsg::Term(Msg::Key(k.clone(), *ev)))
}

/// After every update: the session panes of the Stage show their agent terminals (read while
/// shown, dropped when no pane shows them), and terminal focus follows the reducer's
/// (`Mode::Terminal`, e.g. `Alt+T`).
pub fn sync(app: &mut App, fx: &mut Fx) {
    use neil_ui::stage::ObjectRef;
    let want = match &app.host.st.mode {
        neil_ui::Mode::Terminal { id } => Some(id.clone()),
        _ => None,
    };
    let shown: Vec<SessionId> = app
        .host
        .st
        .stage_vm
        .panes
        .iter()
        .filter_map(|p| match &p.object {
            ObjectRef::Session(id) => Some(id.clone()),
            _ => None,
        })
        .chain(app.term.sessions.open.clone())
        .chain(want.clone())
        .chain(app.term.focus.as_ref().map(|k| k.session.clone()))
        // A terminal activity's shell has no agent terminal.
        .filter(|s| !crate::views::lanes::is_term_id(s))
        .collect();
    let gone: Vec<TermKey> = app
        .term
        .views
        .iter()
        .filter(|(k, _)| k.tab == Tab::Agent && !shown.contains(&k.session))
        .map(|(k, _)| k.clone())
        .collect();
    for k in gone {
        update(app, Msg::Unwatch(k), fx);
    }
    for id in shown {
        let k = TermKey {
            session: id.clone(),
            tab: Tab::Agent,
        };
        if !app.term.views.contains_key(&k)
            && let Some(j) = app.jobs.as_ref()
        {
            let h = j.handle();
            let host = host::Session::new(h.orch.clone(), id, h.rt.clone());
            update(app, Msg::Watch(k, HostRef(host)), fx);
        }
    }
    // The reducer's terminal focus, on a change only.
    if want != app.term.reducer_focus {
        app.term.reducer_focus = want.clone();
        match want {
            Some(id) => {
                let k = crate::views::stage::session::shown_of(app, &id);
                if app.term.views.contains_key(&k) {
                    update(app, Msg::Enter(k), fx);
                }
            }
            None => {
                if app.term.focus.is_some() {
                    update(app, Msg::Leave, fx);
                }
            }
        }
    }
}

/// The reducer's local-shell commands (`ShellNew`, the hand-off, close). Capture and the
/// history list wait for the hub's history hook (4.4).
pub fn local(app: &mut App, c: neil_ui::view::LocalCmd, fx: &mut Fx) {
    use crate::views::stage::session::{self as s, SMsg};
    use neil_ui::view::LocalCmd as L;
    match c {
        L::Open {
            for_id,
            n,
            work_dir,
            command,
            ..
        } => s::start_shell(app, for_id, n, work_dir, &command, fx),
        L::Close { for_id, n } => {
            let k = TermKey {
                session: for_id,
                tab: Tab::Shell(n),
            };
            update(app, Msg::Session(SMsg::CloseShell(k)), fx);
        }
        L::CloseAll(id) => {
            let ns = app.term.sessions.tabs.get(&id).map(|t| t.shells.clone());
            for n in ns.unwrap_or_default() {
                let k = TermKey {
                    session: id.clone(),
                    tab: Tab::Shell(n),
                };
                update(app, Msg::Session(SMsg::CloseShell(k)), fx);
            }
        }
        _ => app.term.note = Some("The shell history arrives with the hub (4.4)".into()),
    }
}

/// A paste while a terminal has the keyboard.
pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    app.term.focus.as_ref()?;
    // A find being typed takes the paste as typed text (the shell's input rule), never
    // the shell.
    if finding(app) {
        return None;
    }
    Some(RootMsg::Term(Msg::Paste(s)))
}

/// Whether a terminal pane's find field has the keyboard: the focused pane's, the lanes'
/// Details pane's or the open session's.
pub fn finding(app: &App) -> bool {
    let t = &app.term;
    let k = match t.focus.clone() {
        Some(k) => Some(k),
        None if crate::views::lanes::on(app) => crate::views::lanes::shown_term(app),
        None => crate::views::stage::session::shown(app),
    };
    (k.and_then(|k| t.views.get(&k)))
        .and_then(|v| v.find.as_ref())
        .is_some_and(|f| f.editing)
}

/// The cell highlights of a view: the selection and the find matches on its rows.
fn marks(v: &View) -> Rc<[pane::Mark]> {
    let g = &v.frame.grid;
    let first = v.frame.first_line();
    let mut out = Vec::new();
    if let Some(s) = &v.sel {
        for (i, _) in g.rows.iter().enumerate() {
            if let Some((c0, c1)) = s.span(first + i, g.cols) {
                out.push(pane::Mark {
                    row: i as u16,
                    c0,
                    c1,
                    kind: pane::MarkKind::Selection,
                });
            }
        }
    }
    if let Some(f) = v.find.as_ref().filter(|f| !f.query.is_empty()) {
        let cur = f.current() == Some(v.frame.back);
        for (i, r) in g.rows.iter().enumerate() {
            for (c0, c1) in find::matches_in_row(r, &f.query) {
                let kind = if cur && i == 0 {
                    pane::MarkKind::Current
                } else {
                    pane::MarkKind::Match
                };
                out.push(pane::Mark {
                    row: i as u16,
                    c0,
                    c1,
                    kind,
                });
            }
        }
    }
    out.into()
}

/// The pane of terminal `k` (a leaf that grows), or `None` when it is not watched.
pub fn view(app: &App, k: &TermKey) -> Option<Node<RootMsg>> {
    let t = &app.term;
    let v = t.views.get(k)?;
    let live = t.live(k);
    let modes = v.frame.modes;
    let (key, prefix, editing) = (
        k.clone(),
        t.prefix,
        v.find.as_ref().is_some_and(|f| f.editing),
    );
    let on_key = Rc::new(move |ev: &KeyEvent| {
        if live && !editing {
            // Chords Neil keeps fall through to the app's keys.
            if input::route(&mut prefix.clone(), ev, modes) == input::Route::Neil {
                return None;
            }
        } else if !editing && !pane_key(ev) {
            // Outside terminal focus a pane takes only its own keys.
            return None;
        }
        Some(RootMsg::Term(Msg::Key(key.clone(), *ev)))
    });
    let leaf = pane::TermPane {
        id: v.hit.to_string().into(),
        frame: v.frame.clone(),
        state: v.pane.clone(),
        live_focus: live,
        marks: marks(v),
        on_key,
    };
    // The PTY follows the pane while it has the keyboard (an act of the person, I14).
    let resize = (live || t.full.as_ref() == Some(k))
        .then(|| t.feed.clone())
        .flatten()
        .map(|f| (f, k.clone(), v.sized.clone()));
    Some(Node::leaf("grow", Sized { leaf, resize }).id(&v.hit))
}

/// The grid size last asked of a PTY.
type SizeCell = Rc<Cell<Option<(u16, u16)>>>;

/// The pane leaf, plus the PTY size request after it painted.
struct Sized {
    leaf: pane::TermPane<RootMsg>,
    resize: Option<(Feed, TermKey, SizeCell)>,
}

impl crate::ui::Widget<RootMsg> for Sized {
    fn render(&self, area: Rect, buf: &mut ratatui::buffer::Buffer, cx: &crate::ui::RenderCx<'_>) {
        self.leaf.render(area, buf, cx);
        if let Some((f, k, sized)) = &self.resize {
            let s = (area.height, area.width);
            if area.height > 0 && area.width > 0 && sized.get() != Some(s) {
                sized.set(Some(s));
                f.send(Cmd::Size(k.clone(), s.0, s.1));
            }
        }
    }
    fn focusable(&self) -> bool {
        true
    }
    fn on_key(&self, key: &KeyEvent) -> Option<RootMsg> {
        crate::ui::Widget::on_key(&self.leaf, key)
    }
}
