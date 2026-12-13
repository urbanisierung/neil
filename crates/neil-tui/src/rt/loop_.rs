//! Neil's loop (plan 0.3, E1 option C).
//!
//! [`Core`] is the pure part: it routes one input or message, keeps one cached view per
//! state change and renders it into a buffer. The test driver uses it directly.
//! [`run`] is the real loop around it: it blocks on the wake channel (zero wake-ups while
//! idle), drains bursts, and draws at most once per [`FRAME_MIN`] inside a synchronized
//! update. The loop thread is marked: storage asserts it is never called from it (H3).

use crate::rt::hits::{self, HitMap, Mouse, MouseIn};
use crate::rt::input::Input;
use crate::rt::wake::Wake;
use crate::rt::{cursor, suspend};
use crate::ui::{Dispatch, Focus, Keymap, Node, NodeKind, Theme, dispatch, render};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Position, Rect};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

/// The most characters a paste types into a field that has no paste of its own.
const PASTE_TYPED: usize = 512;

/// The shortest time between two frames (draw coalescing; ~120 frames/s at most).
pub const FRAME_MIN: Duration = Duration::from_millis(8);

/// What the app tells the loop after an update.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fx {
    pub quit: bool,
    /// Move keyboard focus to this node id.
    pub focus: Option<String>,
    /// Ask for pointer motion (hover) reports, or stop.
    pub motion: Option<bool>,
    /// Bytes for the host terminal itself (OSC 52 copy), written before the next frame.
    pub emit: Vec<u8>,
}

/// A screen program driven by [`Core`]: Elm-style, but input routing is Neil's.
pub trait Program {
    type Msg: Clone + 'static;
    fn update(&mut self, msg: Self::Msg, fx: &mut Fx);
    /// The view of the current state. Built once per state change (cached by the loop);
    /// must not copy collections (H4) and must not do I/O (H3).
    fn view(&self) -> Node<Self::Msg>;
    /// A key that no focused widget took (after the focus ring's Tab handling).
    fn key(&self, _key: &KeyEvent, _kitty: bool) -> Option<Self::Msg> {
        None
    }
    /// A key before any widget or the focus ring sees it, while no modal is open: the
    /// program's own reducer takes the keys it owns (the stage: `Tab` is the next pane).
    fn intercept(&self, _key: &KeyEvent, _kitty: bool, _focus: Option<&str>) -> Option<Self::Msg> {
        None
    }
    /// The input rule: a typed key (a character, with or without `Shift`) while a text field
    /// of the program's own state has the keyboard. `Some` goes to that field before any
    /// widget, modal, keymap or shortcut sees the key, so no list or menu eats text.
    fn text_key(&self, _key: &KeyEvent) -> Option<Self::Msg> {
        None
    }
    fn mouse(&self, _ev: &MouseIn) -> Option<Self::Msg> {
        None
    }
    /// A mouse event before Neil's click and drag resolution, with the target under the
    /// pointer (terminal panes forward or select with full fidelity). `Some` takes it.
    fn raw_mouse(
        &self,
        _ev: &ratatui::crossterm::event::MouseEvent,
        _under: Option<&hits::Target>,
        _now: Instant,
    ) -> Option<Self::Msg> {
        None
    }
    fn paste(&self, _text: String) -> Option<Self::Msg> {
        None
    }
    /// Whether a text field has the keyboard: a paste [`paste`](Self::paste) does not take
    /// is then typed into it, character by character.
    fn typing(&self) -> bool {
        false
    }
    /// Whether keys are recorded for the key-latency probe (not while they go to a
    /// terminal: its echo comes from the PTY, not from Neil).
    fn key_latency(&self) -> bool {
        true
    }
    fn focus(&self, _gained: bool) -> Option<Self::Msg> {
        None
    }
    fn resize(&self, _cols: u16, _rows: u16) -> Option<Self::Msg> {
        None
    }
}

/// Counters for tests, the probe and the perf overlay.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub views: u64,
    pub draws: u64,
    pub msgs: u64,
    /// Returns from a blocking wait on the wake channel.
    pub wakeups: u64,
}

