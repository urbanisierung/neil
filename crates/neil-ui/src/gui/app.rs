use super::{
    CSS,
    fleet::Fleet,
    handle,
    info::InfoPane,
    inspector::InspectorPane,
    terminal::Terminal,
    triage::{EndedPane, InboxOverlay},
    widgets::{
        AnuCompose, ConfirmDialog, DecisionCard, Dot, Empty, Hints, Notices, Palette, PillView,
        WfLog,
    },
};
use crate::registry::ViewId;
use crate::{
    Action, Cmd, KeyChord, Keymap, Mode, ReduceCtx, SessionDetail, TermSnap, UiState, header,
    reduce, set_board, view,
};
use dioxus::prelude::*;
use dioxus_native::winit::{
    event::{MouseScrollDelta, WindowEvent},
    keyboard::{Key, KeyCode, ModifiersKeyState, PhysicalKey},
};
use neil_board::{SessionView, Surface};
use neil_core::SessionId;
use neil_orchestrator::Orchestrator;
use std::{collections::HashMap, sync::Arc, time::Duration};

/// The age clock's period (`stage::age::STEP`).
const CLOCK_EVERY: Duration = Duration::from_secs(crate::stage::age::STEP as u64);

/// The demo's [`super::StageSeedFn`] ran (once per process).
static STAGE_SEEDED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Every command goes to the orchestrator, which gates and guards it; nothing is done here.
async fn exec(o: Arc<Orchestrator>, open: Arc<super::OpenFn>, c: Cmd) -> Result<(), String> {
    let r = match c {
        Cmd::Answer { guard, a } => o.answer(guard, a, Surface::Local).await,
        Cmd::SendLine { guard, line } => o.send_line(guard, &line, Surface::Local).await,
        Cmd::Compact { guard } => o.compact(guard).await,
        // A session that is stored but fails to start reports why, not just "queued".
        Cmd::Spawn(r) => match o.spawn(r).await {
            Ok(id) => {
                return match o.take_start_failure(&id) {
                    Some(why) => Err(format!("session could not start: {why}")),
                    None => Ok(()),
                };
            }
            Err(e) => Err(e),
        },
        Cmd::Resume(id) => match o.resume(&id).await {
            Ok(()) => {
                return match o.take_start_failure(&id) {
                    Some(why) => Err(format!("session could not start: {why}")),
                    None => Ok(()),
                };
            }
            Err(e) => Err(e),
        },
        Cmd::FollowCloud(id, how) => match o.follow_cloud(&id, how).await {
            Ok(()) => {
                return match o.take_start_failure(&id) {
                    Some(why) => Err(format!("session could not start: {why}")),
                    None => Ok(()),
                };
            }
            Err(e) => Err(e),
        },
        Cmd::Archive(id) => o.archive_by(&id, Surface::Local).await,
        Cmd::Unarchive(id) => o.unarchive_by(&id, Surface::Local).await,
        Cmd::Terminate(id) => o.terminate(&id).await,
        Cmd::Overlay { id, edit } => o.set_overlay(&id, edit, Surface::Local).await,
        Cmd::Group(e) => o.edit_group(e, Surface::Local).map(|_| ()),
        Cmd::OpenPr(l) => return open(&crate::BrowserLink::Pr(l), None),
        Cmd::OpenCompare(l) => return open(&crate::BrowserLink::Compare(l), None),
        Cmd::OpenArtifact { link, profile } => {
            return open(&crate::BrowserLink::Artifact(link), Some(&profile));
        }
        Cmd::OpenClaude { link, by, .. } => {
            return open(&crate::BrowserLink::Claude(link), Some(&by));
        }
        // The verdict is shown on the result card; only a check that could not complete
        // (or was refused) becomes an error toast.
        Cmd::Narro { id, kind, url } => {
            return match o.narro_check(&id, kind, &url, Surface::Local).await {
                Ok(r) => match r.error {
                    Some(e) => Err(format!("{} did not complete: {e}", kind.label())),
                    None => Ok(()),
                },
                Err(e) => Err(e.to_string()),
            };
        }
        // Batches run through `bulk::run` (see `dispatch`).
        Cmd::Batch(_)
        | Cmd::PrTask { .. }
        | Cmd::ApprovePrs(..)
        | Cmd::AutoMergePr(_)
        | Cmd::Anu(_)
        | Cmd::CopyTerm { .. }
        | Cmd::CopyQuestion(_)
        | Cmd::CopyMatch { .. }
        | Cmd::SwitchProfile(_)
        | Cmd::Plugin { .. }
        | Cmd::Refresh
        // The store is in the state already; `stage_feed` asks for the board read.
        | Cmd::ItemOverlay { .. }
        // The decision on a change by Claude: the signals of the window do it (`run`).
        | Cmd::Config(_)
        // Run by `gui::allow` on the runtime (see `run`).
        | Cmd::Allow(_)
        // Handed to the cloud source's own task (see `dispatch`).
        | Cmd::CloudCheck
        | Cmd::ReloadView(_)
        | Cmd::HubKv(..)
        | Cmd::Record(_)
        | Cmd::RunWorkflow(_)
        | Cmd::Schedule(..)
        | Cmd::SubPause(..)
        | Cmd::Diary(_)
        | Cmd::CopyText(_)
        | Cmd::OpenPath(_)
        | Cmd::OpenMemory(_)
        | Cmd::Attach(..)
        | Cmd::OpenSetup(_)
        | Cmd::OpenSetupPage(_)
        | Cmd::OpenConfigFile(_)
        | Cmd::ExplainSetting
        | Cmd::CheckConfig
        | Cmd::ShowPaths
        | Cmd::DismissSetup
        | Cmd::OpenIntegrations(_)
        | Cmd::OpenAddTool
        | Cmd::OpenCapabilities
        | Cmd::OpenFeedback
        | Cmd::OpenFeedbackDraft(_)
        | Cmd::OpenCharts
        | Cmd::OpenOrganize
        | Cmd::OpenSlackThread(_)
        | Cmd::OpenCloudGuide
        | Cmd::ConfigureWithClaude(_)
        | Cmd::ConfigureWithAgent
        | Cmd::ApplyQuickFix(_)
        | Cmd::Local(_) => Ok(()),
    };
    r.map_err(|e| neil_orchestrator::error_chain(&e))
}

/// Load view `v`'s data off the UI thread (the app's `hub::<v>::load`) and hand it to the
/// view; its selection and filter stay. Without hub hooks (the demo) nothing happens.
/// Write one audit event through the hub, off the UI thread (fire and forget).
/// One event for the stage reducer, owned (`stage::Input` borrows).
#[derive(Clone, Debug)]
pub(super) enum StageIn {
    Key {
        chord: KeyChord,
        typed: Option<String>,
        repeat: bool,
    },
    FocusGain,
    FocusLoss,
    Click(crate::stage::Click),
    /// A click on a chip of the action row or on an option (`stage::chip`).
    Chip(KeyChord),
    Delivered(SessionId),
    Tick,
    /// A deep link to this session (`neil open`, a click on an OS notification).
    Link(SessionId),
    /// The answer to a `Cmd::Allow`, or a local session the stage started (improve 12.4).
    Allow(crate::stage::allow_lens::AllowIn),
}

/// The pointer handlers of the stage layout, for its components (a context of `Main`):
/// `chip` runs the action of a chip's key, `click` is a click on a row, the terminal or a
/// row of the `.` list.
// Read by the stage components (task 7.8: rows, heads, the terminal).
#[allow(dead_code)]
#[derive(Clone, Copy)]
pub(super) struct StageHandlers {
    pub chip: Callback<KeyChord>,
    pub click: Callback<crate::stage::Click>,
    /// The terminal snapshot the loop read last, of the session of the pane in focus: the
    /// one classic draws. The pane's terminal reads it (one grid per session, §8).
    pub term: Signal<Option<(SessionId, TermSnap)>>,
    /// The terminal snapshots of the session panes that have not the focus (§8): read by
    /// the loop, at most once a second each and only when the generation moved; written
    /// only when one changed.
    pub snaps: Signal<crate::stage::snapshots::Snaps>,
}

/// The session whose terminal and detail the window reads: the selection; in the stage
/// layout the session of the pane in focus.
fn shown_session(st: &UiState) -> Option<SessionId> {
    if st.layout != crate::model::LayoutKind::Stage {
        return st.selected.clone();
    }
    match st.stage_vm.stage_pane().map(|p| &p.object) {
        Some(crate::stage::ObjectRef::Session(id)) => Some(id.clone()),
        _ => None,
    }
}

/// What `Main`'s one command runner reduces: a classic action or a stage event.
enum Do {
    Act(Action),
    Stage(StageIn),
    /// The stage clock's tick, at this time of the reducer's clock ([`arm_hold`]).
    StageTick(i64),
}

/// The one timer of the stage layout: what is armed, the task that sleeps, and the
/// command runner of `Main`, which carries out what a tick sends (the answer at the end
/// of the cancel window, stage-spec §11).
#[derive(Default)]
struct HoldState {
    timer: crate::stage::HoldTimer,
    task: Option<dioxus::core::Task>,
    run: Option<Callback<Do>>,
}
type HoldSlot = std::rc::Rc<std::cell::RefCell<HoldState>>;

/// The stage reducer's clock: unix milliseconds.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// One event through the stage reducer (`stage::event`), at `at` of its clock. Returns
/// its commands for the caller to run, less `Cmd::Refresh`, which is asked for here. The
/// hold timer follows `StageVm::hold_until` ([`arm_hold`]).
fn stage_feed(
    mut ui: Signal<UiState>,
    views: Signal<Vec<SessionView>>,
    mut kick: Signal<u32>,
    hold: &HoldSlot,
    ev: StageIn,
    at: i64,
) -> Vec<Cmd> {
    use crate::stage::Input;
    let h = handle();
    let mut out = {
        let mut st = ui.write();
        let ctx = ReduceCtx {
            cfg: &h.cfg,
            guard: &|id| h.orch.issue_guard(id),
            has_decision: &|id| {
                views
                    .peek()
                    .iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| views.peek().iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|id| (h.term)(id, 0).map(|t| t.text),
            now: at / 1000,
        };
        // §8.3: where a visit is placed needs the cursor row and the screen (DEC mode
        // 1049) of the terminal in the pane in focus. Read once, when the look chord
        // comes, with the reads the terminal keys use: no wait for a parser.
        if let StageIn::Key { chord, .. } = &ev
            && crate::stage::scope(&st, &ctx).resolve(chord) == Some(&crate::stage::keys::act::LOOK)
        {
            let at = shown_session(&st).and_then(|id| {
                let shell = super::terminal::shown(&st, &id, h.orch.is_live(&id));
                let p = match shell {
                    Some(sh) => Some(sh.place()),
                    None => h.orch.cursor_place(&id),
                };
                p.map(|p| (id, p))
            });
            if st.stage_vm.term_place != at {
                st.stage_vm.term_place = at;
            }
        }
        let input = match &ev {
            StageIn::Key {
                chord,
                typed,
                repeat,
            } => Input::Key {
                chord,
                typed: typed.as_deref(),
                repeat: *repeat,
            },
            StageIn::FocusGain => Input::FocusGain,
            StageIn::FocusLoss => Input::FocusLoss,
            StageIn::Click(c) => Input::Click(c),
            StageIn::Chip(c) => Input::Chip(c),
            StageIn::Delivered(id) => Input::Delivered(id),
            StageIn::Tick => Input::Tick,
            StageIn::Link(id) => Input::Link(id),
            StageIn::Allow(a) => Input::Allow(a),
        };
        let out = crate::stage::event(&mut st, input, &ctx, at);
        // A change of pane: the lens in front gets the page of the window.
        let (w, hh) = (st.win_w, st.win_h);
        crate::stage::lens::fit_page(&mut st, w, hh);
        out
    };
    arm_hold(ui, views, kick, hold);
    // `Cmd::ItemOverlay` (task 14.5): the store changed in the reducer. The queue is made
    // again by a board read; the tick writes the stage state file off the UI thread.
    let again = |c: &Cmd| matches!(c, Cmd::Refresh | Cmd::ItemOverlay { .. });
    if out.iter().any(again) {
        out.retain(|c| !again(c));
        kick += 1;
    }
    out
}

/// The stage's clock (stage-spec §11, §7.4): the reducer has no timer, so one task sleeps
/// until `stage::next_clock` (the end of a hold, an opened item that comes back after
/// its ten minutes, or the end of the cancel window `ui.send_delay_s`) and sends one
/// `Input::Tick`. It is replaced when the time changes and cancelled when there is none;
/// nothing polls. The sleep is the runtime's timer, off the UI thread; the tick goes
/// through `Main`'s command runner, so an answer whose cancel window is over is sent
/// and reported like every other.
fn arm_hold(
    ui: Signal<UiState>,
    views: Signal<Vec<SessionView>>,
    kick: Signal<u32>,
    hold: &HoldSlot,
) {
    use crate::stage::Arm;
    let until = crate::stage::next_clock(&ui.peek());
    let arm = hold.borrow_mut().timer.set(until);
    if arm == Arm::Keep {
        return;
    }
    if let Some(old) = hold.borrow_mut().task.take() {
        old.cancel();
    }
    if let Arm::Sleep(t) = arm {
        let slot = hold.clone();
        let wait = Duration::from_millis(u64::try_from(t - now_ms()).unwrap_or(0));
        let task = spawn(async move {
            tokio::time::sleep(wait).await;
            // The task is done with this: a new hold must not cancel it while it runs.
            slot.borrow_mut().task = None;
            // The reducer's clock is the wall clock: never before the time slept for.
            let at = now_ms().max(t);
            let run = slot.borrow().run;
            match run {
                Some(run) => run.call(Do::StageTick(at)),
                // Before `Main` has its runner no key was read: a tick sends nothing.
                None => {
                    let cmds = stage_feed(ui, views, kick, &slot, StageIn::Tick, at);
                    debug_assert!(cmds.is_empty(), "a tick before the first key");
                }
            }
        });
        hold.borrow_mut().task = Some(task);
    }
}

fn record_event(h: &'static super::GuiHandle, e: neil_core::NewEvent) {
    if let Some(f) = super::hub().and_then(|x| x.record.clone()) {
        h.rt.spawn_blocking(move || f(e));
    }
}

fn load_view(v: ViewId, mut ui: Signal<UiState>) {
    let Some(x) = super::hub() else { return };
    let load = x.load.clone();
    let task = handle().rt.spawn_blocking(move || load(v));
    spawn(async move {
        if let Ok(Some(d)) = tokio::task::unconstrained(task).await {
            let mut w = ui.write();
            let feed = matches!(d, crate::views::ViewData::Feed(_));
            if let crate::views::ViewData::Feed(f) = &d {
                crate::updates::on_feed_load(&mut w, f);
            }
            let prs = matches!(d, crate::views::ViewData::Prs(_));
            let ledger = matches!(d, crate::views::ViewData::Ledger(_));
            w.hub.set(d);
            // Stage layout (stage-spec §3; PLAN 14.2): the watched pull requests of this
            // load are queue items. Pure over the loaded rows; the board read it asks
            // for makes the queue. Classic: `fed` gives nothing.
            if prs && let Some(extra) = crate::stage::pr_items::fed(&w) {
                w.stage.extra = extra;
                neil_core::activity::data_changed();
            }
            // The same for the runs of the Feed load and a limit of the Ledger load
            // (`stage::other_items`; PLAN 14.4).
            if (feed || ledger)
                && let Some(extra) = crate::stage::other_items::fed(&w, now())
            {
                w.stage.extra = extra;
                neil_core::activity::data_changed();
            }
            drop(w);
            // Artifacts announce their changes as a Feed change (`hub/artifacts.rs`).
            if feed {
                super::artifacts::load(ui);
            }
        }
    });
}

/// One background read at a time (B4): asks made while it runs fold into one more read
/// after it, so a burst of bus events never queues a pile of blocking jobs.
/// One snapshot read for a pane out of the focus: the session, the generation asked
/// before the read, the time of the pace's clock (ms) and the screen (`None`: no frame).
type SnapRead = (
    SessionId,
    crate::stage::snapshots::Gen,
    u64,
    Option<TermSnap>,
);

struct Bg<T> {
    job: Option<tokio::task::JoinHandle<T>>,
    /// A finished read caught by [`Self::poll_done`], kept for [`Self::take`].
    done: Option<Option<T>>,
    again: bool,
}

impl<T: Send + 'static> Bg<T> {
    fn new() -> Self {
        Self {
            job: None,
            done: None,
            again: false,
        }
    }
    /// A (new) read is wanted.
    fn ask(&mut self) {
        self.again = true;
    }
    /// A read is wanted and none runs: the caller may start one with [`Self::run`].
    fn ready(&self) -> bool {
        self.again && self.job.is_none() && self.done.is_none()
    }
    /// Ready when the running read finished (its result is kept for [`Self::take`]);
    /// pending forever when none runs. Lets the UI loop wait for a result instead of polling.
    fn poll_done(&mut self, cx: &mut std::task::Context<'_>) -> std::task::Poll<()> {
        let Some(j) = self.job.as_mut() else {
            return std::task::Poll::Pending;
        };
        match std::pin::Pin::new(j).poll(cx) {
            std::task::Poll::Ready(r) => {
                self.job = None;
                self.done = Some(r.ok());
                std::task::Poll::Ready(())
            }
            std::task::Poll::Pending => std::task::Poll::Pending,
        }
    }
    fn run(&mut self, j: tokio::task::JoinHandle<T>) {
        self.again = false;
        self.job = Some(j);
    }
    /// No read runs and no result waits for [`Self::take`].
    fn idle(&self) -> bool {
        self.job.is_none() && self.done.is_none()
    }
    /// The result of a finished read (never waits; a panicked read gives `None`).
    async fn take(&mut self) -> Option<T> {
        if let Some(d) = self.done.take() {
            return d;
        }
        if !self.job.as_ref().is_some_and(|j| j.is_finished()) {
            return None;
        }
        let j = self.job.take()?;
        tokio::task::unconstrained(j).await.ok()
    }
}

/// A period measured in real time, so the UI loop may sleep longer when idle (P5).
struct Every {
    last: Option<std::time::Instant>,
    period: Duration,
}

impl Every {
    fn new(period: Duration) -> Self {
        Self { last: None, period }
    }
    /// Due now (the first call always is); restarts the period.
    fn due(&mut self, now: std::time::Instant) -> bool {
        let due = self
            .last
            .is_none_or(|l| now.duration_since(l) >= self.period);
        if due {
            self.last = Some(now);
        }
        due
    }
}

/// Wakes the UI loop: the UI state changed, a window event arrived (focus, size). Pings
/// coalesce, so a burst costs one pass.
static LOOP_WAKE: tokio::sync::Notify = tokio::sync::Notify::const_new();

/// The UI loop's longest sleep: the 1 Hz fallback for changes that come without an event
/// (PR trackers, ages, deep links, the setup clock). A shown live session needs no faster
/// pace: its output wakes the loop (`activity::output_ready`, sent by the output pump as
/// soon as a backend queues output), and its state changes come on the bus. It woke the
/// loop at 4 Hz before, and in this window every wake of a vdom task costs a full repaint
/// (dioxus-native reports a polled task as a change).
const LOOP_CAP: Duration = Duration::from_secs(1);

/// Bus events that become Neil items of the stage (`stage::other_items::Told`).
const TOLD_KINDS: [&str; 2] = ["storage.degraded", "detect.untested_version"];

/// Output marks the board out of date; it is read this long after the last read at most
/// (improve 11.3: was 1 s). While output is pending the loop has this deadline, so the
/// read is on time; with no output there is no deadline and idle is unchanged.
const OUT_HOLD: Duration = Duration::from_millis(250);

/// The board read that output asked for is due: output is pending and the last read is
/// [`OUT_HOLD`] old.
fn out_read_due(pending: bool, since_read: Duration) -> bool {
    pending && since_read >= OUT_HOLD
}

/// Which sessions' ages (`SessionView::facts.age_secs`) are on screen. The round-3 rail
/// prints its own ages (rail facts, clocked per minute), so there only the selected session
/// shows one (header, inspector); the older rail prints every row's.
fn age_shown_ids(st: &UiState) -> impl Fn(&SessionView) -> bool + use<> {
    let (all, sel) = (st.rail.is_empty(), st.selected.clone());
    move |v| all || sel.as_ref() == Some(&v.facts.id)
}

/// The earliest of the loop's pending deadlines (countdowns in ms, debounce instants).
fn next_deadline(cap: Duration, left_ms: &[u32], at: &[Option<std::time::Instant>]) -> Duration {
    let now = std::time::Instant::now();
    let mut d = cap;
    for &l in left_ms.iter().filter(|l| **l > 0) {
        d = d.min(Duration::from_millis(u64::from(l)));
    }
    // An instant already past was acted on in this pass: it is no deadline any more.
    for t in at.iter().flatten().filter(|t| **t > now) {
        d = d.min(t.saturating_duration_since(now));
    }
    d
}

/// Passes a background channel through, waking the UI loop on each message (it drains
/// the returned receiver as before; the wake replaces polling it).
fn forward<M: 'static>(
    rx: Option<tokio::sync::mpsc::UnboundedReceiver<M>>,
) -> Option<tokio::sync::mpsc::UnboundedReceiver<M>> {
    let mut rx = rx?;
    let (tx, out) = tokio::sync::mpsc::unbounded_channel();
    // `unconstrained`: see the UI loop (tokio's coop budget is never refilled here).
    spawn(tokio::task::unconstrained(async move {
        while let Some(m) = rx.recv().await {
            if tx.send(m).is_err() {
                break;
            }
            LOOP_WAKE.notify_one();
        }
    }));
    Some(out)
}

/// Everything the board refresh reads (DB, registries), gathered on a blocking thread.
struct BoardRead {
    views: Vec<SessionView>,
    board: neil_board::Board,
    archived: std::collections::BTreeSet<SessionId>,
    tools: Vec<crate::ToolLine>,
    resumable: Vec<(SessionId, String)>,
    attach_unavailable: Vec<String>,
    workflows: Vec<String>,
    subs: Vec<crate::SubLine>,
    schedules: Vec<crate::ScheduleLine>,
    wf_log: Vec<String>,
    anu: Option<Vec<crate::AnuLine>>,
    notices: Vec<crate::Notice>,
    feedback_drafts: Vec<neil_runner::feedback::AgentDraft>,
    /// Since when each needs-you session waits (inbox order, auto-advance).
    waits: std::collections::BTreeMap<SessionId, i64>,
    /// Prepared rail search text.
    search_idx: crate::rail_search::Index,
    /// LLM usage counts (local transcripts; not auth tokens) per session and hour, 24 h.
    tokens: std::collections::HashMap<SessionId, Vec<(i64, u64)>>,
    /// Round-3 rail facts and the time they were read at.
    rail: crate::rail::Facts,
    now: i64,
}

/// The board read; `narrow` carries the profile fields of the UI state, `filter` the board
/// filter. Blocks on the database: only on a blocking thread.
/// One loop pass of the WP6 detail loader: stores finished loads, follows the selection,
/// starts at most one load (on the blocking thread), prefetches the next `g` target once the
/// selection is loaded, and publishes the selection's block when it changed. Returns the ms
/// clock (of `det_t0`) of the next rest deadline. Never blocks.
#[allow(clippy::too_many_arguments)]
fn detail_pass(
    loader: &mut neil_core::detail::Loader,
    now_ms: u64,
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<(
        neil_core::detail::Request,
        neil_core::detail::Outcome,
    )>,
    tx: &tokio::sync::mpsc::UnboundedSender<(
        neil_core::detail::Request,
        neil_core::detail::Outcome,
    )>,
    hook: Option<Arc<super::ListsFn>>,
    h: &'static super::GuiHandle,
    sel: Option<&SessionId>,
    views: &[SessionView],
    detail: &(Option<SessionId>, SessionDetail),
    st: &UiState,
    mut out: Signal<(Option<SessionId>, neil_core::detail::Block)>,
) -> Option<u64> {
    use neil_core::detail::Block;
    while let Ok((req, o)) = rx.try_recv() {
        loader.finish(&req, o, now_ms);
    }
    let hook = hook?;
    let target_of = |id: &SessionId, d: &SessionDetail| {
        let v = views.iter().find(|v| &v.facts.id == id)?;
        // The stage pane of a hosted cloud session shows Changed too (§6.1): the lists
        // are read for it as for a brief; the classic layout reads them for a brief only.
        (crate::brief::applies(v, d.live, false) || st.layout == crate::model::LayoutKind::Stage)
            .then(|| crate::brief::detail_target(v, d))
            .flatten()
            .map(|t| (v.last_change, t))
    };
    let start = |req: neil_core::detail::Request, t: crate::brief::DetailTarget| {
        let (f, tx) = (hook.clone(), tx.clone());
        h.rt.spawn_blocking(move || {
            let o = f(&t, req.etag.as_deref());
            let _ = tx.send((req, o));
            LOOP_WAKE.notify_one();
        });
    };
    // The selection's target needs its detail (branch from events) for this very session.
    let cur = sel
        .filter(|id| detail.0.as_ref() == Some(*id))
        .and_then(|id| target_of(id, &detail.1).map(|t| (id, t)));
    let Some((id, (last_change, target))) = cur else {
        loader.clear();
        if out.peek().0.is_some() {
            out.set((None, Block::Loading));
        }
        return None;
    };
    loader.select(id.as_str(), last_change, now_ms);
    if let Some(req) = loader.due(now_ms) {
        start(req, target);
    }
    // Prefetch the next `g` target once the selection itself is not loading.
    if !loader.loading(id.as_str())
        && let Some(next) = crate::rail::next_attention(&st.board.needs_me, &st.rail, Some(id))
        && &next != id
        && let Some((lc, t)) = target_of(&next, &SessionDetail::default())
        && let Some(req) = loader.prefetch(next.as_str(), lc, now_ms)
    {
        start(req, t);
    }
    let block = loader.view(id.as_str());
    let cur = out.peek();
    if cur.0.as_ref() != Some(id) || cur.1 != block {
        drop(cur);
        loader.touch(id.as_str());
        out.set((Some(id.clone()), block));
    }
    loader.due_at()
}

