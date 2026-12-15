//! The stage reducer in the terminal (plan 1.2, 1.4; stage-spec §2, §10, §11).
//!
//! The Stage is `neil_ui::stage`: its state lives in [`App::ui`], every key, click, chip
//! and tick goes through [`neil_ui::stage::event`], and what comes out ([`Cmd`]) runs on
//! the app's runtime ([`run`]), never on the loop thread (H3). This module is the driver
//! only: no stage rule is written here.
//!
//! - Time: the reducer's clock is unix milliseconds. [`App::clock`] reads it; each event
//!   carries the time it was read at, so a test drives it with a fixed clock.
//! - The reducer has no timer: after each event [`arm`] asks the runtime to send one
//!   [`Msg::Tick`] at [`neil_ui::stage::next_clock`] (end of a hold, of a cancel window).
//! - Commands: with a live handle they run on its orchestrator and answer with
//!   [`Msg::Done`]; without one (tests) they are kept in [`App::sent`].

use super::Msg;
use crate::App;
use crate::rt::Fx;
use neil_board::{SessionView, Surface};
use neil_core::SessionId;
use neil_core::config::Config;
use neil_runner::PtyGuard;
use neil_ui::handle::AppHandle;
use neil_ui::{Cmd, KeyChord, ReduceCtx, UiState, stage};
use std::rc::Rc;
use std::sync::Arc;

/// Unix milliseconds, the reducer's clock.
pub type Clock = Rc<dyn Fn() -> i64>;

/// The wall clock.
pub fn wall() -> Clock {
    Rc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    })
}

/// A clock that stands still at `ms` until the test moves it.
pub fn fixed(ms: i64) -> (Clock, Rc<std::cell::Cell<i64>>) {
    let c = Rc::new(std::cell::Cell::new(ms));
    let r = c.clone();
    (Rc::new(move || r.get()), c)
}

/// A guard for a hosted session, given the rule state of its board view (no store read: the
/// reducer runs on the UI loop thread, plan H3).
type GuardFn = dyn Fn(&SessionId, &str) -> Option<PtyGuard> + Send + Sync;
type ScreenFn = dyn Fn(&SessionId) -> Option<String> + Send + Sync;

/// What the reducer reads besides its state: config, the session views of the last board
/// read, and two in-memory reads of the orchestrator (no storage, no network).
#[derive(Clone)]
pub struct Src {
    pub cfg: Arc<Config>,
    pub views: Arc<Vec<SessionView>>,
    pub guard: Arc<GuardFn>,
    pub screen: Arc<ScreenFn>,
}

impl Src {
    /// No live sessions: no guard, no screen (tests, the frame before the first read).
    pub fn fixed(cfg: Config, views: Vec<SessionView>) -> Self {
        Self {
            cfg: Arc::new(cfg),
            views: Arc::new(views),
            guard: Arc::new(|_, _| None),
            screen: Arc::new(|_| None),
        }
    }

    pub fn view(&self, id: &SessionId) -> Option<&SessionView> {
        self.views.iter().find(|v| &v.facts.id == id)
    }
}

impl Default for Src {
    fn default() -> Self {
        Self::fixed(Config::default(), Vec::new())
    }
}

/// Runs `f` with the reducer context of `src` at `now_ms`.
pub fn with_ctx<R>(src: &Src, now_ms: i64, f: impl FnOnce(&ReduceCtx) -> R) -> R {
    let views = &src.views;
    let ctx = ReduceCtx {
        cfg: &src.cfg,
        guard: &|id| {
            let v = views.iter().find(|v| &v.facts.id == id)?;
            (src.guard)(id, &v.facts.state)
        },
        has_decision: &|id| {
            views
                .iter()
                .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
        },
        view: &|id| views.iter().find(|v| &v.facts.id == id).cloned(),
        screen: &|id| (src.screen)(id),
        now: now_ms / 1000,
    };
    f(&ctx)
}

/// What the reducer reads: the config and views of `app.host` (one source with the
/// lenses), the guard and screen of `app.src`.
/// The stage screen at `width_px` (`stage::pane::screen_with`, [`PaneSrc::default`], the
/// stage clock), built once per view: the pane body, the action row and the facts column
/// of one view all ask for it (each build costs tens of microseconds).
pub fn screen_at(app: &App, width_px: f32) -> Shared {
    let key = width_px.to_bits();
    if let Some(m) = app.view_memo.borrow().as_ref()
        && let Some(s) = m.iter().find(|e| e.0 == key)
    {
        return s.1.clone();
    }
    let ui = &app.host.st;
    let s = Rc::new(with_ctx(&src_of(app), app.now_ms(), |ctx| {
        stage::pane::screen_with(
            ui,
            ctx,
            &stage::pane::PaneSrc::default(),
            width_px,
            ui.stage_clock,
        )
    }));
    if let Some(m) = app.view_memo.borrow_mut().as_mut() {
        m.push((key, s.clone()));
    }
    s
}