/// The loop's state around a [`Program`].
pub struct Core<P: Program> {
    pub app: P,
    pub theme: Theme,
    pub focus: Focus,
    pub kitty: bool,
    pub quit: bool,
    pub stats: Stats,
    ring: Vec<(String, Rect)>,
    view: Option<Node<P::Msg>>,
    keymap: Keymap<P::Msg>,
    hits: HitMap,
    mouse: Mouse,
    cursor: Option<cursor::Cursor>,
    dirty: bool,
    /// Probe self-test only: sleep this long in every view build.
    inject: Option<Duration>,
    /// Key -> flushed frame times, recorded when asked for (`record_latency`).
    pub latency: Option<Vec<Duration>>,
    /// With `latency`: frames that showed terminal output, as (frame time, output-to-frame
    /// time) (plan 2.6: the flood probe).
    pub term_frames: Vec<(Duration, Duration)>,
    key_at: Option<Instant>,
    /// A size the screen has not taken yet.
    resized: Option<(u16, u16)>,
    /// Bytes for the host terminal ([`Fx::emit`]), written before the next frame.
    pub emitted: Vec<u8>,
}

impl<P: Program> Core<P> {
    pub fn new(app: P, theme: Theme) -> Self {
        let inject = std::env::var("NEIL_TUI_INJECT_VIEW_SLEEP_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&ms| ms > 0)
            .map(Duration::from_millis);
        Self {
            app,
            theme,
            focus: Focus::default(),
            kitty: false,
            quit: false,
            stats: Stats::default(),
            ring: Vec::new(),
            view: None,
            keymap: Keymap::new(),
            hits: HitMap::default(),
            mouse: Mouse::default(),
            cursor: None,
            dirty: true,
            inject,
            latency: None,
            term_frames: Vec::new(),
            key_at: None,
            resized: None,
            emitted: Vec::new(),
        }
    }

    /// Whether the screen changed since the last draw.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// The hit map of the last frame.
    pub fn hits(&self) -> &HitMap {
        &self.hits
    }

    /// The cursor the last frame asked for.
    pub fn cursor(&self) -> Option<cursor::Cursor> {
        self.cursor
    }

    /// Applies one message; the cached view is dropped (the state changed).
    pub fn msg(&mut self, m: P::Msg) {
        let mut fx = Fx::default();
        self.app.update(m, &mut fx);
        self.stats.msgs += 1;
        self.apply(fx);
        self.view = None;
        self.dirty = true;
    }

    fn apply(&mut self, fx: Fx) {
        if fx.quit {
            self.quit = true;
        }
        if let Some(id) = fx.focus {
            self.focus.set(&id);
        }
        if let Some(m) = fx.motion {
            self.mouse.motion = m;
        }
        if !fx.emit.is_empty() {
            self.emitted.extend(fx.emit);
            self.dirty = true;
        }
    }

    fn view(&mut self) -> &Node<P::Msg> {
        if self.view.is_none() {
            self.stats.views += 1;
            if let Some(d) = self.inject {
                std::thread::sleep(d);
            }
            self.view = Some(self.app.view());
        }
        self.view.as_ref().expect("just built")
    }

    /// The focus ring: every id of the last frame, or only the modal's while one is open.
    fn ring_ids(&mut self) -> Vec<String> {
        let ring = std::mem::take(&mut self.ring);
        let view = self.view();
        let ids = match view.active_modal() {
            Some(m) => ring
                .iter()
                .filter(|(id, _)| m.find(id).is_some())
                .map(|(id, _)| id.clone())
                .collect(),
            None => ring.iter().map(|(id, _)| id.clone()).collect(),
        };
        self.ring = ring;
        ids
    }

    /// Routes one input.
    pub fn input(&mut self, input: Input, now: Instant) {
        match input {
            Input::Key(k) => self.key(&k),
            Input::Mouse(m) => {
                if !self.mouse.captured() {
                    let under = self.hits.at(m.column, m.row).filter(|t| !t.is_block());
                    if let Some(msg) = self.app.raw_mouse(&m, under, now) {
                        self.msg(msg);
                        return;
                    }
                }
                if !self.mouse.captured() && self.kit_mouse(&m) {
                    return;
                }
                let Some(ev) = self.mouse.feed(m, &self.hits, now) else {
                    return;
                };
                if matches!(ev.act, hits::MouseAct::Click { .. } | hits::MouseAct::Right) {
                    self.click_focus(ev.x, ev.y);
                }
                if let Some(m) = self.app.mouse(&ev) {
                    self.msg(m);
                }
            }
            Input::Paste(s) => {
                let typing = self.app.typing();
                // A kit text field with the keyboard takes the paste whole (newlines kept,
                // its own cap) when the program has no paste of its own.
                let own = self.app.paste(s.clone());
                match own.or_else(|| self.kit_paste(&s)) {
                    Some(m) => self.msg(m),
                    // The input rule: a paste no field handler takes goes to the field with
                    // the keyboard as typed characters (one line; bounded, the loop stays
                    // responsive).
                    None if typing => {
                        for c in s.chars().take(PASTE_TYPED).map(|c| match c {
                            '\n' | '\t' => ' ',
                            c => c,
                        }) {
                            self.key(&KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
                        }
                    }
                    None => {}
                }
            }
            Input::Focus(g) => {
                if let Some(m) = self.app.focus(g) {
                    self.msg(m);
                }
            }
            Input::Resize(w, h) => {
                self.dirty = true;
                self.resized = Some((w, h));
                if let Some(m) = self.app.resize(w, h) {
                    self.msg(m);
                }
            }
        }
    }

    fn key(&mut self, k: &KeyEvent) {
        let focused = self.focus.current().map(str::to_owned);
        self.view();
        if let Some(m) = self.app.text_key(k) {
            self.msg(m);
            return;
        }
        let view = self.view.as_ref().expect("built above");
        if view.active_modal().is_none()
            && let Some(m) = self.app.intercept(k, self.kitty, focused.as_deref())
        {
            self.msg(m);
            return;
        }
        let view = self.view.as_ref().expect("built above");
        let node = focused.as_deref().and_then(|id| view.find(id));
        let d = dispatch(k, view.active_modal(), node, &self.keymap);
        match d {
            Dispatch::Msg(m) => self.msg(m),
            Dispatch::FocusNext => {
                let ids = self.ring_ids();
                self.focus.next(&ids);
                self.dirty = true;
            }
            Dispatch::FocusPrev => {
                let ids = self.ring_ids();
                self.focus.prev(&ids);
                self.dirty = true;
            }
            // `Unhandled`, and `Prefix` (Neil binds no key sequences) and later variants.
            _ => {
                if let Some(m) = self.app.key(k, self.kitty) {
                    self.msg(m);
                }
            }
        }
    }

    /// The focused node when it is a kit text field (a leaf widget that owns text).
    fn kit_field(&mut self, id: Option<&str>) -> Option<&Node<P::Msg>> {
        let id = id?.to_owned();
        let node = self.view().find(&id)?;
        matches!(node.kind(), NodeKind::Leaf(w) if w.owns_text()).then_some(node)
    }

    /// A paste for a focused kit text field: its own `on_paste` (newlines kept).
    fn kit_paste(&mut self, s: &str) -> Option<P::Msg> {
        let id = self.focus.current().map(str::to_owned);
        self.kit_field(id.as_deref())?.on_paste(s)
    }

    /// A left press or a wheel notch on a kit text field: the field places the caret (or
    /// scrolls) from the rect it was drawn into, and a press focuses it. Neil's own targets
    /// are untouched: only a leaf that owns text is asked.
    fn kit_mouse(&mut self, m: &ratatui::crossterm::event::MouseEvent) -> bool {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind as K};
        let press = matches!(m.kind, K::Down(MouseButton::Left));
        if !press && !matches!(m.kind, K::ScrollUp | K::ScrollDown) {
            return false;
        }
        let Some((id, rect)) = self.field_at(m.column, m.row) else {
            return false;
        };
        let mut ev = cascivo_tui::events::Mouse::new(m.kind, m.column, m.row, Rect::default());
        ev.modifiers = m.modifiers;
        let Some(msg) = self
            .kit_field(Some(&id))
            .and_then(|n| n.handle_mouse_in(ev, rect))
        else {
            return false;
        };
        if press {
            self.click_focus(m.column, m.row);
        }
        self.msg(msg);
        true
    }

    /// The innermost focusable id under a cell that a click may reach (as
    /// [`click_focus`](Self::click_focus) decides), with its rect.
    fn field_at(&mut self, x: u16, y: u16) -> Option<(String, Rect)> {
        let p = Position::new(x, y);
        let (id, rect) = self
            .ring
            .iter()
            .filter(|(_, r)| r.contains(p))
            .min_by_key(|(_, r)| r.area())
            .cloned()?;
        let covered = self.hits.layer_at(x, y) > 0;
        let view = self.view();
        let in_modal = view.active_modal().is_some_and(|m| m.find(&id).is_some());
        ((!covered && view.active_modal().is_none()) || in_modal).then_some((id, rect))
    }

    /// Click-to-focus: the innermost node with an id under the pointer, unless a higher
    /// layer covers the point and the node is not inside the open modal.
    fn click_focus(&mut self, x: u16, y: u16) {
        let p = Position::new(x, y);
        let Some(id) = self
            .ring
            .iter()
            .filter(|(_, r)| r.contains(p))
            .min_by_key(|(_, r)| r.area())
            .map(|(id, _)| id.clone())
        else {
            return;
        };
        let covered = self.hits.layer_at(x, y) > 0;
        let view = self.view();
        let in_modal = view.active_modal().is_some_and(|m| m.find(&id).is_some());
        if (!covered && view.active_modal().is_none()) || in_modal {
            if self.focus.current() != Some(id.as_str()) {
                self.dirty = true;
            }
            self.focus.set(&id);
        }
    }

    /// Renders the cached view into `buf` (which covers the whole frame).
    pub fn draw(&mut self, buf: &mut Buffer) {
        let area = buf.area;
        hits::begin_frame();
        cursor::begin_frame();
        let theme = self.theme.clone();
        let focused = self.focus.current().map(str::to_owned);
        let view = self.view();
        let out = match render(view, area, buf, &theme, focused.as_deref()) {
            Ok(out) => out,
            Err(e) => {
                // A bad class is a bug in a view; show it rather than die.
                buf.set_string(
                    area.x,
                    area.y,
                    format!("view error: {e}"),
                    ratatui::style::Style::new(),
                );
                Default::default()
            }
        };
        self.ring = out.focus;
        let ids = self.ring_ids();
        self.focus.sync(&ids);
        self.hits = hits::end_frame();
        // A Neil leaf's request wins; else the caret a kit text field set while it drew.
        self.cursor = cursor::take().or_else(|| {
            out.cursor.map(|(x, y)| cursor::Cursor {
                at: Position::new(x, y),
                shape: cursor::Shape::Bar,
            })
        });
        self.stats.draws += 1;
        self.dirty = false;
    }
}

/// The output side of [`run`]: a ratatui terminal plus what the loop needs around a frame.
pub trait Screen {
    /// Draws one frame from `core`; returns the time it took to render and encode it
    /// (without waiting for the terminal to take the bytes).
    fn frame<P: Program>(&mut self, core: &mut Core<P>) -> std::io::Result<Duration>;
}

impl<B: ratatui::backend::Backend> Screen for ratatui::Terminal<B> {
    fn frame<P: Program>(&mut self, core: &mut Core<P>) -> std::io::Result<Duration> {
        let t0 = Instant::now();
        // The size comes from resize events: a fixed viewport never asks the terminal
        // (crossterm opens /dev/tty for every size query).
        if let Some((w, h)) = core.resized.take() {
            self.resize(Rect::new(0, 0, w, h))
                .map_err(|e| std::io::Error::other(e.to_string()))?;
        }
        let mut want = None;
        self.draw(|f| {
            core.draw(f.buffer_mut());
            want = core.cursor();
            if let Some(c) = want {
                f.set_cursor_position(c.at);
            }
        })
        .map_err(|e| std::io::Error::other(e.to_string()))?;
        Ok(t0.elapsed())
    }
}

/// A writer whose `flush` waits while `hold` is on: ratatui flushes inside its draw, the
/// loop flushes once the frame is encoded (so the frame's own time leaves out the wait for
/// a slow terminal).
pub struct Deferred<W: std::io::Write> {
    pub w: W,
    pub hold: std::rc::Rc<std::cell::Cell<bool>>,
}

impl<W: std::io::Write> Deferred<W> {
    pub fn new(w: W) -> Self {
        Self {
            w,
            hold: Default::default(),
        }
    }
}

impl<W: std::io::Write> std::io::Write for Deferred<W> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.w.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        if self.hold.get() {
            Ok(())
        } else {
            self.w.flush()
        }
    }
}

