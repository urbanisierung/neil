use crate::{
    archive::{self, due as archive_due},
    queue::{QueueGate, QueueGateFn, SpawnQueue, admit},
    quiet::{Quiet, now_ms},
    tree::subtree,
    watchdog::{WatchEvent, WatchState, assess_at, assess_screen, stall_hash},
};
use bytes::Bytes;
use neil_backend::{BackendError, ExitStatus, PtySize, SessionBackend, SpawnSpec, prompt_text_ok};
use neil_board::{Gate, Surface, Verb};
use neil_bridge::{CommBridge, Inbound, Outbound};
use neil_core::{
    ConfigError, EnvId, Event, EventBus, NewEvent, RepoSlug, SessionId,
    config::{Config, GuardCeiling},
    prompt::{PromptInput, compile_prompt},
};
use neil_rules::{RuleError, Rules, SessionFacts};
use neil_runner::{
    Answer, GuardError, GuardSource, PtyGuard, Redactor, check_guard, sanitize_line,
};
use neil_storage::{Db, ResumeState, SessionRow, SessionStatus, StorageError, ThreadRow};
use neil_vt::{
    DecisionKind, InputModes, ProbePatterns, Size, VtEngine, decision, render_html_trimmed,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, MutexGuard, RwLock},
    time::{Duration, Instant},
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const GUARD_MAX_AGE: Duration = Duration::from_secs(30);