/// A stage screen shared within one view build.
pub type Shared = Rc<Option<stage::pane::StageScreen>>;

/// Turns the memo of [`screen_at`] on for one view build (off again when dropped).
pub struct ViewBuild<'a>(&'a App);

impl<'a> ViewBuild<'a> {
    pub fn start(app: &'a App) -> Self {
        *app.view_memo.borrow_mut() = Some(Vec::new());
        Self(app)
    }
}

impl Drop for ViewBuild<'_> {
    fn drop(&mut self) {
        *self.0.view_memo.borrow_mut() = None;
    }
}

pub fn src_of(app: &App) -> Src {
    Src {
        cfg: app.host.cfg.clone(),
        views: app.host.views.clone(),
        guard: app.src.guard.clone(),
        screen: app.src.screen.clone(),
    }
}

/// The scope that has the keyboard now (`stage::scope`), for the chord builder and hints.
pub fn scope(app: &App, now_ms: i64) -> stage::keys::Scope {
    with_ctx(&src_of(app), now_ms, |ctx| stage::scope(&app.host.st, ctx))
}

/// One stage event, owned (`stage::Input` borrows).
#[derive(Clone, Debug)]
pub enum In {
    Key {
        chord: KeyChord,
        typed: Option<String>,
        repeat: bool,
    },
    Chip(KeyChord),
    Click(stage::Click),
    Focus(bool),
    Delivered(SessionId),
    Link(SessionId),
    Tick,
}

/// The window size the reducer reads (`StageClass::of(win_w)`): a width in px that falls
/// into the same class as `cols` (`fit_cols`), and 20 px per row.
pub fn win_px(cols: u16, rows: u16) -> (f32, f32) {
    use neil_ui::stage::fit::{MID_FROM_COLS, NARROW_FROM_COLS, StageClass, WIDE_FROM_COLS};
    let w = match cols {
        c if c < NARROW_FROM_COLS => StageClass::NARROW_FROM_PX - 1.0,
        c if c < MID_FROM_COLS => StageClass::NARROW_FROM_PX,
        c if c < WIDE_FROM_COLS => StageClass::MID_FROM_PX,
        _ => StageClass::WIDE_FROM_PX,
    };
    (w, f32::from(rows) * 20.0)
}

/// Feeds one event to the reducer at `at` (unix ms) and runs what it sends.
pub fn feed(app: &mut App, ev: In, at: i64, fx: &mut Fx) {
    use stage::Input;
    let src = src_of(app);
    let had_layer = app.host.st.stage_vm.layer.is_some();
    let out = with_ctx(&src, at, |ctx| {
        let input = match &ev {
            In::Key {
                chord,
                typed,
                repeat,
            } => Input::Key {
                chord,
                typed: typed.as_deref(),
                repeat: *repeat,
            },
            In::Chip(c) => Input::Chip(c),
            In::Click(c) => Input::Click(c),
            In::Focus(true) => Input::FocusGain,
            In::Focus(false) => Input::FocusLoss,
            In::Delivered(id) => Input::Delivered(id),
            In::Link(id) => Input::Link(id),
            In::Tick => Input::Tick,
        };
        stage::event(&mut app.host.st, input, ctx, at)
    });
    let (w, h) = (app.host.st.win_w, app.host.st.win_h);
    stage::lens::fit_page(&mut app.host.st, w, h);
    // A closed layer gives the keys back to the stage, not to the first column.
    if had_layer && app.host.st.stage_vm.layer.is_none() {
        fx.focus = Some(super::ID.into());
    }
    // The lens and pane caches of `host` follow the state (3.1-3.3).
    app.host.remake();
    crate::views::stage::watched::after(app);
    crate::views::lens::prs::pump(app);
    arm(app);
    run(app, out, fx);
}

/// Asks for one tick at the reducer's next clock time, when it changed.
pub fn arm(app: &mut App) {
    let at = stage::next_clock(&app.host.st);
    if at == app.armed {
        return;
    }
    app.armed = at;
    if let (Some(t), Some(j)) = (at, app.jobs.as_ref()) {
        j.tick_at(t);
    }
}