/// Synchronized output (DEC 2026) around each frame on a real terminal: no tearing.
pub struct Synced<W: std::io::Write>(
    pub ratatui::Terminal<ratatui::backend::CrosstermBackend<Deferred<W>>>,
    /// The writer's [`Deferred::hold`].
    pub std::rc::Rc<std::cell::Cell<bool>>,
);

impl<W: std::io::Write> Screen for Synced<W> {
    fn frame<P: Program>(&mut self, core: &mut Core<P>) -> std::io::Result<Duration> {
        let t0 = Instant::now();
        self.1.set(true);
        use ratatui::crossterm::{
            queue,
            terminal::{BeginSynchronizedUpdate, EndSynchronizedUpdate},
        };
        if !core.emitted.is_empty() {
            std::io::Write::write_all(self.0.backend_mut(), &std::mem::take(&mut core.emitted))?;
        }
        queue!(self.0.backend_mut(), BeginSynchronizedUpdate)?;
        self.0.frame(core)?;
        if let Some(c) = core.cursor() {
            queue!(self.0.backend_mut(), cursor::style(c.shape))?;
        }
        queue!(self.0.backend_mut(), EndSynchronizedUpdate)?;
        let took = t0.elapsed();
        self.1.set(false);
        std::io::Write::flush(self.0.backend_mut())?;
        Ok(took)
    }
}

