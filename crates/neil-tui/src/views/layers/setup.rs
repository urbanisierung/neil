//! Setup (plan 4.4): first-run plan, the setup pages, and the safe-mode banner.
//!
//! The model is `neil_ui::setup` (`SetupUi`, `reduce`, `page_view`): this layer is its view
//! and its commands runner. Every `SetupCmd` effect blocks (detect, checks, the write, the
//! picker, `gh`), so each runs through [`Env::run`] off the loop thread and comes back as a
//! [`Msg`] (H3). Neil reads no token and nothing secret is shown (H2).
//!
//! The parent attaches the hooks once at start with [`attach`] (it also asks for [`boot`]).

use super::Layer;
use crate::rt::hits::{self, Target};
use crate::rt::input::chord_of;
use crate::rt::wake::Waker;
use crate::rt::{Fx, RtMsg};
use crate::rt::{MouseAct, MouseIn};
use crate::ui::{Node, Placement, RenderCx, Role, Widget, col, row, text};
use crate::{App, Msg as RootMsg};
use neil_core::onboard::{
    Detected, State as Saved,
    status::{ItemState, Page},
    write::Undo,
};
use neil_ui::handle::{AppHandle, ConfigStatus, SetupHooks, StatusFn};
use neil_ui::keymap::{ChordFocus, ChordOutcome, ChordScope, KeyChord};
use neil_ui::setup::{
    self, BoxKind, PageView, Screen, SetupCmd, SetupEvent, SetupUi, Snapshot, reduce,
};
use neil_ui::view::Tone;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Modifier, Style};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// One blocking job: runs off the loop thread, may answer with a message.
pub type Job = Box<dyn FnOnce() -> Option<Msg> + Send>;

/// What the layer needs from the app: the hooks, a way to run a job off the loop, a timer and
/// a status watch. Built from the live handle by [`Env::live`]; tests build their own.
#[derive(Clone)]
pub struct Env {
    hooks: Arc<SetupHooks>,
    run: Arc<dyn Fn(Job) + Send + Sync>,
    later: Arc<dyn Fn(u64, Msg) + Send + Sync>,
    watch: Arc<dyn Fn(Arc<StatusFn>) + Send + Sync>,
}

impl Env {
    /// The hooks (the scope layer reads and writes through the same ones).
    pub(super) fn hooks(&self) -> &SetupHooks {
        &self.hooks
    }
    pub(super) fn hooks_arc(&self) -> Arc<SetupHooks> {
        self.hooks.clone()
    }
    /// Runs a job off the loop thread; its answer is routed as a setup message.
    pub(super) fn spawn(&self, job: Job) {
        (self.run)(job);
    }

    pub fn new(
        hooks: SetupHooks,
        run: impl Fn(Job) + Send + Sync + 'static,
        later: impl Fn(u64, Msg) + Send + Sync + 'static,
        watch: impl Fn(Arc<StatusFn>) + Send + Sync + 'static,
    ) -> Self {
        Self {
            hooks: Arc::new(hooks),
            run: Arc::new(run),
            later: Arc::new(later),
            watch: Arc::new(watch),
        }
    }

    /// The live environment: jobs on the app's runtime, a 1 s status watch that wakes the
    /// loop only when the status changed. `None` when the handle has no setup hooks.
    pub fn live(h: &Arc<AppHandle>, w: &Waker<RootMsg>) -> Option<Self> {
        let s = h.setup.as_ref()?;
        let hooks = SetupHooks {
            status: s.status.clone(),
            detect: s.detect.clone(),
            check: s.check.clone(),
            validator: s.validator.clone(),
            target: s.target.clone(),
            write_config: s.write_config.clone(),
            open_file: s.open_file.clone(),
            check_config: s.check_config.clone(),
            test_notify: s.test_notify.clone(),
            state_dir: s.state_dir.clone(),
            no_setup: s.no_setup,
            paths: s.paths.clone(),
            complete: s.complete.clone(),
            gh_repos: s.gh_repos.clone(),
            pick_folder: s.pick_folder.clone(),
            read_config: s.read_config.clone(),
            probe: s.probe.clone(),
            home: s.home.clone(),
            find_checkout: s.find_checkout.clone(),
        };
        let (rt, wk) = (h.rt.clone(), w.clone());
        let run = {
            let (rt, w) = (rt.clone(), wk.clone());
            move |job: Job| {
                let w = w.clone();
                rt.spawn_blocking(neil_core::task::blocking(move || {
                    if let Some(m) = job() {
                        w.send(wrap(m));
                    }
                }));
            }
        };
        let later = {
            let (rt, w) = (rt.clone(), wk.clone());
            move |ms: u64, m: Msg| {
                let w = w.clone();
                rt.spawn(neil_core::task::boxed(async move {
                    tokio::time::sleep(Duration::from_millis(ms)).await;
                    w.send(wrap(m));
                }));
            }
        };
        let watch = move |f: Arc<StatusFn>| {
            let w = wk.clone();
            rt.spawn(neil_core::task::boxed(async move {
                let mut last: Option<ConfigStatus> = None;
                loop {
                    let s = f();
                    if last.as_ref() != Some(&s) {
                        last = Some(s.clone());
                        if !w.send(wrap(Msg::Status(Box::new(s)))) {
                            return;
                        }
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }));
        };
        Some(Self::new(hooks, run, later, watch))
    }
}

/// What a load brings: the saved progress, detection and the config as setup sees it.
#[derive(Clone, Debug)]
pub struct Loaded {
    pub state: Saved,
    pub det: Detected,
    pub snap: Snapshot,
    pub status: ConfigStatus,
}

/// The undo of the last write, handed from the job that wrote to the layer.
#[derive(Clone)]
pub struct Slot(Arc<Mutex<Option<Undo>>>);

impl std::fmt::Debug for Slot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Slot")
    }
}