/// What the peek of the lens in focus loaded for the session of its selected row (10b.9):
/// its detail (events and pull requests) and Changed (commits and files). Written to a
/// signal only when it differs.
#[derive(Clone, Default, PartialEq)]
struct LensSrc {
    id: Option<SessionId>,
    detail: SessionDetail,
    lists: Option<crate::brief::Lists>,
}

/// The session of the selected row of the lens in focus: the one whose peek is shown.
fn lens_session(st: &UiState) -> Option<SessionId> {
    use crate::stage::{ObjectRef, lens};
    if st.layout != crate::model::LayoutKind::Stage {
        return None;
    }
    let l = lens::lens_in_focus(st)?;
    match lens::selected(st, l)? {
        lens::RowId::Object(ObjectRef::Session(id)) => Some(id),
        _ => None,
    }
}

/// The detail loader of the lens peek: the detail of the selected session is read on the
/// blocking pool once per selection (and on a data change), then one load of Changed per
/// rest of the selection ([`crate::stage::peek::PeekLoader`], 120 ms, a generation so a
/// late result is dropped, the last 32 kept). Nothing here runs on the UI thread but the
/// bookkeeping, and nothing runs while no lens row of a session is selected.
struct LensPeekLoader {
    loader: crate::stage::peek::PeekLoader,
    want: Option<SessionId>,
    job: Bg<(SessionId, SessionDetail)>,
    detail: Option<(SessionId, SessionDetail)>,
    target: Option<crate::brief::DetailTarget>,
    changed: bool,
    tx: tokio::sync::mpsc::UnboundedSender<(
        neil_core::detail::Request,
        neil_core::detail::Outcome,
    )>,
    rx: tokio::sync::mpsc::UnboundedReceiver<(
        neil_core::detail::Request,
        neil_core::detail::Outcome,
    )>,
}

impl LensPeekLoader {
    fn new() -> Self {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        Self {
            loader: crate::stage::peek::PeekLoader::default(),
            want: None,
            job: Bg::new(),
            detail: None,
            target: None,
            changed: false,
            tx,
            rx,
        }
    }

    /// One loop pass: store finished loads, follow the selection, start at most one read,
    /// publish what changed. Returns the ms clock of the next rest deadline.
    #[allow(clippy::too_many_arguments)]
    async fn pass(
        &mut self,
        want: Option<SessionId>,
        (ms, now): (u64, i64),
        data_due: bool,
        hook: Option<Arc<super::ListsFn>>,
        h: &'static super::GuiHandle,
        views: &[SessionView],
        mut out: Signal<LensSrc>,
    ) -> Option<u64> {
        use crate::stage::lens::RowId;
        while let Ok((req, o)) = self.rx.try_recv() {
            self.changed |= self.loader.finish(&req, o, ms);
        }
        if want != self.want {
            self.want = want;
            self.detail = None;
            self.target = None;
            self.loader.rest(None, 0, ms);
            self.changed = true;
            if self.want.is_some() {
                self.job.ask();
            }
        } else if data_due && self.want.is_some() {
            self.job.ask();
        }
        if self.job.ready() {
            match self.want.clone() {
                Some(id) => self.job.run(h.rt.spawn_blocking(move || {
                    let d = (h.detail)(&id);
                    (id, d)
                })),
                None => self.job = Bg::new(),
            }
        }
        if let Some((id, d)) = self.job.take().await {
            if self.want.as_ref() == Some(&id) {
                let v = views.iter().find(|v| v.facts.id == id);
                let target = v
                    .filter(|v| crate::brief::applies(v, d.live, false))
                    .and_then(|v| crate::brief::detail_target(v, &d).map(|t| (v.last_change, t)));
                match &target {
                    Some((lc, _)) => {
                        let row = RowId::Object(crate::stage::ObjectRef::Session(id.clone()));
                        self.loader.rest(Some(&row), *lc, ms);
                    }
                    None => self.loader.rest(None, 0, ms),
                }
                self.target = target.map(|t| t.1);
                self.detail = Some((id, d));
                self.changed = true;
            } else {
                self.job.ask();
            }
        }
        if let (Some(hook), Some(t)) = (hook, self.target.clone())
            && let Some(req) = self.loader.due(ms)
        {
            let tx = self.tx.clone();
            h.rt.spawn_blocking(move || {
                let o = hook(&t, req.etag.as_deref());
                let _ = tx.send((req, o));
                LOOP_WAKE.notify_one();
            });
            self.changed = true;
        }
        if std::mem::take(&mut self.changed) {
            let src = match &self.detail {
                Some((id, d)) => LensSrc {
                    id: Some(id.clone()),
                    detail: d.clone(),
                    lists: self.target.is_some().then(|| self.loader.lists(id, now)),
                },
                None => LensSrc::default(),
            };
            if *out.peek() != src {
                out.set(src);
            }
        }
        self.loader.due_at()
    }
}

/// Since when each of `waiting` waits, from the events of a batched read (`events`: by
/// session; a session without events is absent), and which wait for a permission. As the
/// per-session read did: same order, same rules.
fn waits_of(
    waiting: &[SessionId],
    events: &HashMap<SessionId, Vec<neil_core::Event>>,
    stage: bool,
    perms: &mut std::collections::BTreeSet<SessionId>,
) -> std::collections::BTreeMap<SessionId, i64> {
    waiting
        .iter()
        .filter_map(|id| {
            let events = events.get(id).map_or(&[][..], |v| v.as_slice());
            if crate::needs::is_permission(events) {
                perms.insert(id.clone());
            }
            let t = crate::inbox::wait_since(events, stage)?;
            Some((id.clone(), t))
        })
        .collect()
}

fn read_board(
    h: &super::GuiHandle,
    narrow: &UiState,
    filter: neil_board::BoardFilter,
) -> BoardRead {
    // Seen times of the last interval go to the database with this sync (D18), before the
    // views are read, so the rail sees them.
    if !narrow.seen_flush.is_empty() {
        h.orch.set_last_seen(&narrow.seen_flush);
    }
    let v = (h.views)();
    let archived: std::collections::BTreeSet<SessionId> = v
        .iter()
        .filter(|s| s.archived)
        .map(|s| s.facts.id.clone())
        .collect();
    // Archived sessions (only listed while the drawer is open) get a group of their own
    // at the end of the rail. "This profile only" narrows what the board is built from.
    let mut shown = crate::profiles::narrow(&v, narrow);
    // Rail head (§3.2): all, local only or cloud only.
    let wf = narrow.where_filter;
    shown.retain(|s| wf.keeps(s));
    let board = view::archive_drawer((h.build)(&shown, filter), &archived);
    // Since when each waits, and which wait for a permission (round 3 §3.3 bucket table).
    let mut perms = std::collections::BTreeSet::new();
    // The stage's wait of a watched ask counts from Neil's own status event (§3).
    let stage = narrow.layout == crate::model::LayoutKind::Stage;
    // A watched ask is not on the board's needs-you list (no terminal prompt): the stage
    // adds the cloud sessions that wait.
    let watched_asks = (v.iter())
        .filter(|s| stage && !s.archived && s.facts.state == "cloud_waiting")
        .map(|s| &s.facts.id);
    // One batched read for all of them (improve 11.3), not a query per waiting session.
    let waiting: Vec<SessionId> = board.needs_me.iter().chain(watched_asks).cloned().collect();
    let waits = waits_of(&waiting, &(h.events)(&waiting), stage, &mut perms);
    // Search text (last screen line of live sessions) and the 24 h usage counts.
    let search_idx = crate::rail_search::index(&v, &board, |id| {
        h.orch
            .screen_text(id)
            .and_then(|t| crate::rail_search::last_line(&t))
    });
    let from = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
        - 24 * 3600;
    let tokens = h.orch.session_tokens_since(from);
    // Sessions a restart left behind: offered in the palette, and announced once.
    let resumable = h
        .orch
        .resume_entries()
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.resumable)
        .map(|e| (e.id, e.title))
        .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let mut rail = crate::rail::facts(&v, &waits, &narrow.seen_mem, now);
    crate::rail::mark_permissions(&mut rail, &perms);
    // Since when a stalled terminal gave no output: the stall fact, not the newest event.
    // One batched read as well.
    let stuck: Vec<SessionId> = (rail.iter())
        .filter(|(_, f)| f.bucket == crate::rail::Bucket::Stuck)
        .map(|(id, _)| id.clone())
        .collect();
    let stuck_events = (h.events)(&stuck);
    let stalls = (stuck.iter())
        .filter_map(|id| {
            let t = crate::rail::stalled_output_at(stuck_events.get(id).map_or(&[][..], |v| v))?;
            Some((id.clone(), t))
        })
        .collect();
    crate::rail::mark_stalls(&mut rail, &stalls);
    BoardRead {
        rail,
        now,
        archived,
        board,
        waits,
        search_idx,
        tokens,
        resumable,
        tools: (h.tools)(),
        attach_unavailable: h.orch.attach_unavailable_profiles(),
        workflows: (h.workflows)(),
        subs: (h.subs)(),
        schedules: (h.schedules)(),
        wf_log: (h.wf_log)(),
        anu: h.anu.as_ref().map(|an| (an.list)()),
        notices: (h.notices)(),
        feedback_drafts: h
            .feedback
            .as_ref()
            .map(|f| (f.drafts)())
            .unwrap_or_default(),
        views: v,
    }
}

/// The window root. When safe mode ends the shell swaps in the fully wired handle
/// ([`super::reload`]); the main view is then rebuilt from it (new key), without a restart.
#[component]
pub fn App() -> Element {
    let mut generation = use_signal(super::generation);
    use_future(move || async move {
        loop {
            // Woken by a swap, not polled (P5); the permit covers a swap made before this
            // future first waits.
            tokio::task::unconstrained(super::swapped()).await;
            let g = super::generation();
            if *generation.peek() != g {
                generation.set(g);
            }
        }
    });
    // NEIL_PERF=1: the first committed render is `first-paint`; the first frame with the
    // first board read's data reports `first-frame` (`Main`, `report_first_frame`).
    use_hook(|| {
        if std::env::var_os("NEIL_PERF").is_some() {
            crate::perf::FIRST_FRAME.arm();
        }
    });
    use_effect(|| {
        static ONCE: std::sync::Once = std::sync::Once::new();
        if std::env::var_os("NEIL_PERF").is_some() {
            ONCE.call_once(|| eprintln!("neil-perf first-paint {:.0}", since_start_ms()));
        }
    });
    let g = generation();
    rsx! {
        Main { key: "{g}" }
    }
}