/// Runs the loop until the app quits or a [`Wake::Quit`] arrives. Blocks on `rx` while
/// nothing is dirty; drains whatever arrived in one go; draws at most once per
/// [`FRAME_MIN`]. Returns the final stats.
pub fn run<P: Program, S: Screen>(
    core: &mut Core<P>,
    screen: &mut S,
    rx: &Receiver<Wake<P::Msg>>,
) -> std::io::Result<Stats> {
    neil_core::ui_thread::mark(true);
    let r = run_marked(core, screen, rx);
    neil_core::ui_thread::mark(false);
    r
}

fn run_marked<P: Program, S: Screen>(
    core: &mut Core<P>,
    screen: &mut S,
    rx: &Receiver<Wake<P::Msg>>,
) -> std::io::Result<Stats> {
    let mut last_draw: Option<Instant> = None;
    loop {
        if core.dirty() {
            let due = last_draw.map_or(Duration::ZERO, |t| FRAME_MIN.saturating_sub(t.elapsed()));
            if due.is_zero() {
                let took = screen.frame(core)?;
                let now = Instant::now();
                if core.latency.is_some() {
                    let fed = crate::term::take_out_stamp();
                    if fed > 0 {
                        let age = neil_core::activity::probe_ns().saturating_sub(fed);
                        core.term_frames.push((took, Duration::from_nanos(age)));
                    }
                }
                last_draw = Some(now);
                if let (Some(t), Some(v)) = (core.key_at.take(), core.latency.as_mut()) {
                    v.push(now - t);
                }
                continue;
            }
            match rx.recv_timeout(due) {
                Ok(w) => {
                    core.stats.wakeups += 1;
                    if handle(core, w) {
                        break;
                    }
                }
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match rx.recv() {
                Ok(w) => {
                    core.stats.wakeups += 1;
                    if handle(core, w) {
                        break;
                    }
                }
                Err(_) => break,
            }
        }
        // A burst: everything already queued is applied before the next frame.
        while let Ok(w) = rx.try_recv() {
            if handle(core, w) {
                return Ok(core.stats);
            }
        }
        if core.quit {
            break;
        }
    }
    Ok(core.stats)
}

/// Applies one wake; true to stop.
fn handle<P: Program>(core: &mut Core<P>, w: Wake<P::Msg>) -> bool {
    match w {
        Wake::Quit => return true,
        Wake::Msg(m) => core.msg(m),
        Wake::Input(i) => {
            let now = Instant::now();
            if core.latency.is_some()
                && core.key_at.is_none()
                && matches!(i, Input::Key(_))
                && core.app.key_latency()
            {
                core.key_at = Some(now);
            }
            core.input(i, now)
        }
    }
    core.quit
}

/// Panic text as it may be shown: secrets masked by the shared redactor.
pub fn panic_text(info: &str) -> String {
    neil_runner::Redactor::default().redact(info)
}

/// Installs a panic hook that restores the terminal first, then prints the panic through
/// the redactor (never raw to a terminal that is still in raw mode or the alt screen).
pub fn install_panic_hook(modes: suspend::Modes) {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        suspend::leave(&mut std::io::stdout(), modes);
        eprintln!("{}", panic_text(&info.to_string()));
        let _ = &prev;
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::wake;
    use crate::ui::{Text, col, text};
    use ratatui::backend::TestBackend;

    #[derive(Default)]
    struct Count {
        n: u32,
    }
    impl Program for Count {
        type Msg = u32;
        fn update(&mut self, m: u32, fx: &mut Fx) {
            if m == 0 {
                fx.quit = true;
            }
            self.n += m;
        }
        fn view(&self) -> Node<u32> {
            col("", [Node::from(text(format!("n={}", self.n)) as Text)])
        }
    }

    #[test]
    fn one_view_per_message() {
        let mut c = Core::new(Count::default(), Theme::default());
        let mut buf = Buffer::empty(Rect::new(0, 0, 20, 3));
        c.draw(&mut buf);
        c.draw(&mut buf);
        assert_eq!(c.stats.views, 1);
        for _ in 0..5 {
            c.msg(1);
            c.draw(&mut buf);
        }
        assert_eq!(c.stats.views, 6);
    }

    #[test]
    fn a_burst_is_one_draw_and_idle_never_wakes() {
        let (w, rx) = wake::channel::<u32>();
        for _ in 0..100 {
            w.send(1);
        }
        let t = std::thread::spawn(move || {
            let mut c = Core::new(Count::default(), Theme::default());
            let mut term = ratatui::Terminal::new(TestBackend::new(20, 3)).unwrap();
            let s = run(&mut c, &mut term, &rx).unwrap();
            (s, c.app.n)
        });
        // Let the loop take the burst, draw, then sit idle for 2 s.
        std::thread::sleep(Duration::from_millis(2_100));
        w.quit();
        let (s, n) = t.join().unwrap();
        assert_eq!(n, 100);
        // first frame + one frame for the whole burst (it may land before the first frame)
        assert!(s.draws <= 2, "{s:?}");
        // the burst: one wake (the rest drained); then the quit. Nothing while idle.
        assert!(s.wakeups <= 2, "{s:?}");
    }

    #[test]
    fn the_loop_thread_refuses_storage() {
        if !cfg!(debug_assertions) {
            return;
        }
        let (w, rx) = wake::channel::<u32>();
        struct Io;
        impl Program for Io {
            type Msg = u32;
            fn update(&mut self, _: u32, _: &mut Fx) {
                neil_core::ui_thread::assert_off("storage");
            }
            fn view(&self) -> Node<u32> {
                col("", [])
            }
        }
        w.send(1);
        let r = std::thread::spawn(move || {
            let mut c = Core::new(Io, Theme::default());
            let mut term = ratatui::Terminal::new(TestBackend::new(4, 1)).unwrap();
            run(&mut c, &mut term, &rx)
        })
        .join();
        assert!(
            r.is_err(),
            "storage on the loop thread must panic in debug builds"
        );
    }

    #[test]
    fn panic_text_is_redacted() {
        let tok = format!("ghp_{}", "a1B2".repeat(9));
        let t = panic_text(&format!("panicked at src/x.rs:1: bad header {tok}"));
        assert!(!t.contains(&tok), "{t}");
        assert!(t.contains("panicked at"));
    }
}