/// Runs the reducer's commands: a board read for `Refresh` and item overlays; the stage's
/// own (answers, sends, starts, archive, overlays, links) on the orchestrator ([`exec`]);
/// the rest on the lens host's runner (3.1, `Jobs::run_cmd`). Without a live handle (tests)
/// or a runner for it, a command is kept in `host.unrun`.
pub fn run(app: &mut App, out: Vec<Cmd>, fx: &mut Fx) {
    use neil_ui::keymap::Action;
    for c in out {
        // Commands that open a dialog of the TUI (memory, integrations, ...).
        if crate::views::dialogs::open_cmd(app, &c) {
            continue;
        }
        // The layers the shell owns (capabilities, setup): the reducer asks, the layer opens.
        let open = match &c {
            Cmd::OpenCapabilities => Some(Action::OpenCapabilities),
            Cmd::OpenHome(p) if crate::views::lanes::open_cmd(app, p, fx) => continue,
            Cmd::OpenHome(p) => crate::views::home::action_of(p),
            Cmd::OpenSetup(s) => Some(Action::OpenSetup(*s)),
            Cmd::OpenSetupPage(p) => Some(Action::OpenSetupPage(*p)),
            _ => None,
        };
        if let Some(a) = open {
            crate::views::layers::run_action(app, a, fx);
            continue;
        }
        // Local shells are the terminal pane's (phase 2).
        if let Cmd::Local(l) = c {
            crate::term::local(app, l, fx);
            continue;
        }
        // An item snooze is also the row's (`row_overlay`, seen by every instance and the
        // lanes): written on a job, then the board is read.
        if let Cmd::ItemOverlay {
            key,
            edit: neil_ui::stage::item_overlay::ItemEdit::Snooze(until),
        } = &c
            && let Some(j) = app.jobs.as_ref()
        {
            let (key, op) = (key.clone(), neil_ui::handle::RowOp::Snooze(*until));
            j.blocking(move |h| {
                // The stage's own snooze stands whatever this answers (an item without a row).
                if let Some(rows) = h.hub.as_ref().and_then(|x| x.rows.as_ref()) {
                    let _ = (rows.set)(&key, &op);
                }
                let r = super::read::read(h);
                Some(crate::Msg::Stage(super::Msg::Read(std::sync::Arc::new(r))))
            });
            continue;
        }
        if matches!(c, Cmd::Refresh | Cmd::ItemOverlay { .. }) {
            if let Some(j) = app.jobs.as_ref() {
                j.read_board();
            }
            continue;
        }
        let kept = match app.jobs.as_ref() {
            Some(j) if is_stage_cmd(&c) => {
                let label = neil_ui::view::cmd_label(&c, &app.host.st.all);
                j.exec(c, label);
                None
            }
            Some(j) => j.run_cmd(c),
            None => Some(c),
        };
        if let Some(c) = kept {
            app.host.keep(c);
        }
    }
}

/// The commands [`exec`] runs.
fn is_stage_cmd(c: &Cmd) -> bool {
    matches!(
        c,
        Cmd::Answer { .. }
            | Cmd::SendLine { .. }
            | Cmd::Compact { .. }
            | Cmd::SendKeys { .. }
            | Cmd::Spawn(_)
            | Cmd::Resume(_)
            | Cmd::FollowCloud(..)
            | Cmd::FollowThread { .. }
            | Cmd::Alongside(..)
            | Cmd::SendCloud { .. }
            | Cmd::CancelClone(_)
            | Cmd::Terminate(_)
            | Cmd::Group(_)
            | Cmd::OpenPr(_)
            | Cmd::OpenCompare(_)
            | Cmd::OpenArtifact { .. }
            | Cmd::OpenClaude { .. }
    )
}

/// What came back from a command.
pub fn done(app: &mut App, d: &Done, at: i64, fx: &mut Fx) {
    match (&d.answered, &d.res) {
        (Some(id), Ok(())) => feed(app, In::Delivered(id.clone()), at, fx),
        (Some(id), Err(_)) => stage::answer::not_delivered(&mut app.host.st, id),
        _ => {}
    }
    if let (true, Err(why)) = (d.attached, &d.res) {
        stage::commit::attach_failed(&mut app.host.st, why);
    }
    if let Some(l) = &d.label {
        app.host.st.toast = Some(neil_ui::view::cmd_feedback_for(l, d.types, d.res.clone()));
    }
}

/// The report of one command ([`Msg::Done`]).
#[derive(Clone, Debug)]
pub struct Done {
    pub label: Option<String>,
    pub types: bool,
    pub answered: Option<SessionId>,
    pub attached: bool,
    pub res: Result<(), String>,
}