#[component]
fn Main() -> Element {
    let frame = crate::perf::frame_start();
    let h = handle();
    let keymap = use_hook(|| {
        Arc::new(
            Keymap::defaults()
                .with_config(&h.cfg.bind, &h.cfg.wizard)
                .unwrap_or_else(|_| Keymap::defaults()),
        )
    });
    // View preferences (theme, order, auto-advance) come back from the data dir; a missing
    // or broken file means defaults (`prefs.rs`).
    let mut ui = use_signal(|| {
        if h.cfg.global.perf_overlay {
            crate::perf::set_enabled(true);
        }
        let mut st = UiState {
            layout: crate::model::layout_of(&h.cfg),
            profiles: crate::profiles::tags(&h.cfg),
            profile: h.orch.active_profile(),
            profile_pinned: neil_core::config::instance().is_some(),
            plugin_commands: h.plugins.commands.clone(),
            relevance: crate::rail::Relevance::of(&h.cfg.rail),
            group_by: crate::rail::GroupBy::of(&h.cfg.rail.group_by),
            ..UiState::default()
        };
        st.stage.set_limits(&h.cfg.ui);
        if let Some(dir) = h.prefs_dir.as_deref() {
            // §2.3: the first-run card follows an earlier start (a prefs file exists); a
            // first start ever (and every demo run, a fresh dir) has none.
            let earlier = crate::prefs::path(dir).exists();
            crate::prefs::load(dir).apply(&mut st);
            st.stage_vm.intro &= earlier;
            // `ui.handled` and `ui.last_stage`: the stage layout only.
            if st.layout == crate::model::LayoutKind::Stage {
                crate::prefs::load_stage(dir).apply(&mut st);
            }
            st.recent_repos = crate::recents::load(dir);
        }
        // Setup info and safe mode (onboarding), when the shell supplies them.
        super::setup::initial(&mut st);
        super::integrations::initial(&mut st);
        super::cloud_guide::initial(&mut st);
        // The view shown last; first run and safe mode open Settings.
        st.view = crate::views::start_view_for(
            st.layout,
            super::hub().and_then(|x| x.last_view.as_deref()),
            super::setup::status_now().defaults,
            st.safe_mode.is_some(),
        );
        st
    });
    // The text fields find the state through the context (click to place the caret).
    use_context_provider(move || ui);
    // Config status (safe mode, restart needed), polled from the watch at 1 Hz.
    let mut cfg_status = use_signal(super::setup::status_now);
    // "Configure with Claude": the file as it was before Claude's session, whether it differs
    // now, and the diff overlay (masked text).
    let mut cfg_edit = use_signal(|| None::<neil_core::onboard::snapshot::Snapshot>);
    let mut cfg_edit_changed = use_signal(|| false);
    let mut cfg_diff = use_signal(|| None::<String>);
    // The snapshot a stage `k` (keep) set aside: `Ctrl+Z` puts it back (`Cmd::Config`).
    let mut cfg_kept = use_signal(|| None::<neil_core::onboard::snapshot::Snapshot>);
    // First start on defaults: the plan opens by itself (once the loop runs; detection
    // fills it in from the background).
    let plan_boot = use_hook(|| super::setup::show_plan(&ui.peek(), &cfg_status.peek()));
    // Setup (S01–S04) and its background results; the safe-mode panel; "explain a setting".
    // The integrations hub and its background results (setup opens it too).
    let hub_sig = use_signal(|| None::<crate::integrations::HubUi>);
    let (hub_shell, hub_rx) = use_hook(|| {
        let (sh, rx) = super::integrations::Shell::new(hub_sig, ui);
        (sh, std::rc::Rc::new(std::cell::RefCell::new(Some(rx))))
    });
    let setup_sig = use_signal(|| None::<crate::setup::SetupUi>);
    let (shell, setup_rx) = use_hook(|| {
        let (sh, rx) = super::setup::Shell::new(setup_sig, ui, hub_shell.clone());
        (sh, std::rc::Rc::new(std::cell::RefCell::new(Some(rx))))
    });
    let mut safe_open = use_signal(|| ui.peek().safe_mode.is_some());
    let mut explain = use_signal(|| None::<String>);
    // Window height in logical px at 100 % zoom: pages the help overlay.
    let mut win_h_px = use_signal(|| crate::Layout::WINDOW.1 as f32);
    let mut views = use_signal(Vec::<SessionView>::new);
    // NEIL_PERF: set once by the first applied board read; the effect after the render that
    // follows reports the first frame with data (`perf::FirstFrame`). Unset without NEIL_PERF.
    let mut first_data = use_signal(|| false);
    use_effect(move || {
        if first_data() && crate::perf::FIRST_FRAME.committed() {
            report_first_frame();
        }
    });
    // The snapshot with the session it was taken for (`model::snap_for`).
    let mut term = use_signal(|| None::<(SessionId, TermSnap)>);
    // Stage layout, §8: the snapshots of the session panes that have not the focus.
    let mut snaps = use_signal(crate::stage::snapshots::Snaps::default);
    // The detail with the session it was read for: a read still under way after a selection
    // change must not show the previous session's events or answer for it.
    let mut detail = use_signal(|| (None::<SessionId>, SessionDetail::default()));
    // WP6: commits and files of the briefed selection, with the session they belong to.
    let lists_sig = use_signal(|| (None::<SessionId>, neil_core::detail::Block::Loading));
    // 10b.9: what the peek of the lens in focus loaded for its selected session.
    let lens_sig = use_signal(LensSrc::default);
    // 14.3: the pull requests whose detail is being read (stage-spec §6.3); a request is
    // made once per id until it is answered, never per frame.
    let pr_asked = use_hook(|| {
        std::rc::Rc::new(std::cell::RefCell::new(
            std::collections::BTreeSet::<String>::new(),
        ))
    });
    let mut fit = use_signal(|| view::fit(crate::Layout::WINDOW.0 as f32));
    let mut fleet_px = use_signal(|| view::fleet_px(crate::Layout::WINDOW.1 as f32));
    // Inspector height and footer width, both in logical px at 100 % zoom (`zoom::logical`).
    let mut insp_px = use_signal(|| view::inspector_px(crate::Layout::WINDOW.1 as f32));
    let mut foot_w = use_signal(|| crate::Layout::WINDOW.0 as f32);
    // Bumped by the UI when the board should be re-read at once (filter toggles).
    let mut kick = use_signal(|| 0u32);
    // Stage layout: the one timer that ends a hold (`arm_hold`).
    let hold = use_hook(HoldSlot::default);
    let loop_hold = hold.clone();
    // `--inbox`: set once by the first completed board read (see the effect below).
    let mut boot_inbox = use_signal(|| false);
    let win = dioxus_native::use_window();

    // Terminal at ≤25 fps. The board is re-read when the event bus reports something (or the
    // UI asks), with a 1 Hz fallback for changes that come without an event (PR trackers,
    // ages); signals only change on real diffs.
    let loop_shell = shell.clone();
    let loop_hub = hub_shell.clone();
    use_future(move || {
        let win = win.clone();
        let hold = loop_hold.clone();
        let mut sh = loop_shell.clone();
        let mut hsh = loop_hub.clone();
        let mut setup_rx = forward(setup_rx.borrow_mut().take());
        let mut hub_rx = forward(hub_rx.borrow_mut().take());
        async move {
            if h.setup.is_some() {
                // Never waits: detection and the status run on blocking threads and report
                // back; setup opens by itself on a first run or when something needs you.
                sh.boot(plan_boot);
            }
            // Integrations: one re-check for the top-bar pill (in the background).
            if let Some(hk) = h.integrations.as_ref() {
                match hk.start {
                    Some(at) => hsh.open(at),
                    None => hsh.recheck(),
                }
            }
            let mut tick = 0u32;
            let mut shown: Option<SessionId> = None;
            // The session whose slash commands were last scanned (they are read again only
            // when the selection changes).
            let mut slash_done: Option<SessionId> = None;
            let (mut toast_seen, mut toast_left) = (None::<crate::Toast>, 0u32);
            let mut sized = HashMap::<(SessionId, u8), (u16, u16)>::new();
            // Stage layout (I14): the grid an act of the person gave a session, and the
            // 150 ms between the act and the resize.
            let mut own_grids = HashMap::<SessionId, (u16, u16)>::new();
            let mut grid_pace = super::terminal::GridPace::default();
            // The history list read last: its record generation (a new command was stored).
            let mut hist_gen = 0u64;
            let mut events = h.bus.subscribe();
            let (mut kicked, mut shown_why) = (0u32, false);
            let (mut moved_seen, mut moved_left) = (Vec::<SessionId>::new(), 0u32);
            let (mut seen_clock, seen_t0) =
                (crate::rail::SeenClock::default(), std::time::Instant::now());
            let mut jumped_left = 0u32;
            // Stage layout: the "while you were away" digest (PLAN 11.4, §11).
            let mut digest_clock = crate::stage::clear::DigestClock::default();
            let mut jump_seen = 0u64;
            let mut prefs_saved = crate::prefs::Prefs::of(&ui.peek());
            let mut stage_saved = crate::prefs::StagePrefs::of(&ui.peek());
            let mut recents_saved = ui.peek().recent_repos.clone();
            let (mut typed_seen, mut typed_at) = (String::new(), std::time::Instant::now());
            let mut last_tick = std::time::Instant::now();
            let mut applied_seen = super::cfg_applied();
            // (restart needed, a config change by Claude waits) as last told to the stage.
            let mut told_seen = (false, false);
            // Bus events the stage's Neil items are made of, since the last pass.
            let mut told_ev: Vec<(String, String)> = vec![];
            // Hub views: load each once, then reload one when the app says its data changed;
            // remember the view on screen.
            let mut views_rx = super::hub().map(|x| x.changed.subscribe());
            for v in ViewId::ALL.into_iter().filter(|v| *v != ViewId::Sessions) {
                load_view(v, ui);
            }
            let mut view_saved = ui.peek().view;
            // Artifacts are per profile: a switch loads the new profile's rows.
            let mut art_profile = ui.peek().profile.clone();
            // B4/B11/P5: database and scrollback reads run on blocking threads, one at a
            // time each; the pace is real time, so the idle loop may sleep longer.
            let mut board_job = Bg::<BoardRead>::new();
            let mut detail_job = Bg::new();
            let mut lens_peek = LensPeekLoader::new();
            let mut search_job = Bg::new();
            let mut term_job = Bg::new();
            // §8: the snapshots of the panes out of the focus (`stage::snapshots`): one
            // read job, its pace and the clock the pace counts in.
            let mut snap_job = Bg::<Vec<SnapRead>>::new();
            let mut snap_pace = crate::stage::snapshots::SnapPace::default();
            let snap_t0 = std::time::Instant::now();
            let mut status_job = Bg::new();
            // Search everything (palette): one job at a time; the newest query wins and a
            // stale running one is told to stop (`pal_gen`).
            // Deep links left by `neil open` for this instance (its data dir), shown when no
            // prompt is open. Navigation only (`open_link`).
            let mut links: Vec<neil_core::deeplink::Link> = vec![];
            let mut palette_job = Bg::<(String, Vec<crate::palette::PaletteItem>)>::new();
            let (mut pal_seen, pal_gen) = (
                String::new(),
                Arc::new(std::sync::atomic::AtomicU64::new(0)),
            );
            let mut edit_job = Bg::new();
            let (mut slow, mut fast) = (
                Every::new(Duration::from_secs(1)),
                Every::new(Duration::from_millis(250)),
            );
            let (mut query_seen, mut query_at) = (String::new(), std::time::Instant::now());
            // Bumped when the terminal snapshot changes: history search re-reads only then
            // (or when the query changes).
            let (mut out_gen, mut searched) = (0u64, (u64::MAX, String::new()));
            // WP6 detail loader: selection-driven, one load per rest, LRU cache; the fetch runs
            // on the blocking thread and reports through `det_tx` (then wakes the loop).
            let mut loader = neil_core::detail::Loader::new();
            let det_t0 = std::time::Instant::now();
            let (det_tx, mut det_rx) = tokio::sync::mpsc::unbounded_channel::<(
                neil_core::detail::Request,
                neil_core::detail::Outcome,
            )>();
            // The waiting cloud row whose local request was last asked for, and its state key.
            let mut asked_local: Option<(SessionId, Option<i64>)> = None;
            let mut perf_win = crate::perf::Window::new(std::time::Instant::now());
            // Inbox: cloud rows already asked while the inbox is open (cleared when it closes).
            let mut asked_inbox: std::collections::BTreeSet<SessionId> = Default::default();
            let mut sleep_for;
            let mut woke = false;
            // P5: the board is read when its data changed (bus, file watcher, output), not every
            // second. `data_due`: the watcher (or an in-process source) said so. Output marks
            // `out_pending` and is read at most once a second. Ages advance in memory between
            // reads (`views_at`: the unix time the shown views were read at).
            let (mut data_due, mut out_pending) = (true, false);
            let mut board_at = std::time::Instant::now();
            let (mut views_at, mut hour_seen) = (now(), now() / 3600);
            // Terminal reads (see below): due on output; last asked for this session/scroll.
            let (mut term_due, mut term_for, mut term_back_for) = (true, None::<SessionId>, 0usize);
            // The last image references looked up (an unchanged screen costs nothing).
            let mut img_seen: Option<(SessionId, Vec<String>)> = None;
            // The age clock (stage-spec §7.1, I22): the one timer of the app. `clock_at` is when
            // `stage_clock` was last checked; `clock_shown` whether the window was shown then.
            let mut age_clock = crate::stage::age::AgeClock::default();
            let (mut clock_at, mut clock_shown) = (None::<std::time::Instant>, false);
            loop {
                let tick_at = std::time::Instant::now();
                // Ticks every 10 s while the window is shown (and the stage layout is on), once
                // on show; stops while hidden. Written only when the value changed.
                {
                    let shown = neil_core::activity::get().visible
                        && ui.peek().layout == crate::model::LayoutKind::Stage;
                    let due = clock_at.is_none_or(|t| tick_at.duration_since(t) >= CLOCK_EVERY);
                    if shown && (due || !clock_shown) {
                        clock_at = Some(tick_at);
                        if age_clock.tick(now()) && ui.peek().stage_clock != age_clock.now() {
                            ui.write().stage_clock = age_clock.now();
                        }
                    }
                    clock_shown = shown;
                }
                let (slow_due, fast_due) = (slow.due(tick_at), fast.due(tick_at));
                if let Some(rx) = views_rx.as_mut() {
                    while let Ok(v) = rx.try_recv() {
                        load_view(v, ui);
                    }
                }
                // The Workflows lens asked for its data (opened, or `r`).
                if ui.peek().hub.workflows.want_load {
                    super::workflows::load(ui);
                }
                // The Artifacts lens asked to read again (`r`), or to read a quick look file.
                if ui.peek().hub.named.want_load {
                    ui.write().hub.named.want_load = false;
                    super::artifacts::load(ui);
                }
                if ui.peek().hub.named.want_read.is_some() {
                    super::artifacts::read_wanted(ui);
                }
                if ui.peek().profile != art_profile {
                    art_profile = ui.peek().profile.clone();
                    super::artifacts::load(ui);
                }
                if ui.peek().view != view_saved {
                    view_saved = ui.peek().view;
                    if let Some(x) = super::hub() {
                        let save = x.save_view.clone();
                        h.rt.spawn_blocking(move || save(view_saved));
                    }
                }
                // The handle may have been replaced by an applied config (`apply_config`).
                let h = handle();
                if super::cfg_applied() != applied_seen {
                    applied_seen = super::cfg_applied();
                    let mut st = ui.write();
                    st.layout = crate::model::layout_of(&h.cfg);
                    st.stage.set_limits(&h.cfg.ui);
                    st.profiles = crate::profiles::tags(&h.cfg);
                    st.profile = h.orch.active_profile();
                    if st.toast.is_none() {
                        st.toast = Some(crate::Toast::ok("Settings applied"));
                    }
                }
                // Recent repository picks: written when they change, off the UI thread.
                if let Some(dir) = h.prefs_dir.as_deref()
                    && ui.peek().recent_repos != recents_saved
                {
                    recents_saved = ui.peek().recent_repos.clone();
                    let (dir, list) = (dir.to_path_buf(), recents_saved.clone());
                    h.rt.spawn_blocking(move || {
                        if let Err(e) = crate::recents::save(&dir, &list) {
                            eprintln!("neil: recent repositories not saved ({:?})", e.kind());
                        }
                    });
                }
                // New-session picker: once the typed text has been still for a moment,
                // search in the background; results come back without blocking typing.
                if ui.peek().input.as_str() != typed_seen {
                    typed_seen = ui.peek().input.as_str().to_string();
                    typed_at = std::time::Instant::now();
                } else if typed_at.elapsed()
                    >= Duration::from_millis(crate::wizard::SEARCH_DEBOUNCE_MS)
                    && let Some(find) = h.find_repos.clone()
                {
                    // The read borrow ends before the write below.
                    let want = crate::wizard::wants_search(&ui.peek(), &h.cfg);
                    if let Some(q) = want {
                        crate::wizard::search_started(&mut ui.write(), &q);
                        let task = h.rt.spawn_blocking({
                            let q = q.clone();
                            move || find(&q)
                        });
                        spawn(async move {
                            let hits = tokio::task::unconstrained(task).await.unwrap_or_default();
                            crate::wizard::search_done(&mut ui.write(), &q, hits);
                        });
                    }
                }
                // A changed preference is written once (three fixed words, nothing else);
                // a failure is reported without content and not retried until the next change.
                if let Some(dir) = h.prefs_dir.as_deref() {
                    let now = crate::prefs::Prefs::of(&ui.peek());
                    if crate::prefs::changed(&mut prefs_saved, now) {
                        // The write (with its fsync) runs off the UI thread.
                        let dir = dir.to_path_buf();
                        h.rt.spawn_blocking(move || {
                            if let Err(e) = crate::prefs::save(&dir, now) {
                                eprintln!("neil: view preferences not saved ({:?})", e.kind());
                            }
                        });
                    }
                    // `ui.handled` and `ui.last_stage` (stage layout only): the same way,
                    // on a change, so the file holds the last stage when Neil exits.
                    let stage = ui.peek().layout == crate::model::LayoutKind::Stage;
                    let now = stage
                        .then(|| crate::prefs::stage_changed(&mut stage_saved, &ui.peek()))
                        .flatten();
                    if let Some(now) = now {
                        let dir = dir.to_path_buf();
                        h.rt.spawn_blocking(move || {
                            if let Err(e) = crate::prefs::save_stage(&dir, &now) {
                                eprintln!("neil: stage state not saved ({:?})", e.kind());
                            }
                        });
                    }
                }
                // Setup: background results, the clock, and the config watch (1 Hz).
                if let Some(rx) = setup_rx.as_mut() {
                    sh.drain(rx);
                }
                if let Some(rx) = hub_rx.as_mut() {
                    hsh.drain(rx);
                }
                // Both reads touch the config file: off the UI thread (B18).
                if slow_due && cfg_edit.peek().is_some() {
                    edit_job.ask();
                }
                if edit_job.ready()
                    && let Some(snap) = cfg_edit.peek().clone()
                {
                    edit_job.run(
                        h.rt.spawn_blocking(move || neil_core::onboard::snapshot::changed(&snap)),
                    );
                }
                if let Some(c) = edit_job.take().await
                    && cfg_edit.peek().is_some()
                    && c != *cfg_edit_changed.peek()
                {
                    cfg_edit_changed.set(c);
                }
                // Stage layout (stage-spec §3; PLAN 14.4): what only the shell knows of the
                // config is told to the queue's sources when it changed (an edge, so the
                // demo's seed stays): a restart is needed (a Neil item), a change by Claude
                // waits for keep or discard (a config item). The board read feeds them.
                {
                    let is = (
                        cfg_status.peek().restart_needed,
                        cfg_edit.peek().is_some() && *cfg_edit_changed.peek(),
                    );
                    if is != told_seen {
                        told_seen = is;
                        let at = |on: bool, was: Option<i64>| on.then(|| was.unwrap_or_else(now));
                        let told = ui.peek().stage.told;
                        let new = crate::stage::other_items::Told {
                            restart: at(is.0, told.restart),
                            config: at(is.1, told.config),
                            ..told
                        };
                        if new != told {
                            ui.write().stage.told = new;
                            neil_core::activity::data_changed();
                            // The diff of a new change is read off the UI thread; the pane
                            // of the config change shows it (`stage::other_pane`).
                            if new.config.is_none() {
                                ui.write().stage.config_diff = None;
                            } else if told.config.is_none()
                                && let Some(snap) = cfg_edit.peek().clone()
                            {
                                let task = h.rt.spawn_blocking(move || {
                                    neil_core::onboard::snapshot::diff(&snap)
                                });
                                spawn(async move {
                                    let read = match tokio::task::unconstrained(task).await {
                                        Ok(text) if !text.is_empty() => {
                                            crate::stage::other_pane::DiffRead { text, error: None }
                                        }
                                        Ok(_) => crate::stage::other_pane::DiffRead {
                                            text: String::new(),
                                            error: Some("the file could not be read".into()),
                                        },
                                        Err(e) => crate::stage::other_pane::DiffRead {
                                            text: String::new(),
                                            error: Some(e.to_string()),
                                        },
                                    };
                                    ui.write().stage.config_diff = Some(read);
                                });
                            }
                        }
                    }
                }
                // Without the file watcher (or with a rule on session age) the board and the
                // config status are read every second, as before P5.
                let poll = !neil_core::activity::data_watch() || h.orch.rules().uses_age;
                // In memory and cheap; repaints only when a countdown or re-check moved.
                if sh.ticking() {
                    sh.tick();
                }
                if h.setup.is_some() && (data_due || (slow_due && poll)) {
                    status_job.ask();
                }
                if status_job.ready()
                    && let Some(hk) = h.setup.as_ref()
                {
                    let st = hk.status.clone();
                    status_job.run(h.rt.spawn_blocking(move || st()));
                }
                if let Some(now) = status_job.take().await
                    && *cfg_status.peek() != now
                {
                    let sm = super::setup::safe_mode_for(&now, ui.peek().safe_mode.as_ref());
                    if sm.is_none() && *safe_open.peek() {
                        safe_open.set(false);
                    }
                    ui.write().safe_mode = sm;
                    // Stage layout: safe mode is a Neil item; the board read feeds it.
                    if ui.peek().layout == crate::model::LayoutKind::Stage {
                        neil_core::activity::data_changed();
                    }
                    cfg_status.set(now);
                    // The file changed: the setup status follows.
                    sh.refresh();
                }
                // A clicked notification: bring the window up with the inbox open.
                if neil_core::notify_rt::take_inbox_request() {
                    win.focus_window();
                    boot_inbox.set(true);
                }
                // A clicked notification about one session (PLAN 11.4): the stage layout
                // takes it as a deep link to the session; classic opens the inbox, as above.
                if let Some(id) = neil_core::notify_rt::take_session_request() {
                    win.focus_window();
                    if ui.peek().layout == crate::model::LayoutKind::Stage {
                        links.push(neil_core::deeplink::Link {
                            instance: None,
                            target: neil_core::deeplink::Target::Session(id),
                        });
                    } else {
                        boot_inbox.set(true);
                    }
                }
                // Anything on the bus (or a lagged receiver) means the board may have changed.
                let mut dirty = tick == 0 || std::mem::take(&mut woke);
                loop {
                    use tokio::sync::broadcast::error::TryRecvError::*;
                    match events.try_recv() {
                        Ok(_) | Err(Lagged(_)) => dirty = true,
                        Err(Empty) | Err(Closed) => break,
                    }
                }
                if *kick.peek() != kicked {
                    kicked = *kick.peek();
                    dirty = true;
                }
                // Real elapsed time since the last pass: the loop sleeps until the next event
                // or deadline, so countdowns must not assume a fixed period.
                let real = u32::try_from(last_tick.elapsed().as_millis()).unwrap_or(u32::MAX);
                let dt = crate::model::tick_dt(u128::from(real));
                last_tick = std::time::Instant::now();
                // After the app moved the selection, answers are held back for 0.8 s.
                {
                    let (j, seq) = (ui.peek().jumped, ui.peek().jump_seq);
                    if crate::model::hold_step(j, seq, &mut jump_seen, &mut jumped_left, dt) {
                        let mut w = ui.write();
                        w.jumped = false;
                        w.advanced_from = None;
                    }
                }
                // A moved row stays marked for 3 s.
                let mv = ui.peek().moved.clone();
                if mv != moved_seen {
                    moved_left = if mv.is_empty() { 0 } else { 3000 };
                    moved_seen = mv;
                } else if moved_left > 0 {
                    moved_left = moved_left.saturating_sub(real);
                    if moved_left == 0 {
                        ui.write().moved.clear();
                        moved_seen.clear();
                    }
                }
                // Toasts auto-dismiss; the countdown lives here so it costs no re-render.
                let cur = ui.peek().toast.clone();
                if cur != toast_seen {
                    toast_left = cur.as_ref().map_or(0, |t| t.ttl_ms);
                    toast_seen = cur;
                } else if toast_seen.is_some() {
                    toast_left = toast_left.saturating_sub(real);
                    if toast_left == 0 {
                        ui.write().toast = None;
                        toast_seen = None;
                    }
                }
                // D18: selected 1.5 s with the window focused = seen; kept in memory, written
                // with the next board sync (never from a key handler).
                let seen_left = {
                    let sel = ui.peek().selected.clone();
                    let ms = u64::try_from(seen_t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                    if let Some(id) =
                        seen_clock.tick(sel.as_ref(), neil_core::notify_rt::focused(), ms)
                    {
                        let t = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |d| d.as_secs() as i64);
                        let mut w = ui.write();
                        w.seen_mem.insert(id.clone(), t);
                        w.seen_flush.push((id, t));
                        dirty = true;
                    }
                    seen_clock.left_ms(ms)
                };
                // Stage layout: the digest counts the notifications shown while the window
                // was away, and marks them seen after 1.5 s in focus (§11). Written only
                // when the count changes.
                let digest_left = if ui.peek().layout == crate::model::LayoutKind::Stage {
                    let ms = u64::try_from(seen_t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let (focused, missed) = (
                        neil_core::notify_rt::focused(),
                        neil_core::notify_rt::missed(),
                    );
                    let (n, seen) = digest_clock.tick(&ui.peek(), focused, missed, ms);
                    if seen {
                        neil_core::notify_rt::clear_missed();
                    }
                    if ui.peek().stage.missed != n {
                        ui.write().stage.missed = n;
                    }
                    digest_clock.left_ms(ms)
                } else {
                    0
                };
                // The board read (B4): off the UI thread; signals change only on real diffs.
                // The 24 h token window moves on the hour.
                if now() / 3600 != hour_seen {
                    hour_seen = now() / 3600;
                    dirty = true;
                }
                let out_due = out_read_due(out_pending, board_at.elapsed());
                if dirty || data_due || out_due || (slow_due && poll) {
                    board_job.ask();
                    board_at = std::time::Instant::now();
                    out_pending &= !out_due;
                }
                if board_job.ready() {
                    let (narrow, filter) = {
                        let st = ui.peek();
                        let n = UiState {
                            profiles: st.profiles.clone(),
                            profile: st.profile.clone(),
                            profile_only: st.profile_only,
                            seen_mem: st.seen_mem.clone(),
                            // The stage adds the waits of its watched asks (§3).
                            layout: st.layout,
                            ..UiState::default()
                        };
                        (n, st.filter)
                    };
                    let mut narrow = narrow;
                    if !ui.peek().seen_flush.is_empty() {
                        narrow.seen_flush = std::mem::take(&mut ui.write().seen_flush);
                    }
                    board_job.run(h.rt.spawn_blocking(move || read_board(h, &narrow, filter)));
                }
                if let Some(r) = board_job.take().await {
                    let BoardRead {
                        views: v,
                        board: b,
                        archived,
                        tools: tl,
                        resumable: rs,
                        attach_unavailable: au,
                        workflows: wf,
                        subs: sb,
                        schedules: sc,
                        wf_log: wl,
                        anu: al,
                        notices: n,
                        feedback_drafts: fd,
                        waits,
                        search_idx,
                        tokens,
                        rail,
                        now: rail_now,
                    } = r;
                    views_at = rail_now;
                    // The rail changes with its facts, and its ages once a minute (§5.1).
                    if *ui.peek().rail != rail || ui.peek().rail_now / 60 != rail_now / 60 {
                        let mut w = ui.write();
                        w.rail = std::sync::Arc::new(rail);
                        w.rail_now = rail_now;
                    }
                    let mut reindex = false;
                    if *ui.peek().search_idx != search_idx {
                        ui.write().search_idx = std::sync::Arc::new(search_idx);
                        reindex = true;
                    }
                    if *ui.peek().tokens != tokens {
                        ui.write().tokens = std::sync::Arc::new(tokens);
                    }
                    if ui.peek().archived != archived {
                        ui.write().archived = archived;
                    }
                    if ui.peek().tools != tl {
                        ui.write().tools = tl;
                    }
                    if ui.peek().resumable != rs {
                        let mut w = ui.write();
                        if !rs.is_empty() && !w.resume_offered {
                            w.resume_offered = true;
                            w.toast = Some(crate::Toast::ok(format!(
                                "{} session(s) left after the last run can be resumed (palette: Resume session)",
                                rs.len()
                            )));
                        }
                        w.resumable = rs;
                    }
                    if ui.peek().attach_unavailable != au {
                        ui.write().attach_unavailable = au;
                    }
                    if ui.peek().workflows != wf {
                        ui.write().workflows = wf;
                    }
                    if ui.peek().subs != sb {
                        ui.write().subs = sb;
                    }
                    if ui.peek().schedules != sc {
                        ui.write().schedules = sc;
                    }
                    if ui.peek().wf_log != wl {
                        ui.write().wf_log = wl;
                    }
                    if let Some(al) = al
                        && ui.peek().anu != al
                    {
                        ui.write().anu = al;
                    }
                    if ui.peek().feedback_drafts != fd {
                        ui.write().feedback_drafts = fd;
                    }
                    if ui.peek().notices != n && !matches!(ui.peek().mode, Mode::Notices) {
                        ui.write().notices = n;
                    }
                    let changed = {
                        let st = ui.peek();
                        view::fleet_rows(&b, None) != view::fleet_rows(&st.all, None)
                            || b.needs_me != st.all.needs_me
                    };
                    if changed {
                        set_board(&mut ui.write(), b);
                    } else if reindex && !ui.peek().query.is_empty() {
                        crate::actions::rerank(&mut ui.write());
                    }
                    if ui.peek().inbox_waits != waits {
                        ui.write().inbox_waits = waits;
                    }
                    // The queue (stage-spec §3): recomputed here, on the board read, never per
                    // frame; written only when its value changed. After `rail` and
                    // `attach_unavailable` of the same read.
                    if ui.peek().layout == crate::model::LayoutKind::Stage {
                        // The demo's first state of the stage, once, with the first board
                        // read: before it, the reducer forgets a hand-off of a session it
                        // has no view of (`handoff::settle`).
                        if let Some(seed) = handle().stage_seed.as_ref()
                            && !v.is_empty()
                            && !STAGE_SEEDED.swap(true, std::sync::atomic::Ordering::Relaxed)
                        {
                            seed(&mut ui.write().stage, now());
                        }
                        // The pull requests of the last load (`stage::pr_items`): here
                        // too, for a layout or profile change since; written on a change.
                        let fed = crate::stage::pr_items::fed(&ui.peek());
                        if let Some(extra) = fed {
                            ui.write().stage.extra = extra;
                        }
                        // Runs, a config change and Neil items (`stage::other_items`):
                        // from the state as this read left it (`resumable`, `safe_mode`,
                        // the integrations, what the shell told). Written on a change.
                        let fed = crate::stage::other_items::fed(&ui.peek(), now());
                        if let Some(extra) = fed {
                            ui.write().stage.extra = extra;
                        }
                        // Snoozes and mutes of outside items that ended (`item_overlay`).
                        let ended = crate::stage::item_overlay::settled(&ui.peek(), rail_now);
                        if let Some(items) = ended {
                            ui.write().stage.items = items;
                        }
                        let q = crate::stage::queue::of(&ui.peek(), &v, rail_now);
                        if *ui.peek().stage.queue != q {
                            ui.write().stage.queue = std::sync::Arc::new(q);
                        }
                        // A lens in front makes its rows again from this read's `rail` and
                        // `search_idx` (both written above), once; its row cache hits after.
                        if crate::stage::lens::lens_in_focus(&ui.peek()).is_some() {
                            crate::stage::lens::refresh(&mut ui.write());
                        }
                    }
                    // Views carry ages, overlay flags and PRs: refresh when a read differs
                    // (an unconditional set would re-render the whole app on every read).
                    // §3.2 rail head counts: (local, cloud), unarchived.
                    let counts = v.iter().filter(|s| !s.archived).fold((0, 0), |(l, c), s| {
                        if crate::model::Where::Cloud.keeps(s) {
                            (l, c + 1)
                        } else {
                            (l + 1, c)
                        }
                    });
                    if ui.peek().where_counts != counts {
                        ui.write().where_counts = counts;
                    }
                    // WP8: waiting sessions per profile, for the profile control.
                    let waiting = crate::profiles::waiting_by_profile(&v);
                    if ui.peek().waiting_by_profile != waiting {
                        ui.write().waiting_by_profile = waiting;
                    }
                    if !crate::model::same_views(&views.peek(), &v) {
                        if crate::model::same_shown_views(&views.peek(), &v) {
                            // Only ages moved, inside what they print as: keep the exact
                            // values without a re-render (each one repaints the window).
                            // Deprecated as a pattern, but exactly this: data that readers
                            // `peek` stays current, nothing shown changes.
                            #[allow(deprecated)]
                            {
                                *views.write_silent() = v;
                            }
                        } else {
                            views.set(v);
                        }
                    }
                    // Stage layout, the start-up order (stage-spec §2.3): after the board
                    // read an empty stage takes what the queue has, through the reducer
                    // (an item that arrives on the all-clear stage starts the hold, I6).
                    // Only when it can change something: an event is a write.
                    let start = {
                        let st = ui.peek();
                        st.layout == crate::model::LayoutKind::Stage
                            && st.stage_vm.panes.is_empty()
                            && (!st.stage.queue.items.is_empty()
                                || st.stage_vm.last_stage.is_some()
                                || !st.stage.clear_seen)
                    };
                    if start {
                        let _ = stage_feed(ui, views, kick, &hold, StageIn::Tick, now_ms());
                    }
                    // The start flag is used up by the first board read, empty or not.
                    if super::take_start_inbox() {
                        boot_inbox.set(true);
                    }
                    // NEIL_PERF: this read (empty or not) is on screen after the next render.
                    if crate::perf::FIRST_FRAME.read_applied() {
                        first_data.set(true);
                    }
                }
                let (sz, sf) = (win.surface_size(), win.scale_factor() as f32);
                // One scale: the window size at 100 % zoom drives every layout decision.
                let (win_w, win_h) = crate::zoom::logical(
                    sz.width as f32 / sf,
                    sz.height as f32 / sf,
                    ui.peek().zoom,
                );
                if (ui.peek().win_w - win_w).abs() > 0.5 {
                    let mut st = ui.write();
                    st.win_w = win_w;
                    let hh = st.win_h;
                    // §4.1: a narrower class has fewer panes; they close from the right.
                    crate::stage::panes::fit_width(&mut st);
                    crate::stage::lens::fit_page(&mut st, win_w, hh);
                    crate::textfield::sync(&mut st, &h.cfg);
                }
                // `UiState::win_h` starts at 0 while the signal starts at the default window
                // height: a window of that height must still tell the state (the lens page).
                if *win_h_px.peek() != win_h.round() || (ui.peek().win_h - win_h).abs() > 0.5 {
                    win_h_px.set(win_h.round());
                    ui.write().win_h = win_h;
                    crate::stage::lens::fit_page(&mut ui.write(), win_w, win_h);
                }
                if *foot_w.peek() != win_w.round() {
                    foot_w.set(win_w.round());
                }
                if *insp_px.peek() != view::inspector_px(win_h) {
                    insp_px.set(view::inspector_px(win_h));
                }
                if *fit.peek() != view::fit(win_w) {
                    fit.set(view::fit(win_w));
                }
                if *fleet_px.peek() != view::fleet_px(win_h) {
                    fleet_px.set(view::fleet_px(win_h));
                }
                if ui.peek().rail_px != view::fleet_px(win_h) {
                    ui.write().rail_px = view::fleet_px(win_h);
                }
                let sel = shown_session(&ui.peek());
                // Stage layout: a session's grid follows its pane only by an act of the
                // person (`StageVm::grid_ask`, a window resize), 150 ms after the last
                // one. `own`: classic `None`; stage, the session's grid or none yet.
                let stage_on = ui.peek().layout == crate::model::LayoutKind::Stage;
                if stage_on {
                    let st = ui.peek();
                    let win = (win_w.round() as u32, win_h.round() as u32);
                    let ask = st.stage_vm.grid_ask.as_ref();
                    let now = std::time::Instant::now();
                    let fit = grid_pace.pass(win, ask, sel.as_ref(), now);
                    if let Some(id) = fit.filter(|id| Some(id) == sel.as_ref()) {
                        let (w, h) = crate::stage::pane::term_room_of(&st, win_w, win_h);
                        own_grids.insert(id, view::grid_of(w, h));
                        detail_job.ask();
                    }
                }
                let own = stage_on.then(|| sel.as_ref().and_then(|id| own_grids.get(id).copied()));
                // Search over the terminal history (B11): off the UI thread, once the query
                // has been still for a moment, and again only when the output changed; the
                // first match is jumped to once.
                let (query, jump) = {
                    let st = ui.peek();
                    (st.search.as_str().to_string(), st.search_jump)
                };
                if query != query_seen {
                    query_seen.clone_from(&query);
                    query_at = tick_at;
                }
                let still = tick_at.duration_since(query_at) >= Duration::from_millis(120);
                if !query.is_empty()
                    && sel.is_some()
                    && still
                    && (jump || (fast_due && searched != (out_gen, query.clone())))
                {
                    search_job.ask();
                }
                if search_job.ready()
                    && !query.is_empty()
                    && let Some(id) = sel.clone()
                {
                    let (o, q, g) = (h.orch.clone(), query.clone(), out_gen);
                    search_job.run(h.rt.spawn_blocking(move || {
                        let m = o.vt_search(&id, &q);
                        (id, q, g, m)
                    }));
                }
                if let Some((id, q, g, m)) = search_job.take().await
                    && sel.as_ref() == Some(&id)
                    && q == query
                {
                    searched = (g, q);
                    let jump = ui.peek().search_jump;
                    let changed = ui.peek().search_matches != m;
                    if changed || jump {
                        let mut st = ui.write();
                        st.search_jump = false;
                        if jump && let Some(first) = m.first() {
                            st.term_back = *first;
                            st.search_hit = 0;
                        }
                        if st.search_hit >= m.len() {
                            st.search_hit = 0;
                        }
                        st.search_matches = m;
                    }
                }
                if data_due || (slow_due && poll) {
                    // Deep links are files in the data folder: the watcher sees them arrive.
                    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
                    let dir =
                        neil_core::config::expand_home(&h.cfg.global.data_dir, home.as_deref());
                    links.extend(neil_core::deeplink::take(&dir, now().max(0) as u64));
                }
                if slow_due {
                    // WP8: source ages for the footer (in memory; changes once a minute).
                    let t = now();
                    let ages: Vec<_> = neil_core::sync_status::snapshot()
                        .iter()
                        .map(|s| neil_core::sync_status::label(s, t))
                        .collect();
                    if ui.peek().source_ages != ages {
                        ui.write().source_ages = ages;
                    }
                    let as_of = crate::stage::reach::source_as_of(
                        &neil_core::sync_status::snapshot(),
                        &h.cfg.source,
                    );
                    if ui.peek().source_as_of != as_of {
                        ui.write().source_as_of = as_of;
                    }
                    let why = crate::stage::reach::cloud_why(
                        &neil_core::sync_status::snapshot(),
                        &h.cfg.source,
                    );
                    if ui.peek().source_why_cloud != why {
                        ui.write().source_why_cloud = why;
                    }
                    // Ages between board reads: advanced in memory, written only when what
                    // they print changes (no read, no thread hop).
                    let t = now();
                    if t > views_at {
                        let dt = (t - views_at) as u64;
                        let shown = age_shown_ids(&ui.peek());
                        let moved = views.peek().iter().filter(|v| shown(v)).any(|v| {
                            crate::model::age_shown(v.facts.age_secs)
                                != crate::model::age_shown(v.facts.age_secs + dt)
                        });
                        if moved {
                            let mut v = views.peek().clone();
                            for x in &mut v {
                                x.facts.age_secs += dt;
                            }
                            views.set(v);
                            views_at = t;
                        }
                    }
                    if ui.peek().rail_now / 60 != t / 60 {
                        ui.write().rail_now = t;
                    }
                    // The inspector's ages and windows count from the detail's clock. Ages
                    // show minutes at best (`fmt_age`), so the clock moves once a minute: no
                    // per-second write, no per-second repaint.
                    if sel.is_some() && detail.peek().1.now / 60 != t / 60 {
                        detail.write().1.now = t;
                    }
                }
                if !links.is_empty() && crate::open_link::ready(&ui.peek()) {
                    let link = links.remove(0);
                    let own = neil_core::config::instance();
                    // Stage layout: a session link goes through the stage reducer, an
                    // app-driven change with its hold (`stage::Input::Link`).
                    let stage = ui.peek().layout == crate::model::LayoutKind::Stage
                        && matches!(link.target, neil_core::deeplink::Target::Session(_));
                    if stage {
                        let found = crate::open_link::session(&ui.peek(), &link, own);
                        match found {
                            Ok(id) => {
                                let ev = StageIn::Link(id);
                                // The reducer's own: no command (a link starts no work).
                                let _ = stage_feed(ui, views, kick, &hold, ev, now_ms());
                            }
                            Err(m) => {
                                let t = crate::model::Toast::warn(format!("Link not opened — {m}"));
                                ui.write().toast = Some(t);
                            }
                        }
                    } else {
                        let mut st = ui.write();
                        let ctx = ReduceCtx {
                            cfg: &h.cfg,
                            guard: &|id| h.orch.issue_guard(id),
                            has_decision: &|_| false,
                            view: &|id| views.peek().iter().find(|v| &v.facts.id == id).cloned(),
                            screen: &|_| None,
                            now: now(),
                        };
                        crate::open_link::open_or_toast(&mut st, &link, own, &ctx);
                    }
                }
                {
                    use std::sync::atomic::Ordering::Relaxed;
                    let (pq, open) = {
                        let st = ui.peek();
                        (
                            st.input.as_str().to_string(),
                            matches!(st.mode, Mode::Palette),
                        )
                    };
                    let hook = super::hub().and_then(|x| x.search.clone());
                    if !open {
                        pal_seen.clear();
                    } else if pq != pal_seen && hook.is_some() {
                        pal_seen.clone_from(&pq);
                        pal_gen.fetch_add(1, Relaxed);
                        palette_job.ask();
                    }
                    if palette_job.ready()
                        && open
                        && let Some(f) = hook
                    {
                        let (g, mine) = (pal_gen.clone(), pal_gen.load(Relaxed));
                        let q = pal_seen.clone();
                        palette_job.run(h.rt.spawn_blocking(move || {
                            let hits = f(&q, &|| g.load(Relaxed) != mine);
                            (q, hits)
                        }));
                    }
                    if let Some((q, hits)) = palette_job.take().await
                        && ui.peek().input.as_str() == q
                        && matches!(ui.peek().mode, Mode::Palette)
                    {
                        let mut st = ui.write();
                        st.search_hits = hits;
                        st.search_for = q;
                    }
                }
                // §8: a pane that just lost the focus keeps the screen it showed as its
                // snapshot, until the first snapshot read for it comes (below).
                if stage_on
                    && let Some((id, was)) = term.peek().as_ref()
                    && sel.as_ref() != Some(id)
                    && was.back == 0
                    && snaps.peek().get(id).is_none()
                    && crate::stage::snapshots::background_sessions(&ui.peek()).contains(id)
                {
                    let at = u64::try_from(snap_t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                    let g = crate::stage::snapshots::Gen::Unknown;
                    snaps.write().put(id, Some(was.clone()), g, at);
                }
                let back = ui.peek().term_back;
                // A shell tab shows that shell; a cloud session (no agent terminal here)
                // shows its first shell.
                let local = sel
                    .as_ref()
                    .and_then(|id| super::terminal::shown(&ui.peek(), id, h.orch.is_live(id)));
                // B8: the snapshot (it takes the session's terminal lock and renders HTML) is
                // read on a blocking thread, one read at a time; the pane keeps the last
                // snapshot meanwhile. A read for another selection or scroll is dropped.
                if let Some(id) = sel.clone()
                    && term_job.ready()
                {
                    let (th, l) = (h.term.clone(), local.clone());
                    term_job.run(h.rt.spawn_blocking(move || {
                        let t = match &l {
                            Some(s) => Some(s.snap(back)),
                            None => th(&id, back),
                        };
                        (id, back, t)
                    }));
                }
                let mut fresh = false;
                let t = match term_job.take().await {
                    Some((id, b, t)) if sel.as_ref() == Some(&id) && b == back => {
                        fresh = true;
                        t.map(|t| (id, t))
                    }
                    Some(_) => {
                        term_job.ask();
                        (*term.peek())
                            .clone()
                            .filter(|(i, _)| sel.as_ref() == Some(i))
                    }
                    None => (*term.peek())
                        .clone()
                        .filter(|(i, _)| sel.as_ref() == Some(i)),
                };
                // Read the terminal only when it may have changed: output arrived, another
                // session or scroll position, or the 1 Hz fallback (the read is cached by the
                // engine's generation, so a needless one is cheap but still a wakeup).
                if sel.is_some()
                    && (term_due || sel != term_for || back != term_back_for || slow_due)
                {
                    term_job.ask();
                    term_due = false;
                    term_for.clone_from(&sel);
                    term_back_for = back;
                }
                // A shown history list reads itself again when a command was stored or the
                // search changed (both wake this loop; no polling).
                if let Some(id) = &sel {
                    let (on, q) = {
                        let st = ui.peek();
                        let on = st.shells.selected(id) == crate::shells::TermTab::History
                            && st.shells.history.for_id.as_ref() == Some(id);
                        (
                            on,
                            (st.search.as_str().trim() != st.shells.history.query)
                                .then(|| st.search.as_str().trim().to_string()),
                        )
                    };
                    let g = super::terminal::HISTORY_GEN.load(std::sync::atomic::Ordering::Acquire);
                    if on && (g != hist_gen || q.is_some()) {
                        hist_gen = g;
                        let q = q.unwrap_or_else(|| ui.peek().shells.history.query.clone());
                        ui.write().shells.history.query.clone_from(&q);
                        super::terminal::load_history(ui, h, id.clone(), q);
                    }
                }
                // Every shell of the selected session follows the pane size; ended shells
                // are marked on their tab (focus on an ended shell ends).
                if let Some(id) = &sel {
                    let grid = view::term_grid(win_w, win_h);
                    let grid = own.unwrap_or(Some(grid)).unwrap_or((0, 0));
                    for s in super::terminal::shells_of(id) {
                        let key = (s.for_id.clone(), s.n);
                        if grid.0 > 0 && sized.get(&key) != Some(&grid) {
                            sized.insert(key, grid);
                            s.resize(grid.0, grid.1);
                        }
                        let ended = s.ended();
                        if ui
                            .peek()
                            .shells
                            .get(id, s.n)
                            .is_some_and(|t| t.ended != ended)
                        {
                            let mut st = ui.write();
                            if let Some(t) = st.shells.get_mut(id, s.n) {
                                t.ended = ended;
                            }
                            if ended
                                && matches!(st.mode, Mode::Terminal { .. })
                                && st.shells.active(id) == Some(s.n)
                            {
                                st.mode = Mode::Normal;
                            }
                        }
                    }
                }
                // The terminal says how far back it really went: keep the state honest.
                let real = t.as_ref().map_or(0, |t| t.1.back);
                if fresh && real != back {
                    ui.write().term_back = real;
                }
                if *term.peek() != t {
                    // A `/context` report on the live screen feeds the info panel (kept
                    // after it scrolls away; stamped when first seen).
                    if let Some((id, snap)) = t.as_ref()
                        && let Some(c) = neil_vt::context::parse_context_usage(&snap.text)
                        && ui.peek().ctx_seen.get(id).map(|s| &s.0) != Some(&c)
                    {
                        ui.write().ctx_seen.insert(id.clone(), (c, now()));
                    }
                    // Image paths on the screen: previews below the terminal (off thread).
                    if let Some((id, snap)) = t.as_ref() {
                        let cwd = views
                            .peek()
                            .iter()
                            .find(|v| &v.facts.id == id)
                            .and_then(|v| v.work_dir.clone());
                        super::attach::scan(ui, h, id, &snap.text, cwd, &mut img_seen);
                    }
                    out_gen = out_gen.wrapping_add(1);
                    term.set(t);
                }
                // §8: only the terminal of the pane in focus is live. A session pane out
                // of the focus draws a snapshot, read here (never in a render) on a
                // blocking thread: at most once a second each, and only when the
                // generation of its screen moved (`SnapPace`). The generation is asked
                // without a wait for the parser. `snaps` is written only when a snapshot
                // changed (PLAN rule 5). Nothing here sizes a grid (I14). `snap_due`: when
                // the loop has to pass again for a screen that changed within the second;
                // while a read runs, its end wakes the loop and the pace is asked then.
                let mut snap_due = None::<std::time::Instant>;
                {
                    use crate::stage::snapshots::{Gen, background_sessions};
                    let want = if stage_on {
                        background_sessions(&ui.peek())
                    } else {
                        vec![]
                    };
                    if snaps.peek().has_other(&want) {
                        snaps.write().keep(&want);
                    }
                    for (id, g, at, t) in snap_job.take().await.unwrap_or_default() {
                        if want.contains(&id) && snaps.peek().differs(&id, t.as_ref()) {
                            snaps.write().put(&id, t, g, at);
                        }
                    }
                    if snap_job.idle() {
                        let mut srcs: Vec<_> = {
                            let st = ui.peek();
                            (want.into_iter())
                                .map(|id| {
                                    let back = crate::stage::snapshots::back_of(&st, &id);
                                    let live = h.orch.is_live(&id);
                                    let shell = super::terminal::shown(&st, &id, live);
                                    let g = match &shell {
                                        Some(s) => s.generation(),
                                        None if live => h.orch.screen_generation(&id),
                                        None => None,
                                    };
                                    let g = match g {
                                        Some(g) => Gen::Known(g),
                                        None if live || shell.is_some() => Gen::Changing,
                                        None => Gen::Unknown,
                                    };
                                    (id, shell, g, back)
                                })
                                .collect()
                        };
                        let now_ms =
                            u64::try_from(snap_t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                        let gens: Vec<_> = srcs.iter().map(|s| (s.0.clone(), s.2, s.3)).collect();
                        let pass = snap_pace.pass_at(&gens, now_ms);
                        snap_due = pass.due_ms.map(|ms| snap_t0 + Duration::from_millis(ms));
                        srcs.retain(|s| pass.read.contains(&s.0));
                        if !srcs.is_empty() {
                            let th = h.term.clone();
                            snap_job.run(h.rt.spawn_blocking(move || {
                                (srcs.into_iter())
                                    .map(|(id, shell, g, back)| {
                                        let t = match &shell {
                                            Some(s) => Some(s.snap(back)),
                                            None => th(&id, back),
                                        };
                                        (id, g, now_ms, t)
                                    })
                                    .collect()
                            }));
                        }
                    }
                }
                // Detail (events, PRs, live flag): asked at once on a selection change or a bus
                // event, else 1 Hz (its ages count in seconds); read off the UI thread (B4). A
                // read for an older selection is dropped.
                let why = ui.peek().why;
                if sel != shown || why != shown_why || dirty || data_due {
                    detail_job.ask();
                    shown = sel.clone();
                    shown_why = why;
                }
                if detail_job.ready() {
                    let id = sel.clone();
                    // Claude commands on disk: scanned on the blocking thread, once per
                    // selection, for a Claude session only.
                    let scan = (id != slash_done)
                        .then(|| {
                            let vs = views.peek();
                            let v = vs.iter().find(|v| Some(&v.facts.id) == id.as_ref())?;
                            (v.agent == neil_core::local::Agent::Claude)
                                .then(|| v.work_dir.clone().unwrap_or_default())
                        })
                        .flatten();
                    detail_job.run(h.rt.spawn_blocking(move || {
                        let slash = scan.map(|wd| {
                            let home = crate::slash::home_dir();
                            let dir = crate::slash::expand_home(&wd, home.as_deref())
                                .filter(|_| !wd.is_empty());
                            crate::slash::discover(dir.as_deref(), home.as_deref())
                        });
                        let mut d = id.as_ref().map(|i| (h.detail)(i)).unwrap_or_default();
                        // The rule trace replays the whole event log: only while it is shown.
                        if let (Some(i), true) = (id.as_ref(), why) {
                            d.why = (h.why)(i);
                        }
                        (id, why, d, slash)
                    }));
                }
                if let Some((id, w, d, slash)) = detail_job.take().await {
                    if id != sel || w != why {
                        detail_job.ask();
                    } else {
                        slash_done = id.clone();
                        if let Some(list) = slash {
                            let mut u = ui.write();
                            u.slash = list;
                            u.slash_for = id.clone();
                        }
                        // Keep the PTY grid equal to the pane so the snapshot is never clipped
                        // sideways.
                        if let (Some(id), true) = (sel.as_ref(), d.live) {
                            let grid = view::term_grid(win_w, win_h);
                            let grid = own.unwrap_or(Some(grid)).unwrap_or((0, 0));
                            if grid.0 > 0 && sized.get(&(id.clone(), 0)) != Some(&grid) {
                                sized.insert((id.clone(), 0), grid);
                                let (o, id) = (h.orch.clone(), id.clone());
                                h.rt.spawn(async move {
                                    let _ = o.resize(&id, grid.0, grid.1).await;
                                });
                            }
                        }
                        let cur = detail.peek();
                        if cur.0 != id || cur.1 != d {
                            drop(cur);
                            detail.set((id, d));
                        }
                    }
                }
                // Hand-off steps 1-2: a waiting cloud row, once opened, is read for a request to
                // run something locally: once per state, off the UI thread, never polled.
                let want = sel.as_ref().and_then(|id| {
                    let d = detail.peek();
                    if d.0.as_ref() != Some(id) {
                        return None;
                    }
                    let vs = views.peek();
                    let v = vs.iter().find(|v| &v.facts.id == id)?;
                    let csid = v.cloud_session_id.clone()?;
                    (v.facts.state == "cloud_waiting").then(|| {
                        let at = d.1.events.last().map(|e| e.ts.unix_timestamp());
                        (id.clone(), v.profile.clone(), csid, at)
                    })
                });
                let key = want.as_ref().map(|w| (w.0.clone(), w.3));
                if key.is_some() && key != asked_local {
                    asked_local = key;
                    let hook = super::hub().and_then(|x| x.local_request.clone());
                    if let (Some((id, profile, csid, at)), Some(f)) = (want, hook) {
                        let task = h.rt.spawn_blocking(move || f(&profile, &csid, at));
                        spawn(async move {
                            if let Ok(r) = tokio::task::unconstrained(task).await {
                                let mut st = ui.write();
                                if let Some(r) = r.clone() {
                                    st.cloud_loop.found.insert(id.clone(), r);
                                }
                                if st.selected.as_ref() == Some(&id) {
                                    st.cloud_loop.req = r.map(|r| (id.clone(), r));
                                }
                                let shown = crate::view::note_shown(&mut st, &id);
                                drop(st);
                                if let Some(e) = shown {
                                    record_event(h, e);
                                }
                            }
                        });
                    }
                }
                // WP6: commits and files of the briefed selection (never on this thread).
                let det_hook = super::hub().and_then(|x| x.detail.clone());
                let det_due = detail_pass(
                    &mut loader,
                    det_t0.elapsed().as_millis() as u64,
                    &mut det_rx,
                    &det_tx,
                    det_hook,
                    h,
                    sel.as_ref(),
                    &views.peek(),
                    &detail.peek(),
                    &ui.peek(),
                    lists_sig,
                );
                // 10b.9: the peek of the lens in focus (detail read and Changed load, off the
                // UI thread; nothing while no session row is selected).
                let lens_due = lens_peek
                    .pass(
                        lens_session(&ui.peek()),
                        (det_t0.elapsed().as_millis() as u64, now()),
                        data_due,
                        super::hub().and_then(|x| x.detail.clone()),
                        h,
                        &views.peek(),
                        lens_sig,
                    )
                    .await;
                // The inbox lists waiting cloud rows that ask to run something locally: each is
                // read once per opening (off the UI thread, at most a few), never polled.
                if matches!(ui.peek().mode, Mode::Inbox) {
                    let todo: Vec<_> = views
                        .peek()
                        .iter()
                        .filter(|v| v.facts.state == "cloud_waiting")
                        .filter_map(|v| {
                            Some((
                                v.facts.id.clone(),
                                v.profile.clone(),
                                v.cloud_session_id.clone()?,
                            ))
                        })
                        .filter(|(id, ..)| !asked_inbox.contains(id))
                        .take(crate::needs::MAX_PREFETCH)
                        .collect();
                    let hook = super::hub().and_then(|x| x.local_request.clone());
                    for (id, profile, csid) in todo {
                        asked_inbox.insert(id.clone());
                        let Some(f) = hook.clone() else { continue };
                        let task = h.rt.spawn_blocking(move || f(&profile, &csid, None));
                        spawn(async move {
                            if let Ok(Some(r)) = tokio::task::unconstrained(task).await {
                                let mut st = ui.write();
                                st.cloud_loop.found.insert(id.clone(), r);
                                let shown = crate::view::note_shown(&mut st, &id);
                                drop(st);
                                if let Some(e) = shown {
                                    record_event(h, e);
                                }
                            }
                        });
                    }
                } else if !asked_inbox.is_empty() {
                    asked_inbox.clear();
                }
                tick = tick.wrapping_add(1);
                // P5: no fixed period. The loop sleeps until something happens (a bus event,
                // terminal output for the pane, a UI change, a finished read, a window event)
                // or the next real deadline (a countdown, a debounce, the 1 Hz fallback).
                // Overlay: one relaxed load per pass while it is off.
                let perf_on = crate::perf::enabled();
                if perf_on {
                    perf_win.tick(tick_at.elapsed());
                    let now = std::time::Instant::now();
                    if let Some(s) =
                        perf_win.sample(now, Duration::from_secs(1), crate::perf::rss_mb())
                    {
                        ui.write().perf = Some(s);
                    }
                }
                let typed_due = (!typed_seen.is_empty())
                    .then(|| typed_at + Duration::from_millis(crate::wizard::SEARCH_DEBOUNCE_MS));
                let query_due = (!query.is_empty()).then(|| query_at + Duration::from_millis(120));
                let jump_left = if ui.peek().jumped {
                    jumped_left.clamp(1, 250)
                } else {
                    0
                };
                data_due = false;
                // Idle, nothing open and the watcher running: no 1 Hz pass. The next pass is
                // the next minute (footer and rail ages), the next change of a shown session
                // age, or an event. A selection, setup, a config edit, pending output, no
                // watcher or a rule on age keep the 1 s pace.
                let cap = if poll || sel.is_some() || cfg_edit.peek().is_some() || out_pending {
                    LOOP_CAP
                } else if let Some(d) = sh.tick_in() {
                    // Setup's countdowns (toast, undo) and its 5 s re-check.
                    d.clamp(Duration::from_millis(40), LOOP_CAP)
                } else {
                    let t = now();
                    let dt = u64::try_from(t - views_at).unwrap_or(0);
                    let mut s = 60 - u64::try_from(t.rem_euclid(60)).unwrap_or(0);
                    let shown = age_shown_ids(&ui.peek());
                    for v in views.peek().iter().filter(|v| shown(v)) {
                        s = s.min(crate::model::age_flip_in(v.facts.age_secs + dt));
                    }
                    Duration::from_secs(s.max(1))
                };
                sleep_for = next_deadline(
                    if perf_on {
                        cap.min(Duration::from_secs(1))
                    } else {
                        cap
                    },
                    &[toast_left, moved_left, jump_left, seen_left, digest_left],
                    &[
                        typed_due,
                        query_due,
                        det_due.map(|ms| det_t0 + Duration::from_millis(ms)),
                        lens_due.map(|ms| det_t0 + Duration::from_millis(ms)),
                        clock_shown
                            .then(|| clock_at.map(|t| t + CLOCK_EVERY))
                            .flatten(),
                        grid_pace.due(),
                        snap_due,
                        out_pending.then_some(board_at + OUT_HOLD),
                    ],
                );
                let term_shown = sel.is_some();
                // `unconstrained`: the winit loop runs inside one never-yielding `block_on` poll, so
                // tokio's coop budget is never refilled; a budgeted timer would self-wake forever
                // (UI thread spins, input dies) after ~128 ticks.
                let view_msg = tokio::task::unconstrained(async {
                    tokio::select! {
                        _ = tokio::time::sleep(sleep_for) => None,
                        r = events.recv() => {
                            woke = r.is_ok()
                                || matches!(r, Err(tokio::sync::broadcast::error::RecvError::Lagged(_)));
                            // App-level news for the stage's Neil items (improve 11.3).
                            if let Ok(e) = r
                                && TOLD_KINDS.contains(&e.kind.as_str())
                            {
                                let field = if e.kind == TOLD_KINDS[0] { "reason" } else { "version" };
                                let v = e.data[field].as_str().unwrap_or_default().to_string();
                                told_ev.push((e.kind.clone(), v));
                            }
                            None
                        }
                        _ = LOOP_WAKE.notified() => None,
                        _ = neil_core::activity::data_changed_ready() => {
                            data_due = true;
                            None
                        }
                        // Output for the shown pane: read it now. Output anywhere: the board
                        // (search text, context use) is read within a second; until then
                        // output does not wake the loop again.
                        _ = neil_core::activity::output_ready(), if term_shown || !out_pending => {
                            term_due |= term_shown;
                            out_pending = true;
                            None
                        }
                        _ = std::future::poll_fn(|cx| {
                            let mut any = false;
                            any |= board_job.poll_done(cx).is_ready();
                            any |= detail_job.poll_done(cx).is_ready();
                            any |= lens_peek.job.poll_done(cx).is_ready();
                            any |= search_job.poll_done(cx).is_ready();
                            any |= term_job.poll_done(cx).is_ready();
                            any |= snap_job.poll_done(cx).is_ready();
                            any |= status_job.poll_done(cx).is_ready();
                            any |= palette_job.poll_done(cx).is_ready();
                            any |= edit_job.poll_done(cx).is_ready();
                            if any { std::task::Poll::Ready(()) } else { std::task::Poll::Pending }
                        }) => None,
                        r = async {
                            match views_rx.as_mut() {
                                Some(rx) => rx.recv().await.ok(),
                                None => std::future::pending().await,
                            }
                        } => r,
                    }
                })
                .await;
                if let Some(v) = view_msg {
                    load_view(v, ui);
                }
                // `storage.degraded`, `detect.untested_version`: told to the stage's Neil
                // items (`other_items::Told`); the board read then feeds the queue.
                for (kind, value) in told_ev.drain(..) {
                    let told = ui.peek().stage.told;
                    if let Some(t) = told.with_event(&kind, &value, now()) {
                        ui.write().stage.told = t;
                        data_due = true;
                    }
                }
                // At most one pass per frame (25 fps): a flood of output or UI writes never
                // turns the loop into a busy one.
                let gap = tick_at.elapsed();
                if gap < Duration::from_millis(40) {
                    tokio::task::unconstrained(tokio::time::sleep(Duration::from_millis(40) - gap))
                        .await;
                }
            }
        }
    });

    let undo_shell = shell.clone();
    let undo_cfg_edit = use_callback(move |()| {
        let Some(snap) = cfg_edit.peek().clone() else {
            return;
        };
        ui.write().toast = Some(match neil_core::onboard::snapshot::undo(&snap) {
            Ok(()) => {
                cfg_edit.set(None);
                cfg_edit_changed.set(false);
                cfg_diff.set(None);
                undo_shell.refresh();
                crate::Toast::ok("Config restored to how it was")
            }
            Err(e) => crate::Toast::error(format!("Config not restored — {e}")),
        });
    });
    let undo_km = keymap.clone();
    let cmd_shell = shell.clone();
    let cmd_hub = hub_shell.clone();
    let run_hold = hold.clone();
    let run = use_callback(move |d: Do| {
        let cmds = match d {
            // Stage layout: the stage reducer; its commands run like every other.
            Do::Stage(ev) => stage_feed(ui, views, kick, &run_hold, ev, now_ms()),
            Do::StageTick(at) => stage_feed(ui, views, kick, &run_hold, StageIn::Tick, at),
            Do::Act(a) => {
                let mut st = ui.write();
                let ctx = ReduceCtx {
                    cfg: &h.cfg,
                    guard: &|id| h.orch.issue_guard(id),
                    has_decision: &|id| {
                        views
                            .peek()
                            .iter()
                            .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
                    },
                    view: &|id| views.peek().iter().find(|v| &v.facts.id == id).cloned(),
                    screen: &|id| (h.term)(id, 0).map(|t| t.text),
                    now: now(),
                };
                reduce(&mut st, a, &ctx)
            }
        };
        let mut sh = cmd_shell.clone();
        let mut hsh = cmd_hub.clone();
        for cmd in cmds {
            if matches!(cmd, Cmd::Refresh) {
                kick += 1;
                continue;
            }
            if let Cmd::ReloadView(v) = cmd {
                load_view(v, ui);
                continue;
            }
            // Stage layout, the pane of a config change (PLAN 14.8): the three acts of
            // classic's bar, by the same signals and the same undo. The reducer already
            // changed what it told the queue; one board read makes the queue again.
            if let Cmd::Config(edit) = cmd {
                use crate::stage::other_pane::ConfigEdit;
                match edit {
                    ConfigEdit::Keep => {
                        let snap = cfg_edit.peek().clone();
                        cfg_kept.set(snap);
                        cfg_edit.set(None);
                        cfg_edit_changed.set(false);
                        cfg_diff.set(None);
                    }
                    ConfigEdit::Unkeep => {
                        let snap = cfg_kept.write().take();
                        if snap.is_some() {
                            cfg_edit.set(snap);
                            cfg_edit_changed.set(true);
                        }
                    }
                    ConfigEdit::Discard => undo_cfg_edit.call(()),
                }
                neil_core::activity::data_changed();
                kick += 1;
                continue;
            }
            // Stage layout, the Allow rules lens (improve 12.4): the read and the write run
            // on the runtime; the answer comes back to the stage reducer as an input.
            if let Cmd::Allow(a) = cmd {
                super::allow::run(h, a, {
                    let hold = run_hold.clone();
                    move |i| {
                        let _ = stage_feed(ui, views, kick, &hold, StageIn::Allow(i), now_ms());
                    }
                });
                continue;
            }
            // Stage layout (I20): the cloud source's own task checks; nothing is read here.
            if matches!(cmd, Cmd::CloudCheck) {
                if let Some(check) = super::hub().and_then(|x| x.cloud_check.as_ref()) {
                    check();
                }
                continue;
            }
            // Setup and config commands: carried out by the setup shell, off the UI thread.
            match cmd {
                Cmd::OpenSetup(step) => {
                    sh.open(step.map(crate::setup::page_of));
                    continue;
                }
                Cmd::OpenSetupPage(p) => {
                    sh.open(Some(p));
                    continue;
                }
                Cmd::OpenIntegrations(id) => {
                    hsh.open(id);
                    continue;
                }
                Cmd::OpenAddTool => {
                    hsh.open_add_tool();
                    continue;
                }
                Cmd::OpenCharts => {
                    super::chart::open(&mut ui.write());
                    continue;
                }
                Cmd::OpenOrganize => {
                    super::organize::open(ui);
                    continue;
                }
                Cmd::OpenSlackThread(p) => {
                    super::slack_thread::open(ui, p);
                    continue;
                }
                Cmd::OpenFeedback => {
                    super::feedback::open(ui);
                    continue;
                }
                Cmd::OpenFeedbackDraft(id) => {
                    super::feedback::open_draft(ui, id);
                    continue;
                }
                Cmd::OpenCapabilities => {
                    super::capabilities::open(&mut ui.write());
                    continue;
                }
                Cmd::OpenCloudGuide => {
                    super::cloud_guide::open(ui);
                    continue;
                }
                c @ (Cmd::ConfigureWithClaude(_) | Cmd::ConfigureWithAgent) => {
                    let env = |k: &str| std::env::var_os(k);
                    let target = h
                        .setup
                        .as_ref()
                        .and_then(|s| s.target.clone())
                        .or_else(|| neil_core::config::user_config_path(&env));
                    let origins = neil_core::config::load_outcome(
                        &neil_core::config::default_paths_from(None, &env),
                    )
                    .map(|l| l.origins)
                    .unwrap_or_default();
                    let profile = ui.peek().profile.clone();
                    let planned = match c {
                        Cmd::ConfigureWithClaude(id) => {
                            crate::configure::plan(id, &h.cfg, &profile, target, &origins)
                        }
                        _ => crate::configure::plan_agent(
                            None,
                            &h.cfg,
                            &profile,
                            target,
                            std::env::current_exe().ok().as_deref(),
                            None,
                        ),
                    };
                    match planned {
                        Err(e) => {
                            ui.write().toast = Some(crate::Toast::warn(format!(
                                "Configure with Claude not started: {e}"
                            )));
                        }
                        Ok(p) => {
                            let snap = p.snapshot;
                            let task =
                                h.rt.spawn(exec(h.orch.clone(), h.open.clone(), Cmd::Spawn(p.req)));
                            ui.write().toast = Some(crate::Toast::ok("Starting Claude…"));
                            spawn(async move {
                                let res = match tokio::task::unconstrained(task).await {
                                    Ok(r) => r,
                                    Err(e) => Err(e.to_string()),
                                };
                                ui.write().toast = Some(match res {
                                    Ok(()) => {
                                        cfg_edit_changed.set(false);
                                        cfg_edit.set(Some(snap));
                                        crate::Toast::ok(
                                            "Claude is configuring Neil in a new session",
                                        )
                                    }
                                    Err(e) => crate::Toast::error(format!(
                                        "Configure with Claude not started — {e}"
                                    )),
                                });
                                kick += 1;
                            });
                        }
                    }
                    continue;
                }
                Cmd::OpenConfigFile(line) => {
                    sh.open_config(line);
                    continue;
                }
                Cmd::ExplainSetting => {
                    explain.set(Some(String::new()));
                    continue;
                }
                Cmd::CheckConfig => {
                    sh.check_config();
                    continue;
                }
                Cmd::ShowPaths => {
                    sh.show_paths();
                    continue;
                }
                Cmd::DismissSetup => {
                    sh.dismiss();
                    continue;
                }
                Cmd::ApplyQuickFix(f) => {
                    sh.apply_fix(f);
                    continue;
                }
                _ => {}
            }
            // Plugin commands are queued to the plugin's own thread; nothing waits here.
            if let Cmd::Plugin {
                plugin,
                command,
                session,
            } = cmd
            {
                let r = match &h.plugins.run {
                    Some(run) => run(&plugin, &command, session),
                    None => Err("plugins are not loaded".into()),
                };
                ui.write().toast = Some(match r {
                    Ok(()) => crate::Toast::ok(format!("Sent to plugin {plugin}")),
                    Err(e) => crate::Toast::warn(format!("Plugin {plugin}: {e}")),
                });
                kick += 1;
                continue;
            }
            // anu: switching identity and the preview are local and quick; only the post
            // (which the reducer emits from the preview alone) goes to the network, on the
            // runtime, and its outcome comes back as a toast.
            if let Cmd::Anu(act) = cmd {
                let Some(an) = h.anu.as_ref() else {
                    ui.write().toast = Some(crate::Toast::warn("anu is not available"));
                    continue;
                };
                match act {
                    crate::AnuAct::Use(name) => {
                        ui.write().toast = Some(match (an.use_identity)(&name) {
                            Ok(()) => crate::Toast::ok(format!("anu: posting as {name}")),
                            Err(e) => crate::Toast::error(format!("anu: not switched — {e}")),
                        });
                        ui.write().anu = (an.list)();
                    }
                    crate::AnuAct::Preview(text) => match (an.preview)(&text) {
                        Ok((render, code)) => {
                            crate::anu_previewed(&mut ui.write(), text, code, render)
                        }
                        Err(e) => {
                            ui.write().toast =
                                Some(crate::Toast::error(format!("anu: no preview — {e}")))
                        }
                    },
                    crate::AnuAct::Post { text, code } => {
                        let task = h.rt.spawn((an.post)(text, code));
                        ui.write().toast = Some(crate::Toast::ok("anu: posting…"));
                        spawn(async move {
                            let t = match tokio::task::unconstrained(task).await {
                                Ok(Ok(m)) => crate::Toast::ok(m),
                                Ok(Err(e)) => crate::Toast::error(format!("anu: not posted — {e}")),
                                Err(e) => crate::Toast::error(format!("anu: not posted — {e}")),
                            };
                            ui.write().toast = Some(t);
                        });
                    }
                }
                continue;
            }
            // A batch is one orchestrator verb per session; the toast counts the outcome.
            if let Cmd::Batch(b) = cmd {
                let (o, verb) = (h.orch.clone(), crate::bulk::verb(&b));
                let archive = matches!(b, crate::bulk::Batch::Archive(_));
                let undo_key = undo_km.key_for(&Action::Undo);
                let task = h.rt.spawn(async move { crate::bulk::run(&o, b).await });
                spawn(async move {
                    let t = match tokio::task::unconstrained(task).await {
                        Ok(r) => crate::bulk::toast(verb, archive, undo_key.as_deref(), &r),
                        Err(e) => crate::Toast::error(format!("Not done — {e}")),
                    };
                    ui.write().toast = Some(t);
                    kick += 1;
                });
                continue;
            }
            // Copy: plain text of the visible terminal page to the system clipboard through an
            // external helper (argv only, text on stdin; see `clip.rs`). Reads, never types.
            if let Cmd::CopyTerm { id, back } = cmd {
                let o = h.orch.clone();
                let task = h.rt.spawn_blocking(move || match o.vt_text_at(&id, back) {
                    None => Err("Terminal not attached here — nothing to copy".to_string()),
                    Some(t) => {
                        let n = crate::search::line_count(&t);
                        crate::clip::copy_wait(&t)
                            .map(|()| n)
                            .map_err(|e| format!("Not copied — {e}"))
                    }
                });
                spawn(async move {
                    let t = match tokio::task::unconstrained(task).await {
                        Ok(Ok(n)) => crate::Toast::ok(format!(
                            "Copied {n} {} (raw terminal text)",
                            if n == 1 { "line" } else { "lines" }
                        )),
                        Ok(Err(e)) => crate::Toast::warn(e),
                        Err(e) => crate::Toast::error(format!("Not copied — {e}")),
                    };
                    ui.write().toast = Some(t);
                });
                continue;
            }
            // Copy of the highlighted inbox question (redacted, as displayed) or of the one
            // line a search match sits on. Same helper path as above: reads, never types.
            if matches!(cmd, Cmd::CopyQuestion(_) | Cmd::CopyMatch { .. }) {
                let o = h.orch.clone();
                let task = h.rt.spawn_blocking(move || {
                    let (text, done, none) = match &cmd {
                        Cmd::CopyQuestion(id) => (
                            o.screen_text(id)
                                .and_then(|t| crate::inbox::question_text(&t)),
                            "Copied question",
                            "No question text to copy",
                        ),
                        Cmd::CopyMatch { id, back } => (
                            o.vt_text_at(id, *back)
                                .and_then(|t| crate::clip::matched_line(&t)),
                            "Copied matched line (raw terminal text)",
                            "No matched line to copy",
                        ),
                        _ => (None, "", "Nothing to copy"),
                    };
                    match text {
                        None => Err(none.to_string()),
                        Some(t) => crate::clip::copy_wait(&t)
                            .map(|()| done)
                            .map_err(|e| format!("Not copied — {e}")),
                    }
                });
                spawn(async move {
                    let t = match tokio::task::unconstrained(task).await {
                        Ok(Ok(m)) => crate::Toast::ok(m),
                        Ok(Err(e)) => crate::Toast::warn(e),
                        Err(e) => crate::Toast::error(format!("Not copied — {e}")),
                    };
                    ui.write().toast = Some(t);
                });
                continue;
            }
            // Profile switch: an in-memory orchestrator setting, checked there again.
            if let Cmd::SwitchProfile(name) = &cmd {
                let res = (h.switch_profile)(name);
                let mut st = ui.write();
                let label = crate::profiles::label_of(&st, name);
                if res.is_ok() {
                    st.profile = h.orch.active_profile();
                }
                st.toast = Some(crate::profiles::switched(&label, res));
                drop(st);
                kick += 1;
                continue;
            }
            // claude.ai: the opener takes only a validated link; the toast names the profile.
            if let Cmd::OpenClaude { link, profile, by } = cmd {
                // Stage layout: the notice of the hand-off says it, a toast would cover the
                // card; only a page that did not open is told.
                let stage = ui.peek().layout == crate::model::LayoutKind::Stage;
                // Starting the browser is a process spawn: off the UI thread.
                let (open, l) = (h.open.clone(), link.clone());
                let task =
                    h.rt.spawn_blocking(move || open(&crate::BrowserLink::Claude(l), Some(&by)));
                spawn(async move {
                    let res = match tokio::task::unconstrained(task).await {
                        Ok(r) => r,
                        Err(e) => Err(e.to_string()),
                    };
                    if !(stage && res.is_ok()) {
                        ui.write().toast = Some(crate::profiles::opened(&link, &profile, res));
                    }
                    // The opened item leaves the queue and the counts: one board read.
                    kick += 1;
                });
                continue;
            }
            // Artifact page: the profile's browser, off the UI thread; Neil never renders it.
            if let Cmd::OpenArtifact { link, profile } = cmd {
                let (open, l, p) = (h.open.clone(), link.clone(), profile.clone());
                let task =
                    h.rt.spawn_blocking(move || open(&crate::BrowserLink::Artifact(l), Some(&p)));
                spawn(async move {
                    let res = match tokio::task::unconstrained(task).await {
                        Ok(r) => r,
                        Err(e) => Err(e.to_string()),
                    };
                    ui.write().toast = Some(match res {
                        Ok(()) => crate::Toast::ok(format!(
                            "Opened the artifact in the {profile} browser"
                        )),
                        Err(e) => crate::Toast::error(format!(
                            "Not opened — {}",
                            crate::view::clip(&neil_runner::Redactor::default().redact(&e), 120)
                        )),
                    });
                });
                continue;
            }
            // PR link: the same off-thread spawn as claude.ai (never on the UI thread).
            if let Cmd::OpenPr(l) = cmd {
                let (open, link) = (h.open.clone(), l.clone());
                let task =
                    h.rt.spawn_blocking(move || open(&crate::BrowserLink::Pr(link), None));
                spawn(async move {
                    let res = match tokio::task::unconstrained(task).await {
                        Ok(r) => r,
                        Err(e) => Err(e.to_string()),
                    };
                    ui.write().toast = Some(match res {
                        Ok(()) => crate::Toast::ok(format!("Opened {} in the browser", l.label())),
                        Err(e) => crate::Toast::error(format!(
                            "Not opened — {}",
                            crate::view::clip(&neil_runner::Redactor::default().redact(&e), 120)
                        )),
                    });
                });
                continue;
            }
            if let Cmd::RunWorkflow(n) = &cmd {
                ui.write().toast = Some(match (h.run_workflow)(n) {
                    Ok(()) => crate::Toast::ok(format!("Workflow {n} started")),
                    Err(e) => crate::Toast::error(format!("Workflow {n} not started — {e}")),
                });
                continue;
            }
            if let Cmd::Record(e) = &cmd {
                record_event(h, e.clone());
                continue;
            }
            if let Cmd::HubKv(k, v) = &cmd {
                if let Some(x) = super::hub() {
                    let (set, k, v) = (x.set_kv.clone(), k.clone(), v.clone());
                    h.rt.spawn_blocking(move || set(&k, &v));
                }
                continue;
            }
            // PR actions: GitHub is read on the runtime (read-only `gh` shapes); the wizard
            // opens with the text once it is here. A failure is a toast, nothing starts.
            if let Cmd::PrTask { kind, repo, number } = &cmd {
                if let Some(x) = super::hub() {
                    let fut = (x.pr_task)(*kind, repo.clone(), *number);
                    let (task, repo, cfg) = (h.rt.spawn(fut), repo.clone(), h.cfg.clone());
                    spawn(async move {
                        match tokio::task::unconstrained(task).await {
                            Ok(Ok(text)) => {
                                crate::pr_task_ready(&mut ui.write(), &cfg, &repo, text)
                            }
                            Ok(Err(e)) => ui.write().toast = Some(crate::Toast::warn(e)),
                            Err(_) => {
                                ui.write().toast =
                                    Some(crate::Toast::error("Could not read the pull request"));
                            }
                        }
                    });
                }
                continue;
            }
            // The only GitHub writes of the PRs view: after the confirm dialog, on the
            // runtime. The answer is one toast with a line per pull request.
            if let Cmd::ApprovePrs(..) | Cmd::AutoMergePr(_) = &cmd {
                // Marked PRs skipped before the write are reported with the result.
                let mut skipped = vec![];
                let w = match cmd {
                    Cmd::ApprovePrs(v, s) => {
                        skipped = s;
                        crate::views::prs::PrWrite::Approve(v)
                    }
                    Cmd::AutoMergePr(t) => crate::views::prs::PrWrite::AutoMerge(t),
                    _ => continue,
                };
                let skipped = skipped
                    .iter()
                    .map(|s| format!("Skipped {s}"))
                    .collect::<Vec<_>>()
                    .join("; ");
                if let Some(x) = super::hub() {
                    let task = h.rt.spawn((x.pr_write)(w));
                    ui.write().toast = Some(crate::Toast::ok("Writing to GitHub…"));
                    spawn(async move {
                        let t = match tokio::task::unconstrained(task).await {
                            Ok(Ok(m)) if skipped.is_empty() => crate::Toast::ok(m),
                            Ok(Ok(m)) => crate::Toast::warn(format!("{m}; {skipped}")),
                            Ok(Err(e)) => crate::Toast::warn(e),
                            Err(_) => crate::Toast::error("The GitHub write did not finish"),
                        };
                        ui.write().toast = Some(t);
                    });
                }
                continue;
            }
            if let Cmd::Diary(c) = &cmd {
                if let Some(x) = super::hub() {
                    let (run, c) = (x.diary.clone(), c.clone());
                    let task = h.rt.spawn_blocking(move || run(c));
                    spawn(async move {
                        let t = match tokio::task::unconstrained(task).await {
                            Ok(Ok(m)) => crate::Toast::ok(m),
                            Ok(Err(e)) => crate::Toast::error(e),
                            Err(_) => crate::Toast::error("Diary write failed"),
                        };
                        ui.write().toast = Some(t);
                        load_view(ViewId::Diary, ui);
                    });
                }
                continue;
            }
            // The local terminal of the cloud hand-off lives here, not in the orchestrator.
            if let Cmd::Local(c) = cmd {
                let grid = view::term_grid(foot_w(), *win_h_px.peek());
                let v = match &c {
                    crate::view::LocalCmd::Capture { for_id: id, .. } => {
                        views.peek().iter().find(|v| &v.facts.id == id).cloned()
                    }
                    _ => None,
                };
                super::terminal::exec(ui, handle(), c, grid, v);
                continue;
            }
            // The helper runs off the UI thread (B9); the verdict comes back as a toast.
            if let Cmd::CopyText(t) = cmd {
                let task = h.rt.spawn_blocking(move || crate::clip::copy_wait(&t));
                spawn(async move {
                    ui.write().toast = Some(match tokio::task::unconstrained(task).await {
                        Ok(Ok(())) => crate::Toast::ok("Copied"),
                        Ok(Err(e)) => crate::Toast::warn(format!("Not copied — {e}")),
                        Err(e) => crate::Toast::error(format!("Not copied — {e}")),
                    });
                });
                continue;
            }
            // Starting the opener is a process spawn: off the UI thread.
            if let Cmd::OpenPath(p) = cmd {
                let task = h.rt.spawn_blocking(move || {
                    super::setup::open_file_os(std::path::Path::new(&p), None)
                });
                spawn(async move {
                    ui.write().toast = Some(match tokio::task::unconstrained(task).await {
                        Ok(Ok(())) => crate::Toast::ok("Opened"),
                        Ok(Err(e)) => crate::Toast::warn(format!("Not opened — {e}")),
                        Err(e) => crate::Toast::error(format!("Not opened — {e}")),
                    });
                });
                continue;
            }
            if let Cmd::Attach(id, clipboard) = &cmd {
                super::attach::exec(ui, h, id.clone(), *clipboard);
                continue;
            }
            if let Cmd::OpenMemory(id) = &cmd {
                super::memory::open(&mut ui.write(), id);
                continue;
            }
            if let Cmd::SubPause(id, p) = &cmd {
                ui.write().toast = Some(match (h.sub_pause)(id, *p) {
                    Ok(m) => crate::Toast::ok(m),
                    Err(e) => crate::Toast::error(format!("Subscription {id}: {e}")),
                });
                continue;
            }
            if let Cmd::Schedule(n, op) = &cmd {
                ui.write().toast = Some(match (h.schedule)(n, *op) {
                    Ok(m) => crate::Toast::ok(m),
                    Err(e) => crate::Toast::error(format!("Schedule {n}: {e}")),
                });
                continue;
            }
            let label = view::cmd_label(&cmd, &ui.peek().all);
            let types = view::cmd_types(&cmd);
            // Stage layout: the report of an answer goes back to the stage (§11).
            let answered = match &cmd {
                Cmd::Answer { guard, .. }
                    if ui.peek().layout == crate::model::LayoutKind::Stage =>
                {
                    Some(guard.session_id.clone())
                }
                _ => None,
            };
            // Stage layout: an attach that fails says so on the stage (§17 row 22).
            let attached = matches!(
                &cmd,
                Cmd::FollowCloud(_, neil_orchestrator::CloudFollow::Attach)
            ) && ui.peek().layout == crate::model::LayoutKind::Stage;
            let hold = run_hold.clone();
            // Stage layout: a local session that starts gets the notice of the allow rules
            // of its folder (improve 12.4).
            if let (Cmd::Spawn(r), true) =
                (&cmd, ui.peek().layout == crate::model::LayoutKind::Stage)
            {
                let r = r.clone();
                let hold = hold.clone();
                super::allow::start(h, r, label, types, ui, move |i| {
                    if let Some(i) = i {
                        let _ = stage_feed(ui, views, kick, &hold, StageIn::Allow(i), now_ms());
                    }
                    kick += 1;
                });
                continue;
            }
            let task = h.rt.spawn(exec(h.orch.clone(), h.open.clone(), cmd));
            spawn(async move {
                let res = match tokio::task::unconstrained(task).await {
                    Ok(r) => r,
                    Err(e) => Err(e.to_string()),
                };
                match answered {
                    Some(id) if res.is_ok() => {
                        let ev = StageIn::Delivered(id);
                        let _ = stage_feed(ui, views, kick, &hold, ev, now_ms());
                    }
                    Some(id) => crate::stage::answer::not_delivered(&mut ui.write(), &id),
                    None => {}
                }
                if let (true, Err(why)) = (attached, &res) {
                    crate::stage::commit::attach_failed(&mut ui.write(), why);
                }
                // Every command reports back: "… ✓" or why nothing happened.
                if let Some(l) = label {
                    ui.write().toast = Some(view::cmd_feedback_for(&l, types, res));
                }
                kick += 1;
            });
        }
    });
    // The stage clock's tick runs its commands through the same runner (`arm_hold`).
    if hold.borrow().run.is_none() {
        hold.borrow_mut().run = Some(run);
    }
    let dispatch = use_callback(move |a: Action| run.call(Do::Act(a)));
    // Stage layout: keys, the window focus and the pointer go to the stage reducer.
    let stage_in = use_callback(move |e: StageIn| run.call(Do::Stage(e)));
    use_context_provider(|| StageHandlers {
        chip: Callback::new(move |c: KeyChord| stage_in.call(StageIn::Chip(c))),
        click: Callback::new(move |c: crate::stage::Click| stage_in.call(StageIn::Click(c))),
        term,
        snaps,
    });

    // The UI loop sleeps until something happens: any change of the state it reads wakes it
    // (the effect subscribes only itself, so this adds no render).
    use_effect(move || {
        let _ = ui.read();
        let _ = kick.read();
        let _ = cfg_edit.read();
        LOOP_WAKE.notify_one();
    });

    // `--inbox`: once the first board is in, open the inbox through the ordinary action
    // (top row selected, answers held like after any move the app makes).
    use_effect(move || {
        if boot_inbox() {
            boot_inbox.set(false);
            if matches!(ui.peek().mode, Mode::Normal) {
                dispatch.call(Action::ToggleInbox);
            }
        }
    });

    // Terminal focus: keys, pastes and wheel reports to the PTY, in order (one writer task;
    // a task per key could reorder fast typing).
    let keys_tx = use_hook(|| {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(SessionId, Vec<u8>)>();
        let o = h.orch.clone();
        h.rt.spawn(async move {
            while let Some((id, b)) = rx.recv().await {
                let _ = o.send_keys(&id, &b, Surface::Local).await;
            }
        });
        tx
    });
    let wheel_tx = keys_tx.clone();

    // Keys come from the window, not the DOM: blitz only delivers `keydown` to the focused
    // node and loses that focus after pointer clicks, which would leave the keyboard dead.
    let km = keymap.clone();
    let key_shell = shell.clone();
    let key_hub = hub_shell.clone();
    let mut mods = use_signal(|| (false, false, false));
    let mut meta = use_signal(|| false);
    // Right Alt (Stage key rules only; no repaint), and the go modifier, resolved once.
    let right_alt = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(false)));
    let go_mod = use_hook(|| {
        let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let platform = crate::keymap::Platform::current();
        crate::keymap::resolve_go_modifier(h.cfg.keys.go_modifier, platform, &desktop).modifier
    });
    // The mounted root: the way to the document, whose viewport holds the renderer's zoom.
    let mut root = use_signal(|| None::<dioxus_native::NodeHandle>);
    // Pointer position in logical px, to know which pane the wheel is over.
    let pointer = use_hook(|| Arc::new(std::sync::Mutex::new((0.0f32, 0.0f32))));
    let wheel_win = dioxus_native::use_window();
    dioxus_native::use_window_event(move |e, _| match e {
        WindowEvent::PointerMoved { position, .. } => {
            let sf = wheel_win.scale_factor() as f32;
            let p = (position.x as f32 / sf, position.y as f32 / sf);
            *pointer.lock().unwrap_or_else(|e| e.into_inner()) = p;
        }
        WindowEvent::MouseWheel { delta, .. } => {
            // No scroll containers in blitz: the wheel moves our own windows instead.
            let notches = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                _ => 0.0,
            };
            let focus = match &ui.peek().mode {
                Mode::Terminal { id } => Some(id.clone()),
                _ => None,
            };
            if notches == 0.0
                || !(matches!(ui.peek().mode, Mode::Normal) || focus.is_some())
                || ui.peek().help
            {
                return;
            }
            let up = notches > 0.0;
            let steps = (notches.abs().ceil() as i32).clamp(1, 10) * view::WHEEL_ROWS;
            let z = ui.peek().zoom;
            let (x, y) = *pointer.lock().unwrap_or_else(|e| e.into_inner());
            let (x, y) = (crate::zoom::unzoom(x, z), crate::zoom::unzoom(y, z));
            let sz = wheel_win.surface_size();
            let w = crate::zoom::unzoom(sz.width as f32 / wheel_win.scale_factor() as f32, z);
            // Stage (§4.3): the pane under the pointer takes the wheel, not the one in focus.
            let stage = ui.peek().layout == crate::model::LayoutKind::Stage;
            if stage {
                use crate::stage::panes::{
                    Wheel, wheel_lens, wheel_pane, wheel_snap, wheel_target,
                };
                let target = wheel_target(&ui.peek(), x, Some(&snaps.peek()));
                let by = if up { -steps } else { steps };
                match target {
                    Wheel::Terminal => {}
                    Wheel::Lens(l) => {
                        wheel_lens(&mut ui.write(), l, by);
                        return;
                    }
                    // A snapshot: only the pane's offset moves; the loop reads the
                    // snapshot at it off the UI thread (no terminal is touched here).
                    Wheel::Snapshot(at) => {
                        let max_back = {
                            let st = ui.peek();
                            let id = match st.stage_vm.panes.get(at).map(|p| &p.object) {
                                Some(crate::stage::ObjectRef::Session(id)) => Some(id.clone()),
                                _ => None,
                            };
                            id.and_then(|id| snaps.peek().get(&id).map(|s| s.term.max_back))
                                .unwrap_or(0)
                        };
                        if wheel_snap(&mut ui.write(), at, by, max_back) {
                            LOOP_WAKE.notify_one();
                        }
                        return;
                    }
                    Wheel::Pages(at) => {
                        wheel_pane(&mut ui.write(), at, by);
                        return;
                    }
                    Wheel::None => return,
                }
            }
            let rail = if stage { 0.0 } else { fit.peek().left as f32 };
            let inspector = !stage && fit.peek().inspector && x > w - fit.peek().right as f32;
            if x < rail {
                let px = *fleet_px.peek();
                view::scroll_fleet(&mut ui.write(), px, if up { -steps } else { steps });
            } else if inspector {
                dispatch.call(Action::InspScroll(if up { -steps } else { steps }));
            } else {
                // Terminal focus and the application asked for the mouse (a full-screen
                // UI scrolling itself): the wheel is reported to it. Else Neil's scrollback.
                if let Some(id) = focus {
                    let h_px = sz.height as f32 / wheel_win.scale_factor() as f32;
                    let h_px = crate::zoom::unzoom(h_px, z);
                    let (col, row) = view::term_cell(w, h_px, x, y);
                    let modes = h.orch.input_modes(&id).unwrap_or_default();
                    if let Some(b) = crate::termkeys::encode_wheel(up, col, row, modes) {
                        let n = (notches.abs().ceil() as usize).clamp(1, 5);
                        let _ = wheel_tx.send((id, b.repeat(n)));
                        return;
                    }
                }
                dispatch.call(Action::ScrollTerm(if up { steps } else { -steps }));
            }
        }
        WindowEvent::Focused(f) => {
            neil_core::notify_rt::set_focused(*f);
            let a = neil_core::activity::get();
            neil_core::activity::set(neil_core::activity::Activity { focused: *f, ..a });
            // Stage layout (F1 to F3): a focus gain starts the hold; a loss changes nothing.
            if ui.peek().layout == crate::model::LayoutKind::Stage {
                stage_in.call(if *f {
                    StageIn::FocusGain
                } else {
                    StageIn::FocusLoss
                });
            }
            LOOP_WAKE.notify_one();
        }
        WindowEvent::Occluded(o) => {
            let a = neil_core::activity::get();
            neil_core::activity::set(neil_core::activity::Activity { visible: !*o, ..a });
            LOOP_WAKE.notify_one();
        }
        // The loop sizes the panes and the PTY from the window: a new size wakes it.
        WindowEvent::SurfaceResized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            LOOP_WAKE.notify_one();
        }
        WindowEvent::ModifiersChanged(m) => {
            // Written only on change: each signal write repaints the whole window.
            let s = m.state();
            let now = (s.control_key(), s.shift_key(), s.alt_key());
            if *mods.peek() != now {
                mods.set(now);
            }
            if *meta.peek() != s.meta_key() {
                meta.set(s.meta_key());
            }
            right_alt.set(m.ralt_state() == ModifiersKeyState::Pressed);
        }
        WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
            let name = match &event.logical_key {
                Key::Named(n) => format!("{n:?}"),
                Key::Character(c) => c.to_string(),
                _ => return,
            };
            let (ctrl, shift, alt) = *mods.peek();
            // Zoom, on the physical keys (Ctrl / Super). The renderer shell has no keys of its
            // own (K9, vendor/blitz-shell): the model steps and the renderer is set to its level.
            if ctrl || *meta.peek() {
                let z = match event.physical_key {
                    PhysicalKey::Code(KeyCode::Equal) => Some(Action::ZoomIn),
                    PhysicalKey::Code(KeyCode::Minus) => Some(Action::ZoomOut),
                    PhysicalKey::Code(KeyCode::Digit0) => Some(Action::ZoomReset),
                    _ => None,
                };
                if let Some(z) = z {
                    dispatch.call(z);
                    if let Some(n) = root.peek().as_ref() {
                        set_renderer_zoom(&mut n.doc_mut(), ui.peek().zoom);
                    }
                    return;
                }
            }
            let mut c = KeyChord::from_key_name(&name, ctrl, shift, alt);
            let stage = ui.peek().layout == crate::model::LayoutKind::Stage;
            if stage {
                use crate::keymap::{ChordOutcome, KeyMods, LogicalKey};
                let logical = match &event.logical_key {
                    Key::Named(_) => LogicalKey::Named(&name),
                    Key::Character(c) => LogicalKey::Character(c),
                    Key::Dead(_) => LogicalKey::Dead,
                    _ => LogicalKey::Unidentified,
                };
                let physical = match event.physical_key {
                    PhysicalKey::Code(k) => format!("{k:?}"),
                    _ => String::new(),
                };
                let key_mods = KeyMods {
                    ctrl,
                    shift,
                    alt,
                    right_alt: right_alt.get(),
                    alt_graph: false,
                    meta: *meta.peek(),
                };
                let st = ui.peek();
                let scope = crate::keymap::ClassicScope {
                    keymap: &km,
                    mode: &st.mode,
                    view: st.view,
                    text_field: crate::textfield::is_active(&st)
                        || matches!(st.mode, Mode::ViewEdit),
                    go: go_mod,
                };
                let platform = crate::keymap::Platform::current();
                let outcome =
                    crate::keymap::chord_from_event(logical, &physical, key_mods, platform, &scope);
                drop(st);
                match outcome {
                    ChordOutcome::Nothing => return,
                    ChordOutcome::Text(t) => c = KeyChord::from_key_name(&t, false, shift, false),
                    ChordOutcome::Chord(chord) => c = chord,
                }
            }
            // Cmd chords (macOS) are the system's, except in a text field, where the usual
            // editing ones (a c x v z, arrows, backspace) are its own: mapped to ctrl / home / end.
            // Stage: the platform rules already folded the meta key into the chord.
            let mut is_meta = if stage { c.meta } else { *meta.peek() };
            let text_open = {
                let st = ui.peek();
                crate::textfield::is_active(&st) || matches!(st.mode, Mode::ViewEdit)
            };
            if is_meta && text_open {
                match crate::textfield::cmd_chord(&c.key, c.shift, c.alt) {
                    Some(m) => {
                        c = m;
                        is_meta = false;
                    }
                    None => return,
                }
            }
            let (ctrl, shift, alt) = (c.ctrl, c.shift, c.alt);
            // Go to a view: before every overlay and terminal focus (plan 3 §3.1). The
            // overlays stay open over the new view; terminal focus ends.
            // (The view is copied out first: no borrow of the state may live across the
            // dispatch, which writes it.)
            let on_view = ui.peek().view;
            // Stage layout: the keys are the stage reducer's (the registry of
            // `stage::keys`) while no classic overlay or mode has them.
            let stage_keys = stage && {
                let st = ui.peek();
                matches!(st.mode, Mode::Normal | Mode::Terminal { .. }) && !st.help
            };
            if (ctrl || alt)
                && !stage_keys
                && !is_meta
                && !(text_open && crate::textfield::is_edit_chord(&c))
                && !event.repeat
                && let Some(a @ Action::GoView(_)) = km.resolve_for(&c, &Mode::Normal, on_view)
            {
                dispatch.call(a);
                return;
            }
            let focus = match &ui.peek().mode {
                Mode::Terminal { id } => Some(id.clone()),
                _ => None,
            };
            // Super / Cmd chords are the system's (zoom aside, handled above): never keys here,
            // except Cmd+V, a paste into the focused terminal.
            if is_meta && !(focus.is_some() && c.key == "v") {
                return;
            }
            let typed = event.text.as_deref();
            // The large image preview is modal: Esc, Enter or Space closes it.
            if ui.peek().attach.viewing.is_some() {
                if matches!(c.key.as_str(), "esc" | "enter" | "space") {
                    ui.write().attach.viewing = None;
                }
                return;
            }
            // The result preview is modal: Enter sends (copy + claude.ai), Esc sends nothing.
            if ui.peek().cloud_loop.preview.is_some() {
                match c.key.as_str() {
                    "enter" if !ctrl && !alt => dispatch.call(Action::LocalReturn),
                    "esc" => dispatch.call(Action::LocalPreviewClose),
                    _ => {}
                }
                return;
            }
            // "Explain a setting": typing filters, Esc closes.
            let q = explain.peek().clone();
            if let Some(mut q) = q {
                match c.key.as_str() {
                    "esc" => explain.set(None),
                    "backspace" => {
                        q.pop();
                        explain.set(Some(q));
                    }
                    _ => {
                        if let Some(t) =
                            typed.filter(|t| !ctrl && !alt && !t.chars().any(char::is_control))
                        {
                            q.push_str(t);
                            explain.set(Some(q));
                        }
                    }
                }
                return;
            }
            // Setup is modal while it is open (and `u` undoes a write for 10 s after it).
            let mut sh = key_shell.clone();
            if sh.key(&c, typed) {
                return;
            }
            // The integrations hub is modal too.
            if key_hub.clone().key(&c, typed) {
                return;
            }
            // So is the cloud guide.
            if super::cloud_guide::key(ui, &c, &dispatch) {
                return;
            }
            // So is "What can I do" (its chord closes nothing: Esc does).
            if super::feedback::key(&mut ui, &c, typed) {
                return;
            }
            if super::memory::key(&mut ui, &c, &dispatch) {
                return;
            }
            if super::updates::key(&mut ui, &c, &dispatch) {
                return;
            }
            if super::artifacts::key(&mut ui, &c, &dispatch) {
                return;
            }
            if super::chart::key(&mut ui, &c) {
                return;
            }
            if super::organize::key(ui, &c) {
                return;
            }
            if super::slack_thread::key(ui, &c, typed) {
                return;
            }
            if super::capabilities::key(&mut ui, &c, typed, &dispatch, &h.rt) {
                return;
            }
            // The safe-mode panel (S06): its own keys, modal while open.
            if *safe_open.peek() && ui.peek().safe_mode.is_some() {
                let (pending, backup) = ui
                    .peek()
                    .safe_mode
                    .as_ref()
                    .map_or((false, false), |s| (s.pending.is_some(), s.has_backup));
                match c.key.as_str() {
                    _ if ctrl || alt => {}
                    "f" | "o" => {
                        dispatch.call(Action::OpenSetupPage(neil_core::onboard::Page::Config))
                    }
                    "e" => dispatch.call(Action::OpenConfigFile),
                    "r" => sh.check_config(),
                    "b" if backup => sh.restore_backup(),
                    "enter" if pending => dispatch.call(Action::ConfirmFix),
                    "esc" if pending => dispatch.call(Action::Cancel),
                    "esc" => safe_open.set(false),
                    k => {
                        if let Some(n) = k.parse::<u8>().ok().filter(|n| (1..=9).contains(n)) {
                            dispatch.call(Action::QuickFix(n));
                        }
                    }
                }
                return;
            }
            // Stage layout: every key-down goes to the stage reducer. In terminal focus the
            // route is asked first (§12.2, `termkeys::stage_route`): a reserved chord is
            // Neil's only; every other key is the terminal's and is written below (the
            // reducer still sees it: it ends the strip notice). Paste and copy are done by
            // the window, as in classic.
            if stage_keys {
                use crate::termkeys::{StageRoute, stage_route};
                let window_does = ctrl && shift && !alt && matches!(c.key.as_str(), "c" | "v");
                let neil = matches!(stage_route(&c), StageRoute::Neil | StageRoute::HeldBack);
                let to_pty = focus.is_some() && (!neil || window_does);
                stage_in.call(StageIn::Key {
                    chord: c.clone(),
                    typed: typed.map(str::to_string),
                    repeat: event.repeat,
                });
                if !to_pty {
                    return;
                }
            }
            // Every text field (new session, palette, prompts, filter, search, help search) is a
            // `LineEdit`: its editing keys win over the keymap, so no editing chord can reach a
            // global shortcut. What the field does not use (up / down / tab for the choice list,
            // `→` at the end of the wizard's text) falls through to the keymap below.
            if text_open {
                let help = {
                    let st = ui.peek();
                    st.help && matches!(st.mode, Mode::Normal)
                };
                // Behind the help overlay its own close / page keys come first.
                let own = help
                    && km
                        .resolve_meta(&c, &ui.peek(), event.repeat, false)
                        .is_some();
                if !own {
                    use crate::textfield::EditResult as R;
                    let r = crate::textfield::edit_key(&mut ui.write(), &c, typed);
                    match r {
                        R::Handled => return,
                        R::Do(a) => {
                            // A held key only repeats movement, never an answer.
                            if !event.repeat || matches!(a, Action::ChoiceNext | Action::ChoicePrev)
                            {
                                dispatch.call(a);
                            }
                            return;
                        }
                        R::Paste => {
                            let task = h.rt.spawn_blocking(|| {
                                crate::clip::paste_max(16 * 1024).map(|t| t.to_string())
                            });
                            spawn(async move {
                                match tokio::task::unconstrained(task).await {
                                    Ok(Ok(t)) => crate::textfield::paste(&mut ui.write(), &t),
                                    Ok(Err(e)) => {
                                        ui.write().toast = Some(crate::Toast::warn(format!(
                                            "Nothing pasted — {e}"
                                        )))
                                    }
                                    Err(_) => {}
                                }
                            });
                            return;
                        }
                        R::Pass => {}
                    }
                }
            }
            // A view's field in edit (its filter, a form field) takes every key; Ctrl+V and
            // Ctrl+Shift+V paste into it.
            if matches!(ui.peek().mode, Mode::ViewEdit) {
                if (ctrl && !alt && c.key == "v") || (shift && !ctrl && c.key == "insert") {
                    let task =
                        h.rt.spawn_blocking(|| crate::clip::paste_max(4096).map(|t| t.to_string()));
                    spawn(async move {
                        match tokio::task::unconstrained(task).await {
                            Ok(Ok(t)) => crate::views::edit_paste(&mut ui.write(), &t),
                            Ok(Err(e)) => {
                                ui.write().toast =
                                    Some(crate::Toast::warn(format!("Nothing pasted — {e}")))
                            }
                            Err(_) => {}
                        }
                    });
                } else {
                    let mut w = ui.write();
                    crate::views::edit_key(&mut w, &c, typed);
                    if let Some(y) = crate::views::edit_yank(&mut w) {
                        // Never waits: the helper runs on its own thread.
                        let _ = crate::clip::copy(&y);
                    }
                }
                return;
            }
            // Terminal focus: every key is the session's but the leave key; Ctrl+Shift+V /
            // Cmd+V paste and Ctrl+Shift+C copies the page (terminal-emulator chords: the
            // application gets the same byte for Ctrl+Shift+<key> as for Ctrl+<key>).
            if let Some(id) = focus {
                if !stage_keys
                    && km.resolve_meta(&c, &ui.peek(), event.repeat, false)
                        == Some(Action::TermLeave)
                {
                    dispatch.call(Action::TermLeave);
                    return;
                }
                // A shell tab (or a cloud session's shell): keys go to the user's shell.
                let agent = h.orch.is_live(&id);
                // The read guard ends here: a key below dispatches, and its reducer writes.
                let shown = super::terminal::shown(&ui.peek(), &id, agent);
                if let Some(sh) = shown {
                    if c.key == "enter" && ctrl && !alt {
                        dispatch.call(Action::LocalResult);
                        return;
                    }
                    let modes = sh.modes();
                    if (ctrl && shift && !alt || is_meta) && c.key == "v" {
                        let task = h.rt.spawn_blocking(move || {
                            let t = crate::clip::paste_max(crate::clip::TERM_PASTE_MAX)
                                .map_err(|e| format!("Nothing pasted — {e}"))?;
                            sh.write(&crate::termkeys::encode_paste(&t, sh.modes()));
                            Ok::<(), String>(())
                        });
                        spawn(async move {
                            if let Ok(Err(e)) = tokio::task::unconstrained(task).await {
                                ui.write().toast = Some(crate::Toast::warn(e));
                            }
                        });
                        return;
                    }
                    let m = crate::termkeys::Mods { ctrl, shift, alt };
                    let alt_is_meta = !cfg!(target_os = "macos");
                    if let Some(b) =
                        crate::termkeys::encode_key(&name, typed, m, modes, alt_is_meta)
                    {
                        if ui.peek().term_back > 0 {
                            dispatch.call(Action::TermLive);
                        }
                        sh.write(&b);
                    }
                    return;
                }
                let Some(modes) = h.orch.input_modes(&id) else {
                    dispatch.call(Action::TermLeave);
                    ui.write().toast = Some(crate::Toast::warn(
                        "The session is not running here any more — left the terminal",
                    ));
                    return;
                };
                let chord = ctrl && shift && !alt;
                if (chord || is_meta) && c.key == "v" {
                    let (o, tx) = (h.orch.clone(), keys_tx.clone());
                    let img_id = id.clone();
                    let task = h.rt.spawn_blocking(move || {
                        // An image on the clipboard is attached (like the CLI's own image
                        // paste); otherwise the text is pasted.
                        if let Ok(Some(png)) =
                            crate::clip::paste_image(crate::attach::MAX_FILE_BYTES)
                        {
                            return Ok(Some(png));
                        }
                        let t = crate::clip::paste_max(crate::clip::TERM_PASTE_MAX)
                            .map_err(|e| format!("Nothing pasted — {e}"))?;
                        // The modes as they are when the text arrives.
                        let modes = o.input_modes(&id).unwrap_or(modes);
                        let _ = tx.send((id, crate::termkeys::encode_paste(&t, modes)));
                        Ok::<Option<Vec<u8>>, String>(None)
                    });
                    spawn(async move {
                        match tokio::task::unconstrained(task).await {
                            Ok(Err(e)) => ui.write().toast = Some(crate::Toast::warn(e)),
                            Ok(Ok(Some(png))) => {
                                super::attach::stage(ui, h, img_id, super::attach::Source::Png(png))
                            }
                            _ => {}
                        }
                    });
                    return;
                }
                if chord && c.key == "c" {
                    dispatch.call(Action::CopyTerm);
                    return;
                }
                let m = crate::termkeys::Mods { ctrl, shift, alt };
                let alt_is_meta = !cfg!(target_os = "macos");
                if let Some(b) = crate::termkeys::encode_key(&name, typed, m, modes, alt_is_meta) {
                    // Typing goes to the live screen: leave any history view.
                    if ui.peek().term_back > 0 {
                        dispatch.call(Action::TermLive);
                    }
                    // Enter sends the staged attachments with the message: their paths go
                    // on the prompt line first (one bracketed paste), then the Enter.
                    if c.key == "enter"
                        && !ctrl
                        && !alt
                        && !shift
                        && !ui.peek().attach.staged_for(&id).is_empty()
                        && let Some(p) = super::attach::take_for_send(&mut ui.write(), &id, modes)
                    {
                        let _ = keys_tx.send((id.clone(), p));
                    }
                    let _ = keys_tx.send((id, b));
                }
                return;
            }
            // Empty fleet and Claude missing: Enter is "Fix it".
            if c.key == "enter"
                && !ctrl
                && !alt
                && matches!(ui.peek().mode, Mode::Normal)
                && !ui.peek().help
                && ui.peek().selected.is_none()
                && view::empty_fleet_setup(&ui.peek(), &km, &h.cfg).is_some()
            {
                dispatch.call(Action::OpenSetup(Some(neil_core::onboard::Step::Claude)));
                return;
            }
            let action = km.resolve_meta(&c, &ui.peek(), event.repeat, false);
            if let Some(a) = action {
                dispatch.call(a);
            }
        }
        _ => {}
    });

    let st = ui.read();
    let sel = shown_session(&st);
    let view = sel
        .as_ref()
        .and_then(|id| views.read().iter().find(|v| &v.facts.id == id).cloned());
    let det = {
        let d = detail.read();
        if d.0 == sel {
            d.1.clone()
        } else {
            SessionDetail {
                now: d.1.now,
                ..SessionDetail::default()
            }
        }
    };
    let live = view.is_some() && det.live;
    let hdr = view.as_ref().map(header);
    // Round 3: a selected rail line that is not a session shows its table (WP7).
    let table_now = crate::table::for_state(&st);
    // Fitted to the window: whole quiet chips go before anything is clipped.
    let bar = crate::hints::fit_top_bar(view::top_bar_for(&st), foot_w());
    // Only the rows of the visible window are annotated and rendered.
    let mut rows = view::fleet_window_at(view::fleet_rows_for(&st), fleet_px(), st.fleet_top);
    view::annotate_rows(&mut rows.rows, &views.read(), det.now, &st.moved);
    view::annotate_tokens(&mut rows.rows, &st.board, &st.tokens, det.now);
    crate::profiles::tag_rows(&mut rows.rows, &views.read(), &st);
    let inbox = matches!(st.mode, Mode::Inbox).then(|| {
        let vs = views.read();
        let live = |id: &SessionId| h.orch.is_live(id);
        let screen = |id: &SessionId| (h.term)(id, 0).map(|t| t.text);
        crate::inbox::inbox_view(&st, &vs, &screen, &live, &keymap, now())
    });
    let notices = view::notices_view(&st, det.now.max(now()));
    let updates_view = super::updates::screen_view(&st);
    let artifacts_view = super::artifacts::screen_view(&st);
    let anu = view::anu_view(&st);
    let light = st.light_theme;
    let reduce_motion = h.cfg.ui.reduce_motion;
    let palette = view::palette_view(&st, &keymap);
    let wf_log = st.wf_log_open.then(|| st.wf_log.clone());
    let confirm = view::confirm_view(&st);
    let why = (st.why && view.is_some()).then(|| view::why_view(&det.why, 6));
    let mut acts = view
        .as_ref()
        .map(|v| view::session_actions(v, &h.cfg, &keymap, det.now, st.why))
        .unwrap_or_default()
        .into_iter()
        .map(|mut c| {
            if !st.marked.is_empty() && crate::bulk::targets_marks(&c.action) {
                c.label = format!("{} ({} marked)", c.label, st.marked.len());
            }
            c
        })
        .collect::<Vec<_>>();
    // A live Claude session: its slash commands (the palette, with `/` typed).
    if live
        && view
            .as_ref()
            .is_some_and(|v| v.agent == neil_core::local::Agent::Claude)
    {
        acts.push(view::Choice {
            keys: keymap.key_for(&Action::SlashPicker).unwrap_or_default(),
            label: "/ Commands".into(),
            action: Action::SlashPicker,
            primary: false,
        });
    }
    let fit = fit();
    // A view other than Sessions draws from its screen; its footer is its own.
    // A stage lens that shows a hub view (§9.5) draws the same body through the same
    // component; the confirm or the lock of the pane is its one line over the list.
    let hub_lens = (st.layout == crate::model::LayoutKind::Stage)
        .then(|| crate::stage::hub_lens::view_in_focus(&st))
        .flatten();
    // The Workflows lens has no classic view: its body is the same screen of the same
    // component (`views::workflows`, stage-spec §9.5).
    let wf_lens =
        (st.layout == crate::model::LayoutKind::Stage) && crate::stage::wf_lens::in_focus(&st);
    // Artifacts and Notices, by name: the same screen of the same component (§9.5).
    let named_lens = (st.layout == crate::model::LayoutKind::Stage)
        .then(|| crate::stage::named_lens::in_focus(&st))
        .flatten();
    // Allow rules, by name (improve 12.4): its screen carries the confirm and the result.
    let allow_lens =
        (st.layout == crate::model::LayoutKind::Stage) && crate::stage::allow_lens::in_focus(&st);
    let screen = if allow_lens {
        Some(crate::stage::allow_lens::screen(&st))
    } else if let Some(w) = named_lens {
        let mut s = crate::views::named::screen(&st, w, &keymap);
        if let Some(words) = crate::stage::hub_lens::layer_words(&st) {
            s.error = Some(words);
        }
        Some(s)
    } else if wf_lens {
        let mut s = crate::views::workflows::screen(&st, &keymap);
        if let Some(words) = crate::stage::hub_lens::layer_words(&st) {
            s.error = Some(words);
        }
        Some(s)
    } else {
        hub_lens
            .or((st.view != ViewId::Sessions).then_some(st.view))
            .map(|v| {
                let mut s = crate::views::screen(&st, v, &keymap);
                if let Some(words) = hub_lens.and_then(|_| crate::stage::hub_lens::layer_words(&st))
                {
                    s.error = Some(words);
                }
                s
            })
    };
    // WP8: one age per source at the right; at most 6 hints in the room left.
    let ages = st.source_ages.clone();
    let ages_px: f32 = ages
        .iter()
        .map(|(t, _)| t.chars().count() as f32 * 6.6 + 16.0)
        .sum();
    let foot = crate::hints::fit_hints(
        {
            let mut hs = match &screen {
                Some(s) if !matches!(st.mode, Mode::ViewEdit) => s.footer.clone(),
                _ => view::footer_hints(&st, &keymap, &h.cfg, view.as_ref(), live),
            };
            hs.truncate(crate::hints::MAX_FOOTER_HINTS);
            hs
        },
        view::mode_label(&st),
        (foot_w() - ages_px).max(200.0),
        true,
    );
    // Cloud hand-off: the request card and the local terminal of the selected session.
    let local_card = view
        .as_ref()
        .and_then(|v| view::local_card(&st, v, &keymap));
    let shell_tabs = sel
        .as_ref()
        .filter(|id| st.shells.has(id) || st.shells.selected(id) == crate::shells::TermTab::History)
        .map(|id| {
            (
                st.shells.tabs(id).to_vec(),
                st.shells.selected(id),
                st.shells.full(id).is_none(),
            )
        });
    let local_on = shell_tabs.is_some();
    // The History tab replaces the terminal with the list (the selected session's).
    let history_v = sel
        .as_ref()
        .filter(|id| st.shells.selected(id) == crate::shells::TermTab::History)
        .filter(|id| st.shells.history.for_id.as_ref() == Some(*id))
        .map(|id| (st.shells.history.clone(), st.shells.tabs(id).to_vec()));
    // Attachments: a local session whose terminal runs here (not the hand-off shell).
    let attach_to = view
        .as_ref()
        .filter(|v| live && !local_on && v.location == neil_core::local::Location::Local)
        .map(|v| v.facts.id.clone());
    let staged = attach_to
        .as_ref()
        .map(|id| st.attach.staged_for(id).to_vec())
        .unwrap_or_default();
    let shown_imgs = sel
        .as_ref()
        .and_then(|id| st.attach.shown.get(id).cloned())
        .unwrap_or_default();
    let viewing = st.attach.viewing.clone();
    let drop_hover = st.attach.hover && attach_to.is_some();
    let preview = st.cloud_loop.preview.clone();
    // Vitals (3.1) shows the context as a bar: the text row is not repeated in the card.
    // Round 3 §3.3: a session without a live terminal here gets the brief.
    let briefed = st.view == ViewId::Sessions
        && view
            .as_ref()
            .is_some_and(|v| local_card.is_none() && crate::brief::applies(v, live, local_on));
    let vitals = view
        .as_ref()
        .filter(|_| !briefed)
        .and_then(|v| crate::vitals::vitals(&det, v.facts.context));
    let details = view
        .as_ref()
        .map(|v| {
            let mut d = view::session_details(v, live);
            if vitals.as_ref().is_some_and(|x| x.context.is_some()) {
                d.retain(|(k, _)| k != "Context");
            }
            crate::profiles::detail_rows(&mut d, v, &st);
            let extra = crate::views::diary::sessions::rows(
                &st,
                v.facts.id.as_str(),
                v.location == neil_core::Location::Cloud,
                &det.events,
                det.now,
            );
            crate::views::diary::sessions::insert(&mut d, extra);
            d
        })
        .unwrap_or_default();
    // Brief inspector (§3.4, D17): facts with a value only; pin, snooze and `.` stay.
    let details = match view.as_ref().filter(|_| briefed) {
        Some(v) => {
            let parent = v.parent.as_ref().and_then(|p| {
                views
                    .read()
                    .iter()
                    .find(|x| &x.facts.id == p)
                    .map(|x| x.title.clone())
            });
            let asked = matches!(v.facts.state.as_str(), "needs_me" | "cloud_waiting")
                .then(|| format!("{} ago", crate::model::fmt_age(v.facts.age_secs)));
            crate::brief::facts(v, &det, parent.as_deref(), asked)
        }
        None => details,
    };
    // D20: under 1100 px the inspector is one context line under the brief header.
    let brief_context = (briefed && !fit.inspector).then(|| {
        let mut parts: Vec<String> = details
            .iter()
            .filter(|(k, _)| k != "Parent")
            .map(|(k, v)| match k.as_str() {
                "Started" => format!("started {v}"),
                "Asked" => format!("asked {v}"),
                _ => v.clone(),
            })
            .collect();
        if let Some(v) = view.as_ref().filter(|v| !v.profile.is_empty()) {
            parts.push(crate::profiles::label_of(&st, &v.profile));
        }
        parts.join(" · ")
    });
    if briefed {
        acts.retain(|c| matches!(c.action, Action::TogglePin | Action::Snooze));
    }
    let attention: Vec<String> = view
        .as_ref()
        .map(|v| {
            v.attention
                .iter()
                .map(|a| a.name.replace('_', " "))
                .collect()
        })
        .unwrap_or_default();
    // The brief's chip already says why it waits (D17: one place per fact).
    let attention = if briefed { vec![] } else { attention };
    let mut prs = view::pr_cards(&det.prs, &h.cfg, det.now);
    for c in &mut prs {
        // Read-only: what the repo's policy would allow; the write path decides again.
        if let Ok(repo) = c.repo.parse() {
            let r = neil_core::PrRef {
                repo,
                number: c.number,
            };
            c.policy = view::policy_tags(&h.orch.policy_verdicts(&r));
        }
    }
    let tl = view::timeline(&det.events, det.now, 14);
    let checks = crate::narro::cards(&det.events, det.now);
    let mut blocks = view::inspector_blocks(
        &details,
        !attention.is_empty(),
        acts.len(),
        why.as_ref(),
        &prs,
        &tl.iter().map(|t| !t.detail.is_empty()).collect::<Vec<_>>(),
    );
    crate::narro::insert_blocks(&mut blocks, crate::narro::blocks(&checks));
    let results = sel
        .as_ref()
        .map(|id| crate::updates::session_cards(&st, id.as_str(), det.now.max(now())))
        .unwrap_or_default();
    crate::narro::insert_blocks(&mut blocks, crate::updates::blocks(&results));
    let artifacts = sel
        .as_ref()
        .map(|id| crate::artifacts::session_rows(&st, id.as_str(), now()))
        .unwrap_or_default();
    crate::artifacts::insert_blocks(&mut blocks, crate::artifacts::blocks(&artifacts));
    if briefed {
        // D17: no row without a fact ("No pull request tracked").
        blocks.retain(|(b, _)| !matches!(b, view::InspBlock::PrNone));
    }
    if let Some(v) = &vitals {
        blocks.insert(
            0,
            (view::InspBlock::Vitals, crate::vitals::height(v) * 1.04),
        );
    }
    let (page, top) = view::inspector_page(&blocks, st.insp_top, insp_px());
    if top != st.insp_top {
        // A scroll position is view state: write the clamped value back.
        spawn(async move {
            if ui.peek().insp_top != top {
                ui.write().insp_top = top;
            }
        });
    }
    let prompt = view::prompt_view(&st, &h.cfg);
    // A hub view draws the open prompt (topic, learning, note…) in its own center pane.
    let screen = screen.map(|mut s| {
        s.prompt = prompt.clone();
        s
    });
    let new_session = crate::wizard::form_view(&st, &h.cfg);
    let help = (st.help && matches!(st.mode, Mode::Normal))
        .then(|| crate::help::view_in(&keymap, &h.cfg, &st, st.help_page, win_h_px()));
    if let Some(page) = help.as_ref().map(|v| v.page).filter(|p| *p != st.help_page) {
        // The page is clamped against the real content and written back.
        spawn(async move {
            if ui.peek().help_page != page {
                ui.write().help_page = page;
            }
        });
    }
    // Never the previous session's terminal or prompt under a new selection.
    let snap = crate::model::snap_for(term.read().as_ref(), sel.as_ref()).cloned();
    let decision = view.as_ref().and_then(|v| {
        view::decision_view(v, snap.as_ref().map(|t| t.text.as_str()), live, &keymap)
    });
    // D1: the selected answer option, shown on the card; `Enter` sends it.
    let pick = crate::brief::pick_for(&st.pick, sel.as_ref());
    let decision = decision.map(|mut d| {
        use crate::brief::Pick;
        for c in d
            .choices
            .iter_mut()
            .filter(|c| c.action == Action::AnswerEnter)
        {
            c.label = match pick {
                Some(Pick::Option(n)) => format!("send “{n}”"),
                Some(Pick::Default) => "send the default".into(),
                None => "select (Enter again sends)".into(),
            };
        }
        if let Some(Pick::Option(n)) = pick {
            for o in &mut d.options {
                o.current = o
                    .label
                    .split_once(". ")
                    .and_then(|(k, _)| k.trim().parse::<u8>().ok())
                    == Some(n);
            }
        }
        d
    });
    // WP6: the loader's lists for this selection (a skeleton until they land: same height).
    let brief_lists = view
        .as_ref()
        .filter(|_| briefed || st.layout == crate::model::LayoutKind::Stage)
        .map(|v| {
            use crate::brief::{Lists, Load};
            use neil_core::detail::Block;
            let n = if st.layout == crate::model::LayoutKind::Stage {
                // The stage's Changed block takes the rows its column has room for
                // (`stage::cloud_pane`); the pane cuts to what fits.
                crate::stage::cloud_pane::LISTS_LOADED
            } else if foot_w() >= crate::model::Layout::WIDE_FROM_PX as f32 {
                crate::brief::LIST_ROWS_WIDE
            } else {
                crate::brief::LIST_ROWS
            };
            let got = lists_sig.read();
            let mut l = match (got.0.as_ref() == sel.as_ref(), &got.1) {
                (true, Block::Ready(x)) => {
                    let mut l = Lists::from_detail(x, det.now);
                    l.commits.truncate(n);
                    l.files.truncate(n);
                    l
                }
                (true, Block::Failed { cause }) => Lists {
                    load: Load::Failed(cause.clone()),
                    ..Lists::default()
                },
                (true, Block::Loading) => Lists {
                    load: Load::Loading,
                    ..Lists::default()
                },
                // Not published yet for this selection: loading if there is anything to load.
                (false, _) => Lists {
                    load: if super::hub().is_some_and(|x| x.detail.is_some())
                        && crate::brief::detail_target(v, &det).is_some()
                    {
                        Load::Loading
                    } else {
                        Load::Idle
                    },
                    ..Lists::default()
                },
            };
            l.recap = crate::brief::recap_of(&det.events);
            l
        })
        .unwrap_or_default();
    let brief_v = view.as_ref().filter(|_| briefed).map(|v| {
        crate::brief::brief(
            v,
            &det,
            &crate::brief::Ctx {
                km: &keymap,
                cfg: &h.cfg,
                lists: &brief_lists,
                screen: snap.as_ref().map(|t| t.text.as_str()),
                live,
                pick,
            },
        )
    });
    // What `Enter` does on this brief, for the reducer (written back like a scroll clamp).
    let primary = view.as_ref().filter(|_| briefed).and_then(|v| {
        let s = crate::brief::state(v, &det, live);
        crate::brief::primary_of(s, v, &det, &h.cfg).map(|(p, _)| (v.facts.id.clone(), p))
    });
    if primary != st.brief_primary {
        spawn(async move {
            if ui.peek().brief_primary != primary {
                ui.write().brief_primary = primary;
            }
        });
    }
    let toast = st.toast.clone();
    let since_left = st
        .since_left
        .clone()
        .filter(|_| st.view == ViewId::Sessions);
    let setup_view = setup_sig
        .read()
        .as_ref()
        .and_then(super::setup::screen_view);
    let stage_hosted = st.layout == crate::model::LayoutKind::Stage;
    // Stage layout: safe mode and the setup pages are drawn in the stage frame, not over it.
    let stage_safe = (stage_hosted && setup_view.is_none())
        .then(|| {
            crate::stage::safe_pane::safe_pane(
                &st,
                safe_open(),
                cfg_status.read().data_dir_note.clone(),
            )
        })
        .flatten();
    let safe_view = (safe_open() && setup_view.is_none() && !stage_hosted)
        .then(|| st.safe_mode.as_ref().map(view::safe_mode_view))
        .flatten();
    let banner = super::setup::banner(&cfg_status.read(), st.safe_mode.as_ref());
    let data_note = cfg_status.read().data_dir_note.clone();
    let explain_q = explain.read().clone();
    let hub_view = hub_sig
        .read()
        .as_ref()
        .and_then(super::integrations::screen_view);
    let cap_view = super::capabilities::screen_view(&st);
    let guide_view = super::cloud_guide::screen_view(&st);
    let mem_view = super::memory::screen_view(&st);
    let fb_view = super::feedback::screen_view(&st);
    let org_view = super::organize::screen_view(&st);
    let slack_view = super::slack_thread::screen_view(&st);
    // Over a modal the toast must stay readable: drawn after it.
    let toast_top = setup_view.is_some()
        || safe_view.is_some()
        || explain_q.is_some()
        || hub_view.is_some()
        || cap_view.is_some()
        || guide_view.is_some()
        || mem_view.is_some()
        || fb_view.is_some();
    let fleet_empty =
        view::fleet_rows(&st.all, None).is_empty() && st.query.as_str().trim().is_empty();
    let checklist = st
        .setup
        .as_ref()
        .filter(|_| fleet_empty)
        .and_then(super::setup::checklist);
    let fleet_empty_state = view::empty_fleet_setup(&st, &keymap, &h.cfg)
        .unwrap_or_else(|| view::empty_fleet(&st.filter, st.query.as_str(), &keymap, &h.cfg));
    // Stage layout: the Line replaces the top bar; no rail, no inspector (phase 1).
    let stage = st.layout == crate::model::LayoutKind::Stage;
    let line =
        stage.then(|| crate::stage::line::fit_line(crate::stage::line::line_of(&st), st.win_w));
    // §9.7: the first-run card, over the stage, while `ui.stage_intro` is due.
    let intro = stage.then(|| crate::stage::clear::intro_vm(&st)).flatten();
    // 14.3 (§6.3, §17 row 17): the detail of the pull request on the stage and of the next
    // item, read once off the UI thread when it is wanted ([`crate::stage::pr_pane::wants`]);
    // the answer is written back as one change of the stage state.
    if stage {
        let ids = crate::stage::pr_pane::wants(&st, &pr_asked.borrow());
        let poll = st.hub.data.prs.now;
        for id in ids {
            let Some((repo, n)) = crate::stage::pr_pane::split_id(&id) else {
                continue;
            };
            let (repo, n) = (repo.to_string(), n);
            let hook = super::hub().and_then(|x| x.pr_detail.clone());
            pr_asked.borrow_mut().insert(id.clone());
            let asked = pr_asked.clone();
            let mut ui = ui;
            spawn(async move {
                let read = match hook {
                    Some(f) => match tokio::task::unconstrained(h.rt.spawn(f(repo, n))).await {
                        Ok(r) => r,
                        Err(_) => Err("the read did not finish".to_string()),
                    },
                    None => Err("GitHub is not read in this window".to_string()),
                };
                let mut w = ui.write();
                w.stage_vm.pr.finish(&id, read, poll);
                crate::stage::pr_pane::arrived(&mut w);
                drop(w);
                asked.borrow_mut().remove(&id);
            });
        }
    }
    // Stage layout (phase 7): the pane or the clear screen, computed once per render (a signal
    // change), never per frame. Only the pane's own session gets the loaded detail and lists.
    let (stage_screen, stage_notice) = if stage {
        let ctx = ReduceCtx {
            cfg: &h.cfg,
            guard: &|_| None,
            has_decision: &|id| {
                views
                    .peek()
                    .iter()
                    .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
            },
            view: &|id| views.peek().iter().find(|v| &v.facts.id == id).cloned(),
            screen: &|id| (h.term)(id, 0).map(|t| t.text),
            now: now(),
        };
        let mine = matches!(
            st.stage_vm.stage_pane().map(|p| &p.object),
            Some(crate::stage::ObjectRef::Session(id)) if Some(id) == sel.as_ref()
        );
        // A lens in focus: the detail and Changed of the session of its selected row.
        let lens_src = lens_sig.read();
        let lens_mine = lens_src.id.is_some() && lens_src.id == lens_session(&st);
        // §8: a session pane out of the focus reads the snapshot the loop keeps for it,
        // never the terminal (this signal changes only when a snapshot changed).
        let snaps_now = snaps.read();
        let src = crate::stage::pane::PaneSrc {
            snaps: Some(&snaps_now),
            detail: if mine {
                Some(&det)
            } else {
                lens_mine.then_some(&lens_src.detail)
            },
            lists: if mine {
                Some(&brief_lists)
            } else {
                lens_src.lists.as_ref().filter(|_| lens_mine)
            },
        };
        let off = h.cfg.notify.quiet.utc_offset_minutes.unwrap_or(0) * 60;
        let notice = st
            .stage_vm
            .notice
            .as_ref()
            .map(|n| n.parts(&|t| crate::views::ledger::limits::clock(t, off)));
        (
            crate::stage::pane::screens_with(&st, &ctx, &src, st.win_w, st.stage_clock),
            notice,
        )
    } else {
        (Vec::new(), None)
    };
    // Stage layout: the open menu (§9.6) and its band, the item the strip names (12.3).
    let stage_menu = (st.stage_vm.menu.as_ref().filter(|_| stage))
        .map(|m| (m.clone(), crate::stage::strip::band(&st, st.stage_clock)));
    // One pane of the stage body: the component of its object (PLAN rule 4). The pane in
    // focus of several panes and the only pane are drawn the same way.
    // `bg`: the index of a pane that has not the focus. Whatever its chips, rows and heads
    // report, it is one click on that pane (`Click::Pane`: the reducer focuses it and acts on
    // nothing, §8).
    let stage_slot = |scr: crate::stage::pane::StageScreen,
                      notice: Option<crate::stage::NoticeVm>,
                      bg: Option<usize>|
     -> Element {
        let chip_ev = move |c: crate::KeyChord| match bg {
            Some(i) => stage_in.call(StageIn::Click(crate::stage::Click::Pane(i))),
            None => stage_in.call(StageIn::Chip(c)),
        };
        let click_ev = move |c: crate::stage::Click| match bg {
            Some(i) => stage_in.call(StageIn::Click(crate::stage::Click::Pane(i))),
            None => stage_in.call(StageIn::Click(c)),
        };
        rsx! {
                        match scr {
                            crate::stage::pane::StageScreen::Pane(vm) => rsx! {
                                super::stage::Pane {
                                    vm: *vm,
                                    notice: notice.clone(),
                                    onchip: chip_ev,
                                }
                            },
                            crate::stage::pane::StageScreen::Lens(vm) => rsx! {
                                super::lens::LensPane {
                                    vm: *vm,
                                    onevent: move |e: super::lens::LensEvent| match e {
                                        super::lens::LensEvent::Row(r, p) => {
                                            click_ev(crate::stage::Click::Lens(r, p))
                                        }
                                        super::lens::LensEvent::Key(k) => {
                                            if let Ok(c) = k.parse::<KeyChord>() {
                                                chip_ev(c);
                                            }
                                        }
                                        super::lens::LensEvent::Word(w) => {
                                            click_ev(crate::stage::Click::FilterWord(w))
                                        }
                                    },
                                }
                            },
                            crate::stage::pane::StageScreen::Clear(vm) => rsx! {
                                super::stage_clear::StageClear {
                                    vm,
                                    notice: notice.clone(),
                                    onchip: chip_ev,
                                    onpage: move |p| dispatch.call(Action::OpenSetupPage(p)),
                                }
                            },
                        }
        }
    };
    crate::perf::frame_end(frame);
    rsx! {
        style { {CSS} }
        div {
            class: crate::view::root_class(fit.class, fit.compact, light, reduce_motion),
            onmounted: move |e| root.set(e.data().downcast::<dioxus_native::NodeHandle>().cloned()),
            if let Some(vm) = line {
                super::stage::Line { vm, onaction: move |a| dispatch.call(a) }
            }
            if let Some(vm) = intro {
                super::stage_clear::IntroCard {
                    vm,
                    onclose: move |()| {
                        if let Ok(chord) = "esc".parse::<KeyChord>() {
                            stage_in.call(StageIn::Key { chord, typed: None, repeat: false });
                        }
                    },
                }
            }
            if !stage {
            div { class: "topbar",
                span { class: "brand", "Neil" }
                for t in bar.tabs {
                    span {
                        class: if t.active { "tab on click" } else { "tab click" },
                        key: "{t.view.name()}",
                        onclick: {
                            let v = t.view;
                            move |_| dispatch.call(Action::GoView(v))
                        },
                        span { class: "tab-digit", "{t.view.digit()}" }
                        if !t.label.is_empty() { span { "{t.label}" } }
                        if let Some(b) = t.badge.clone() {
                            span { class: if b == "!" { "tab-badge warn" } else { "tab-badge" }, "{b}" }
                        }
                    }
                }
                for p in bar.pills {
                    PillView { key: "{p.label}", pill: p, chip: false, onaction: move |a| dispatch.call(a) }
                }
                span { class: "spacer" }
                for p in bar.filters {
                    PillView { key: "{p.label}", pill: p, chip: true, onaction: move |a| dispatch.call(a) }
                }
            }
            }
            if let Some((text, warn)) = banner {
                super::setup::ConfigBanner { text, warn, onopen: move |_| safe_open.set(true) }
            }
            if let (true, Some(_)) = (cfg_edit_changed(), cfg_edit.read().as_ref()) {
                super::configure::ConfigEditBar {
                    text: crate::configure::changed_text(cfg_status.read().restart_needed),
                    ondiff: move |_| {
                        let d = cfg_edit
                            .peek()
                            .as_ref()
                            .map(neil_core::onboard::snapshot::diff)
                            .unwrap_or_default();
                        cfg_diff.set(Some(d));
                    },
                    onundo: move |_| undo_cfg_edit.call(()),
                    onkeep: move |_| {
                        cfg_edit.set(None);
                        cfg_edit_changed.set(false);
                        cfg_diff.set(None);
                    },
                }
            }
            if let Some(scr) = screen {
                {{
                    let cw = (st.win_w - fit.left as f32 - if fit.inspector { fit.right as f32 + 24.0 } else { 0.0 } - 32.0).max(160.0);
                    super::views::body(scr, fit.inspector, cw, super::chart::theme(&st), EventHandler::new(move |a| dispatch.call(a)))
                }}
            } else {
            div { class: "body",
                if !stage {
                div { class: "left",
                    div { class: "section-label rail-head",
                        span { "Sessions" }
                        span {
                            class: "rail-count click",
                            title: "click: all / local / cloud",
                            onclick: move |_| dispatch.call(Action::CycleWhere),
                            "{crate::model::where_label(st.where_filter, st.where_counts)}"
                        }
                        if st.relevance.is_some() {
                            span {
                                class: "rail-group click",
                                title: "group the folded sessions by repo / status",
                                onclick: move |_| dispatch.call(Action::CycleGroupBy),
                                "by {st.group_by.word()}"
                            }
                        }
                    }
                    Fleet {
                        win: rows,
                        compact: fit.compact,
                        theme: super::chart::theme(&st),
                        empty: fleet_empty_state,
                        onaction: move |a| dispatch.call(a),
                    }
                    if let Some(items) = checklist {
                        super::setup::SetupChecklist { items, onaction: move |a| dispatch.call(a) }
                    }
                }
                }
                if let Some(vm) = stage_safe {
                    div { class: "center",
                        super::setup::StageSafe {
                            vm,
                            onfix: move |_| dispatch.call(Action::OpenSetupPage(neil_core::onboard::Page::Config)),
                        }
                    }
                } else if let (true, Some(v)) = (stage, setup_view.clone()) {
                    div { class: "center",
                        super::setup::SetupOverlay {
                            v,
                            inline: true,
                            onevent: {
                                let ev_shell = shell.clone();
                                move |e| ev_shell.clone().feed(e)
                            },
                        }
                    }
                } else if let [one] = stage_screen.as_slice() {
                    div { class: "center",
                        {stage_slot(one.screen.clone(), stage_notice.clone(), None)}
                    }
                } else if !stage_screen.is_empty() {
                    div { class: "center",
                        div { class: "stage-panes",
                            for (i, p) in stage_screen.iter().enumerate() {
                                div {
                                    key: "{p.key}",
                                    class: if i > 0 { "stage-cell sep" } else { "stage-cell" },
                                    // A click anywhere in a pane out of the focus focuses it.
                                    onclick: {
                                        let focused = p.focused;
                                        move |_| if !focused { stage_in.call(StageIn::Click(crate::stage::Click::Pane(i))) }
                                    },
                                    div {
                                        class: if p.focused { "stage-slot focus" } else { "stage-slot" },
                                        {stage_slot(p.screen.clone(), stage_notice.clone().filter(|_| p.focused), (!p.focused).then_some(i))}
                                    }
                                }
                            }
                        }
                    }
                } else if !stage {
                div {
                    class: if drop_hover { "center drop-on" } else { "center" },
                    ondragover: {
                        let on = attach_to.is_some();
                        move |_| if on && !ui.peek().attach.hover { ui.write().attach.hover = true; }
                    },
                    ondragleave: move |_| if ui.peek().attach.hover { ui.write().attach.hover = false; },
                    ondrop: {
                        let to = attach_to.clone();
                        move |e: DragEvent| {
                            use dioxus::html::HasFileData;
                            if ui.peek().attach.hover {
                                ui.write().attach.hover = false;
                            }
                            let paths: Vec<_> = e.data().files().iter().map(|f| f.path()).collect();
                            match to.clone() {
                                Some(id) if !paths.is_empty() => super::attach::stage(
                                    ui,
                                    h,
                                    id,
                                    super::attach::Source::Paths(paths),
                                ),
                                Some(_) => {}
                                None => {
                                    ui.write().toast = Some(crate::Toast::warn(
                                        "Files can be attached to a local session running here",
                                    ))
                                }
                            }
                        }
                    },
                    if let Some(t) = table_now.clone() {
                        super::table::TableView { t, onaction: move |a| dispatch.call(a) }
                    } else {
                    if let Some(t) = since_left {
                        div { class: "since-left", "{t}" }
                    }
                    if let Some(hd) = hdr.filter(|_| brief_v.is_none()) {
                        div { class: "header",
                            Dot { light: hd.light }
                            span { class: "header-title", "{hd.title}" }
                            span { class: if hd.needs_me { "tag tag-red" } else { "tag" }, "{view::state_label(&hd.state)}" }
                            if !live && hd.status == "running" { span { class: "tag", "not attached" } }
                            if let Some(l) = snap.as_ref().and_then(|t| view::scroll_label(t.back, t.max_back, keymap.key_for(&Action::TermLive).as_deref())) {
                                span {
                                    class: "tag tag-scroll click",
                                    onclick: move |_| dispatch.call(Action::TermLive),
                                    "{l}"
                                }
                            }
                            if let Some(l) = crate::search::label(st.search.as_str(), st.search_hit, st.search_matches.len(), None) {
                                span { class: "tag tag-scroll", "{l}" }
                            }
                            span { class: "spacer" }
                            if !fit.compact {
                                if let Some(r) = hd.repo { span { class: "meta", "{r}" } }
                                if let Some(u) = hd.context {
                                    span { class: view::context_class(u.percent, &h.cfg), "context {u.label()}" }
                                }
                                span { class: "meta", "{hd.status}" }
                                span { class: "meta", "{hd.age}" }
                            }
                        }
                    }
                    if let Some(d) = decision.filter(|_| brief_v.is_none()) {
                        DecisionCard { d, onaction: move |a| dispatch.call(a) }
                    }
                    if let Some((tabs, tsel, can_add)) = shell_tabs {
                        super::terminal::ShellTabBar {
                            tabs,
                            sel: tsel,
                            agent: live,
                            can_add,
                            result_key: keymap.key_for(&Action::LocalResult),
                            onaction: move |a| dispatch.call(a),
                        }
                    }
                    if let Some(id) = attach_to.clone().filter(|_| !staged.is_empty()) {
                        super::attach::AttachBar { id, items: staged.clone() }
                    }
                    if let Some((list, tabs)) = history_v {
                        super::terminal::HistoryPane { list, tabs, onact: move |a| dispatch.call(Action::ShellHistoryAct(a)) }
                    } else if let Some(b) = brief_v {
                        super::brief::BriefPane { b, context: brief_context.clone(), onaction: move |a| dispatch.call(a) }
                    } else if let Some(t) = snap {
                        Terminal {
                            html: view::mark_match(t.html, st.search.as_str(), &st.search_matches, st.search_hit, t.back),
                            focused: matches!(st.mode, Mode::Terminal { .. }),
                            // A click on a live terminal types into it (as `t` does).
                            onfocus: move |_| {
                                if (live || local_on) && matches!(ui.peek().mode, Mode::Normal) && !ui.peek().help {
                                    dispatch.call(Action::TermFocus);
                                }
                            },
                        }
                    } else if let Some(v) = view.as_ref().filter(|v| crate::next_steps::ended(&v.facts.status) && view::cloud_live(v).is_none()) {
                        EndedPane {
                            state: view::empty_terminal(v, &det, &keymap, &h.cfg),
                            steps: crate::next_steps::next_steps(v, &det.prs, &keymap, &h.cfg),
                            onaction: move |a| dispatch.call(a),
                        }
                    } else if let Some(c) = local_card.as_ref() {
                        Empty { state: view::local_empty(c, &keymap) }
                    } else if let Some(v) = view.as_ref() {
                        Empty { state: view::empty_terminal(v, &det, &keymap, &h.cfg) }
                    } else {
                        Empty { state: view::empty_center(&st, &keymap, &h.cfg) }
                    }
                    if !shown_imgs.is_empty() {
                        super::attach::ImageStrip { items: shown_imgs.clone() }
                    }
                    if let Some(p) = prompt {
                        super::widgets::PromptBar { p, onaction: move |a| dispatch.call(a) }
                    }
                    }
                }
                }
                if stage {
                } else if fit.inspector && st.info {
                  div { class: "right info",
                    InfoPane {
                        info: view.as_ref().map(|v| crate::info::session_info(v, &det, sel.as_ref().and_then(|id| st.ctx_seen.get(id)))),
                        close_key: keymap.key_for(&Action::ToggleInfo),
                        onaction: move |a| dispatch.call(a),
                    }
                  }
                } else if let (true, None, Some(t)) = (fit.inspector, view.as_ref(), table_now.as_ref()) {
                  div { class: "right",
                    super::table::TableInspector { rows: t.selection.clone(), note: t.note.clone() }
                  }
                } else if fit.inspector {
                  div { class: "right",
                    InspectorPane {
                        selected: view.is_some(),
                        details,
                        attention,
                        actions: acts,
                        why,
                        prs,
                        checks,
                        results,
                        artifacts,
                        page,
                        page_keys: (keymap.key_for(&Action::InspScroll(-crate::keymap::INSP_PAGE)), keymap.key_for(&Action::InspScroll(crate::keymap::INSP_PAGE))),
                        open_key: keymap.key_for(&Action::OpenPr),
                        timeline: tl,
                        local: local_card,
                        vitals,
                        theme: super::chart::theme(&st),
                        onaction: move |a| dispatch.call(a),
                    }
                  }
                }
            }
            }
            if let Some(p) = st.perf.as_ref() {
                div { class: "perf", "{crate::perf::line(p)}" }
            }
            if !stage {
            div { class: "footer",
                span { class: "mode", "{view::mode_label(&st)}" }
                Hints { hints: foot.hints, show: foot.show }
                span { class: "spacer" }
                for (i, (t, tone)) in ages.into_iter().enumerate() {
                    span {
                        key: "{i}",
                        class: match tone {
                            neil_core::sync_status::Tone::Quiet => "src-age",
                            neil_core::sync_status::Tone::Stale => "src-age stale",
                            neil_core::sync_status::Tone::Failed => "src-age failed",
                        },
                        "{t}"
                    }
                }
            }
            }
            if let (Some(t), false) = (toast.clone(), toast_top) {
                div {
                    class: if t.undo.is_empty() { "toast toast-{t.class()}" } else { "toast toast-{t.class()} click" },
                    onclick: {
                        let undo = !t.undo.is_empty();
                        move |_| if undo { dispatch.call(Action::Undo) }
                    },
                    span { class: "toast-dot" }
                    span { "{t.text}" }
                }
            }
            if let Some(f) = new_session {
                super::widgets::NewSession { f, onaction: move |a| dispatch.call(a) }
            }
            if let Some(p) = palette {
                Palette { p, onaction: move |a| dispatch.call(a) }
            }
            if let Some((menu, band)) = stage_menu {
                super::menu::Menu { menu, band }
            }
            if let Some(p) = preview {
                super::terminal::ResultPreviewCard { p, onaction: move |a| dispatch.call(a) }
            }
            if let Some((path, name)) = viewing {
                super::attach::ImageViewer { path, name }
            }
            if let Some(iv) = inbox {
                InboxOverlay { v: iv, onaction: move |a| dispatch.call(a) }
            }
            if let Some(n) = notices {
                Notices { n, onaction: move |a| dispatch.call(a) }
            }
            if let Some(v) = updates_view {
                super::updates::UpdatesDrawer { v, onaction: move |a| dispatch.call(a) }
            }
            if let Some(v) = artifacts_view {
                super::artifacts::ArtifactsDrawer { v, onaction: move |a| dispatch.call(a) }
            }
            if let Some(lines) = wf_log {
                WfLog { lines, onaction: move |a| dispatch.call(a) }
            }
            if let Some(av) = anu {
                AnuCompose { v: av }
            }
            if let Some(c) = confirm {
                ConfirmDialog { c, onaction: move |a| dispatch.call(a) }
            }
            if let Some(hv) = help {
                super::widgets::HelpOverlay { v: hv, onaction: move |a| dispatch.call(a) }
            }
            if let Some(v) = safe_view {
                super::setup::SafePanel {
                    v,
                    note: data_note,
                    onfix: move |_| dispatch.call(Action::OpenSetupPage(neil_core::onboard::Page::Config)),
                }
            }
            if let Some(v) = hub_view {
                super::integrations::HubOverlay { v }
            }
            if st.charts.is_some() {
                super::chart::ChartsOverlay { ui: st.charts.clone().unwrap_or_default(), charts: super::chart::all(&st), w: st.win_w, theme: super::chart::theme(&st) }
            }
            if let Some(v) = org_view {
                super::organize::OrganizeOverlay { v }
            }
            if let Some(v) = slack_view {
                super::slack_thread::SlackThreadOverlay { v }
            }
            if let Some(v) = mem_view {
                super::memory::MemoryOverlay { v }
            }
            if let Some(v) = fb_view {
                super::feedback::FeedbackOverlay { v }
            }
            if let Some(v) = guide_view {
                super::cloud_guide::GuideOverlay {
                    v,
                    onkey: move |k: &'static str| {
                        super::cloud_guide::key(ui, &KeyChord::plain(k), &dispatch);
                    },
                }
            }
            if let Some(v) = cap_view {
                super::capabilities::CapabilitiesOverlay { v, onaction: move |a| dispatch.call(a) }
            }
            if let (Some(v), false) = (setup_view, stage) {
                super::setup::SetupOverlay {
                    v,
                    onevent: {
                        let ev_shell = shell.clone();
                        move |e| ev_shell.clone().feed(e)
                    },
                }
            }
            if let Some(d) = cfg_diff() {
                super::configure::DiffOverlay {
                    diff: d,
                    onundo: move |_| undo_cfg_edit.call(()),
                    onclose: move |_| cfg_diff.set(None),
                }
            }
            if let Some(query) = explain_q {
                super::setup::ExplainOverlay { query }
            }
            if let (Some(t), true) = (toast, toast_top) {
                div { class: "toast toast-{t.class()}",
                    span { class: "toast-dot" }
                    span { "{t.text}" }
                }
            }
        }
    }
}