#[derive(Default)]
pub struct State {
    env: Option<Env>,
    ui: Option<SetupUi>,
    status: ConfigStatus,
    /// A load made by [`boot`], used when the layer opens by itself.
    preloaded: Option<Loaded>,
    undo: Option<Slot>,
    t0: Option<Instant>,
    /// Top line set by PageUp / PageDown; `None`: the top, or following the cursor.
    manual: Option<usize>,
    /// The cursor moved: the window follows it.
    follow: bool,
    /// The top line the last frame drew (a frame cannot write state).
    top: std::cell::Cell<usize>,
    notice: Option<String>,
    tick_armed: bool,
    booted: bool,
    /// The page to show when the layer opens (set by [`request`]).
    want: Option<Page>,
    /// The exact file text the page's `Enter` would write.
    file_text: Option<String>,
}

impl State {
    /// The setup model, once loaded.
    pub fn ui(&self) -> Option<&SetupUi> {
        self.ui.as_ref()
    }

    /// The config status as the watch last reported it.
    pub fn status(&self) -> &ConfigStatus {
        &self.status
    }

    fn now_ms(&mut self) -> u64 {
        let t0 = *self.t0.get_or_insert_with(Instant::now);
        u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX)
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Once at start: watch the status and decide whether setup opens by itself.
    Boot,
    Status(Box<ConfigStatus>),
    Loaded(Box<Loaded>),
    /// An event for the reducer (a result from a job).
    Ev(SetupEvent),
    Detected(Box<Detected>),
    Written(Slot),
    /// A short message under the page.
    Toast(String),
    Tick,
    /// `Esc` (the overlay traps it so a text box can take it first).
    Esc,
    /// PageUp (-1) and PageDown (1).
    Scroll(i32),
    /// Wheel notches over the page (positive down): three lines each.
    Wheel(i32),
    /// A message of the scope wizard (its jobs run through this layer's runner).
    Scope(Box<super::scope::Msg>),
}

/// A layer message as the app routes it.
pub fn wrap(m: Msg) -> RootMsg {
    RootMsg::Layer(super::Msg::Setup(m))
}

/// Hands the live hooks to the layer and starts [`boot`] through the loop (call once, after
/// the app is made). A handle without setup hooks leaves setup out.
pub fn attach(app: &mut App, h: &Arc<AppHandle>, w: &Waker<RootMsg>) {
    if let Some(env) = Env::live(h, w) {
        install(app, env);
        w.send(wrap(Msg::Boot));
    }
}

/// Gives the layer its environment (tests, and [`attach`]).
pub fn install(app: &mut App, env: Env) {
    app.lu.setup.env = Some(env);
}

/// The environment the scope wizard runs its jobs in.
pub(super) fn env_of(app: &App) -> Option<Env> {
    app.lu.setup.env.clone()
}

/// Opens the first-start plan that waited behind the scope wizard (it was loaded, not shown).
pub(super) fn open_held(app: &mut App, fx: &mut Fx) {
    if app.lu.setup.preloaded.is_some() && !app.layers.contains(&Layer::Setup) {
        app.rt(RtMsg::OpenLayer(Layer::Setup), fx);
    }
}

/// Opens at `page` the next time the layer opens (the menu's "Setup: ..." entries).
pub fn request(app: &mut App, page: Page) {
    app.lu.setup.want = Some(page);
}

// ---------------------------------------------------------------------------------------
// Update

fn boot(app: &mut App, fx: &mut Fx) {
    let st = &mut app.lu.setup;
    let Some(env) = st.env.clone() else { return };
    if st.booted {
        return;
    }
    st.booted = true;
    st.status = (env.hooks.status)();
    (env.watch)(env.hooks.status.clone());
    if !env.hooks.no_setup {
        load(&env);
    }
    let _ = fx;
}

/// Reads the saved progress, detects the machine and reads the file, off the loop.
fn load(env: &Env) {
    let h = env.hooks.clone();
    (env.run)(Box::new(move || {
        let state = h.state_dir.as_deref().map(Saved::load).unwrap_or_default();
        let det = (h.detect)();
        let file = (h.read_config)();
        let status = (h.status)();
        let snap = setup::snapshot(
            file.as_ref().map(|(p, t)| (p.as_path(), t.as_str())),
            &status.problems,
            &h.validator,
            &det,
            &state,
            &*h.probe,
            h.home.as_deref(),
        );
        Some(Msg::Loaded(Box::new(Loaded {
            state,
            det,
            snap,
            status,
        })))
    }));
}

pub fn opened(app: &mut App, fx: &mut Fx) {
    let _ = fx;
    let st = &mut app.lu.setup;
    st.manual = None;
    st.follow = false;
    st.notice = None;
    st.ui = None;
    let Some(env) = st.env.clone() else { return };
    match st.preloaded.take() {
        Some(l) => build(st, &env, l),
        None => load(&env),
    }
}

fn build(st: &mut State, env: &Env, l: Loaded) {
    let h = &env.hooks;
    st.status = l.status;
    let mut ui = SetupUi::new(l.det, l.state, l.snap, true).with_validator(h.validator.clone());
    if let Some(t) = &h.target {
        ui = ui.with_target(tilde(t, h.home.as_deref()));
    }
    if let Some(p) = st.want.take() {
        ui.open(p);
    }
    ui.now_ms = st.now_ms();
    st.ui = Some(ui);
    st.manual = None;
    st.follow = false;
    st.refresh_preview();
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Boot => boot(app, fx),
        Msg::Scope(m) => super::scope::update(app, *m, fx),
        Msg::Status(s) => app.lu.setup.status = *s,
        Msg::Loaded(l) => loaded(app, *l, fx),
        Msg::Ev(ev) => feed(app, ev, fx),
        Msg::Detected(d) => {
            feed(app, SetupEvent::Detected(d), fx);
            exec(app, SetupCmd::Refresh, fx);
        }
        Msg::Written(slot) => {
            app.lu.setup.undo = Some(slot);
            feed(app, SetupEvent::Written, fx);
        }
        Msg::Toast(t) => app.lu.setup.notice = Some(t),
        Msg::Tick => {
            app.lu.setup.tick_armed = false;
            feed(app, SetupEvent::Tick { now_ms: 0 }, fx);
        }
        Msg::Esc => feed(app, SetupEvent::Key(KeyChord::plain("esc")), fx),
        Msg::Scroll(d) => {
            let st = &mut app.lu.setup;
            let step = usize::from(app.rows.saturating_sub(10).max(3));
            let top = st.top.get();
            st.manual = Some(if d < 0 {
                top.saturating_sub(step)
            } else {
                top + step
            });
            st.follow = false;
        }
        Msg::Wheel(n) => {
            let st = &mut app.lu.setup;
            let top = st.top.get();
            let d = usize::try_from(n.unsigned_abs()).unwrap_or(1) * WHEEL_LINES;
            st.manual = Some(if n < 0 {
                top.saturating_sub(d)
            } else {
                top + d
            });
            st.follow = false;
        }
    }
}