/// One command on the orchestrator (the GUI's `exec`, for what the stage sends). Commands
/// that other areas run (dialogs, hub, plugins) report `Ok` and do nothing here.
pub async fn exec(h: Arc<AppHandle>, c: Cmd) -> Result<(), String> {
    let (o, open) = (&h.orch, &h.open);
    let started = |id: &SessionId| match o.take_start_failure(id) {
        Some(why) => Err(format!("session could not start: {why}")),
        None => Ok(()),
    };
    let r = match c {
        Cmd::Answer { guard, a } => o.answer(guard, a, Surface::Local).await,
        Cmd::SendLine { guard, line } => o.send_line(guard, &line, Surface::Local).await,
        Cmd::Compact { guard } => o.compact(guard).await,
        Cmd::SendKeys { id, bytes } => o.send_keys(&id, &bytes, Surface::Local).await,
        Cmd::Spawn(r) => match o.spawn(r).await {
            Ok(id) => return started(&id),
            Err(e) => Err(e),
        },
        Cmd::Resume(id) => match o.resume(&id).await {
            Ok(()) => return started(&id),
            Err(e) => Err(e),
        },
        Cmd::FollowCloud(id, how) => match o.follow_cloud(&id, how).await {
            Ok(()) => return started(&id),
            Err(e) => Err(e),
        },
        Cmd::FollowThread { csid, how, hint } => match o.follow_thread(&csid, how, &hint).await {
            Ok(out) if how == neil_orchestrator::ThreadHow::Teleport => return started(&out.id),
            Ok(_) => Ok(()),
            Err(e) => Err(e),
        },
        Cmd::Alongside(id, branch) => o.alongside(&id, &branch).await.map(|_| ()),
        Cmd::SendCloud { id, message } => o.send_cloud(&id, &message).await.map(|_| ()),
        Cmd::CancelClone(id) => {
            return if o.cancel_clone(&id) {
                Ok(())
            } else {
                Err("No clone is running".into())
            };
        }
        Cmd::Archive(id) => o.archive_by(&id, Surface::Local).await,
        Cmd::Unarchive(id) => o.unarchive_by(&id, Surface::Local).await,
        Cmd::Terminate(id) => o.terminate(&id).await,
        Cmd::Overlay { id, edit } => o.set_overlay(&id, edit, Surface::Local).await,
        Cmd::Group(e) => o.edit_group(e, Surface::Local).map(|_| ()),
        Cmd::OpenPr(l) => return open(&neil_ui::BrowserLink::Pr(l), None),
        Cmd::OpenCompare(l) => return open(&neil_ui::BrowserLink::Compare(l), None),
        Cmd::OpenArtifact { link, profile } => {
            return open(&neil_ui::BrowserLink::Artifact(link), Some(&profile));
        }
        Cmd::OpenClaude { link, by, .. } => {
            return open(&neil_ui::BrowserLink::Claude(link), Some(&by));
        }
        _ => return Ok(()),
    };
    r.map_err(|e| neil_orchestrator::error_chain(&e))
}

/// Puts `st` at the window size of `cols` x `rows` cells. A class with room for fewer
/// panes closes them from the right (`panes::fit_width`, as the GUI's window does).
pub fn set_size(st: &mut UiState, cols: u16, rows: u16) {
    let (w, h) = win_px(cols, rows);
    st.win_w = w;
    st.win_h = h;
    stage::panes::fit_width(st);
    stage::lens::fit_page(st, w, h);
}

/// The stage message handler for driver messages; returns `true` when it took `m`.
pub fn update(app: &mut App, m: &Msg, fx: &mut Fx) -> bool {
    match m {
        Msg::In(ev, at) => feed(app, ev.clone(), *at, fx),
        Msg::Tick(at) => {
            app.armed = None;
            feed(app, In::Tick, *at, fx);
        }
        Msg::Read(r) => {
            super::read::apply(app, r);
            app.loaded = true;
            // The stage starts (puts its first item on stage) on its first event: a read
            // that finds it empty gives it one, so the first frame with data has a pane.
            if app.host.st.stage_vm.panes.is_empty() {
                let at = app.now_ms();
                feed(app, In::Tick, at, fx);
            } else {
                arm(app);
            }
        }
        Msg::Done(d, at) => done(app, d, *at, fx),
        _ => return false,
    }
    true
}

/// The view of session `id` in the last read.
pub fn view_of<'a>(app: &'a App, id: &SessionId) -> Option<&'a SessionView> {
    app.host.views.iter().find(|v| &v.facts.id == id)
}