/// Milliseconds since process start (`NEIL_PERF`).
fn since_start_ms() -> f64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(crate::perf::process_start)
        .elapsed()
        .as_secs_f64()
        * 1000.0
}

/// The first frame with the first board read's data was committed (`perf::FirstFrame`):
/// print `neil-perf first-frame <ms>` (scripts parse it), then start the frame probe
/// (`NEIL_PERF=probe`) or exit (`NEIL_PERF_EXIT=1`).
fn report_first_frame() {
    eprintln!("neil-perf first-frame {:.0}", since_start_ms());
    // NEIL_PERF=probe (scripts/stage-probe.sh): frame times and PTY resizes, once a second.
    if std::env::var("NEIL_PERF").is_ok_and(|v| v == "probe") {
        crate::perf::start_probe();
    }
    if std::env::var_os("NEIL_PERF_EXIT").is_some() {
        std::process::exit(0);
    }
}

/// The renderer draws at the model's zoom level. The shell has no zoom keys of its own (K9).
fn set_renderer_zoom(doc: &mut blitz_dom::BaseDocument, z: crate::zoom::Zoom) {
    doc.zoom_to(z.renderer());
}

/// I23 (stage-spec §13 K9): the renderer shell handles no key by itself.
#[cfg(test)]
mod shell_key_tests {
    use super::set_renderer_zoom;
    use crate::zoom::Zoom;
    use blitz_dom::Document as _;
    use blitz_traits::events::{BlitzKeyEvent, KeyState, UiEvent};
    use dioxus::html::{Code, Key, Location, Modifiers, NamedKey};
    use dioxus::prelude::*;
    use dioxus_native::{DioxusDocument, DocumentConfig, NodeHandle};