fn loaded(app: &mut App, l: Loaded, fx: &mut Fx) {
    let Some(env) = app.lu.setup.env.clone() else {
        return;
    };
    let open = app.layers.contains(&Layer::Setup);
    if open && app.lu.setup.ui.is_none() {
        build(&mut app.lu.setup, &env, l);
        arm_tick(app);
        return;
    }
    app.lu.setup.status = l.status.clone();
    if open {
        return;
    }
    // At start: the plan opens by itself on a first run on built-in defaults (never in safe
    // mode, never with NEIL_NO_SETUP=1).
    let auto = !env.hooks.no_setup && !l.status.safe && l.status.defaults && !l.state.seen_plan;
    if auto {
        app.lu.setup.preloaded = Some(l);
        // The scope wizard goes first; the plan opens when it closes.
        if !super::scope::hold_plan(app) {
            app.rt(RtMsg::OpenLayer(Layer::Setup), fx);
        }
    }
}

/// One event into the reducer, then its commands.
fn feed(app: &mut App, ev: SetupEvent, fx: &mut Fx) {
    let st = &mut app.lu.setup;
    let now = st.now_ms();
    let is_key = matches!(ev, SetupEvent::Key(_) | SetupEvent::Input(_));
    let ev = match ev {
        SetupEvent::Tick { .. } => SetupEvent::Tick { now_ms: now },
        e => e,
    };
    let Some(ui) = st.ui.as_mut() else { return };
    ui.now_ms = ui.now_ms.max(now);
    let before = (ui.screen, ui.cursor);
    let cmds = reduce(ui, ev);
    if ui.screen != before.0 {
        st.manual = None;
        st.follow = false;
    } else if ui.cursor != before.1 {
        st.manual = None;
        st.follow = true;
    }
    if is_key {
        st.notice = None;
    }
    st.refresh_preview();
    for c in cmds {
        exec(app, c, fx);
    }
    arm_tick(app);
}

impl State {
    fn refresh_preview(&mut self) {
        self.file_text = self.ui.as_ref().and_then(|ui| {
            let Screen::Page(p) = ui.screen else {
                return None;
            };
            if ui.preview(p).is_empty() {
                return None;
            }
            ui.render(&ui.page_edits(p)).ok()
        });
    }
}

fn arm_tick(app: &mut App) {
    let st = &mut app.lu.setup;
    if st.tick_armed {
        return;
    }
    let (Some(env), Some(ui)) = (st.env.clone(), st.ui.as_ref()) else {
        return;
    };
    if let Some(ms) = ui.next_tick_in_ms() {
        st.tick_armed = true;
        (env.later)(ms.max(100), Msg::Tick);
    }
}

fn toast_job(env: &Env, f: impl FnOnce() -> String + Send + 'static) {
    (env.run)(Box::new(move || Some(Msg::Toast(f()))));
}