#[derive(Debug, thiserror::Error)]
pub enum OrchError {
    #[error(transparent)]
    Storage(#[from] StorageError),
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error(transparent)]
    Rules(#[from] RuleError),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error(transparent)]
    Guard(#[from] GuardError),
    #[error("denied: {0}")]
    Denied(&'static str),
    #[error("no pending decision")]
    NoDecision,
    #[error("session not running")]
    NotRunning,
    /// A resume was asked for a session that cannot be resumed (the reason is plain words).
    #[error("cannot resume: {0}")]
    NotResumable(String),
    #[error("session still active: {0}")]
    Active(SessionId),
    #[error(transparent)]
    Narro(#[from] neil_narro::NarroError),
    /// New sessions are off while the config is invalid (safe mode); carries the reason.
    #[error("safe mode: new sessions are off until the config is valid ({0})")]
    SafeMode(String),
}

/// Longest a spawn waits for start-up recovery before it is refused.
const RECOVER_WAIT: Duration = Duration::from_secs(30);

pub trait Clock: Send + Sync {
    fn now(&self) -> i64;
    fn instant(&self) -> Instant;
}

pub struct SystemClock;
impl Clock for SystemClock {
    fn now(&self) -> i64 {
        time::OffsetDateTime::now_utc().unix_timestamp()
    }
    fn instant(&self) -> Instant {
        Instant::now()
    }
}

/// Manually advanced clock for tests.
pub struct TestClock {
    base: Instant,
    now: Mutex<i64>,
    /// Seconds [`TestClock::advance`]d: the monotonic clock moves with them.
    mono: Mutex<u64>,
}
impl TestClock {
    pub fn new(start: i64) -> Self {
        Self {
            base: Instant::now(),
            now: Mutex::new(start),
            mono: Mutex::new(0),
        }
    }
    /// Time passes: the wall clock and the monotonic clock both move.
    pub fn advance(&self, secs: i64) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) += secs;
        *self.mono.lock().unwrap_or_else(|e| e.into_inner()) += secs.max(0) as u64;
    }
    /// The wall clock alone steps (NTP, resume from suspend); no time passes.
    pub fn jump_wall(&self, secs: i64) {
        *self.now.lock().unwrap_or_else(|e| e.into_inner()) += secs;
    }
}
impl Clock for TestClock {
    fn now(&self) -> i64 {
        *self.now.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn instant(&self) -> Instant {
        self.base + Duration::from_secs(*self.mono.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

pub struct Deps {
    /// Config, rules and gate at start. A reload swaps them ([`Orchestrator::reload_config`]):
    /// read the current ones with [`Orchestrator::cfg`] / [`Orchestrator::rules`].
    pub cfg: Arc<Config>,
    pub db: Db,
    pub bus: EventBus,
    pub backend: Arc<dyn SessionBackend>,
    pub rules: Arc<Rules>,
    pub gate: Gate,
    pub bridges: Vec<Arc<dyn CommBridge>>,
    pub clock: Arc<dyn Clock>,
    pub redactor: Arc<Redactor>,
    /// Initially active profile (already resolved: `--profile` > `NEIL_PROFILE` > config).
    pub profile: String,
}

/// One edit of a session's personal overlay. Closed set; every kind is gated by `overlay.allow`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OverlayEdit {
    Pin(bool),
    Mute(bool),
    /// Silence for this many seconds from now, any value in `1..=MAX_SNOOZE_SECS` (the
    /// window picks it); `None` wakes it.
    Snooze(Option<u32>),
    /// Short personal note (`None` or blank clears it). Stored redacted.
    Note(Option<String>),
}

impl OverlayEdit {
    pub const MAX_NOTE_CHARS: usize = 200;
    /// 30 days.
    pub const MAX_SNOOZE_SECS: u32 = 30 * 86_400;

    /// The `overlay.allow` entry that must be present for this edit.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Pin(_) => "pin",
            Self::Mute(_) => "mute",
            Self::Snooze(_) => "snooze",
            Self::Note(_) => "note",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct SpawnRequest {
    pub repo: Option<RepoSlug>,
    pub env: Option<EnvId>,
    pub task: String,
    pub title: Option<String>,
    pub parent: Option<SessionId>,
    /// Profile to run under. `None` ⇒ the parent's profile for a child, else the active one.
    /// A child always runs under its parent's profile (a different one is refused).
    pub profile: Option<String>,
    /// Cloud or local. `None` ⇒ the parent's for a child, else the profile's
    /// `default_location` (default cloud).
    pub location: Option<neil_core::Location>,
    /// Working directory of a local session (absolute or `~/…`), validated against the
    /// profile's `work_dirs`, cloud or local. `None` ⇒ the chosen repository's checkout
    /// ([`Orchestrator::repo_checkout`]), else the parent's for a child, else (local only)
    /// the first `work_dirs`. A cloud session with a repository but no checkout is refused.
    pub dir: Option<std::path::PathBuf>,
    /// Coding agent. `None` ⇒ the parent's for a child, else the profile's `default_agent`
    /// (default claude). An agent without cloud support needs a local session.
    pub agent: Option<neil_core::Agent>,
    /// One directory a local session may use in addition to the profile's `work_dirs` (still
    /// canonicalized and checked). Only "Configure with Claude" sets it (Neil's own config
    /// dir); it never widens the profile.
    pub extra_root: Option<std::path::PathBuf>,
    /// Claude `--allowedTools` rules for this one spawn only (local claude; ignored
    /// otherwise). Never changes the profile's permission mode or other sessions. Only
    /// "Configure with agent" sets it (`Bash(<neil exe> config:*)`).
    pub allowed_tools: Vec<String>,
    /// Claude `--model` for this one spawn only (local claude; opencode ignores it). Only
    /// "Configure with agent" sets it (`config_agent.model` or `--model`).
    pub model: Option<String>,
    /// Folders a local session may also use (`claude --add-dir`, local claude only; ignored
    /// otherwise): the other repositories of a multi-repository start
    /// (docs/design/tui/08-local-repos.md). Each is resolved and checked like `dir`.
    pub add_dirs: Vec<std::path::PathBuf>,
    /// The session profile it starts from (local claude only; boxed: rarely set).
    pub session_profile: Option<Box<ProfileLaunch>>,
    /// Started by a schedule, a workflow or a subscription, not typed by the user. Only
    /// such a start may be held by the limit *forecast* (`limits.hold_queue_on_forecast`);
    /// a start by hand is never held by one (a reached limit still holds every start).
    pub unattended: bool,
}

/// What a session profile adds to one local session (`neil_core::session_profile`).
/// Stored, so the session is listed as loose while in no project and a resume repeats it.
#[derive(Clone, Debug, Default)]
pub struct ProfileLaunch {
    /// The profile's name (`""`: none, but a loose session).
    pub name: String,
    /// `claude --append-system-prompt` text (the profile's instructions). Never written
    /// into a folder.
    pub append_system_prompt: Option<String>,
    /// Claude `--permission-mode` instead of the account's.
    pub permission_mode: Option<neil_core::local::PermissionMode>,
    /// Folders the session may use besides the account's `work_dirs` (the profile's working
    /// and `--add-dir` folders; still canonicalized and checked). The scratch root
    /// (`neil_core::session_profile::scratch_root`) is always allowed.
    pub extra_roots: Vec<std::path::PathBuf>,
}

/// `--append-system-prompt <text>` (nothing for none or blank text).
pub fn append_args(text: Option<&str>) -> Vec<String> {
    match text.filter(|t| !t.trim().is_empty()) {
        Some(t) => vec!["--append-system-prompt".into(), t.into()],
        None => vec![],
    }
}

/// A stored `--permission-mode` (`session_resume.permission_mode`).
pub fn parse_permission_mode(s: &str) -> Option<neil_core::local::PermissionMode> {
    serde_json::from_value(serde_json::Value::String(s.into())).ok()
}

/// `--add-dir <p>` for each folder (a resume repeats them).
pub fn add_dir_args(dirs: &[String]) -> Vec<String> {
    dirs.iter()
        .flat_map(|d| ["--add-dir".to_string(), d.clone()])
        .collect()
}

/// [`neil_vt::probe`] for a session of `agent`. The decision and context parsers read
/// Claude Code's screen; for an agent without supported screen signals both are left unset
/// (unsupported, never guessed), so only the generic fingerprint (stall / resume) applies.
static OPENCODE_WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn probe_for(agent: neil_core::Agent, vt: &dyn VtEngine, pats: &ProbePatterns) -> neil_vt::Probe {
    let mut p = neil_vt::probe(vt, pats);
    if !agent.screen_signals() {
        p.decision = None;
        p.context_pct = None;
    }
    p
}

/// Claude's per-spawn `--model` / `--allowedTools`, in the order Claude needs (`--allowedTools`
/// is variadic, so it goes last). Used by the first spawn and by a resume.
pub(crate) fn launch_args(model: Option<&str>, allowed_tools: &[String]) -> Vec<String> {
    let mut a = vec![];
    if let Some(m) = model {
        a.extend(["--model".to_string(), m.to_string()]);
    }
    if !allowed_tools.is_empty() {
        a.push("--allowedTools".into());
        a.extend(allowed_tools.iter().cloned());
    }
    a
}

/// `pid` → process start time, `None` when unknown or gone.
pub type ProcProbe = dyn Fn(u32) -> Option<u64> + Send + Sync;

pub(crate) struct Live {
    pub(crate) agent: neil_core::Agent,
    pub(crate) vt: Arc<Mutex<Box<dyn VtEngine>>>,
    /// Shared with [`Pump`]: drained outside the global `live` lock.
    out: Arc<Mutex<Out>>,
    /// Shared with [`Pump`]: see [`Shown`].
    shown: Arc<Mutex<Shown>>,
    /// Shared with [`Pump`]: when output last reached the terminal (quiet-edge probe).
    pub(crate) quiet: Arc<Quiet>,
    /// Wakes the quiet-edge prober ([`Orchestrator::run`]) when output was fed.
    wake: Arc<tokio::sync::Notify>,
    /// The nonce this session's hooks send (`crate::hooks`); `None` without a hook layer.
    pub(crate) hook_nonce: Option<String>,
    exit: Option<oneshot::Receiver<ExitStatus>>,
    pid: u32,
    watch: WatchState,
    active: bool,
    /// Fingerprint of the prompt rows (`DecisionPrompt::fp`, not the whole screen) at the
    /// time of the last answer; that prompt is not re-reported and not answered again.
    ack_fp: Option<[u8; 32]>,
    terminating: bool,
    /// The claude.ai session id has been read off the screen (or is already stored).
    csid_known: bool,
    /// claude.ai ids in the task prompt: echoed by Claude Code, never this session's own.
    csid_ignore: Vec<String>,
    /// A cloud session: only those have a claude.ai id of their own on screen.
    cloud: bool,
    /// An id seen at the end of a line on the last read (see [`crate::csid::harvest`]).
    csid_pending: Option<String>,
    /// PR links already recorded (`session.pr_url`), and those seen at the end of a line on
    /// the last read (see [`crate::pr_urls::harvest`]).
    pr_seen: std::collections::HashSet<String>,
    pr_pending: Vec<String>,
}

/// A session's watch state copied out of [`Live`] for one tick's probe.
struct ProbeSnap {
    id: SessionId,
    /// The program exited this tick: (code, stopped by Neil). Not probed.
    ended: Option<(Option<i32>, bool)>,
    pump: Pump,
    quiet: Arc<Quiet>,
    agent: neil_core::Agent,
    cloud: bool,
    csid_known: bool,
    csid_ignore: Vec<String>,
    csid_pending: Option<String>,
    pr_pending: Vec<String>,
    ack_fp: Option<[u8; 32]>,
    watch: WatchState,
    active: bool,
}

/// One tick's probe of one session, written back into [`Live`] under the lock.
struct ProbeResult {
    id: SessionId,
    ack_before: Option<[u8; 32]>,
    ack: Option<[u8; 32]>,
    watch: WatchState,
    active: bool,
    csid: Option<String>,
    csid_pending: Option<String>,
    pr_pending: Vec<String>,
    urls: Vec<String>,
    /// `None` for a session that exited this tick.
    events: Option<Vec<(&'static str, Value)>>,
}

/// Longest the pump thread parks when no session has output waiting. Backends unpark it
/// when they queue output (`activity::output_pending`) and a spawn unparks it, so the
/// timeout only bounds a missed wake and lets shutdown be noticed: no idle polling (it
/// slept 200 ms steps, 5 wakeups/s, while any terminal was live).
const PUMP_PARKED: Duration = Duration::from_secs(5);
/// Longest wait for one bridge to take one notification (the tick waits for it).
pub const BRIDGE_TIMEOUT: Duration = Duration::from_secs(10);

/// Most output bytes one [`Pump::run`] feeds to a session's terminal; the rest waits for
/// the next run. Keeps any one caller short while a session floods.
const PUMP_BUDGET: usize = 1 << 20;
/// Most output bytes a UI call ([`Orchestrator::live_vt`], guards) feeds before reading:
/// one slice, and only when no more than that is waiting (an echo, a prompt). A flood is
/// left to the pump thread, so a screen read never parses one on the caller's thread.
const UI_PUMP_BUDGET: usize = FEED_SLICE;
/// Most output bytes a guard or an answer feeds before judging the screen ([`Pump::settle`]):
/// a little trailing output is fed on the spot; more than this refuses the input instead.
const SETTLE_BUDGET: usize = 4 * FEED_SLICE;
/// Most bytes fed to a terminal per hold of its lock. The backend hands output over in
/// chunks of up to 256 KB; parsing one under the lock kept every screen read waiting for
/// it (a flood stalled the UI's reads for up to a second on a slow, debug-built runner).
/// Smaller slices cost pump throughput (the engine digests the screen after each feed):
/// 1 MB in debug takes 338 ms in 16 KB slices, 353 ms in 8 KB, 382 ms in 4 KB.
const FEED_SLICE: usize = 8 << 10;

/// A session's received output not yet fed to its terminal.
pub(crate) struct Out {
    rx: mpsc::Receiver<Bytes>,
    /// The rest of a chunk a budget or slice cut short; fed before the next chunk.
    carry: Bytes,
}

impl Out {
    fn new(rx: mpsc::Receiver<Bytes>) -> Self {
        Self {
            rx,
            carry: Bytes::new(),
        }
    }

    /// The next at most `max` bytes, in order.
    fn next(&mut self, max: usize) -> Option<Bytes> {
        if self.carry.is_empty() {
            self.carry = self.rx.try_recv().ok()?;
        }
        let n = self.carry.len().min(max);
        Some(self.carry.split_to(n))
    }

    fn is_empty(&self) -> bool {
        self.carry.is_empty() && self.rx.is_empty()
    }

    /// More is waiting than a UI call feeds: the rest of a cut chunk, or several chunks.
    fn flooding(&self) -> bool {
        !self.carry.is_empty() || self.rx.len() > 1
    }
}

/// What UI calls last read from a session's terminal. Answered again while the terminal is
/// busy taking output, so a UI call never waits for the parser; the HTML is also reused
/// while the screen has not changed.
#[derive(Default)]
pub(crate) struct Shown {
    html: Option<ShownView<String>>,
    grid: Option<ShownView<Arc<neil_vt::grid::Grid>>>,
    modes: Option<InputModes>,
    place: Option<neil_vt::CursorPlace>,
    /// When a read first found a synchronized update (`DECSET 2026`) open: the views keep
    /// the last whole frame until it ends, at most [`SYNC_HOLD`] from then.
    sync_seen: Option<std::time::Instant>,
}

/// The longest a synchronized update holds the shown view (an application that never ends
/// one still gets drawn). Ghostty and others use a similar bound.
pub const SYNC_HOLD: std::time::Duration = std::time::Duration::from_millis(150);

struct ShownView<T> {
    generation: u64,
    size: Size,
    view: T,
    scrollback: usize,
}

/// The pending prompt a guard was issued on ([`Orchestrator::issue_guard_with_question`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AskedPrompt {
    /// Extracted and redacted as the `vt.decision` event records it.
    pub question: String,
    /// [`neil_vt::DecisionPrompt::dialog`]: the whole dialog, e.g. the command box above the
    /// question (in memory only, never recorded).
    pub dialog: [u8; 32],
}

/// What draining one session's output needs, taken under the global `live` lock and run
/// after it is released (blocking audit B8).
#[derive(Clone)]
pub(crate) struct Pump {
    out: Arc<Mutex<Out>>,
    vt: Arc<Mutex<Box<dyn VtEngine>>>,
    shown: Arc<Mutex<Shown>>,
    quiet: Arc<Quiet>,
    wake: Arc<tokio::sync::Notify>,
}

impl Pump {
    /// Feeds received output to the terminal, at most [`PUMP_BUDGET`] bytes. The terminal
    /// lock is taken per [`FEED_SLICE`], so readers of the screen get in between. `true`
    /// when more output is waiting. Never waits for another pump of the same session.
    pub(crate) fn run(&self) -> bool {
        self.run_budget(PUMP_BUDGET)
    }

    /// [`Self::run`] for callers on the UI's path: feeds what fits in [`UI_PUMP_BUDGET`]
    /// when that is all that is waiting, else nothing (the pump thread takes a flood).
    pub(crate) fn run_ui(&self) -> bool {
        let flooding = match self.out.try_lock() {
            Ok(g) => g.flooding(),
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner().flooding(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        if flooding {
            return true;
        }
        self.run_budget(UI_PUMP_BUDGET)
    }

    /// `true` when all output received so far is on the terminal, after feeding at most
    /// [`SETTLE_BUDGET`] bytes. `false` (more waits, or another pump holds the queue) means
    /// the screen may be behind what the session printed: guarded input must not judge it.
    /// Bounded: never drains a flood on the caller's (UI) thread.
    pub(crate) fn settle(&self) -> bool {
        if self.run_budget(SETTLE_BUDGET) {
            return false;
        }
        for _ in 0..2 {
            match self.out.try_lock() {
                Ok(g) => return g.is_empty(),
                Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner().is_empty(),
                // Another pump is feeding: let it finish its slice, then look again.
                Err(std::sync::TryLockError::WouldBlock) => std::thread::yield_now(),
            }
        }
        false
    }

    fn run_budget(&self, budget: usize) -> bool {
        // Held while draining: two pumps of one session keep the bytes in order. When
        // another pump is draining this session, it takes the output; nobody waits for it.
        let mut out = match self.out.try_lock() {
            Ok(g) => g,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        let mut fed = 0;
        while fed < budget {
            if fed > 0 {
                // A reader woken by the unlock gets the terminal before the next slice
                // (std's mutex is not fair: this thread would otherwise take it again).
                std::thread::yield_now();
            }
            let Some(b) = out.next(FEED_SLICE.min(budget - fed)) else {
                break;
            };
            fed += b.len();
            lock(&self.vt).feed(&b);
        }
        if fed > 0 {
            // The quiet-edge prober reads this screen once the output stops.
            self.quiet.output(now_ms());
            self.wake.notify_one();
            // The window reads the shown terminal on this (wakes coalesce). Every feed:
            // gated on a full budget, an echo waited for the window's 1 s fallback read.
            neil_core::activity::output();
        }
        !out.is_empty()
    }

    /// The terminal for a UI read, or `None` when the pump is feeding it right now and
    /// `cached` can answer instead (no wait for the parser).
    fn try_vt(&self, cached: bool) -> Option<MutexGuard<'_, Box<dyn VtEngine>>> {
        match self.vt.try_lock() {
            Ok(g) => Some(g),
            Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) if cached => None,
            Err(std::sync::TryLockError::WouldBlock) => Some(lock(&self.vt)),
        }
    }

    /// HTML of the live screen and the scrollback length; rendered once per screen
    /// generation. While output is being fed, the last HTML read (at most one
    /// [`FEED_SLICE`] behind).
    fn live_html(&self) -> (String, usize) {
        self.live_view(
            |s| &mut s.html,
            |vt| render_html_trimmed(vt, &Default::default()),
        )
    }

    /// The live screen as cells ([`neil_vt::grid`]), like [`Self::live_html`].
    fn live_grid(&self) -> (Arc<neil_vt::grid::Grid>, usize) {
        self.live_view(
            |s| &mut s.grid,
            |vt| Arc::new(neil_vt::grid::grid_trimmed(vt)),
        )
    }

    /// A view of the live screen and the scrollback length; built once per screen
    /// generation. While output is being fed, the last view read (at most one
    /// [`FEED_SLICE`] behind).
    fn live_view<T: Clone + Default>(
        &self,
        slot: fn(&mut Shown) -> &mut Option<ShownView<T>>,
        build: fn(&dyn VtEngine) -> T,
    ) -> (T, usize) {
        // Never wait long for the screen: while output is being fed, the last view read; before
        // the first read, a short bounded retry (a feeder that keeps re-taking the lock could
        // starve a blocking wait), then nothing — the next read builds it.
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(25);
        let vt = loop {
            if let Some(vt) = self.try_vt(true) {
                break vt;
            }
            if let Some(h) = slot(&mut lock(&self.shown)).as_ref() {
                return (h.view.clone(), h.scrollback);
            }
            if std::time::Instant::now() >= deadline {
                return (T::default(), 0);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        let (generation, size, scrollback) = (vt.generation(), vt.size(), vt.scrollback_len());
        {
            let mut sh = lock(&self.shown);
            // DEC 2026: mid-frame, keep showing the last whole frame (bounded); the window
            // is told when to read again, so a frame left open is drawn after the bound.
            let now = std::time::Instant::now();
            let open = if vt.synced_update() == Some(true) {
                Some(*sh.sync_seen.get_or_insert(now))
            } else {
                sh.sync_seen = None;
                None
            };
            let held = open.filter(|seen| now.saturating_duration_since(*seen) < SYNC_HOLD);
            if let Some(seen) = held
                && let Some(h) = slot(&mut sh).as_ref().filter(|h| h.size == size)
            {
                neil_core::activity::hold_until(seen + SYNC_HOLD);
                return (h.view.clone(), h.scrollback);
            }
            if let Some(h) = slot(&mut sh)
                .as_mut()
                .filter(|h| h.generation == generation && h.size == size)
            {
                h.scrollback = scrollback;
                return (h.view.clone(), scrollback);
            }
        }
        // Build without holding `shown`: other readers (input_modes) use its cached values.
        let view = build(&**vt);
        *slot(&mut lock(&self.shown)) = Some(ShownView {
            generation,
            size,
            view: view.clone(),
            scrollback,
        });
        (view, scrollback)
    }

    /// The terminal's input modes; while output is being fed, the last modes read.
    pub(crate) fn input_modes(&self) -> InputModes {
        let cached = lock(&self.shown).modes;
        // Never wait for the screen: while another reader holds it, the last modes (or the
        // defaults, before the first read) are used; the next call reads the real ones.
        match self.try_vt(true) {
            Some(vt) => {
                let m = vt.input_modes();
                lock(&self.shown).modes = Some(m);
                m
            }
            None => cached.unwrap_or_default(),
        }
    }

    /// Where the terminal's cursor is and whether its alternate screen is shown; while
    /// output is being fed, the last place read. `None` before the first read can be made:
    /// the caller then knows nothing (never a wait for the parser).
    pub(crate) fn cursor_place(&self) -> Option<neil_vt::CursorPlace> {
        let cached = lock(&self.shown).place;
        match self.try_vt(true) {
            Some(vt) => {
                let p = neil_vt::CursorPlace::of(&**vt);
                lock(&self.shown).place = Some(p);
                Some(p)
            }
            None => cached,
        }
    }

    /// The generation of the terminal's screen (it moves when the screen changed). `None`
    /// while output is being fed: the screen is changing, and the caller never waits for
    /// the parser.
    pub(crate) fn generation(&self) -> Option<u64> {
        self.try_vt(true).map(|vt| vt.generation())
    }
}

impl Live {
    fn pump_handle(&self) -> Pump {
        Pump {
            out: self.out.clone(),
            vt: self.vt.clone(),
            shown: self.shown.clone(),
            quiet: self.quiet.clone(),
            wake: self.wake.clone(),
        }
    }
}

/// The field of an event that carries what the session asks. A blocking screen (trust,
/// login, ...) has no question; its one-line summary is it.
fn ask_field(kind: &str) -> Option<&'static str> {
    match kind {
        "vt.decision" => Some("question"),
        "vt.blocked" => Some("summary"),
        _ => None,
    }
}

/// The line of a dead session's last screen that says why it stopped: the last line naming
/// an error, else the last non-blank line. Clipped to 300 characters.
fn exit_reason(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let line = lines
        .iter()
        .rev()
        .find(|l| l.to_ascii_lowercase().contains("error"))
        .or(lines.last())?;
    Some(line.chars().take(300).collect())
}

/// Session a bridge thread belongs to + the guard captured at notify time.
type ThreadEntry = (SessionId, Option<PtyGuard>);

/// A remote line that a menu, a yes / no prompt or the agent's input would act on as a choice
/// or a command rather than as text: a lone digit, `y` / `n` (any case), or a line starting
/// with `!` (shell) or `/` (slash command).
fn remote_line_refused(line: &str) -> bool {
    let t = line.trim();
    let lone = |c: char| c.is_ascii_digit() || matches!(c.to_ascii_lowercase(), 'y' | 'n');
    let mut cs = t.chars();
    matches!((cs.next(), cs.next()), (Some(c), None) if lone(c))
        || t.starts_with('!')
        || t.starts_with('/')
}

/// What [`Orchestrator::reload_config`] swaps, together.
struct Settings {
    cfg: Arc<Config>,
    rules: Arc<Rules>,
    gate: Gate,
    /// View filter compiled from `cfg` (profile `cloud_scope` / `repos`).
    scope: Arc<neil_core::scope_filter::ScopeFilter>,
}

pub struct Orchestrator {
    pub(crate) d: Deps,
    settings: RwLock<Arc<Settings>>,
    pub(crate) live: Mutex<HashMap<SessionId, Live>>,
    pub(crate) queue: Mutex<SpawnQueue>,
    /// Asked before queued work starts (plan limits). `None` = always go.
    queue_gate: Mutex<Option<Arc<QueueGateFn>>>,
    /// Start time of a pid (liveness check; replaced in tests).
    pub(crate) probe: Mutex<Arc<ProcProbe>>,
    /// Whether a pid exists at all (used when its start time is unknown; replaced in tests).
    pub(crate) exists: Mutex<Arc<dyn Fn(u32) -> bool + Send + Sync>>,
    notified: Mutex<HashSet<(SessionId, String, i64)>>,
    /// (bridge, thread) → session + the guard captured when the notification went out.
    threads: Mutex<HashMap<(String, String), ThreadEntry>>,
    pats: ProbePatterns,
    /// Browser checks (`crate::narro`); unset ⇒ every check is refused.
    pub(crate) narro: crate::narro::NarroSlot,
    /// Profile new top-level sessions run under (switchable at runtime).
    active_profile: Mutex<String>,
    /// `Some(reason)`: the config is invalid, so [`Orchestrator::spawn`] is refused.
    /// Existing sessions can still be viewed, answered and stopped.
    safe_mode: Mutex<Option<String>>,
    /// Finds a repository's checkout on this machine (see [`Orchestrator::repo_checkout`]).
    checkouts: Mutex<CheckoutFinder>,
    /// Checkouts of cloud sessions' repositories, scanned once per config load, and the
    /// clones in flight (`crate::checkouts`, `crate::clone_flow`).
    pub(crate) resolver: crate::checkouts::CheckoutResolver,
    pub(crate) clones: Mutex<HashMap<SessionId, crate::clone_flow::CloneJob>>,
    /// Why a session could not be started, until [`Orchestrator::take_start_failure`] reads it.
    start_failures: Mutex<HashMap<SessionId, String>>,
    /// Teleported sessions whose local claude id is not known yet (`crate::cloud_follow`).
    pub(crate) teleports: Mutex<HashMap<SessionId, crate::cloud_follow::Teleport>>,
    /// Local table-agent sessions whose own session id is not known yet, and the ids already
    /// taken by one of them (`crate::agent_ids`).
    pub(crate) agent_ids: Mutex<HashMap<SessionId, crate::agent_ids::AgentWatch>>,
    pub(crate) agent_taken: Mutex<std::collections::HashSet<String>>,
    /// What `auto_archive` and `asked` need from each session's event log,
    /// kept up to date by reading only the events added since (blocking audit B7).
    scans: Mutex<HashMap<SessionId, EventScan>>,
    /// When the auto-archive sweep runs (on a session ending, and every 60 s).
    archive_gate: archive::Gate,
    /// The output pump thread: parked while no terminal is live, unparked when one starts.
    pump_thread: std::sync::OnceLock<std::thread::Thread>,
    /// Pinged by every pump that fed output: wakes the quiet-edge prober.
    pub(crate) out_seen: Arc<tokio::sync::Notify>,
    /// Hook layer and its counters (`crate::hooks`).
    pub(crate) hooks: crate::hooks::HookState,
    /// Session grants (`crate::grants`).
    pub(crate) grants: crate::grants::GrantState,
    /// Where kept sessions' holders live ([`Orchestrator::enable_keep`]).
    keep: std::sync::OnceLock<keep::Cfg>,
    /// One probe pass at a time (the tick and the quiet-edge prober read and write the same
    /// watch state). Held for the read of the screens only, never across a notification.
    probing: tokio::sync::Mutex<()>,
    /// Start of the monotonic time the watchdog counts in ([`Self::mono`]).
    epoch: Instant,
    /// `false` between [`Self::hold_spawns_until_recovered`] and the end of
    /// [`Self::recover`]: nothing is stored or queued meanwhile.
    pub(crate) recovered: tokio::sync::watch::Sender<bool>,
}

/// Facts folded from a session's event log, up to event id `after`.
#[derive(Clone, Default)]
struct EventScan {
    after: i64,
    /// A person brought the session back from the archive.
    unarchived: bool,
    /// Unix time of the last `session.exited`.
    exited_at: Option<i64>,
    /// The last event that decides whether a question is pending (see
    /// [`Orchestrator::asked`]).
    question: Option<neil_core::Event>,
}

impl EventScan {
    fn fold(&mut self, evs: Vec<neil_core::Event>) {
        for e in evs {
            self.after = self.after.max(e.id);
            match e.kind.as_str() {
                "session.unarchived" => self.unarchived = true,
                "session.exited" => {
                    self.exited_at = Some(e.ts.unix_timestamp());
                    self.question = Some(e);
                }
                "vt.decision"
                | "vt.decision_cleared"
                | "vt.blocked"
                | "vt.blocked_cleared"
                | "user.answered" => self.question = Some(e),
                _ => {}
            }
        }
    }
}

/// `(repo, profile work_dirs, HOME)` → a local checkout of the repository, if any.
pub type CheckoutFinder = Arc<
    dyn Fn(&RepoSlug, &[String], Option<&std::path::Path>) -> Option<std::path::PathBuf>
        + Send
        + Sync,
>;

/// `e` and every `source()` under it, joined by `: ` (a source whose text the outer
/// message already shows is skipped, as `#[error(transparent)]` / `"…: {0}"` wrappers do).
pub fn error_chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut out = e.to_string();
    let mut cur = e.source();
    while let Some(s) = cur {
        let t = s.to_string();
        if !out.contains(&t) {
            out.push_str(": ");
            out.push_str(&t);
        }
        cur = s.source();
    }
    out
}

/// The refusal for a cloud session whose repository has no checkout on this machine;
/// `searched` are the folders the search looked in.
pub fn no_checkout_message(slug: &RepoSlug, searched: &[std::path::PathBuf]) -> String {
    let where_ = if searched.is_empty() {
        String::new()
    } else {
        let l: Vec<String> = searched.iter().map(|d| d.display().to_string()).collect();
        format!(" (searched {})", l.join(", "))
    };
    format!(
        "no local clone of {slug} found{where_}: a cloud session starts in the repository's \
         checkout (claude --cloud uses its GitHub remote and branch). Set `path` for {slug} \
         under [[repos]] in neil.toml, or add its parent folder to the profile's work_dirs"
    )
}

/// Whether `p` is inside a git work tree (a `.git` directory or file in it or an ancestor).
fn in_git_tree(p: &std::path::Path) -> bool {
    p.ancestors().any(|a| a.join(".git").exists())
}

/// Checks the resolved working directory of a cloud session (from `--dir`, the repository's
/// checkout or the parent's) before anything is stored. `claude --cloud`
/// clones the GitHub remote of its folder at the folder's current branch (or uploads the
/// repository), so a chosen repository must start in a git checkout. A folder that does not
/// exist is refused (the start would fail). Without a repository, a non-git folder is only
/// logged: what `claude` does there is its own call, shown in the session's terminal.
fn cloud_cwd_ok(cwd: Option<&std::path::Path>, repo: Option<&RepoSlug>) -> Result<(), OrchError> {
    let Some(d) = cwd else { return Ok(()) };
    if !d.is_dir() {
        return Err(ConfigError::invalid(
            "dir",
            format!(
                "{} does not exist; a cloud session starts in {}",
                d.display(),
                repo.map_or_else(|| "a folder".to_string(), |s| format!("the clone of {s}"))
            ),
        )
        .into());
    }
    if in_git_tree(d) {
        return Ok(());
    }
    match repo {
        Some(s) => Err(ConfigError::invalid(
            "dir",
            format!(
                "{} is not a git repository, so it cannot be the clone of {s} (claude --cloud \
                 reads the GitHub remote of its folder). Pass the clone's folder, or set \
                 `path` for {s} under [[repos]] in neil.toml",
                d.display()
            ),
        )
        .into()),
        None => {
            tracing::warn!(
                cwd = %d.display(),
                "cloud session without a repository starts outside a git repository"
            );
            Ok(())
        }
    }
}

/// The default [`CheckoutFinder`]: GitHub checkouts under the profile's work folders (or
/// the common checkout folders under HOME), via [`neil_core::onboard::pick::RepoFinder`].
pub fn system_checkout(
    slug: &RepoSlug,
    work_dirs: &[String],
    home: Option<&std::path::Path>,
) -> Option<std::path::PathBuf> {
    use neil_core::onboard::{SystemProbe, pick};
    let home = home?;
    let dirs = pick::checkout_search_dirs(&SystemProbe, work_dirs, home);
    let t = std::time::Instant::now();
    let found = pick::find_checkout(&SystemProbe, slug, &dirs, Some(home));
    tracing::debug!(
        %slug,
        ?dirs,
        found = ?found,
        ms = t.elapsed().as_millis() as u64,
        "checkout search"
    );
    found
}

/// `Orchestrator::send_keys` / `input_modes` (GUI terminal focus).
mod groups;
mod keep;
mod raw_input;
pub use groups::GroupEdit;

pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl GuardSource for Orchestrator {
    fn current(&self, id: &SessionId) -> Option<(u32, String, u64)> {
        let g = lock(&self.live);
        let l = g.get(id)?;
        let state = self.d.db.get_session(id).ok()?.state;
        let generation = lock(&l.vt).generation();
        Some((l.pid, state, generation))
    }
}

impl Orchestrator {
    pub fn new(deps: Deps) -> Arc<Self> {
        Arc::new(Self {
            live: Mutex::default(),
            queue: Mutex::default(),
            queue_gate: Mutex::new(None),
            probe: Mutex::new(Arc::new(neil_core::local::proc_start_time)),
            exists: Mutex::new(Arc::new(neil_core::local::pid_exists)),
            notified: Mutex::default(),
            threads: Mutex::default(),
            pats: ProbePatterns::default(),
            narro: Default::default(),
            active_profile: Mutex::new(deps.profile.clone()),
            safe_mode: Mutex::default(),
            checkouts: Mutex::new(Arc::new(system_checkout)),
            resolver: Default::default(),
            clones: Mutex::new(HashMap::new()),
            start_failures: Mutex::new(HashMap::new()),
            teleports: Mutex::new(HashMap::new()),
            agent_ids: Mutex::new(HashMap::new()),
            agent_taken: Mutex::default(),
            scans: Mutex::default(),
            archive_gate: Default::default(),
            pump_thread: std::sync::OnceLock::new(),
            out_seen: Arc::default(),
            hooks: Default::default(),
            grants: Default::default(),
            keep: Default::default(),
            probing: tokio::sync::Mutex::new(()),
            epoch: deps.clock.instant(),
            recovered: tokio::sync::watch::Sender::new(true),
            settings: RwLock::new(Arc::new(Settings {
                cfg: deps.cfg.clone(),
                rules: deps.rules.clone(),
                gate: deps.gate.clone(),
                scope: Arc::new(neil_core::scope_filter::ScopeFilter::new(&deps.cfg)),
            })),
            d: deps,
        })
    }

    fn settings(&self) -> Arc<Settings> {
        self.settings
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// The config in effect (the one at start, or the last [`Self::reload_config`]).
    pub fn cfg(&self) -> Arc<Config> {
        self.settings().cfg.clone()
    }

    /// The view filter compiled from [`Self::cfg`]: which stored rows the config lets show
    /// (and be polled). Swapped with the config on reload.
    pub fn scope(&self) -> Arc<neil_core::scope_filter::ScopeFilter> {
        self.settings().scope.clone()
    }

    /// The rules compiled from [`Self::cfg`].
    pub fn rules(&self) -> Arc<Rules> {
        self.settings().rules.clone()
    }

    /// Apply a changed, validated config in place (the caller checks with
    /// `config::hot::classify` that only hot sections differ). Rules and gate are rebuilt as
    /// at wiring; when that fails nothing changes. Running sessions keep their settings; the
    /// active profile stays while it exists, else it is resolved as at startup.
    pub fn reload_config(&self, cfg: Config, ceiling: &GuardCeiling) -> Result<(), OrchError> {
        use neil_core::config::{PROFILE_ENV, active_profile_name, profile};
        let rules = Arc::new(Rules::compile(&cfg)?);
        let gate = Gate::from_config(&cfg, ceiling)?;
        let mut active = lock(&self.active_profile);
        let fallback = match profile(&cfg, &active) {
            Some(_) => None,
            None => {
                let env = std::env::var(PROFILE_ENV).ok();
                Some(
                    active_profile_name(&cfg, None, env.as_deref())
                        .or_else(|_| active_profile_name(&cfg, None, None))?,
                )
            }
        };
        let scope = Arc::new(neil_core::scope_filter::ScopeFilter::new(&cfg));
        let cfg = Arc::new(cfg);
        *self.settings.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(Settings {
            cfg,
            rules,
            gate,
            scope,
        });
        if let Some(p) = fallback {
            tracing::info!(from = %active, to = %p, "active profile gone after a config change");
            *active = p;
        }
        Ok(())
    }

    /// Replace how a repository's local checkout is found (tests; default [`system_checkout`]).
    pub fn set_checkout_finder(&self, f: CheckoutFinder) {
        *lock(&self.checkouts) = f;
    }

    /// The local checkout of `slug`: its `[[repos]] path` when set (`~/…` expanded), else
    /// one found by the [`CheckoutFinder`] under `work_dirs`.
    pub fn repo_checkout(
        &self,
        slug: &RepoSlug,
        work_dirs: &[String],
        home: Option<&std::path::Path>,
    ) -> Option<std::path::PathBuf> {
        if let Some(p) = self
            .d
            .cfg
            .repos
            .iter()
            .find(|x| &x.slug == slug)
            .and_then(|x| x.path.as_deref())
        {
            return Some(neil_core::config::expand_home(p, home));
        }
        let f = lock(&self.checkouts).clone();
        f(slug, work_dirs, home)
    }

    /// Profile that new top-level sessions run under.
    pub fn active_profile(&self) -> String {
        lock(&self.active_profile).clone()
    }

    /// Switch the profile for future spawns. Running sessions keep theirs.
    pub fn set_active_profile(&self, name: &str) -> Result<(), OrchError> {
        if neil_core::config::profile(&self.cfg(), name).is_none() {
            return Err(ConfigError::invalid("profile", format!("unknown {name:?}")).into());
        }
        *lock(&self.active_profile) = name.to_string();
        Ok(())
    }

    /// Enter (`Some(reason)`) or leave (`None`) safe mode. In safe mode every spawn is
    /// refused with [`OrchError::SafeMode`]; nothing else changes.
    pub fn set_safe_mode(&self, reason: Option<String>) {
        *lock(&self.safe_mode) = reason;
    }

    /// The safe-mode reason, if new sessions are currently refused.
    pub fn safe_mode(&self) -> Option<String> {
        lock(&self.safe_mode).clone()
    }

    // ---------- spawn / queue ----------

    /// Store, queue and (capacity permitting) start a new session. Every refusal is logged at
    /// `error` with its full cause chain; a start that fails after the session was stored is
    /// logged too and kept for [`Self::take_start_failure`].
    pub async fn spawn(&self, r: SpawnRequest) -> Result<SessionId, OrchError> {
        let repo = r.repo.as_ref().map(|s| s.to_string());
        let location = r.location.map(|l| l.as_str());
        let dir = r.dir.as_ref().map(|d| d.display().to_string());
        tracing::debug!(?repo, ?location, ?dir, profile = ?r.profile, "new session requested");
        let res = self.spawn_checked(r).await;
        match &res {
            Ok(id) => tracing::debug!(%id, ?repo, "new session stored"),
            Err(e) => tracing::error!(
                ?repo,
                ?location,
                ?dir,
                "new session refused: {}",
                error_chain(e)
            ),
        }
        res
    }

    /// Why session `id` could not be started, if it failed right away (each failure is
    /// returned once). The GUI shows this instead of a bare "failed".
    pub fn take_start_failure(&self, id: &SessionId) -> Option<String> {
        lock(&self.start_failures).remove(id)
    }

    async fn spawn_checked(&self, r: SpawnRequest) -> Result<SessionId, OrchError> {
        // Safe mode (invalid config): nothing new starts, whatever asks for it.
        if let Some(reason) = self.safe_mode() {
            return Err(OrchError::SafeMode(reason));
        }
        // The task may carry untrusted text (a workflow can template a PR body into it) and
        // it is typed into the session's terminal: a control character would be a keystroke.
        // Refused before anything is stored or started.
        if !prompt_text_ok(&r.task) || r.title.as_deref().is_some_and(|t| !prompt_text_ok(t)) {
            return Err(OrchError::Denied("control character in task or title"));
        }
        // Start-up recovery first: it must never see a row of this run as an orphan.
        self.wait_recovered().await?;
        let cfg = &self.cfg();
        let parent_row = match &r.parent {
            Some(p) => Some(self.d.db.get_session(p)?),
            None => None,
        };
        let parent_profile = parent_row.as_ref().map(|p| p.profile.clone());
        let profile_name = match (&r.profile, parent_profile) {
            (Some(a), Some(b)) if *a != b => {
                return Err(ConfigError::invalid(
                    "profile",
                    format!("a child runs under its parent's profile {b:?}, not {a:?}"),
                )
                .into());
            }
            (_, Some(b)) => b,
            (Some(a), None) => a.clone(),
            (None, None) => self.active_profile(),
        };
        let profile = neil_core::config::profile(cfg, &profile_name)
            .ok_or_else(|| ConfigError::invalid("profile", format!("unknown {profile_name:?}")))?;
        if let Some(s) = &r.repo
            && !profile.allows_repo(s.as_str())
        {
            return Err(ConfigError::invalid(
                "repo",
                format!("{s} is not allowed for profile {profile_name:?}"),
            )
            .into());
        }
        let repo_env = r
            .repo
            .as_ref()
            .and_then(|s| cfg.repos.iter().find(|x| &x.slug == s))
            .and_then(|x| x.environment.clone());
        let env: EnvId = match (&r.env, repo_env) {
            (Some(e), _) => e.clone(),
            (None, Some(e)) => e.parse()?,
            (None, None) => profile.default_environment(cfg).parse()?,
        };
        if !profile.allows_env(env.as_str()) {
            return Err(ConfigError::invalid(
                "environment",
                format!("{env} is not allowed for profile {profile_name:?}"),
            )
            .into());
        }
        let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
        let location = r
            .location
            .or_else(|| parent_row.as_ref().and_then(|p| p.location.parse().ok()))
            .unwrap_or_else(|| profile.default_location());
        let agent = r
            .agent
            .or_else(|| parent_row.as_ref().and_then(|p| p.agent.parse().ok()))
            .unwrap_or_else(|| profile.default_agent());
        if location == neil_core::Location::Cloud && !agent.supports_cloud() {
            return Err(ConfigError::invalid(
                "agent",
                format!("{agent} runs local sessions only (use --local)"),
            )
            .into());
        }
        let mut roots = neil_core::local::local_roots(&profile.work_dirs, home.as_deref());
        roots.extend(r.extra_root.clone());
        if let Some(sp) = &r.session_profile {
            roots.extend(sp.extra_roots.iter().cloned());
            let data = neil_core::config::expand_home(&cfg.global.data_dir, home.as_deref());
            roots.push(neil_core::session_profile::scratch_root(&data));
        }
        let parent_dir = parent_row
            .as_ref()
            .and_then(|p| p.work_dir.as_ref().map(std::path::PathBuf::from));
        // A chosen repository runs in its checkout (`claude --cloud` infers the repository
        // from its working directory, and has no flag to name one).
        let repo_dir = match (&r.dir, &r.repo) {
            (None, Some(slug)) => self.repo_checkout(slug, &profile.work_dirs, home.as_deref()),
            _ => None,
        };
        let requested = match location {
            neil_core::Location::Cloud => {
                if let (None, None, Some(slug)) = (&r.dir, &repo_dir, &r.repo) {
                    return Err(ConfigError::invalid(
                        "repo",
                        no_checkout_message(
                            slug,
                            &home.as_deref().map_or_else(Vec::new, |h| {
                                neil_core::onboard::pick::checkout_search_dirs(
                                    &neil_core::onboard::SystemProbe,
                                    &profile.work_dirs,
                                    h,
                                )
                            }),
                        ),
                    )
                    .into());
                }
                r.dir.clone().or(repo_dir).or(parent_dir)
            }
            neil_core::Location::Local => Some(
                r.dir
                    .clone()
                    .or(repo_dir)
                    .or(parent_dir)
                    .or_else(|| profile.work_dir(home.as_deref()))
                    .ok_or_else(|| {
                        ConfigError::invalid(
                            "dir",
                            "a local session needs a working directory (--dir or the profile's work_dirs)",
                        )
                    })?,
            ),
        };
        let work_dir = requested
            .map(|req| neil_core::local::resolve_local_dir(&req, &roots, home.as_deref()))
            .transpose()
            .map_err(|m| ConfigError::invalid("dir", m))?;
        // The checkout search only returns git checkouts; a folder named by hand (`--dir`,
        // `[[repos]] path`) is checked here.
        let by_hand = r.dir.is_some()
            || r.repo
                .as_ref()
                .is_some_and(|s| cfg.repos.iter().any(|x| &x.slug == s && x.path.is_some()));
        if location == neil_core::Location::Cloud && by_hand {
            cloud_cwd_ok(work_dir.as_deref(), r.repo.as_ref())?;
        }
        let add_dirs: Vec<String> =
            if location == neil_core::Location::Local && agent == neil_core::Agent::Claude {
                (r.add_dirs.iter())
                    .map(|d| neil_core::local::resolve_local_dir(d, &roots, home.as_deref()))
                    .map(|d| d.map(|d| d.to_string_lossy().into_owned()))
                    .collect::<Result<_, _>>()
                    .map_err(|m| ConfigError::invalid("add_dir", m))?
            } else {
                vec![]
            };
        let cwd = work_dir
            .clone()
            .or_else(|| profile.work_dir(home.as_deref()));
        tracing::debug!(
            location = location.as_str(),
            agent = agent.as_str(),
            cwd = ?cwd.as_ref().map(|d| d.display().to_string()),
            "new session resolved"
        );
        let cloud_env_id = neil_core::config::environment(cfg, env.as_str())
            .map(|e| e.cloud_env_id.clone())
            .ok_or_else(|| ConfigError::invalid("environment", format!("unknown {env}")))?;
        let prompt = compile_prompt(&PromptInput {
            cfg,
            env: &env,
            repo: r.repo.as_ref(),
            task: &r.task,
            parent: r.parent.as_ref(),
        })?;
        if !prompt_text_ok(&prompt.text) {
            return Err(OrchError::Denied("control character in prompt"));
        }
        let id = SessionId::new();
        let now = self.d.clock.now();
        self.d.db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: r.parent.clone(),
            env_id: env.to_string(),
            repo: r.repo.as_ref().map(|s| s.to_string()),
            // redact the whole text before truncating so a cut can't hide a secret from the patterns
            title: match &r.title {
                Some(t) => self.d.redactor.redact(t),
                None => self.d.redactor.redact(&r.task).chars().take(40).collect(),
            },
            status: SessionStatus::Queued,
            state: "pending".into(),
            light: self.rules().states.light_of("pending"),
            pid: None,
            cloud_session_id: None,
            prompt_sha: hex::encode(Sha256::digest(prompt.text.as_bytes())),
            created_at: now,
            updated_at: now,
            archived_at: None,
            profile: profile_name.clone(),
            location: location.as_str().into(),
            work_dir: work_dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
            agent: agent.as_str().into(),
        })?;
        // The branch a local session starts on: a resume puts its folder back on it
        // (`branch_here`). Read off the async threads.
        if location == neil_core::Location::Local
            && let Some(d) = work_dir.clone()
            && let Ok(Some(b)) =
                tokio::task::spawn_blocking(move || crate::branch_here::current_branch(&d)).await
        {
            self.emit(&id, "session.branch", json!({ "branch": b }))
                .await;
        }
        // A local claude gets this session's id (a UUID) so `claude --resume` can find it after
        // a restart of Neil.
        let mut extra = neil_backend::LaunchExtras::default();
        if location == neil_core::Location::Local && agent == neil_core::Agent::Claude {
            extra.args = vec!["--session-id".into(), id.to_string()];
            extra.hooks = self.hook_layer();
            // Allow rules the person accepted for this exact directory (improve PLAN 12.3);
            // they reach claude only through the hook layer's settings file.
            if let Some(d) = work_dir.as_ref().and_then(|d| d.to_str()) {
                extra.allow = neil_core::config::allow::rules_for(&cfg.allow_rules, d);
            }
            self.d.db.set_resume_claude_id(&id, id.as_str())?;
            let model = r.model.as_deref().map(str::trim).filter(|m| !m.is_empty());
            if let Some(sp) = &r.session_profile {
                let append = (sp.append_system_prompt.as_deref()).filter(|t| !t.trim().is_empty());
                extra.args.extend(append_args(append));
                // repeated by `claude --resume`; also marks the session as loose
                let mode = sp.permission_mode.map(|m| m.as_arg());
                self.d.db.set_resume_profile(&id, &sp.name, append, mode)?;
            }
            extra.args.extend(launch_args(model, &r.allowed_tools));
            if model.is_some() || !r.allowed_tools.is_empty() {
                // repeated by `claude --resume` after a restart
                self.d.db.set_resume_launch(&id, model, &r.allowed_tools)?;
            }
            if !add_dirs.is_empty() {
                extra.args.extend(add_dir_args(&add_dirs));
                self.d.db.set_resume_add_dirs(&id, &add_dirs)?;
            }
        }
        if location == neil_core::Location::Local {
            extra.keep = self.keep_layer();
        }
        let unattended = r.unattended;
        let spec = (
            id.clone(),
            SpawnSpec {
                session_id: id.clone(),
                env,
                cloud_env_id,
                // A local session with no task starts interactive (a quick session).
                prompt: if location == neil_core::Location::Local && r.task.trim().is_empty() {
                    String::new()
                } else {
                    prompt.text
                },
                cwd,
                size: PtySize {
                    rows: 40,
                    cols: 120,
                },
                agent_bin: profile.agent_bin(cfg, agent).to_string(),
                agent,
                profile_env: profile.launch_env(home.as_deref()),
                profile: profile_name,
                extra,
                location,
                permission_mode: (r.session_profile.as_ref())
                    .and_then(|sp| sp.permission_mode)
                    .filter(|_| location == neil_core::Location::Local)
                    .unwrap_or_else(|| profile.permission_mode()),
                granted_env: profile.local_env.clone(),
            },
        );
        if unattended {
            lock(&self.queue).push_unattended(spec.0, spec.1);
        } else {
            lock(&self.queue).push(spec.0, spec.1);
        }
        self.start_ready().await;
        Ok(id)
    }

    /// Install the check that runs before queued work starts. A `Wait` leaves the session
    /// queued; it is looked at again on every start pass and `tick`. Never sleeps.
    /// Session `id` waits in Neil's queue for a free slot.
    pub fn is_queued(&self, id: &SessionId) -> bool {
        lock(&self.queue).contains(id)
    }

    pub fn set_queue_gate(&self, g: Arc<QueueGateFn>) {
        *lock(&self.queue_gate) = Some(g);
    }

    /// Profiles whose queued work may not start now: `(hard, soft)`. Hard: a limit is
    /// reached, nothing of the profile starts. Soft: the forecast holds (`why` is
    /// [`crate::queue::WHY_FORECAST`]); it holds only starts nobody typed.
    fn blocked_profiles(&self) -> (Vec<String>, Vec<String>) {
        let Some(g) = lock(&self.queue_gate).clone() else {
            return (vec![], vec![]);
        };
        let (cfg, now) = (self.cfg(), self.d.clock.now());
        let profiles = lock(&self.queue).profiles();
        let (mut hard, mut soft) = (vec![], vec![]);
        for p in profiles {
            let key = format!("queue.hold.{p}");
            match g(&cfg, &p, now) {
                QueueGate::Go => {
                    // clear a stored hold once (empty value = none)
                    if self
                        .d
                        .db
                        .ui_kv_get(&key)
                        .ok()
                        .flatten()
                        .is_some_and(|v| !v.is_empty())
                    {
                        self.d.db.track(self.d.db.ui_kv_set(&key, "")).ok();
                    }
                }
                QueueGate::Wait { until, why } => {
                    tracing::debug!(profile = %p, ?until, %why, "queued work waits");
                    // persist `until` (epoch s) so a restart and the UI can show it
                    if let Some(u) = until {
                        let v = u.to_string();
                        if self.d.db.ui_kv_get(&key).ok().flatten().as_deref() != Some(&v) {
                            self.d.db.track(self.d.db.ui_kv_set(&key, &v)).ok();
                        }
                    }
                    if why == crate::queue::WHY_FORECAST {
                        soft.push(p);
                    } else {
                        hard.push(p);
                    }
                }
            }
        }
        (hard, soft)
    }

    async fn start_ready(&self) {
        let max = self.cfg().global.max_concurrent_sessions as usize;
        if admit(lock(&self.live).len(), max) == 0 || lock(&self.queue).is_empty() {
            return;
        }
        let (hard, soft) = self.blocked_profiles();
        loop {
            if admit(lock(&self.live).len(), max) == 0 {
                break;
            }
            let Some((id, spec)) = lock(&self.queue).pop_startable(&hard, &soft) else {
                break;
            };
            self.start_one(id, spec).await;
        }
    }

    pub(crate) async fn start_ready_now(&self) {
        self.start_ready().await;
    }

    /// Starts queued session `id` now, past `max_concurrent_sessions`: only for a start the
    /// person asked for by name (a local session alongside a cloud one). Every other
    /// queued session keeps its place and the limit.
    pub(crate) async fn start_now(&self, id: &SessionId) {
        let spec = lock(&self.queue).take(id);
        if let Some(spec) = spec {
            self.start_one(id.clone(), spec).await;
        }
    }

    async fn start_one(&self, id: SessionId, spec: SpawnSpec) {
        use SessionStatus::*;
        if self
            .dbw(&id, self.d.db.update_status(&id, Queued, Spawning))
            .is_none()
        {
            return; // terminated/archived while queued
        }
        let size = spec.size;
        let local = spec.location == neil_core::Location::Local;
        let csid_ignore = neil_core::claude_ai::find_session_ids(&spec.prompt);
        let agent = spec.agent;
        let cloud = spec.location == neil_core::Location::Cloud;
        let hook_nonce = spec.extra.hooks.as_ref().map(|h| h.nonce.to_string());
        if local && agent == neil_core::Agent::Claude {
            self.queue_version_check(&id, &spec.agent_bin);
        }
        let mut spec = spec;
        let watch = (local
            && !matches!(agent, neil_core::Agent::Claude | neil_core::Agent::Opencode))
        .then(|| neil_core::agents::spec(&self.cfg(), agent).map(|a| a.usage))
        .flatten()
        .filter(|u| u.reads_files())
        .map(|u| (u, spec.cwd.clone(), spec.profile_env.clone()));
        // A table agent (codex, gemini, aider, `[[agent]]`) starts with the table's argv,
        // unless a resume already set its own.
        if !matches!(agent, neil_core::Agent::Claude | neil_core::Agent::Opencode)
            && spec.extra.agent.is_none()
        {
            spec.extra.agent =
                neil_core::agents::spec(&self.cfg(), agent).map(|a| neil_backend::AgentLaunch {
                    args: a.args,
                    prompt: a.prompt,
                });
        }
        match self.d.backend.spawn(spec).await {
            Ok(sp) => {
                self.dbw(&id, self.d.db.set_pid(&id, Some(sp.pid)));
                if local {
                    let start = (lock(&self.probe).clone())(sp.pid);
                    self.dbw(&id, self.d.db.set_resume_proc(&id, sp.pid, start));
                }
                self.dbw(&id, self.d.db.update_status(&id, Spawning, Running));
                let pid = sp.pid;
                self.go_live(&id, sp, agent, size, hook_nonce, csid_ignore, cloud);
                if let Some((kind, cwd, penv)) = &watch {
                    self.watch_agent_id(&id, *kind, cwd.as_deref(), penv);
                }
                self.emit(&id, "session.spawned", json!({"pid": pid})).await;
                // Warn once per run: Neil cannot set or check opencode's permissions.
                if agent == neil_core::Agent::Opencode
                    && !OPENCODE_WARNED.swap(true, std::sync::atomic::Ordering::Relaxed)
                {
                    self.emit(
                        &id,
                        "session.warning",
                        json!({"message": neil_core::local::OPENCODE_PERMISSION_WARNING}),
                    )
                    .await;
                }
            }
            Err(e) => {
                let why = error_chain(&e);
                tracing::error!(%id, ?agent, "session could not start: {why}");
                self.dbw(&id, self.d.db.update_status(&id, Spawning, Failed));
                {
                    let mut f = lock(&self.start_failures);
                    // Only the GUI reads these; keep the map small for callers that never do.
                    if f.len() >= 64 {
                        f.clear();
                    }
                    f.insert(id.clone(), why.clone());
                }
                self.emit(&id, "session.failed", json!({"error": why}))
                    .await;
            }
        }
    }

    /// A started (or re-attached) program becomes a live session here: its screen, its
    /// output queue, its exit. Wakes the output pump.
    #[allow(clippy::too_many_arguments)]
    fn go_live(
        &self,
        id: &SessionId,
        sp: neil_backend::SpawnedSession,
        agent: neil_core::Agent,
        size: PtySize,
        hook_nonce: Option<String>,
        csid_ignore: Vec<String>,
        cloud: bool,
    ) {
        lock(&self.live).insert(
            id.clone(),
            Live {
                agent,
                vt: Arc::new(Mutex::new(neil_vt::new_engine(Size {
                    rows: size.rows,
                    cols: size.cols,
                }))),
                out: Arc::new(Mutex::new(Out::new(sp.output))),
                shown: Arc::default(),
                quiet: Arc::default(),
                wake: self.out_seen.clone(),
                hook_nonce,
                exit: Some(sp.exit),
                pid: sp.pid,
                watch: WatchState::default(),
                active: false,
                ack_fp: None,
                terminating: false,
                csid_known: false,
                csid_ignore,
                cloud,
                csid_pending: None,
                pr_seen: self.recorded_pr_urls(id),
                pr_pending: vec![],
            },
        );
        if let Some(t) = self.pump_thread.get() {
            t.unpark();
        }
    }

    // ---------- events / rules / notify ----------

    fn facts(&self, row: &SessionRow) -> SessionFacts {
        SessionFacts {
            id: row.id.clone(),
            repo: row.repo.clone(),
            status: row.status.as_str().into(),
            state: row.state.clone(),
            light: row.light,
            age_secs: self.d.clock.now().saturating_sub(row.created_at).max(0) as u64,
            unread: self.d.db.unread_count(&row.id).unwrap_or(0),
            context: lock(&self.live)
                .get(&row.id)
                .and_then(|l| l.watch.context_usage()),
            blocked_children: 0,
        }
    }

    /// Append (redacted) → bus → state machine → attention → bridges. Failures never panic.
    pub(crate) async fn emit(&self, id: &SessionId, kind: &str, mut data: Value) {
        self.d.redactor.redact_json(&mut data);
        // What the session was asking before this event: a new ask is judged against it.
        let asked_before = ask_field(kind).and_then(|_| self.asked(id));
        let Some(ev) = self.dbw(
            id,
            self.d.db.append_event(
                &NewEvent {
                    session_id: id.clone(),
                    kind: kind.into(),
                    data,
                },
                self.d.clock.now(),
            ),
        ) else {
            return;
        };
        self.d.bus.publish(ev.clone());
        let Ok(mut row) = self.d.db.get_session(id) else {
            return;
        };
        let rules = self.rules();
        let Ok(t) = rules.states.step(&row.state, &ev, &self.facts(&row)) else {
            return;
        };
        // A new, different ask while the session already waits for the person changes no
        // state, but they must hear of it: the attention rules run again (once per event).
        let second_ask = t.to == row.state
            && asked_before.is_some_and(|before| {
                ask_field(kind)
                    .and_then(|f| ev.data.get(f))
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .is_some_and(|q| !q.is_empty() && q != before)
            });
        if t.to == row.state && !second_ask {
            return;
        }
        if !second_ask {
            let light = rules.states.light_of(&t.to);
            if self
                .dbw(id, self.d.db.set_rule_state(id, &t.to, light))
                .is_none()
            {
                return;
            }
            row.state = t.to;
            row.light = light;
        }
        let hits = self
            .d
            .rules
            .attention(&self.facts(&row))
            .unwrap_or_default();
        for h in hits {
            if h.notify.is_empty()
                || !lock(&self.notified).insert((id.clone(), h.name.clone(), ev.id))
            {
                continue;
            }
            self.notify(&row, &h.name, &h.notify).await;
        }
    }

    /// Announce an arrival (a new ask or a stuck item). Every bridge, the desktop toast
    /// included, gets the title and the state word only: never question, option, command
    /// or last-message text (I10, stage-spec §16, §18).
    async fn notify(&self, row: &SessionRow, what: &str, targets: &[String]) {
        // A session the current config hides (profile scope) does not notify.
        if !self
            .scope()
            .visible_at(&row.profile, &row.location, row.repo.as_deref())
        {
            return;
        }
        // What the remote human sees is this moment's screen; replies are checked against it.
        let guard = self.issue_guard(&row.id);
        let m = Outbound {
            session_id: row.id.clone(),
            title: row.title.clone(),
            text: self.d.redactor.redact(&format!("{what}: {}", row.state)),
            light: row.light,
            thread: None,
            repo: row.repo.as_ref().map(ToString::to_string),
            // The person's stored mute mark: persistent, per session.
            muted: self.d.db.get_overlay(&row.id).is_ok_and(|o| o.muted),
        };
        let cfg = self.cfg();
        let profile = neil_core::config::profile(&cfg, &row.profile);
        for b in &self.d.bridges {
            if !targets.iter().any(|t| t == b.name()) {
                continue;
            }
            // A profile's notifications only go over the bridges it allows; an unknown
            // profile (removed from config) gets none.
            if !profile.as_ref().is_some_and(|p| p.allows_bridge(b.name())) {
                continue;
            }
            // Bounded: a bridge that does not answer must not hold up the tick.
            let sent = tokio::time::timeout(BRIDGE_TIMEOUT, b.notify(&m))
                .await
                .unwrap_or_else(|_| Err(neil_bridge::BridgeError::Transport("timed out".into())));
            // trace: bridge + rule name only, never the text
            let kind = if sent.is_ok() {
                "notify.sent"
            } else {
                "notify.failed"
            };
            self.record(&row.id, kind, json!({"bridge": b.name(), "reason": what}));
            if let Ok(Some(ext)) = sent {
                let t = self.d.db.upsert_thread(&ThreadRow {
                    session_id: row.id.clone(),
                    bridge: b.name().into(),
                    external_id: ext.clone(),
                    unread: 1,
                    updated_at: self.d.clock.now(),
                });
                self.dbw(&row.id, t);
                lock(&self.threads).insert((b.name().into(), ext), (row.id.clone(), guard.clone()));
            }
        }
    }

    /// What the session waits on, whole and trimmed, as its last `vt.decision` /
    /// `vt.blocked` recorded it; `None` when that was answered or cleared since.
    fn asked(&self, id: &SessionId) -> Option<String> {
        let last = self.scan(id)?.question?;
        let q = last.data.get(ask_field(&last.kind)?)?.as_str()?.trim();
        Some(q.to_string())
    }

    /// Storage faults (locked, read-only, full, io, corrupt) seen on this database's
    /// tracked writes since start.
    pub fn storage_errors(&self) -> u64 {
        self.d.db.write_errors()
    }

    /// A write whose failure must not stop the caller: a storage fault is counted and, the
    /// first time for its kind, raised as `storage.degraded` on the bus (it cannot be
    /// stored: `id` is 0) and in the log. `None` when the write failed.
    pub(crate) fn dbw<T>(&self, id: &SessionId, r: neil_storage::Result<T>) -> Option<T> {
        let r = self.d.db.track(r);
        if let Some((fault, msg)) = self.d.db.take_new_fault() {
            tracing::error!(reason = fault.as_str(), "storage degraded: {msg}");
            let mut data = json!({
                "reason": fault.as_str(),
                "error": msg,
                "errors": self.storage_errors(),
            });
            self.d.redactor.redact_json(&mut data);
            self.d.bus.publish(Event {
                id: 0,
                session_id: id.clone(),
                ts: time::OffsetDateTime::from_unix_timestamp(self.d.clock.now())
                    .unwrap_or(time::OffsetDateTime::UNIX_EPOCH),
                kind: "storage.degraded".into(),
                data,
            });
        }
        r.ok()
    }

    /// Log-only event (redacted, appended, published) that bypasses the state machine.
    fn record(&self, id: &SessionId, kind: &str, mut data: Value) {
        self.d.redactor.redact_json(&mut data);
        let ev = self.d.db.append_event(
            &NewEvent {
                session_id: id.clone(),
                kind: kind.into(),
                data,
            },
            self.d.clock.now(),
        );
        if let Some(ev) = self.dbw(id, ev) {
            self.d.bus.publish(ev);
        }
    }

    // ---------- guarded input ----------

    /// A guard for what the session's terminal shows right now. The decision fingerprint is
    /// taken from the screen at this moment (not from the last watchdog tick) and is `None`
    /// when there is no prompt or the prompt on screen was already answered.
    /// `None` also while received output is not yet on the screen (it would be stale).
    pub fn issue_guard(&self, id: &SessionId) -> Option<PtyGuard> {
        self.issue_guard_with_question(id).ok().map(|(g, _)| g)
    }

    /// [`Self::issue_guard`] plus the question of the pending prompt, read from the same
    /// screen the guard is bound to (under the same lock), extracted and redacted exactly as
    /// the `vt.decision` event records it. `None` when there is no unanswered prompt. A
    /// caller that decided what to answer from a recorded question compares it with this one
    /// before answering with the guard (a newer prompt may be on screen), and the
    /// [`AskedPrompt::dialog`] it saw then with this one (same question, other command).
    /// `Stale` while received output is not yet on the screen.
    pub fn issue_guard_with_question(
        &self,
        id: &SessionId,
    ) -> Result<(PtyGuard, Option<AskedPrompt>), OrchError> {
        // The live part first: a session that is not hosted here reads no row.
        self.settled(id)?;
        lock(&self.live).get(id).ok_or(OrchError::NotRunning)?;
        let state = self.d.db.get_session(id)?.state;
        self.guard_in(id, state)
    }

    /// [`Self::issue_guard`] with the rule `state` the caller already holds (the board's
    /// view of the session), so no store read happens: for the UI loop thread (plan H3).
    /// The send checks the guard against the store again, so a stale `state` is refused
    /// there, never sent.
    pub fn issue_guard_as(&self, id: &SessionId, state: &str) -> Option<PtyGuard> {
        self.settled(id).ok()?;
        self.guard_in(id, state.to_string()).ok().map(|(g, _)| g)
    }

    fn guard_in(
        &self,
        id: &SessionId,
        state: String,
    ) -> Result<(PtyGuard, Option<AskedPrompt>), OrchError> {
        let (pid, generation, fingerprint, asked) = {
            let g = lock(&self.live);
            let l = g.get(id).ok_or(OrchError::NotRunning)?;
            let vt = lock(&l.vt);
            let p = probe_for(l.agent, &**vt, &self.pats);
            let d = p.decision.as_ref().filter(|d| l.ack_fp != Some(d.fp));
            let asked = d.map(|d| AskedPrompt {
                question: self.decision_question(&vt.screen_text()),
                dialog: d.dialog,
            });
            (l.pid, vt.generation(), d.map(|_| p.fingerprint), asked)
        };
        let g = PtyGuard {
            session_id: id.clone(),
            pid,
            state,
            generation,
            fingerprint,
            issued_at: Instant::now(),
        };
        Ok((g, asked))
    }

    /// Feeds what a guarded input may (bounded) and refuses when received output is still
    /// not on the screen: the screen would be judged stale (a flood hides a newer prompt).
    fn settled(&self, id: &SessionId) -> Result<(), OrchError> {
        let p = lock(&self.live).get(id).map(Live::pump_handle);
        match p {
            Some(p) if !p.settle() => Err(GuardError::Stale("output pending".into()).into()),
            _ => Ok(()),
        }
    }

    /// What a prompt on `screen` asks (the probe line of a menu is only its cursor row).
    /// Redacted before the question is cut to length, so a secret can never survive as a
    /// fragment at the cut, and again as `emit` does for the recorded event.
    fn decision_question(&self, screen: &str) -> String {
        let screen = self.d.redactor.redact(screen);
        let q = decision::extract(&screen)
            .map(|a| a.question)
            .unwrap_or_default();
        self.d.redactor.redact(&q)
    }

    pub(crate) fn allow(&self, via: Surface, v: Verb) -> Result<(), OrchError> {
        if self.settings().gate.allow(via, v) {
            Ok(())
        } else {
            Err(OrchError::Denied("gate"))
        }
    }

    fn guard(&self, g: &PtyGuard) -> Result<(), OrchError> {
        self.settled(&g.session_id)?; // generation must reflect everything received so far
        Ok(check_guard(g, self, GUARD_MAX_AGE)?)
    }

    /// Suggested allow rules (improve PLAN 12.2; read API for the Stage surface, 12.4):
    /// exact read-only commands the person answered yes to in enough sessions and days, not
    /// yet in the config. Reads the event log on the blocking pool; empty on any error or
    /// with `allow_rules.suggest = false`.
    pub async fn allow_suggestions(&self) -> Vec<crate::allow::AllowSuggestion> {
        let cfg = self.cfg();
        if !cfg.allow_rules.suggest {
            return vec![];
        }
        let db = self.d.db.clone();
        tokio::task::spawn_blocking(move || {
            db.recent_events(&["user.answered"], crate::allow::MAX_EVENTS)
                .map(|ev| crate::allow::suggest(&ev, &cfg.allow_rules))
                .unwrap_or_default()
        })
        .await
        .unwrap_or_default()
    }

    /// Accepts (`accept = true`) or revokes an allow rule in the user config at `path`
    /// (improve PLAN 12.4 calls this; one key each). Runs on the blocking pool; the config
    /// reload applies it to sessions started afterwards. Refuses a rule the deny-list or the
    /// read-only check refuses.
    pub async fn set_allow_rule(
        path: std::path::PathBuf,
        rule: neil_core::config::AllowRule,
        accept: bool,
    ) -> Result<(), String> {
        tokio::task::spawn_blocking(move || {
            neil_core::config::allow::edit_file(&path, &rule, accept)
        })
        .await
        .map_err(|e| e.to_string())?
    }

    pub async fn answer(&self, g: PtyGuard, a: Answer, via: Surface) -> Result<(), OrchError> {
        self.allow(via, Verb::Answer)?;
        self.guard(&g)?;
        let ask: Option<String>;
        {
            // One lock for everything the answer depends on: all output received so far is
            // on the screen, the screen is the one the guard was issued for, it shows a
            // prompt, and that prompt has not been answered yet. The watchdog's last tick
            // is deliberately not trusted here (it can be seconds old).
            self.settled(&g.session_id)?;
            let mut live = lock(&self.live);
            let l = live.get_mut(&g.session_id).ok_or(OrchError::NotRunning)?;
            let vt = lock(&l.vt);
            if vt.generation() != g.generation {
                return Err(GuardError::Stale("screen changed".into()).into());
            }
            let p = probe_for(l.agent, &**vt, &self.pats);
            // "Already answered" is about the prompt's own rows: the status line below it
            // may tick (41% → 42% context) without making it a new prompt.
            let Some(prompt) = p.decision.as_ref().filter(|d| l.ack_fp != Some(d.fp)) else {
                return Err(OrchError::NoDecision);
            };
            if g.fingerprint != Some(p.fingerprint) {
                return Err(GuardError::Stale("decision changed".into()).into());
            }
            // `y` / `n` are only typed into a yes / no line. In a menu `n` is not "no" (and
            // the Enter after it confirms the highlighted option); a free-text question
            // takes a line, not a letter. Enter stays allowed for every pending prompt.
            if matches!(a, Answer::Yes | Answer::No) && prompt.kind != DecisionKind::YesNo {
                return Err(OrchError::Denied("yes / no only answers a yes / no prompt"));
            }
            // Enter confirms the highlighted menu row, which the session chose and a remote
            // person never saw: away from the local window only a yes / no line takes it.
            if a == Answer::Enter && via != Surface::Local && prompt.kind != DecisionKind::YesNo {
                return Err(OrchError::Denied(
                    "Enter only answers a yes / no prompt remotely",
                ));
            }
            if let Answer::Option(n) = a {
                // A digit is only typed into a numbered menu that is unmistakably the
                // active prompt and offers that number, and only from the local window.
                if via != Surface::Local {
                    return Err(OrchError::Denied("numbered answers are local only"));
                }
                let numbered = matches!(prompt.kind, DecisionKind::Numbered(_));
                let offered = decision::extract_vt(&**vt).is_some_and(|d| d.has_option(n.get()));
                if !numbered || !offered {
                    return Err(OrchError::Denied("no such option on screen"));
                }
            }
            // The person said yes to a Bash permission ask: its exact command, for the
            // allow-rule counter (improve PLAN 12.2). Read from this same screen.
            ask = (self.cfg().allow_rules.suggest
                && l.agent == neil_core::Agent::Claude
                && decision::extract_vt(&**vt).is_some_and(|d| crate::allow::is_plain_yes(a, &d)))
            .then(|| crate::allow::bash_ask(&vt.screen_text()))
            .flatten()
            .filter(|c| crate::allow::recordable(c) && self.d.redactor.redact(c) == *c);
            let answered = prompt.fp;
            drop(vt);
            l.ack_fp = Some(answered);
        }
        self.d.backend.send_input(&g.session_id, a.bytes()).await?;
        let mut data = json!({"via": format!("{via:?}"), "answer": a.name()});
        if let Some(command) = ask
            && let Ok(row) = self.d.db.get_session(&g.session_id)
            && row.location == neil_core::Location::Local.as_str()
            && let Some(cwd) = row.work_dir
        {
            data["allow_ask"] = json!({"cwd": cwd, "command": command});
        }
        self.emit(&g.session_id, "user.answered", data).await;
        Ok(())
    }

    /// A free-text line. Same single-lock re-probe as [`Self::answer`]: the screen is the one
    /// the guard was issued for, and a pending prompt must be a free-text question the guard
    /// was bound to and not answered yet (it is answered by this line). From the local window
    /// only, a line may also go to a session that shows no prompt at all (typing into its
    /// input). From any other surface a pending free-text question is required, and a line
    /// that a menu, a yes / no prompt or the agent's input would read as a choice or a command
    /// (a lone digit, `y`, `n`, or a leading `!` / `/`) is refused.
    pub async fn send_line(&self, g: PtyGuard, line: &str, via: Surface) -> Result<(), OrchError> {
        self.allow(via, Verb::SendLine)?;
        let bytes = sanitize_line(line)?;
        if via != Surface::Local && remote_line_refused(line) {
            return Err(OrchError::Denied("line reads as a choice or a command"));
        }
        self.guard(&g)?;
        {
            self.settled(&g.session_id)?;
            let mut live = lock(&self.live);
            let l = live.get_mut(&g.session_id).ok_or(OrchError::NotRunning)?;
            let vt = lock(&l.vt);
            if vt.generation() != g.generation {
                return Err(GuardError::Stale("screen changed".into()).into());
            }
            let p = probe_for(l.agent, &**vt, &self.pats);
            match p.decision.as_ref() {
                Some(prompt) if l.ack_fp != Some(prompt.fp) => {
                    if g.fingerprint != Some(p.fingerprint) {
                        return Err(GuardError::Stale("decision changed".into()).into());
                    }
                    if prompt.kind != DecisionKind::FreeText {
                        return Err(OrchError::Denied(
                            "a line only answers a free-text question",
                        ));
                    }
                    let answered = prompt.fp;
                    drop(vt);
                    l.ack_fp = Some(answered);
                }
                // An answered prompt still on screen: wait for the session to move on.
                Some(_) => return Err(OrchError::NoDecision),
                None if via == Surface::Local && g.fingerprint.is_none() => {}
                None => return Err(OrchError::NoDecision),
            }
        }
        self.d.backend.send_input(&g.session_id, &bytes).await?;
        // only the length is recorded, never the content
        self.emit(&g.session_id, "user.line", json!({"len": line.len()}))
            .await;
        Ok(())
    }

    pub async fn compact(&self, g: PtyGuard) -> Result<(), OrchError> {
        self.allow(Surface::Local, Verb::Compact)?;
        self.guard(&g)?;
        {
            // `/compact` + Enter typed into a prompt would answer it (Enter confirms a menu).
            let live = lock(&self.live);
            let l = live.get(&g.session_id).ok_or(OrchError::NotRunning)?;
            if probe_for(l.agent, &**lock(&l.vt), &self.pats)
                .decision
                .is_some()
            {
                return Err(OrchError::Denied("a prompt is waiting; answer it first"));
            }
        }
        self.d
            .backend
            .send_input(&g.session_id, b"/compact\r")
            .await?;
        self.emit(&g.session_id, "user.compact", json!({})).await;
        Ok(())
    }

    /// Inbound bridge text is data: mapped to a closed set, then Gate(Remote) + the guard stored at notify time.
    pub async fn handle_inbound(&self, bridge: &str, i: Inbound) -> Result<(), OrchError> {
        let thread = match &i {
            Inbound::Answer { thread, .. }
            | Inbound::Line { thread, .. }
            | Inbound::Read { thread } => thread.clone(),
        };
        let (id, guard) = lock(&self.threads)
            .get(&(bridge.to_string(), thread))
            .cloned()
            .ok_or(OrchError::NotRunning)?;
        let notified = || guard.clone().ok_or(OrchError::NotRunning);
        match i {
            Inbound::Answer { answer, .. } => {
                let a = match answer.trim().to_lowercase().as_str() {
                    "y" | "yes" => Answer::Yes,
                    "n" | "no" => Answer::No,
                    "" | "enter" => Answer::Enter,
                    _ => return Ok(()),
                };
                self.answer(notified()?, a, Surface::Remote).await
            }
            Inbound::Line { text, .. } => self.send_line(notified()?, &text, Surface::Remote).await,
            Inbound::Read { .. } => Ok(self.d.db.mark_read(&id)?),
        }
    }

    // ---------- lifecycle ----------

    pub async fn terminate(&self, id: &SessionId) -> Result<(), OrchError> {
        self.allow(Surface::Local, Verb::Terminate)?;
        if lock(&self.queue).remove(id) {
            self.d
                .db
                .update_status(id, SessionStatus::Queued, SessionStatus::Terminated)?;
            self.emit(id, "session.terminated", json!({})).await;
            return Ok(());
        }
        match lock(&self.live).get_mut(id) {
            Some(l) => l.terminating = true,
            None => return Err(OrchError::NotRunning),
        }
        self.d.backend.terminate(id).await?;
        Ok(())
    }

    /// Archive on a person's request (gated like every other verb).
    pub async fn archive_by(&self, id: &SessionId, via: Surface) -> Result<(), OrchError> {
        self.allow(via, Verb::Archive)?;
        self.archive(id).await
    }

    /// Undo an archive on a person's request: same gate as [`Self::archive_by`], only for an
    /// archived session, only that session (not its subtree). The session goes back to the
    /// ended status it had; nothing is spawned or typed. The event records the kind only.
    pub async fn unarchive_by(&self, id: &SessionId, via: Surface) -> Result<(), OrchError> {
        self.allow(via, Verb::Archive)?;
        let row = self.d.db.get_session(id)?;
        if row.archived_at.is_none() {
            return Err(OrchError::Denied("session is not archived"));
        }
        if row.location == neil_storage::SUB_HOST_LOCATION {
            return Err(OrchError::Denied(
                "the subscription event log is not a session",
            ));
        }
        let restore = self.status_before_archive(id);
        self.d.db.unarchive(id, restore)?;
        self.emit(id, "session.unarchived", json!({})).await;
        Ok(())
    }

    /// [`Self::unarchive_by`] for `id` and every archived session below it (the inverse of
    /// [`Self::archive_by`], which archives the whole subtree). Same gate; `id` itself must be
    /// archived. Each session goes back to the ended status it had, through the same
    /// compare-and-set as `unarchive_by` (a row unarchived meanwhile is skipped, not an
    /// error); descendants that are not archived are left alone. Nothing is spawned or typed;
    /// events record the kind only. Returns the sessions brought back, root first.
    pub async fn unarchive_subtree_by(
        &self,
        id: &SessionId,
        via: Surface,
    ) -> Result<Vec<SessionId>, OrchError> {
        self.allow(via, Verb::Archive)?;
        if self.d.db.get_session(id)?.archived_at.is_none() {
            return Err(OrchError::Denied("session is not archived"));
        }
        let mut done = vec![];
        for (k, s) in subtree(&self.d.db, id).into_iter().enumerate() {
            if self.d.db.get_session(&s)?.archived_at.is_none() {
                continue;
            }
            let restore = self.status_before_archive(&s);
            match self.d.db.unarchive(&s, restore) {
                Ok(()) => {}
                // the root must succeed; a descendant raced by another unarchive is skipped
                Err(StorageError::Conflict) if k > 0 => continue,
                Err(e) => return Err(e.into()),
            }
            self.emit(&s, "session.unarchived", json!({})).await;
            done.push(s);
        }
        Ok(done)
    }

    /// From the last `session.archived` event (`from`), else from how the session ended.
    fn status_before_archive(&self, id: &SessionId) -> SessionStatus {
        use SessionStatus::*;
        let evs = self.d.db.events_since(id, 0).unwrap_or_default();
        let from = evs
            .iter()
            .rev()
            .find(|e| e.kind == "session.archived")
            .and_then(|e| e.data.get("from")?.as_str()?.parse().ok());
        if let Some(s @ (Exited | Failed | Terminated)) = from {
            return s;
        }
        let ended = evs.iter().rev().find(|e| {
            matches!(
                e.kind.as_str(),
                "session.exited" | "session.terminated" | "session.failed" | "session.lost"
            )
        });
        match ended {
            Some(e) if e.kind == "session.terminated" => Terminated,
            Some(e) if e.kind == "session.exited" && e.data.get("code") == Some(&json!(0)) => {
                Exited
            }
            _ => Failed,
        }
    }

    /// Edit the personal overlay of a session (pin / mute / snooze / note). Local window
    /// only, each kind only if `overlay.allow` lists it; it never touches the session's
    /// terminal. The note is validated and stored redacted; the event log records the kind,
    /// never the text.
    pub async fn set_overlay(
        &self,
        id: &SessionId,
        edit: OverlayEdit,
        via: Surface,
    ) -> Result<(), OrchError> {
        if via != Surface::Local {
            return Err(OrchError::Denied("overlay edits are local only"));
        }
        if !self.cfg().overlay.allow.iter().any(|a| a == edit.kind()) {
            return Err(OrchError::Denied("overlay kind not allowed by config"));
        }
        self.d.db.get_session(id)?; // unknown session → error, nothing written
        let mut row = self.d.db.get_overlay(id)?;
        let on = match &edit {
            OverlayEdit::Pin(on) => {
                row.pinned = *on;
                *on
            }
            OverlayEdit::Mute(on) => {
                row.muted = *on;
                *on
            }
            OverlayEdit::Snooze(None) => {
                row.snooze_until = None;
                false
            }
            OverlayEdit::Snooze(Some(secs)) => {
                // Judged against this process's clock, not the window's.
                if *secs == 0 {
                    return Err(GuardError::Invalid("snooze must end in the future".into()).into());
                }
                if *secs > OverlayEdit::MAX_SNOOZE_SECS {
                    return Err(GuardError::Invalid("snooze is longer than 30 days".into()).into());
                }
                row.snooze_until = Some(self.d.clock.now().saturating_add(i64::from(*secs)));
                true
            }
            OverlayEdit::Note(text) => {
                let t = text.as_deref().map(str::trim).unwrap_or_default();
                if t.chars()
                    .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
                {
                    return Err(GuardError::Invalid("control character".into()).into());
                }
                if t.chars().count() > OverlayEdit::MAX_NOTE_CHARS {
                    return Err(GuardError::Invalid("note too long".into()).into());
                }
                row.note = (!t.is_empty()).then(|| self.d.redactor.redact(t));
                row.note.is_some()
            }
        };
        self.d.db.set_overlay(&row)?;
        self.emit(id, "user.overlay", json!({"kind": edit.kind(), "on": on}))
            .await;
        Ok(())
    }

    /// Context-window usage last seen on the session's screen (read-only).
    pub fn context_usage(&self, id: &SessionId) -> Option<neil_rules::ContextUsage> {
        lock(&self.live)
            .get(id)
            .and_then(|l| l.watch.context_usage())
    }

    pub async fn archive(&self, id: &SessionId) -> Result<(), OrchError> {
        let ids = subtree(&self.d.db, id);
        let mut rows = vec![];
        for i in &ids {
            let r = self.d.db.get_session(i)?;
            if matches!(
                r.status,
                SessionStatus::Queued | SessionStatus::Spawning | SessionStatus::Running
            ) {
                return Err(OrchError::Active(i.clone()));
            }
            rows.push(r);
        }
        for r in rows.into_iter().filter(|r| r.archived_at.is_none()) {
            self.d.db.archive(&r.id, self.d.clock.now())?;
            lock(&self.scans).remove(&r.id);
            // the status it had, so an unarchive can put it back
            self.emit(
                &r.id,
                "session.archived",
                json!({"from": r.status.as_str()}),
            )
            .await;
        }
        Ok(())
    }

    pub fn vt_html(&self, id: &SessionId) -> Option<String> {
        self.vt_html_at(id, 0).map(|(html, _)| html)
    }

    /// Like [`Self::vt_html`] for the view whose last row is `back` lines above the live
    /// bottom (clamped), plus the largest useful `back`. Read-only: the terminal is never
    /// scrolled, so probes, guards and answers keep judging the live screen.
    pub fn vt_html_at(&self, id: &SessionId, back: usize) -> Option<(String, usize)> {
        let p = self.live_pump(id)?;
        if back > 0 {
            // A scrolled view is a copy of the screen and its history, rendered fresh.
            let vt = lock(&p.vt);
            if let Some((view, _)) = vt.scrollback_view(back) {
                return Some((
                    render_html_trimmed(&*view, &Default::default()),
                    vt.scrollback_len(),
                ));
            }
        }
        // The live view (every ordinary render) must not copy the screen and its history.
        Some(p.live_html())
    }

    /// Like [`Self::vt_html_at`], as cells for the GUI's terminal surface.
    pub fn vt_grid_at(
        &self,
        id: &SessionId,
        back: usize,
    ) -> Option<(Arc<neil_vt::grid::Grid>, usize)> {
        let p = self.live_pump(id)?;
        if back > 0 {
            let vt = lock(&p.vt);
            if let Some((view, _)) = vt.scrollback_view(back) {
                return Some((
                    Arc::new(neil_vt::grid::grid_trimmed(&*view)),
                    vt.scrollback_len(),
                ));
            }
        }
        Some(p.live_grid())
    }

    /// Lines of the session's terminal history (scrollback + live screen) that contain
    /// `query` (case-insensitive), newest first, as `back` offsets for [`Self::vt_html_at`] /
    /// [`Self::vt_text_at`] that show the match on the view's top row (live screen: `0`).
    /// Read-only, on frozen copies: the live screen is never scrolled. Empty when the session
    /// is not hosted here or nothing matches (see `neil_vt::search`).
    pub fn vt_search(&self, id: &SessionId, query: &str) -> Vec<usize> {
        let Some(vt) = self.live_vt(id) else {
            return vec![];
        };
        // Copy the rows out under the lock (one copy of the screen), match without it.
        let (lines, rows) = {
            let g = lock(&vt);
            (g.history_lines(), usize::from(g.size().rows))
        };
        neil_vt::search::search_lines(&lines, lines.len().saturating_sub(rows), query)
    }

    /// Plain text of the view whose last row is `back` lines above the live bottom (clamped),
    /// for copying; `back == 0` is [`Self::screen_text`]. Same stance as `screen_text` /
    /// `vt_html_at`: what the terminal pane shows, read-only, never the probe's input.
    pub fn vt_text_at(&self, id: &SessionId, back: usize) -> Option<String> {
        let vt = self.live_vt(id)?;
        Some(neil_vt::search::text_at(&**lock(&vt), back))
    }

    /// The last `n` lines of the session's history then its screen, oldest first
    /// (`neil_vt::search::tail_text`): the snapshot of a pane out of the focus fills its
    /// height with them (stage-spec §8, B50). Read-only, like [`Self::vt_text_at`].
    pub fn vt_tail(&self, id: &SessionId, n: usize) -> Option<String> {
        let vt = self.live_vt(id)?;
        Some(neil_vt::search::tail_text(&**lock(&vt), n))
    }

    /// What the repo's policy (keelstack / bosun / none) says about each GitHub action for
    /// `pr`, for display only: allowed / blocked plus a short fixed reason. Writes are still
    /// decided by the review flow and the runner when they happen.
    pub fn policy_verdicts(&self, pr: &neil_core::PrRef) -> Vec<neil_github::PolicyVerdict> {
        let cfg = self.cfg();
        neil_github::verdicts(cfg.repos.iter().find(|r| r.slug == pr.repo))
    }

    /// The session's terminal with all output received so far fed to it. The global `live`
    /// lock is held only to clone the handles.
    pub(crate) fn live_vt(&self, id: &SessionId) -> Option<Arc<Mutex<Box<dyn VtEngine>>>> {
        self.live_pump(id).map(|p| p.vt)
    }

    /// The session's pump after feeding what a UI call may ([`Pump::run_ui`]).
    pub(crate) fn live_pump(&self, id: &SessionId) -> Option<Pump> {
        let p = lock(&self.live).get(id)?.pump_handle();
        p.run_ui();
        Some(p)
    }

    /// Whether this process hosts the session's terminal (read-only).
    pub fn is_live(&self, id: &SessionId) -> bool {
        lock(&self.live).contains_key(id)
    }

    /// Plain text of the current screen (read-only; same content the terminal pane shows).
    pub fn screen_text(&self, id: &SessionId) -> Option<String> {
        let vt = self.live_vt(id)?;
        Some(lock(&vt).screen_text())
    }

    pub async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), OrchError> {
        let vt = lock(&self.live)
            .get(id)
            .ok_or(OrchError::NotRunning)?
            .vt
            .clone();
        neil_core::activity::pty_resized();
        lock(&vt).resize(Size { rows, cols });
        self.d.backend.resize(id, rows, cols).await?;
        Ok(())
    }

    /// Start-up only, before [`Self::recover`] runs in the background: every spawn, resume
    /// and cloud follow waits (async, bounded) until recovery is done.
    pub fn hold_spawns_until_recovered(&self) {
        self.recovered.send_replace(false);
    }

    /// Whether start-up recovery is done (always true when no hold was asked for).
    pub fn recovered(&self) -> bool {
        *self.recovered.borrow()
    }

    /// Waits for start-up recovery. Refused after [`RECOVER_WAIT`]: never a hang.
    pub(crate) async fn wait_recovered(&self) -> Result<(), OrchError> {
        let mut rx = self.recovered.subscribe();
        match tokio::time::timeout(RECOVER_WAIT, rx.wait_for(|done| *done)).await {
            Ok(Ok(_)) => Ok(()),
            _ => Err(OrchError::Denied("the start-up check has not finished")),
        }
    }

    /// Rows left in Queued/Spawning/Running without a live PTY (previous run died) → Failed,
    /// each marked resumable or not (with the reason). Nothing is ever signalled or killed.
    /// A session whose holder still runs is attached to again first and stays Running.
    /// Reads only the rows in a live status (one query), then opens the spawn gate.
    pub async fn recover(&self) -> Result<(), OrchError> {
        for r in self.d.db.live_status_sessions()? {
            let orphan =
                !lock(&self.live).contains_key(&r.id) && !lock(&self.queue).contains(&r.id);
            if orphan {
                // A kept session (`global.keep_sessions`) is attached to again, not lost.
                let refused = match self.held(&r).await {
                    keep::Held::Kept => continue,
                    keep::Held::Refused(why) => Some(why),
                    keep::Held::No => None,
                };
                self.d
                    .db
                    .update_status(&r.id, r.status, SessionStatus::Failed)?;
                self.dbw(&r.id, self.d.db.set_pid(&r.id, None));
                let (state, mut reason) = self.classify_lost(&r);
                if let (ResumeState::Resumable, Some(why)) = (state, refused) {
                    reason = why;
                }
                self.d.db.set_resume_state(&r.id, state, &reason)?;
                self.emit(
                    &r.id,
                    "session.lost",
                    json!({"resumable": state == ResumeState::Resumable, "reason": reason}),
                )
                .await;
            }
        }
        self.recovered.send_replace(true);
        Ok(())
    }

    // ---------- watchdog tick ----------

    /// Drains every session's received output. The global `live` lock is held only to
    /// collect the handles. `true` when some session has more output waiting.
    pub fn pump_all(&self) -> bool {
        let pumps: Vec<Pump> = lock(&self.live).values().map(Live::pump_handle).collect();
        pumps.iter().fold(false, |more, p| p.run() | more)
    }

    /// Monotonic time since this orchestrator started: what stall and idle are counted in
    /// (the wall clock steps on NTP corrections and after a suspend).
    fn mono(&self) -> Duration {
        self.d.clock.instant().saturating_duration_since(self.epoch)
    }

    /// The safety net, every `thresholds.poll_secs`: reads every session's screen, then
    /// starts queued work and archives what is due. Sessions whose output just stopped are
    /// read sooner by [`Self::probe_one`].
    pub async fn tick(&self) {
        self.probe(None).await;
        self.note_versions().await;
        self.note_teleports().await;
        self.note_agent_ids().await;
        self.start_ready().await;
        self.auto_archive().await;
    }

    /// Reads one session's screen now and reports what changed (the quiet-edge probe).
    pub async fn probe_one(&self, id: &SessionId) {
        self.probe(Some(std::slice::from_ref(id))).await;
    }

    /// Sessions whose screen is due for a read now, and when the next one is.
    fn quiet_due(&self, now: u64) -> (Vec<SessionId>, Option<u64>) {
        let (mut due, mut next) = (vec![], None::<u64>);
        for (id, l) in lock(&self.live).iter() {
            match l.quiet.due() {
                Some(t) if t <= now => due.push(id.clone()),
                Some(t) => next = Some(next.map_or(t, |n| n.min(t))),
                None => {}
            }
        }
        (due, next)
    }

    /// Probes sessions [`crate::quiet::QUIET`] after their output stopped, until `stop`.
    /// Sleeps on a notification while no session has unread output (no idle wakeups).
    async fn quiet_loop(&self, stop: &CancellationToken) {
        while !stop.is_cancelled() {
            let now = now_ms();
            let (due, next) = self.quiet_due(now);
            if !due.is_empty() {
                self.probe(Some(&due)).await;
                continue;
            }
            // New output cannot be due before one quiet window from now: with something
            // pending, sleep (at most that long) instead of waking on every chunk of a flood.
            let wait = async {
                match next {
                    Some(t) => {
                        let ms = (t - now).min(crate::quiet::QUIET.as_millis() as u64);
                        tokio::time::sleep(Duration::from_millis(ms)).await
                    }
                    None => self.out_seen.notified().await,
                }
            };
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = wait => {}
            }
        }
    }

    /// One probe pass over `only` (every live session when `None`): exits, watch events,
    /// harvested ids and links.
    async fn probe(&self, only: Option<&[SessionId]>) {
        let pass = self.probing.lock().await;
        let mono = self.mono();
        let now = mono.as_secs() as i64;
        let th = &self.cfg().thresholds;
        let mut exits = vec![];
        let mut probes = vec![];
        let mut csids = vec![];
        let mut pr_urls = vec![];
        // 1. Under the global `live` lock: only handles, state copies and exit checks, all
        //    cheap. Pumping and probing happen after it is released (blocking audit B8), so
        //    the UI's terminal calls never wait for every session to be probed.
        let mut snaps = vec![];
        {
            let mut g = lock(&self.live);
            for (id, l) in g.iter_mut() {
                if only.is_some_and(|o| !o.contains(id)) {
                    continue;
                }
                let code = match l.exit.as_mut().map(|r| r.try_recv()) {
                    Some(Ok(s)) => Some(s.code),
                    Some(Err(oneshot::error::TryRecvError::Closed)) => Some(None),
                    _ => None,
                };
                if code.is_some() {
                    l.exit = None;
                }
                snaps.push(ProbeSnap {
                    ended: code.map(|c| (c, l.terminating)),
                    id: id.clone(),
                    pump: l.pump_handle(),
                    quiet: l.quiet.clone(),
                    agent: l.agent,
                    cloud: l.cloud,
                    csid_known: l.csid_known,
                    csid_ignore: l.csid_ignore.clone(),
                    csid_pending: l.csid_pending.take(),
                    pr_pending: std::mem::take(&mut l.pr_pending),
                    ack_fp: l.ack_fp,
                    watch: l.watch.clone(),
                    active: l.active,
                });
            }
        }
        // 2. Without it.
        let mut results = vec![];
        for mut sn in snaps {
            sn.pump.run();
            if sn.quiet.take_hook() {
                self.hooks.counters.hook_read();
            }
            // Output fed after this point leaves the session due for another read.
            let mark = sn.quiet.mark();
            let vt = sn.pump.vt.clone();
            let mut found_csid = None;
            if !sn.csid_known && sn.cloud && sn.agent.screen_signals() {
                found_csid =
                    crate::csid::harvest(&**lock(&vt), &sn.csid_ignore, &mut sn.csid_pending);
            }
            // PR links the cloud session prints (its PR tracker reads them from events).
            let urls = if sn.cloud && sn.agent.screen_signals() {
                crate::pr_urls::harvest(&**lock(&vt), &mut sn.pr_pending)
            } else {
                vec![]
            };
            if let Some((code, terminating)) = sn.ended {
                // Output that arrived while the exit was being noticed: the last words.
                while sn.pump.run() {}
                // Why it stopped, in the agent's own words (e.g. a refused argument).
                let reason = (code != Some(0) && !terminating)
                    .then(|| exit_reason(&lock(&vt).screen_text()))
                    .flatten();
                exits.push((sn.id.clone(), code, terminating, reason));
                results.push(ProbeResult {
                    id: sn.id,
                    ack_before: sn.ack_fp,
                    ack: sn.ack_fp,
                    watch: sn.watch,
                    active: sn.active,
                    csid: found_csid,
                    csid_pending: sn.csid_pending,
                    pr_pending: sn.pr_pending,
                    urls,
                    events: None,
                });
                continue;
            }
            let mut p = probe_for(sn.agent, &**lock(&vt), &self.pats);
            // Before an answered prompt is masked: what the screen shows, for the hook check.
            let mut asking = p.decision.is_some();
            let mut spinner = false;
            let mut ack = sn.ack_fp;
            match (ack, &p.decision) {
                (Some(fp), Some(d)) if fp == d.fp => p.decision = None,
                _ => ack = None,
            }
            let prev = sn.watch;
            // Screen probes first: a blocking screen or a finished turn suppresses stall.
            let (mid, evs) = if sn.agent.screen_signals() {
                let ss = neil_vt::screen_state(&**lock(&vt));
                asking |= ss.blocked.is_some();
                spinner = ss.working;
                assess_screen(&prev, &ss, mono)
            } else if sn.agent.soft_wait_signal() {
                let t = now_ms();
                let quiet_for = Duration::from_millis(t - sn.quiet.last_signal(t).min(t));
                crate::watchdog::assess_maybe_waiting(&prev, lock(&vt).cursor_visible(), quiet_for)
            } else {
                (prev.clone(), vec![])
            };
            let stall_fp = stall_hash(&lock(&vt).screen_text());
            let (mut ns, more) = assess_at(&mid, &p, stall_fp, now, th);
            // Watch events first, then the screen's: a finished turn is the last word.
            let mut evs: Vec<WatchEvent> = more.into_iter().chain(evs).collect();
            sn.quiet.probed(now_ms(), mark);
            if sn.agent.soft_wait_signal() && !ns.maybe_waiting {
                // Look again when it has been quiet for long enough (never in the past).
                let t = now_ms();
                let at = sn.quiet.last_signal(t)
                    + crate::watchdog::MAYBE_WAITING_AFTER.as_millis() as u64
                    + 20;
                if at > t {
                    sn.quiet.recheck_at(at);
                }
            }
            // A permission hook with no prompt Neil can read; a session gone silent.
            let det = &self.hooks.counters;
            let det = crate::hooks::detect(&sn.quiet, &mut ns, asking, spinner, now_ms(), det);
            if det.unknown {
                evs.push(WatchEvent::UnknownScreen);
            }
            if ns.idle_since.is_some() {
                // Nothing may be printed while the input box settles: look again then.
                sn.quiet
                    .recheck_at(now_ms() + crate::watchdog::IDLE_AFTER.as_millis() as u64 + 20);
            }
            let changed = prev.stall_fp != ns.stall_fp;
            let mut active = sn.active;
            let mut out: Vec<(&str, Value)> = vec![];
            for e in evs {
                out.push(match e {
                    WatchEvent::Stall { secs } => {
                        active = false;
                        ("vt.stall", json!({"secs": secs}))
                    }
                    WatchEvent::Resumed => ("vt.resumed", json!({})),
                    WatchEvent::Decision(d) => {
                        active = false;
                        let question = self.decision_question(&lock(&vt).screen_text());
                        (
                            "vt.decision",
                            json!({"line": d.line, "kind": format!("{:?}", d.kind), "question": question}),
                        )
                    }
                    WatchEvent::DecisionCleared => ("vt.decision_cleared", json!({})),
                    WatchEvent::ContextHigh(p) => ("vt.context_high", json!({"pct": p})),
                    WatchEvent::Blocked(b) => {
                        active = false;
                        (
                            "vt.blocked",
                            json!({"kind": format!("{:?}", b.kind), "summary": b.summary}),
                        )
                    }
                    WatchEvent::BlockedCleared => ("vt.blocked_cleared", json!({})),
                    WatchEvent::Working => ("vt.working", json!({})),
                    WatchEvent::Idle { turn_done } => ("vt.idle", json!({"turn_done": turn_done})),
                    WatchEvent::MaybeWaiting => {
                        active = false;
                        ("vt.maybe_waiting", json!({}))
                    }
                    WatchEvent::UnknownScreen => {
                        active = false;
                        ("detect.unknown_screen", json!({"hook": "permission"}))
                    }
                });
            }
            out.extend(det.health.map(|h| ("detect.health", h)));
            if changed
                && ns.decision.is_none()
                && ns.blocked.is_none()
                && !ns.unknown_screen
                && !active
            {
                active = true;
                // Before the screen's events of this tick (a turn that already finished
                // stays finished).
                let at = out
                    .iter()
                    .position(|(k, _)| matches!(*k, "vt.working" | "vt.idle"))
                    .unwrap_or(out.len());
                out.insert(at, ("vt.activity", json!({})));
            }
            results.push(ProbeResult {
                id: sn.id,
                ack_before: sn.ack_fp,
                ack,
                watch: ns,
                active,
                csid: found_csid,
                csid_pending: sn.csid_pending,
                pr_pending: sn.pr_pending,
                urls,
                events: Some(out),
            });
        }
        // 3. Under the lock again: write the new state back (a session stopped meanwhile is
        //    skipped). An answer given meanwhile set its own `ack_fp`; it is kept.
        {
            let mut g = lock(&self.live);
            for r in results {
                let Some(l) = g.get_mut(&r.id) else { continue };
                if l.ack_fp == r.ack_before {
                    l.ack_fp = r.ack;
                }
                l.watch = r.watch;
                l.active = r.active;
                l.csid_pending = r.csid_pending;
                l.pr_pending = r.pr_pending;
                if let Some(c) = r.csid {
                    l.csid_known = true;
                    csids.push((r.id.clone(), c));
                }
                for url in r.urls {
                    if l.pr_seen.len() < crate::pr_urls::MAX_PER_SESSION
                        && l.pr_seen.insert(url.clone())
                    {
                        pr_urls.push((r.id.clone(), url));
                    }
                }
                if let Some(out) = r.events {
                    probes.push((r.id, out));
                }
            }
        }
        drop(pass);
        // claude.ai jump target: first id seen wins, never overwritten (storage enforces it).
        for (id, c) in csids {
            self.dbw(&id, self.d.db.set_cloud_session_id(&id, &c));
        }
        // Log-only: a link says nothing about the session's state.
        for (id, url) in pr_urls {
            self.record(&id, "session.pr_url", json!({"url": url}));
        }
        for (id, code, terminating, reason) in exits {
            self.finish(&id, code, terminating, reason).await;
        }
        for (id, evs) in probes {
            for (k, d) in evs {
                self.emit(&id, k, d).await;
            }
        }
    }

    async fn finish(
        &self,
        id: &SessionId,
        code: Option<i32>,
        terminating: bool,
        reason: Option<String>,
    ) {
        use SessionStatus::*;
        // The last screen of a cloud session's claude (create output, attach refusal).
        let cloud_screen = {
            let g = lock(&self.live);
            g.get(id)
                .filter(|l| l.cloud)
                .map(|l| lock(&l.vt).screen_text())
        };
        // A stop is checked first: claude exits 0 on the hangup that ends it.
        let st = match code {
            _ if terminating => Terminated,
            Some(0) => Exited,
            _ => Failed,
        };
        lock(&self.live).remove(id);
        self.drop_hook_settings(id);
        self.end_grants(id, "session ended").await;
        self.dbw(id, self.d.db.update_status(id, Running, st));
        self.dbw(id, self.d.db.set_pid(id, None));
        let mut data = json!({"code": code});
        if let Some(r) = reason {
            data["reason"] = json!(r);
        }
        self.emit(id, "session.exited", data).await;
        self.archive_gate.exited();
        if let Some(screen) = cloud_screen
            && self.after_cloud_exit(id, code, terminating, &screen).await
            && st == Failed
        {
            // a refused attach: the session itself is fine, it runs on in the cloud
            self.dbw(id, self.d.db.update_status(id, Failed, Exited));
        }
    }

    /// The session's [`EventScan`], after reading only the events added since the last
    /// call. `None` when the log cannot be read.
    fn scan(&self, id: &SessionId) -> Option<EventScan> {
        let after = lock(&self.scans).get(id).map_or(0, |s| s.after);
        let evs = self.d.db.events_since(id, after).ok()?;
        let mut g = lock(&self.scans);
        let s = g.entry(id.clone()).or_default();
        // Another caller may have folded these meanwhile: only newer ones count.
        let cut = s.after;
        s.fold(evs.into_iter().filter(|e| e.id > cut).collect());
        Some(s.clone())
    }

    /// One query for every child that could be archived (see [`Db::archive_candidates`]),
    /// run when a session ended and every minute, not every tick.
    async fn auto_archive(&self) {
        let now = self.d.clock.now();
        if !self.archive_gate.due(now) {
            return;
        }
        let Ok(cands) = self.d.db.archive_candidates() else {
            return;
        };
        let cfg = self.cfg();
        for c in cands {
            if archive_due(&c, now, &cfg.thresholds) {
                let _ = self.archive(&c.row.id).await;
            }
        }
    }

    /// [`Self::run`] on a thread of its own (`neil-orch`) with a current-thread runtime
    /// (improve 8.4): the loops write to the database synchronously, and a write can wait
    /// seconds for another process's lock. On the caller's runtime that wait would hold one
    /// of its few workers; here it holds only the orchestrator. The receiver resolves when
    /// the loops have ended (after `shutdown`).
    pub fn run_isolated(
        self: Arc<Self>,
        shutdown: CancellationToken,
    ) -> std::io::Result<oneshot::Receiver<()>> {
        // Its blocking pool serves the few `spawn_blocking` calls the loops make (process
        // start, version probe, socket bind); idle threads end after the keep-alive.
        let rt = tokio::runtime::Builder::new_current_thread()
            .max_blocking_threads(4)
            .thread_keep_alive(Duration::from_secs(5))
            .thread_name("neil-orch-blocking")
            .enable_all()
            .build()?;
        let (tx, rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("neil-orch".into())
            .spawn(move || {
                rt.block_on(self.run(shutdown));
                // Tasks the loops spawned (bridge inbound) end with the runtime; a blocking
                // call still running is not waited for longer than this.
                rt.shutdown_timeout(Duration::from_secs(2));
                let _ = tx.send(());
            })?;
        Ok(rx)
    }

    pub async fn run(self: Arc<Self>, shutdown: CancellationToken) {
        for b in &self.d.bridges {
            if let Some(mut rx) = b.inbound().await {
                let (me, name) = (self.clone(), b.name());
                tokio::spawn(async move {
                    while let Some(i) = rx.recv().await {
                        let _ = me.handle_inbound(name, i).await;
                    }
                });
            }
        }
        // Output pump: its own thread, so a slow tick (a bridge, the database) never stops
        // the drain of any session (blocking audit B2). Busy while output is waiting.
        let (me, stop) = (Arc::downgrade(&self), shutdown.clone());
        let pump = std::thread::Builder::new()
            .name("neil-pump".into())
            .spawn(move || {
                neil_core::activity::register_pump();
                while !stop.is_cancelled() {
                    let Some(o) = me.upgrade() else { break };
                    let more = o.pump_all();
                    drop(o);
                    if more {
                        std::thread::yield_now();
                    } else {
                        // Nothing waiting: park until a backend queues output or a spawn
                        // unparks it. An unpark that came while pumping is kept, so output
                        // queued after `pump_all` looked is never left behind.
                        std::thread::park_timeout(PUMP_PARKED);
                    }
                }
                neil_core::activity::unregister_pump();
            });
        if let Ok(h) = &pump {
            let _ = self.pump_thread.set(h.thread().clone());
        }
        let poll = || Duration::from_secs(self.cfg().thresholds.poll_secs.max(1));
        let ticks = async {
            let mut last = tokio::time::Instant::now() - poll();
            loop {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    // Sleep until the next tick is due, not on a fixed 200 ms beat (no idle
                    // wakeups). Read each time: a reloaded config may change the period.
                    _ = tokio::time::sleep(poll().saturating_sub(last.elapsed()).max(Duration::from_millis(50))) => {
                        if last.elapsed() >= poll() {
                            last = tokio::time::Instant::now();
                            self.tick().await;
                        }
                    }
                }
            }
        };
        // Side by side, not in turn: a tick held up by a bridge that does not answer must
        // not keep another session's ask from being seen.
        tokio::join!(
            ticks,
            self.quiet_loop(&shutdown),
            self.hook_loop(&shutdown),
            self.clone().grant_loop(shutdown.clone())
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_backend::FakeBackend;
    use neil_board::Surface;
    use neil_core::config::load_str;

    const CEIL: GuardCeiling = GuardCeiling {
        verbs: &[
            "view",
            "answer",
            "send_line",
            "archive",
            "spawn",
            "terminate",
        ],
        shapes: &[],
        fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
        overlay: &["pin", "mute", "note", "snooze"],
    };

    fn orch(script: Vec<Vec<u8>>) -> (Arc<Orchestrator>, FakeBackend) {
        let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
        let fake = FakeBackend::new(script);
        let o = Orchestrator::new(Deps {
            profile: neil_core::config::active_profile_name(&cfg, None, None).unwrap(),
            gate: Gate::from_config(&cfg, &CEIL).unwrap(),
            rules: Arc::new(Rules::compile(&cfg).unwrap()),
            cfg: Arc::new(cfg),
            db: Db::open_in_memory().unwrap(),
            bus: EventBus::new(16),
            backend: Arc::new(fake.clone()),
            bridges: vec![],
            clock: Arc::new(TestClock::new(1_000_000)),
            redactor: Arc::new(Redactor::default()),
        });
        (o, fake)
    }

    fn req(task: &str) -> SpawnRequest {
        SpawnRequest {
            task: task.into(),
            ..Default::default()
        }
    }

    /// The window re-reads the shown terminal when `activity::output_ready` fires. Every
    /// feed must fire it, not only a feed that filled the whole pump budget (1 MiB):
    /// before, a typed key's echo or a busy agent's redraw reached the stage terminal only
    /// with the window's 1 s fallback read (the terminal looked frozen and laggy).
    #[tokio::test]
    async fn every_feed_wakes_the_window() {
        use std::time::Duration;
        let (o, fake) = orch(vec![]);
        let id = o.spawn(req("echo")).await.unwrap();
        o.pump_all();
        // Use up a wake another test or the spawn may have left.
        let _ = tokio::time::timeout(
            Duration::from_millis(1),
            neil_core::activity::output_ready(),
        )
        .await;
        fake.push_output(&id, b"a").unwrap();
        o.pump_all();
        let woke =
            tokio::time::timeout(Duration::from_secs(1), neil_core::activity::output_ready()).await;
        assert!(woke.is_ok(), "a one-byte echo did not wake the window");
    }

    #[tokio::test]
    async fn event_scan_reads_only_new_events_and_matches_a_full_read() {
        let (o, _fake) = orch(vec![]);
        let id = o.spawn(req("scan")).await.unwrap();
        o.record(&id, "vt.decision", json!({"question": "Proceed?"}));
        let first = o.scan(&id).unwrap();
        assert_eq!(
            first.question.as_ref().map(|e| e.kind.as_str()),
            Some("vt.decision")
        );
        assert_eq!(o.asked(&id).as_deref(), Some("Proceed?"));
        o.record(&id, "user.answered", json!({}));
        o.record(&id, "session.exited", json!({"code": 0}));
        o.record(&id, "session.unarchived", json!({}));
        let second = o.scan(&id).unwrap();
        assert!(second.after > first.after);
        // Same as folding the whole log at once.
        let mut full = EventScan::default();
        full.fold(o.d.db.events_since(&id, 0).unwrap());
        assert_eq!(second.after, full.after);
        assert_eq!(second.unarchived, full.unarchived);
        assert!(second.unarchived);
        assert_eq!(second.exited_at, full.exited_at);
        assert!(second.exited_at.is_some());
        assert_eq!(second.question.map(|e| e.id), full.question.map(|e| e.id));
        assert_eq!(o.asked(&id), None);
    }

    /// Blocking audit (improve PLAN 2.6): the tick does not read directories itself.
    #[tokio::test]
    async fn teleport_lookup_runs_off_the_tick_thread() {
        let (o, _fake) = orch(vec![]);
        let id = SessionId::new();
        lock(&o.teleports).insert(
            id,
            crate::cloud_follow::Teleport::at(std::env::temp_dir().join("neil-demo-none")),
        );
        let seen = Arc::new(Mutex::new(None));
        let s = seen.clone();
        o.note_teleports_with(move |_| {
            *lock(&s) = Some(std::thread::current().id());
            None
        })
        .await;
        let ran_on = lock(&seen).expect("looked");
        assert_ne!(ran_on, std::thread::current().id(), "on the tick's thread");
    }

    /// F3: the agent's own id is looked up off the tick's thread, stored once when exactly
    /// one file fits, never guessed when two do, and not taken twice.
    #[tokio::test]
    async fn agent_id_lookup_stores_one_match_and_never_guesses() {
        use neil_core::ledger::agents::{Lookup, SessionFile};
        let (o, _fake) = orch(vec![]);
        let (a, b) = (
            o.spawn(req("x")).await.unwrap(),
            o.spawn(req("y")).await.unwrap(),
        );
        for id in [&a, &b] {
            lock(&o.agent_ids).insert(
                id.clone(),
                crate::agent_ids::AgentWatch::at(
                    neil_core::agents::Usage::Codex,
                    "/work/acme",
                    std::env::temp_dir().join("neil-demo-none"),
                ),
            );
        }
        let file = |id: &str| SessionFile {
            path: id.into(),
            id: id.into(),
            started: None,
        };
        let ran = Arc::new(Mutex::new(None));
        let r = ran.clone();
        let (fa, fb) = (a.clone(), b.clone());
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let n = calls.clone();
        o.note_agent_ids_with(move |_, _| {
            *lock(&r) = Some(std::thread::current().id());
            // first watch: one file; second: two candidates
            match n.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
                0 => Lookup::One(file("0195cda5-aaaa")),
                _ => Lookup::Ambiguous(2),
            }
        })
        .await;
        let _ = (&fa, &fb);
        assert_ne!(
            lock(&ran).unwrap(),
            std::thread::current().id(),
            "on the tick's thread"
        );
        let stored = |id: &SessionId| {
            o.d.db
                .resume_info(id)
                .unwrap()
                .map(|i| i.claude_session_id)
                .unwrap_or_default()
        };
        let got: Vec<String> = [&a, &b].iter().map(|i| stored(i)).collect();
        // map order is not fixed: exactly one id stored, the other left unset
        assert_eq!(
            got.iter().filter(|s| *s == "0195cda5-aaaa").count(),
            1,
            "{got:?}"
        );
        assert_eq!(got.iter().filter(|s| s.is_empty()).count(), 1, "{got:?}");
        assert_eq!(
            lock(&o.agent_ids).len(),
            1,
            "the ambiguous one keeps waiting"
        );
        assert!(lock(&o.agent_taken).contains("0195cda5-aaaa"));
    }

    /// Improve 8.1: a write the disk refuses is counted and said once, not dropped.
    #[tokio::test]
    async fn failed_write_raises_storage_degraded_once() {
        let (o, _fake) = orch(vec![]);
        let id = o.spawn(req("x")).await.unwrap();
        let mut rx = o.d.bus.subscribe();
        o.d.db
            .with_conn(|c| c.pragma_update(None, "query_only", "ON").unwrap());
        o.emit(&id, "note", json!({})).await;
        o.emit(&id, "note", json!({})).await;
        o.record(&id, "note", json!({}));
        let mut got = vec![];
        while let Ok(e) = rx.try_recv() {
            got.push(e);
        }
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].kind, "storage.degraded");
        assert_eq!(got[0].session_id, id);
        assert_eq!(got[0].data["reason"], "read_only");
        assert_eq!(o.storage_errors(), 3);
        // The disk works again: writes land, nothing more is said.
        o.d.db
            .with_conn(|c| c.pragma_update(None, "query_only", "OFF").unwrap());
        o.emit(&id, "note", json!({})).await;
        assert_eq!(rx.try_recv().unwrap().kind, "note");
        assert_eq!(o.storage_errors(), 3);
    }

    #[tokio::test]
    async fn safe_mode_refuses_spawn_but_answers_existing() {
        let (o, fake) = orch(vec![b"Do you want to proceed? (y/n)".to_vec()]);
        let id = o.spawn(req("before")).await.unwrap();
        o.tick().await;

        o.set_safe_mode(Some("neil.toml:3:1: bad key".into()));
        assert_eq!(o.safe_mode().as_deref(), Some("neil.toml:3:1: bad key"));
        let r = o.spawn(req("after")).await;
        match r {
            Err(OrchError::SafeMode(m)) => assert!(m.contains("neil.toml:3:1")),
            other => panic!("expected SafeMode, got {other:?}"),
        }
        // nothing was stored for the refused spawn
        let rows = o.d.db.list_sessions(Default::default()).unwrap();
        assert_eq!(rows.len(), 1);

        // the existing session still accepts an answer
        let g = o.issue_guard(&id).unwrap();
        o.answer(g, Answer::Yes, Surface::Local).await.unwrap();
        assert_eq!(fake.inputs(&id).last().unwrap(), b"y\r");

        // leaving safe mode allows spawning again
        o.set_safe_mode(None);
        assert!(o.spawn(req("again")).await.is_ok());
    }

    #[tokio::test]
    async fn reload_config_swaps_settings_and_keeps_running_sessions() {
        let (o, _fake) = orch(vec![]);
        let id = o.spawn(req("before")).await.unwrap();
        assert_eq!(o.active_profile(), "default");
        // profiles appear (setup wrote them): the implicit `default` is gone, so the
        // active profile falls back like at startup
        let mut cfg = (*o.cfg()).clone();
        cfg.global.max_concurrent_sessions = 7;
        cfg.global.default_profile = "b".into();
        for p in ["a", "b"] {
            cfg.profiles.insert(p.into(), Default::default());
        }
        o.reload_config(cfg, &CEIL).unwrap();
        assert_eq!(o.cfg().global.max_concurrent_sessions, 7);
        assert_eq!(o.active_profile(), "b");
        // a new profile is usable at once, and the active one stays while it exists
        o.set_active_profile("a").unwrap();
        let mut cfg = (*o.cfg()).clone();
        cfg.profiles.insert("c".into(), Default::default());
        o.reload_config(cfg, &CEIL).unwrap();
        assert_eq!(o.active_profile(), "a");
        // the running session keeps its settings
        let row = o.d.db.get_session(&id).unwrap();
        assert_eq!(row.profile, "default");
        assert!(o.is_live(&id));
        // a config whose rules do not compile is refused and changes nothing
        let rules = o.rules();
        let mut bad = (*o.cfg()).clone();
        bad.attention[0].when = "((".into();
        bad.global.max_concurrent_sessions = 1;
        assert!(o.reload_config(bad, &CEIL).is_err());
        assert_eq!(o.cfg().global.max_concurrent_sessions, 7);
        assert!(Arc::ptr_eq(&rules, &o.rules()));
    }
}