    /// The vendored shell's window code, as built into Neil.
    const SHELL_WINDOW: &str = include_str!("../../../../vendor/blitz-shell/src/window.rs");

    thread_local! {
        /// The mounted root, as `Main` keeps it.
        static ROOT: std::cell::RefCell<Option<NodeHandle>> = const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn Host() -> Element {
        rsx! {
            div { id: "host",
                onmounted: |e| ROOT.set(e.data().downcast::<NodeHandle>().cloned()),
                button { "one" }
                button { "two" }
                span { "text" }
            }
        }
    }

    fn key(doc: &mut DioxusDocument, key: Key, code: Code, modifiers: Modifiers) {
        for state in [KeyState::Pressed, KeyState::Released] {
            let e = BlitzKeyEvent {
                key: key.clone(),
                code,
                modifiers,
                location: Location::Standard,
                is_auto_repeating: false,
                is_composing: false,
                state,
                text: None,
            };
            doc.handle_ui_event(if state.is_pressed() {
                UiEvent::KeyDown(e)
            } else {
                UiEvent::KeyUp(e)
            });
        }
        doc.poll(None);
    }

    /// What a shell key would change: the zoom and the two debug overlays, plus the tree.
    fn flags(doc: &DioxusDocument) -> (f32, bool, bool, String) {
        let d = doc.inner.borrow();
        let host = d.query_selector("#host").unwrap().expect("the host");
        (
            d.viewport().zoom(),
            d.devtools().show_layout,
            d.devtools().highlight_hover,
            d.get_node(host).unwrap().outer_html(),
        )
    }

    #[test]
    fn renderer_shell_handles_no_key() {
        // The shell's key arm only forwards the key to the document: none of upstream's six
        // handlers is left. A renderer upgrade that drops the patch fails here.
        let arm = SHELL_WINDOW
            .split_once("WindowEvent::KeyboardInput {")
            .expect("the key arm")
            .1;
        let arm = arm.split_once("WindowEvent::").expect("the arm after it").0;
        assert!(arm.contains("UiEvent::KeyDown") && arm.contains("UiEvent::KeyUp"));
        assert!(arm.contains("self.doc.handle_ui_event(event)"));
        for gone in [
            "zoom",
            "devtools",
            "toggle_show_layout",
            "toggle_highlight_hover",
            "print_taffy_tree",
            "KeyCode::",
            "physical_key",
        ] {
            assert!(!arm.contains(gone), "the shell handles a key: `{gone}`");
        }

        // The six chords, as the shell hands them on: the document changes nothing for them.
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        let before = flags(&doc);
        assert_eq!((before.0, before.1, before.2), (1.0, false, false));
        let ch = |c: &str| Key::Character(c.into());
        for mods in [Modifiers::CONTROL, Modifiers::META] {
            key(&mut doc, ch("="), Code::Equal, mods);
            key(&mut doc, ch("-"), Code::Minus, mods);
            key(&mut doc, ch("0"), Code::Digit0, mods);
        }
        key(&mut doc, ch("d"), Code::KeyD, Modifiers::ALT);
        key(&mut doc, ch("h"), Code::KeyH, Modifiers::ALT);
        key(&mut doc, ch("t"), Code::KeyT, Modifiers::ALT);
        assert_eq!(flags(&doc), before);

        // The two keys the document still handles (Neil's window hook has them first, and
        // cannot veto them): `Tab` only moves the document's focus, `Ctrl+C` copies a
        // selection and there is none. Neither reaches the zoom, the overlays or the tree.
        key(
            &mut doc,
            Key::Named(NamedKey::Tab),
            Code::Tab,
            Modifiers::empty(),
        );
        assert!(doc.inner.borrow().get_focussed_node_id().is_some());
        key(
            &mut doc,
            Key::Named(NamedKey::Tab),
            Code::Tab,
            Modifiers::SHIFT,
        );
        key(&mut doc, ch("c"), Code::KeyC, Modifiers::CONTROL);
        assert_eq!(flags(&doc), before);
    }

    /// Zoom is Neil's: the model's level is what the renderer draws at, step for step,
    /// set through the mounted root as the window hook does.
    #[test]
    fn renderer_zoom_follows_the_model() {
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        let root = ROOT
            .take()
            .expect("the root is mounted with the first build");
        let zoom = |doc: &DioxusDocument| doc.inner.borrow().viewport().zoom();
        let mut z = Zoom::default();
        for (step, want) in [
            (Zoom::zoom_in as fn(Zoom) -> Zoom, 1.1),
            (Zoom::zoom_in, 1.2),
            (Zoom::zoom_out, 1.1),
            (Zoom::reset, 1.0),
            (Zoom::zoom_out, 0.9),
        ] {
            z = step(z);
            set_renderer_zoom(&mut root.doc_mut(), z);
            assert_eq!(zoom(&doc), want);
        }
    }
}

#[cfg(test)]
mod bg_tests {
    use super::*;