fn exec(app: &mut App, c: SetupCmd, fx: &mut Fx) {
    let Some(env) = app.lu.setup.env.clone() else {
        return;
    };
    let h = env.hooks.clone();
    match c {
        SetupCmd::Close => {
            app.layers.retain(|l| *l != Layer::Setup);
            let st = &mut app.lu.setup;
            st.ui = None;
            st.file_text = None;
        }
        SetupCmd::SaveState(s) => {
            if let Some(dir) = h.state_dir.clone() {
                toast_job_opt(&env, move || {
                    s.save(&dir)
                        .err()
                        .map(|e| format!("Setup progress not saved ({:?})", e.kind()))
                });
            }
        }
        SetupCmd::Write(t) => {
            if h.target.is_none() {
                feed(
                    app,
                    SetupEvent::WriteFailed(
                        "There is no place for the config file (HOME is not set). Run: neil init --config PATH".into(),
                    ),
                    fx,
                );
                return;
            }
            (env.run)(Box::new(move || {
                Some(match (h.write_config)(&t) {
                    Ok(u) => Msg::Written(Slot(Arc::new(Mutex::new(Some(u))))),
                    Err(e) => Msg::Ev(SetupEvent::WriteFailed(e)),
                })
            }));
        }
        SetupCmd::Undo => {
            let slot = app.lu.setup.undo.take();
            let Some(u) = slot.and_then(|s| s.0.lock().ok().and_then(|mut g| g.take())) else {
                app.lu.setup.notice = Some("Nothing to undo".into());
                return;
            };
            (env.run)(Box::new(move || {
                Some(match u.apply() {
                    Ok(()) => Msg::Ev(SetupEvent::Undone),
                    Err(e) => Msg::Toast(format!("Not undone: {e}")),
                })
            }));
        }
        SetupCmd::Detect => (env.run)(Box::new(move || {
            Some(Msg::Detected(Box::new((h.detect)())))
        })),
        SetupCmd::Refresh => {
            let Some(ui) = app.lu.setup.ui.as_ref() else {
                return;
            };
            let (det, state) = (ui.detected.clone(), ui.state.clone());
            (env.run)(Box::new(move || {
                let file = (h.read_config)();
                let extra = (h.status)().problems;
                let snap = setup::snapshot(
                    file.as_ref().map(|(p, t)| (p.as_path(), t.as_str())),
                    &extra,
                    &h.validator,
                    &det,
                    &state,
                    &*h.probe,
                    h.home.as_deref(),
                );
                Some(Msg::Ev(SetupEvent::Status(Box::new(snap))))
            }));
        }
        SetupCmd::Check { field, text } => (env.run)(Box::new(move || {
            let check = (h.check)(field, &text);
            Some(Msg::Ev(SetupEvent::Checked { field, text, check }))
        })),
        SetupCmd::Copy(t) => toast_job(&env, move || match neil_ui::clip::copy(&t) {
            Ok(()) => "Copied".into(),
            Err(e) => format!("Not copied: {e}"),
        }),
        SetupCmd::TestNotify => toast_job(&env, move || match (h.test_notify)() {
            Ok(()) => "Test notification sent".into(),
            Err(e) => format!("No test notification: {e}"),
        }),
        SetupCmd::PickFolder => (env.run)(Box::new(move || match (h.pick_folder)() {
            Ok(None) => None,
            Ok(Some(p)) => Some(Msg::Ev(SetupEvent::Picked(Some(tilde(
                &p,
                h.home.as_deref(),
            ))))),
            Err(_) => Some(Msg::Ev(SetupEvent::NoPicker)),
        })),
        SetupCmd::Complete { text } => (env.run)(Box::new(move || {
            let items = (h.complete)(&text);
            Some(Msg::Ev(SetupEvent::Completed { text, items }))
        })),
        SetupCmd::LoadGhRepos => (env.run)(Box::new(move || {
            Some(Msg::Ev(SetupEvent::GhRepos((h.gh_repos)())))
        })),
        SetupCmd::FindCheckout { slug } => (env.run)(Box::new(move || {
            let path = (h.find_checkout)(&slug).map(|p| tilde(&p, h.home.as_deref()));
            Some(Msg::Ev(SetupEvent::Checkout { slug, path }))
        })),
        SetupCmd::OpenFile { path, line } => {
            let Some(path) = path.or_else(|| h.target.clone()) else {
                app.lu.setup.notice = Some("No config file is known here".into());
                return;
            };
            toast_job(&env, move || match (h.open_file)(&path, line) {
                Ok(()) => format!("Opened {}", tilde(&path, h.home.as_deref())),
                Err(e) => format!("Not opened: {e}"),
            });
        }
        SetupCmd::LoginCheck { dir } => (env.run)(Box::new(move || {
            let present = login_present(&dir, h.home.as_deref());
            Some(Msg::Ev(SetupEvent::LoginChecked { dir, present }))
        })),
        SetupCmd::Notice(t) => app.lu.setup.notice = Some(t),
        SetupCmd::OpenCapabilities => {
            app.layers.retain(|l| *l != Layer::Setup);
            app.rt(RtMsg::OpenLayer(Layer::Capabilities), fx);
        }
        SetupCmd::OpenHub => {
            app.lu.setup.notice = Some("Integrations: run `neil connect` in a shell".into());
        }
        SetupCmd::OpenCloudGuide => {
            app.lu.setup.notice = Some("Cloud discovery guide: run `neil doctor cloud`".into());
        }
    }
}

fn toast_job_opt(env: &Env, f: impl FnOnce() -> Option<String> + Send + 'static) {
    (env.run)(Box::new(move || f().map(Msg::Toast)));
}

/// Whether a login folder holds a claude login: the presence of one of two files, never
/// their content (Neil reads no token).
fn login_present(dir: &str, home: Option<&std::path::Path>) -> bool {
    let p = match (dir.strip_prefix("~/"), home) {
        (Some(rest), Some(h)) => h.join(rest),
        _ => std::path::PathBuf::from(dir),
    };
    [".credentials.json", ".claude.json"]
        .iter()
        .any(|f| p.join(f).is_file())
}

/// `~/...` when under home, so the path shown is portable.
fn tilde(p: &std::path::Path, home: Option<&std::path::Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

// ---------------------------------------------------------------------------------------
// Keys

struct Scope(ChordFocus);

impl ChordScope for Scope {
    fn is_bound(&self, _: &KeyChord) -> bool {
        false
    }
    fn focus(&self) -> ChordFocus {
        self.0
    }
}

/// The text of the open box (or the repository filter), when keys type.
fn boxed_text(ui: &SetupUi) -> Option<String> {
    ui.field
        .as_ref()
        .map(|f| f.text.clone())
        .or_else(|| (ui.screen == Screen::Page(Page::Repos)).then(|| ui.filter.clone()))
}

fn ev(e: SetupEvent) -> Option<RootMsg> {
    Some(wrap(Msg::Ev(e)))
}

pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let ui = app.lu.setup.ui.as_ref()?;
    if ui.screen == Screen::Closed {
        return None;
    }
    match k.code {
        KeyCode::PageUp => return Some(wrap(Msg::Scroll(-1))),
        KeyCode::PageDown => return Some(wrap(Msg::Scroll(1))),
        _ => {}
    }
    let boxed = boxed_text(ui);
    let focus = if boxed.is_some() {
        ChordFocus::TextField
    } else {
        ChordFocus::Object
    };
    let (chord, typed) = match chord_of(k, &Scope(focus)) {
        ChordOutcome::Chord(c) => (Some(c), None),
        ChordOutcome::Text(t) => (None, Some(t)),
        ChordOutcome::Nothing => return None,
    };
    if let Some(cur) = boxed {
        if let Some(c) = &chord
            && c.key == "backspace"
            && !c.ctrl
            && !c.alt
        {
            let mut t = cur;
            t.pop();
            return ev(SetupEvent::Input(t));
        }
        let t = typed.clone().or_else(|| {
            chord
                .as_ref()
                .filter(|c| !c.ctrl && !c.alt && c.key.chars().count() == 1)
                .map(|c| {
                    if c.shift {
                        c.key.to_uppercase()
                    } else {
                        c.key.clone()
                    }
                })
        });
        if let Some(t) = t.filter(|t| !t.is_empty() && !t.chars().any(char::is_control)) {
            // While a box is empty the letters its page acts on act instead, so the hints
            // always work before typing starts.
            let step = match (ui.screen, t.as_str()) {
                (Screen::Page(Page::Repos), " ") => true,
                (Screen::Page(Page::Agents), "r" | "y" | "u")
                | (Screen::Page(Page::Repos), "s" | "b" | "r" | "u") => cur.is_empty(),
                _ => false,
            };
            if !step {
                return ev(SetupEvent::Input(format!("{cur}{t}")));
            }
        }
    }
    let c = chord.or_else(|| {
        let t = typed?;
        (t.chars().count() == 1).then(|| KeyChord::plain(&t).normalized())
    })?;
    forwardable(&c).then(|| wrap(Msg::Ev(SetupEvent::Key(c))))
}