    #[test]
    fn asks_during_a_read_fold_into_one_more_read() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let n = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let mut bg = Bg::<u32>::new();
        assert!(!bg.ready(), "nothing asked yet");
        bg.ask();
        assert!(bg.ready());
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let c = n.clone();
        bg.run(rt.spawn_blocking(move || {
            rx.recv().unwrap();
            c.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
        }));
        // Three asks while the read runs: no second job now, one later.
        bg.ask();
        bg.ask();
        bg.ask();
        assert!(!bg.ready());
        assert_eq!(
            rt.block_on(bg.take()),
            None,
            "never waits on a running read"
        );
        tx.send(()).unwrap();
        let got = rt.block_on(async {
            loop {
                if let Some(v) = bg.take().await {
                    break v;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        assert_eq!(got, 1);
        assert!(bg.ready(), "the folded asks give exactly one more read");
        bg.run(rt.spawn_blocking(|| 2));
        assert!(!bg.ready());
    }

    #[test]
    fn every_is_due_once_per_period() {
        let t0 = std::time::Instant::now();
        let mut e = Every::new(Duration::from_millis(250));
        assert!(e.due(t0));
        assert!(!e.due(t0 + Duration::from_millis(100)));
        assert!(e.due(t0 + Duration::from_millis(260)));
        assert!(!e.due(t0 + Duration::from_millis(300)));
    }

    #[test]
    fn idle_waits_for_the_next_real_deadline() {
        let cap = Duration::from_secs(1);
        assert_eq!(
            next_deadline(cap, &[0, 0], &[None]),
            cap,
            "nothing pending: the cap"
        );
        assert_eq!(
            next_deadline(cap, &[300, 0], &[]),
            Duration::from_millis(300)
        );
        let past = std::time::Instant::now() - Duration::from_secs(1);
        assert_eq!(
            next_deadline(cap, &[], &[Some(past)]),
            cap,
            "a past instant is no deadline"
        );
        let soon = std::time::Instant::now() + Duration::from_millis(100);
        assert!(next_deadline(cap, &[], &[Some(soon)]) <= Duration::from_millis(100));
        assert_eq!(LOOP_CAP, cap);
    }

    #[test]
    fn output_is_read_within_250ms_and_idle_has_no_deadline() {
        assert!(OUT_HOLD <= Duration::from_millis(250));
        assert!(!out_read_due(true, Duration::from_millis(249)));
        assert!(out_read_due(true, OUT_HOLD));
        assert!(
            !out_read_due(false, Duration::from_secs(60)),
            "no output, no read"
        );
        // The loop's deadline while output is pending: the hold, not the 1 s cap.
        let read_at = std::time::Instant::now();
        let d = next_deadline(LOOP_CAP, &[], &[Some(read_at + OUT_HOLD)]);
        assert!(d <= OUT_HOLD, "{d:?}");
        // Idle: no deadline from output, the cap stays.
        let none: Option<std::time::Instant> = false.then_some(read_at + OUT_HOLD);
        assert_eq!(next_deadline(LOOP_CAP, &[], &[none]), LOOP_CAP);
    }

    #[test]
    fn batched_waits_are_the_per_session_waits() {
        use neil_core::Event;
        let ev = |id: &SessionId, t: i64, kind: &str, data: serde_json::Value| Event {
            id: t,
            session_id: id.clone(),
            ts: time::OffsetDateTime::from_unix_timestamp(t).unwrap(),
            kind: kind.into(),
            data,
        };
        let (a, b, c) = (SessionId::new(), SessionId::new(), SessionId::new());
        let q = serde_json::json!({"question": "Proceed?", "options": []});
        let mut by = HashMap::new();
        by.insert(a.clone(), vec![ev(&a, 100, "vt.decision", q.clone())]);
        by.insert(
            b.clone(),
            vec![ev(&b, 50, "vt.activity", serde_json::json!({}))],
        );
        let waiting = vec![a.clone(), b.clone(), c.clone()];
        let mut perms = std::collections::BTreeSet::new();
        let got = waits_of(&waiting, &by, true, &mut perms);
        // Each as the read of that session alone would give it (`c` has no events).
        for id in &waiting {
            let one = by.get(id).cloned().unwrap_or_default();
            assert_eq!(got.get(id).copied(), crate::inbox::wait_since(&one, true));
            assert_eq!(perms.contains(id), crate::needs::is_permission(&one));
        }
    }
}