/// The chords setup reads; every other (Ctrl+Q, Ctrl+K, ...) is left to the shell.
fn forwardable(c: &KeyChord) -> bool {
    if c.ctrl || c.alt || c.meta {
        return false;
    }
    matches!(
        c.key.as_str(),
        "enter" | "esc" | "tab" | "up" | "down" | " "
    ) || c.key.chars().count() == 1
}

pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    let ui = app.lu.setup.ui.as_ref()?;
    let cur = boxed_text(ui)?;
    let clean: String = s.chars().filter(|c| !c.is_control()).collect();
    ev(SetupEvent::Input(format!("{cur}{clean}")))
}

// ---------------------------------------------------------------------------------------
// Mouse

/// A pointer event on setup (`layer.setup.*` ids). A click is the event its key is: a row is
/// `Space`, a button or hint is its first key, a choice is its letter; the rail opens its
/// page (`Tab` / `Shift+Tab` walk the same pages) and a row's `->` line is the row's own
/// action. The wheel scrolls the page three lines a notch.
pub fn mouse(app: &App, m: &MouseIn) -> Option<RootMsg> {
    let t = m.target.as_ref()?;
    let ui = app.lu.setup.ui.as_ref()?;
    if ui.screen == Screen::Closed {
        return None;
    }
    if let MouseAct::Wheel(n) = m.act {
        return Some(wrap(Msg::Wheel(i32::from(n))));
    }
    let MouseAct::Click { .. } = m.act else {
        return None;
    };
    let i = t.item?;
    let chord = |hs: &[setup::SetupHint]| {
        let c = hs.get(i)?.keys.first()?.clone();
        forwardable(&c).then(|| wrap(Msg::Ev(SetupEvent::Key(c))))
    };
    match t.id.as_ref() {
        "layer.setup.rail" => {
            let p = setup::rail(ui).get(i)?.page;
            ev(SetupEvent::GoTo(p))
        }
        "layer.setup.row" => ev(SetupEvent::Click(i)),
        "layer.setup.action" => ev(SetupEvent::RowAction(i)),
        "layer.setup.button" => chord(&setup::page_view(ui)?.buttons),
        "layer.setup.hint" => match ui.screen {
            Screen::Plan => chord(&setup::plan_view(ui).hints),
            _ => chord(&setup::page_view(ui)?.hints),
        },
        "layer.setup.choice" => {
            let pv = setup::page_view(ui)?;
            let c = pv.choices.iter().flat_map(|(_, cs)| cs).nth(i)?;
            c.enabled.then(|| {
                wrap(Msg::Ev(SetupEvent::Key(
                    KeyChord::plain(&c.key).normalized(),
                )))
            })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------
// View

#[derive(Clone, Copy, PartialEq, Eq)]
enum Cls {
    Plain,
    Dim,
    Head,
    Good,
    Warn,
    Bad,
    Accent,
}

impl Cls {
    fn of(t: Tone) -> Self {
        match t {
            Tone::Neutral => Cls::Dim,
            Tone::Good => Cls::Good,
            Tone::Attention => Cls::Warn,
            Tone::Warn => Cls::Bad,
            Tone::You => Cls::Accent,
        }
    }
    fn style(self, base: Style, cx: &RenderCx<'_>) -> Style {
        let fg = |r| base.fg(cx.theme.color(r));
        match self {
            Cls::Plain => base,
            Cls::Dim => fg(Role::Muted),
            Cls::Head => base.add_modifier(Modifier::BOLD),
            Cls::Good => fg(Role::Success),
            Cls::Warn => fg(Role::Warning),
            Cls::Bad => fg(Role::Danger),
            Cls::Accent => fg(Role::Accent).add_modifier(Modifier::BOLD),
        }
    }
}

type Seg = (String, Cls, Option<Target>);

struct Body {
    lines: Vec<Seg>,
    cursor: Option<usize>,
    w: usize,
    /// The target the lines pushed now carry (a row and its detail lines).
    hit: Option<Target>,
}

impl Body {
    fn push(&mut self, t: impl Into<String>, c: Cls) {
        self.lines.push((t.into(), c, self.hit.clone()));
    }
    fn blank(&mut self) {
        if self.lines.last().is_some_and(|l| !l.0.is_empty()) {
            self.push("", Cls::Plain);
        }
    }
    /// Word-wrapped text; continuation lines use `indent`.
    fn para(&mut self, indent: &str, t: &str, c: Cls) {
        let w = self.w.saturating_sub(indent.chars().count()).max(10);
        let mut cur = String::new();
        for word in t.split_whitespace() {
            if !cur.is_empty() && cur.chars().count() + 1 + word.chars().count() > w {
                self.push(format!("{indent}{cur}"), c);
                cur.clear();
            }
            if !cur.is_empty() {
                cur.push(' ');
            }
            cur.push_str(word);
        }
        if !cur.is_empty() {
            self.push(format!("{indent}{cur}"), c);
        }
    }
    /// A file's text, line by line, exactly as it is.
    fn file(&mut self, t: &str) {
        for l in t.lines() {
            self.push(format!("| {l}"), Cls::Plain);
        }
        if t.is_empty() {
            self.push("| (empty file)", Cls::Dim);
        }
    }
}

/// The problems of the config, every one with its place and words, and the notes the status
/// carries (safe mode, a restart, the data dir, ignored local keys).
fn status_lines(app: &App, ui: Option<&SetupUi>, full: bool, b: &mut Body) {
    let st = &app.lu.setup.status;
    let mut problems = st.problems.clone();
    if let Some(ui) = ui {
        for p in &ui.snap.problems {
            if !problems.contains(p) {
                problems.push(p.clone());
            }
        }
    }
    let notes = st.restart_needed || st.data_dir_note.is_some() || st.local_note.is_some();
    if !st.safe && problems.is_empty() && !notes {
        return;
    }
    if !full {
        if !problems.is_empty() {
            let n = problems.len();
            b.push(
                format!(
                    "The config has {n} problem{}: see the Config file page.",
                    if n == 1 { "" } else { "s" }
                ),
                Cls::Warn,
            );
            b.blank();
        }
        return;
    }
    if !problems.is_empty() {
        let sm = neil_ui::model::SafeMode::new(problems);
        let v = neil_ui::view::safe_mode_view(&sm);
        b.push(
            if st.safe {
                v.banner.clone()
            } else {
                format!("The config file is invalid now: {}", v.banner)
            },
            Cls::Bad,
        );
        if st.safe {
            b.para("", neil_ui::stage::safe_pane::NOTE, Cls::Dim);
        } else {
            b.para("", "The running settings stay in effect.", Cls::Dim);
        }
        for r in &v.rows {
            let key = r
                .key
                .as_deref()
                .map(|k| format!(" ({k})"))
                .unwrap_or_default();
            b.push(format!("{}. {}{key}", r.n, r.location), Cls::Head);
            b.para("   ", &r.message, Cls::Plain);
            if let Some(e) = &r.explanation {
                b.para("   ", e, Cls::Dim);
            }
        }
    }
    if st.restart_needed {
        let t = if st.safe {
            "The config is valid again. Restart Neil to leave safe mode."
        } else {
            "The config file changed. Restart Neil to apply it."
        };
        b.push(t, Cls::Warn);
    }
    if let Some(n) = &st.data_dir_note {
        b.para("", n, Cls::Warn);
    }
    if let Some(n) = &st.local_note {
        b.para("", n, Cls::Warn);
    }
    b.blank();
}

fn mark(status: &str) -> &'static str {
    match status {
        "done" => "+",
        "broken" => "x",
        "skipped" => "-",
        "missing" => "o",
        _ => " ",
    }
}

fn rail_line(ui: &SetupUi, w: usize) -> String {
    let items = setup::rail(ui);
    let full = items
        .iter()
        .map(|r| {
            if r.current {
                format!("[{}]", r.title)
            } else {
                format!("{}{}", mark(&r.status), r.title)
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    if full.chars().count() <= w {
        return full;
    }
    match items.iter().position(|r| r.current) {
        Some(i) => format!("{}/{}  {}", i + 1, items.len(), items[i].title),
        None => String::new(),
    }
}

fn page_lines(app: &App, ui: &SetupUi, pv: &PageView, b: &mut Body) {
    let st = &app.lu.setup;
    status_lines(app, Some(ui), pv.page == Page::Config, b);
    if !pv.intro.is_empty() {
        b.para("", &pv.intro, Cls::Dim);
    }
    if !pv.profile.is_empty() {
        b.push(pv.profile.clone(), Cls::Accent);
    }
    match &pv.claude {
        Some(setup::ClaudeView::Missing { install, searched }) => {
            b.push("Claude was not found on this computer.", Cls::Warn);
            b.push(format!("Install it with: {install}"), Cls::Plain);
            if !searched.is_empty() {
                b.para("", &format!("Looked in: {}", searched.join(", ")), Cls::Dim);
            }
        }
        Some(setup::ClaudeView::Checking) => b.push("Checking for Claude...", Cls::Dim),
        None => {}
    }
    let mut flat = 0;
    for (head, choices) in &pv.choices {
        b.blank();
        b.push(head.clone(), Cls::Head);
        for c in choices {
            let dot = if c.on { "(*)" } else { "( )" };
            let cls = if c.enabled { Cls::Plain } else { Cls::Dim };
            b.hit = c
                .enabled
                .then(|| Target::new("layer.setup.choice").item(flat));
            flat += 1;
            b.push(format!("  [{}] {dot} {}", c.key, c.label), cls);
            b.hit = None;
        }
    }
    if !pv.rows.is_empty() || pv.empty.is_some() {
        b.blank();
        if !pv.rows_title.is_empty() {
            b.push(pv.rows_title.clone(), Cls::Head);
        }
    }
    if let Some(f) = &pv.filter {
        b.push(format!("Filter: {f}_"), Cls::Plain);
    }
    let mut group = String::new();
    for (n, r) in pv.rows.iter().enumerate() {
        if r.group != group && !r.group.is_empty() {
            b.push(r.group.clone(), Cls::Dim);
        }
        group.clone_from(&r.group);
        let cur = if r.cursor { ">" } else { " " };
        let check = match r.check {
            Some(true) => "[x] ",
            Some(false) => "[ ] ",
            None => "",
        };
        let tag = r
            .tag
            .as_ref()
            .map(|t| format!("  [{}]", t.text))
            .unwrap_or_default();
        let cls = if r.cursor {
            Cls::Accent
        } else {
            r.tag.as_ref().map_or(Cls::Plain, |t| Cls::of(t.tone))
        };
        if r.cursor {
            b.cursor = Some(b.lines.len());
        }
        b.hit = Some(Target::new("layer.setup.row").item(n));
        b.push(format!("{cur} {check}{}{tag}", r.label), cls);
        if !r.detail.is_empty() {
            b.para("      ", &r.detail, Cls::Dim);
        }
        if let Some(c) = &r.command {
            b.push(format!("      $ {c}"), Cls::Plain);
        }
        if let Some(a) = &r.action {
            b.hit = Some(Target::new("layer.setup.action").item(n));
            b.push(format!("      -> {a}"), Cls::Accent);
        }
        b.hit = None;
    }
    if pv.rows.is_empty()
        && let Some(e) = &pv.empty
    {
        b.para("", e, Cls::Dim);
    }
    if let Some(i) = &pv.input {
        b.blank();
        b.push(format!("{}: {}_", i.label, i.text), Cls::Accent);
        if i.text.is_empty() && !i.placeholder.is_empty() {
            b.push(format!("  e.g. {}", i.placeholder), Cls::Dim);
        }
        if let Some(p) = &i.problem {
            b.para("  ", p, Cls::Bad);
        } else if i.ok && !i.ok_note.is_empty() {
            b.para("  ", &i.ok_note, Cls::Good);
        }
        if let Some(s) = &i.suggestion {
            b.push(format!("  Tab accepts: {s}"), Cls::Plain);
        }
        for (n, c) in i.completions.iter().enumerate() {
            let m = if n == i.completion { ">" } else { " " };
            b.push(format!("  {m} {c}"), Cls::Plain);
        }
    }
    for n in &pv.notes {
        b.blank();
        b.para("", n, Cls::Dim);
    }
    if let Some(e) = &pv.error {
        b.blank();
        b.para("", e, Cls::Bad);
    }
    // What Enter writes, as the exact text of the file, before anything is written.
    if !pv.pending.is_empty() {
        b.blank();
        b.push(format!("Enter writes {} with:", ui.target), Cls::Head);
        for p in &pv.pending {
            b.para("  ", p, Cls::Plain);
        }
        if let Some(t) = &st.file_text {
            b.blank();
            b.push(
                "The file will read exactly (nothing is written until you press Enter):",
                Cls::Head,
            );
            b.file(t);
        }
    } else if pv.page == Page::Review {
        b.blank();
        match &ui.snap.text {
            Some(t) => {
                b.push(format!("{} now:", ui.target), Cls::Head);
                b.file(t);
            }
            None => b.para(
                "",
                &format!(
                    "No config file yet: Neil runs on built-in defaults. Each page writes {} only when you press Enter on it.",
                    ui.target
                ),
                Cls::Dim,
            ),
        }
    }
    if !pv.keys.is_empty() {
        b.blank();
        b.push("Settings this page sets:", Cls::Head);
        for k in &pv.keys {
            b.para(
                "  ",
                &format!("{}: {} (default {})", k.key, k.summary, k.default),
                Cls::Dim,
            );
        }
    }
}

fn plan_lines(app: &App, ui: &SetupUi, b: &mut Body) -> (String, Vec<setup::SetupHint>) {
    let pv = setup::plan_view(ui);
    status_lines(app, Some(ui), true, b);
    b.para("", &pv.subtitle, Cls::Dim);
    b.blank();
    for l in &pv.lines {
        let req = if l.required { "*" } else { " " };
        b.push(
            format!("{req} {}: {}  [{}]", l.title, l.value, l.tag.text),
            Cls::of(l.tag.tone),
        );
        b.para("    ", &l.help, Cls::Dim);
    }
    b.blank();
    b.para("", &pv.note, Cls::Dim);
    (pv.title, pv.hints)
}

/// Footer hints and buttons as chips: the text of each and, when a click on it is the key
/// it names, its target (`id`, item = its place in the list).
type Chip = (String, Option<Target>);

fn chips(hs: &[setup::SetupHint], id: &'static str) -> Vec<Chip> {
    hs.iter()
        .enumerate()
        .map(|(i, h)| {
            let h = h.hint();
            (
                format!("{} {}", h.keys, h.label),
                Some(Target::new(id).item(i)),
            )
        })
        .collect()
}

/// The chips as at most `max` lines, broken between chips.
fn wrap_chips(items: &[Chip], w: usize, max: usize) -> Vec<Vec<Chip>> {
    let mut out: Vec<Vec<Chip>> = vec![vec![]];
    let mut used = 0;
    for it in items.iter().filter(|c| !c.0.is_empty()) {
        let n = it.0.chars().count();
        if used > 0 && used + 2 + n > w {
            if out.len() == max {
                break;
            }
            out.push(vec![]);
            used = 0;
        }
        if used > 0 {
            used += 2;
        }
        used += n;
        out.last_mut().expect("one line").push(it.clone());
    }
    out
}

/// A line of chips as segments, two spaces between them.
fn chip_segs(line: &[Chip], cls: Cls) -> Vec<Seg> {
    let mut v: Vec<Seg> = Vec::new();
    for (i, (t, hit)) in line.iter().enumerate() {
        if i > 0 {
            v.push(("  ".into(), cls, None));
        }
        v.push((t.clone(), cls, hit.clone()));
    }
    v
}

/// The rail as segments: one per page when they all fit (a click opens the page), else the
/// short "n/m  title" text.
fn rail_segs(ui: &SetupUi, w: usize) -> Vec<Seg> {
    let items = setup::rail(ui);
    let text = rail_line(ui, w);
    let full: Vec<String> = items
        .iter()
        .map(|r| {
            if r.current {
                format!("[{}]", r.title)
            } else {
                format!("{}{}", mark(&r.status), r.title)
            }
        })
        .collect();
    if text != full.join(" ") {
        return vec![(text, Cls::Dim, None)];
    }
    let mut v: Vec<Seg> = Vec::new();
    for (i, t) in full.into_iter().enumerate() {
        if i > 0 {
            v.push((" ".into(), Cls::Dim, None));
        }
        v.push((t, Cls::Dim, Some(Target::new("layer.setup.rail").item(i))));
    }
    v
}

/// The hit layer of setup (over the stage and its layers).
const LAYER: u8 = 7;
/// Lines the wheel moves per notch.
const WHEEL_LINES: usize = 3;
const BODY: &str = "layer.setup.body";

/// One line of the box: segments side by side, each with its own target. The whole line
/// also answers the wheel.
struct Strip(Vec<Seg>, Cls);

impl<M> Widget<M> for Strip {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.is_empty() {
            return;
        }
        let old = hits::set_layer(LAYER);
        hits::push(area, Target::new(BODY));
        let base = cx.style().bg(cx.theme.color(Role::Surface2));
        buf.set_style(area, self.1.style(base, cx));
        let mut x = area.x;
        for (t, cls, hit) in &self.0 {
            if x >= area.right() {
                break;
            }
            let room = usize::from(area.right() - x);
            let shown = ellipsis(t, room);
            let (nx, _) = buf.set_stringn(x, area.y, &shown, room, cls.style(base, cx));
            if let Some(h) = hit {
                hits::push(Rect::new(x, area.y, nx - x, 1), h.clone());
            }
            x = nx;
        }
        hits::set_layer(old);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

/// A line of segments; the rest of the line takes the style `fill`.
/// `t` cut to `room` columns, ending in `…` when it did not fit.
fn ellipsis(t: &str, room: usize) -> String {
    let w = |c: char| ratatui::text::Span::raw(c.to_string()).width();
    if t.chars().map(w).sum::<usize>() <= room {
        return t.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in t.chars() {
        if used + w(c) + 1 > room {
            break;
        }
        used += w(c);
        out.push(c);
    }
    out.push('…');
    out
}

fn strip(class: &str, segs: Vec<Seg>, fill: Cls) -> Node<RootMsg> {
    Node::leaf(class, Strip(segs, fill))
}

pub fn view(app: &App) -> Node<RootMsg> {
    let st = &app.lu.setup;
    let inner = usize::from(app.cols.saturating_sub(5)).max(20);
    let h = usize::from(app.rows);
    let mut b = Body {
        lines: vec![],
        cursor: None,
        w: inner,
        hit: None,
    };
    let (head, rail, buttons, hints): (String, Vec<Seg>, Vec<Chip>, Vec<Chip>) = match &st.ui {
        None => {
            let t = if st.env.is_some() {
                "Reading the config..."
            } else {
                "Setup is not available here."
            };
            b.push(t, Cls::Dim);
            (
                "Setup".to_string(),
                vec![],
                vec![],
                vec![("Esc close".into(), None)],
            )
        }
        Some(ui) => match ui.screen {
            Screen::Plan => {
                let (title, hs) = plan_lines(app, ui, &mut b);
                (title, vec![], vec![], chips(&hs, "layer.setup.hint"))
            }
            Screen::Page(_) => match setup::page_view(ui) {
                Some(pv) => {
                    page_lines(app, ui, &pv, &mut b);
                    let tag = format!("[{}]", pv.tag.text);
                    (
                        format!("{}  {tag}", pv.kicker),
                        rail_segs(ui, inner),
                        chips(&pv.buttons, "layer.setup.button"),
                        chips(&pv.hints, "layer.setup.hint"),
                    )
                }
                None => (String::new(), vec![], vec![], vec![]),
            },
            Screen::Closed => (String::new(), vec![], vec![], vec![]),
        },
    };
    // Hints on at most two lines.
    let hint_lines = wrap_chips(&hints, inner, 2);
    // Header 2 lines, footer: message, buttons, hints; the border 2.
    let n = h.saturating_sub(6 + hint_lines.len()).max(3);
    let total = b.lines.len();
    let start = match (st.manual, b.cursor) {
        (Some(m), _) => m,
        (None, Some(c)) if st.follow => setup::window_start(c, total, n),
        _ => 0,
    }
    .min(total.saturating_sub(n));
    st.top.set(start);
    let mut body: Vec<Node<RootMsg>> = Vec::with_capacity(n);
    for l in b.lines.iter().skip(start).take(n) {
        body.push(strip("w-full h-1", vec![l.clone()], l.1));
    }
    let msg = match (&st.notice, st.ui.as_ref().and_then(|u| u.toast.as_ref())) {
        (Some(n), _) => n.clone(),
        (None, Some(t)) => {
            let undo = st.ui.as_ref().is_some_and(SetupUi::undo_live);
            format!("{}{}", t.text, if undo { "  (u undoes it)" } else { "" })
        }
        _ => String::new(),
    };
    let scroll = if start + n < total || start > 0 {
        format!(
            "PgUp/PgDn scroll {}-{}/{total}",
            start + 1,
            (start + n).min(total)
        )
    } else {
        String::new()
    };
    let mut children: Vec<Node<RootMsg>> = vec![
        text(head).class("truncate bold text-accent").into(),
        strip("w-full h-1", rail, Cls::Dim),
        col("grow", body),
        text(msg).class("truncate text-success").into(),
        row(
            "",
            [
                strip("grow", chip_segs(&buttons, Cls::Head), Cls::Head),
                Node::from(text(scroll).class("nowrap text-muted shrink-0")),
            ],
        ),
    ];
    for l in hint_lines {
        children.push(strip("w-full h-1", chip_segs(&l, Cls::Dim), Cls::Dim));
    }
    col("border rounded bg-surface2 px-1 w-full h-full", children)
        .title("Setup")
        .overlay(Placement::Center)
        .trap(|k| (k.code == KeyCode::Esc && k.modifiers.is_empty()).then(|| wrap(Msg::Esc)))
}

// ---------------------------------------------------------------------------------------
// Banner

/// The persistent config strip: safe mode while `ConfigStatus.safe`, and a file that is
/// invalid now or changed. The parent places it in the shell. `None`: nothing to say.
pub fn banner(app: &App) -> Option<Node<RootMsg>> {
    let st = &app.lu.setup.status;
    let n = st.problems.len();
    let (t, warn) = if st.safe && st.restart_needed {
        (
            "The config is valid again. Restart Neil to leave safe mode.".to_string(),
            false,
        )
    } else if st.safe {
        (
            format!(
                "Safe mode: the config has {n} problem{}. Sessions cannot start until it is fixed. Menu (Ctrl+K) > Setup lists them.",
                if n == 1 { "" } else { "s" }
            ),
            true,
        )
    } else if let Some(p) = st.problems.first() {
        (
            format!("The config file is invalid now ({p}). The running settings stay in effect."),
            true,
        )
    } else if st.restart_needed {
        (
            "The config file changed. Restart Neil to apply it.".to_string(),
            false,
        )
    } else {
        return None;
    };
    let cls = if warn {
        "h-1 px-1 truncate bold text-warning"
    } else {
        "h-1 px-1 truncate text-muted"
    };
    Some(text(t).class(cls).into())
}

#[allow(dead_code)]
fn _states(_: ItemState, _: BoxKind) {}
