//! Native OS notifications: policy (pure, tested) + a thin OS backend.
//!
//! Everything a notification may show goes through [`Notifier::send`]: redacted, control
//! characters stripped, clipped. Policy (enabled, per kind, mute, focus, quiet hours,
//! dedupe, rate limit) is decided in [`Notifier::decide`] from plain data so it is testable
//! without a desktop. Features (workflows, plugins) call [`send_notification`].
use crate::bridge::*;
use async_trait::async_trait;
use neil_core::{
    Light, SessionId,
    config::{NotifyCfg, NotifyKind},
    notify_rt,
};
use neil_runner::Redactor;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, RwLock,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, TrySendError, sync_channel},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;

const MAX_TITLE: usize = 80;
const MAX_BODY: usize = 160;

/// How long [`Notifier::send`] waits for the OS to show one notification. The OS call (a
/// D-Bus round trip on Linux) has no timeout of its own; a hung notification daemon must
/// cost a caller at most this, never more.
pub const SHOW_TIMEOUT: Duration = Duration::from_secs(5);
/// Notifications waiting for the show thread. Beyond this they are dropped, not queued.
const SHOW_QUEUE: usize = 16;
/// Notifications waiting for [`OsNotifyBridge`]'s sender thread. Beyond this they are dropped.
const BRIDGE_QUEUE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    QuestionWaiting,
    SessionDone,
    SessionFailed,
    CiFailed,
    ReviewComment,
    WorkflowDone,
    /// A `[[subscription]]` with `notify = true` saw something new.
    Subscription,
    /// The day's estimated cost passed `[ledger] daily_warn_usd`.
    BudgetWarn,
    /// A plan limit window crossed its warning level.
    LimitWarn,
    /// A plan limit window is reached.
    LimitHit,
    /// A reached plan limit window is open again.
    LimitReset,
    /// A review loop changed state and needs a look.
    ReviewLoop,
    /// A new, verified Slack mention.
    Mention,
    /// A reminder you set is due.
    Reminder,
    /// The daily digest.
    Digest,
    Test,
}

impl Kind {
    pub const ALL: [Kind; 16] = [
        Kind::QuestionWaiting,
        Kind::SessionDone,
        Kind::SessionFailed,
        Kind::CiFailed,
        Kind::ReviewComment,
        Kind::WorkflowDone,
        Kind::Subscription,
        Kind::BudgetWarn,
        Kind::LimitWarn,
        Kind::LimitHit,
        Kind::LimitReset,
        Kind::ReviewLoop,
        Kind::Mention,
        Kind::Reminder,
        Kind::Digest,
        Kind::Test,
    ];
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::QuestionWaiting => "question_waiting",
            Kind::SessionDone => "session_done",
            Kind::SessionFailed => "session_failed",
            Kind::CiFailed => "ci_failed",
            Kind::ReviewComment => "review_comment",
            Kind::WorkflowDone => "workflow_done",
            Kind::Subscription => "subscription",
            Kind::BudgetWarn => "budget_warn",
            Kind::LimitWarn => "limit_warn",
            Kind::LimitHit => "limit_hit",
            Kind::LimitReset => "limit_reset",
            Kind::ReviewLoop => "review_loop",
            Kind::Mention => "mention",
            Kind::Reminder => "reminder",
            Kind::Digest => "digest",
            Kind::Test => "test",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }
    /// Kind for an attention rule: explicit `[notify.rules]` entry first, then the rule
    /// name, then the light (red ⇒ somebody is waiting).
    pub fn for_rule(cfg: &NotifyCfg, rule: &str, light: Light) -> Kind {
        if let Some(k) = cfg.rules.get(rule).and_then(|k| Kind::parse(k)) {
            return k;
        }
        let r = rule.to_lowercase();
        let has = |w: &[&str]| w.iter().any(|w| r.contains(w));
        if has(&["ci"]) && has(&["fail", "red"]) {
            Kind::CiFailed
        } else if has(&["review", "comment"]) {
            Kind::ReviewComment
        } else if has(&["workflow"]) {
            Kind::WorkflowDone
        } else if has(&["fail", "error", "crash"]) {
            Kind::SessionFailed
        } else if has(&["done", "finish", "complete", "exit", "idle"]) {
            Kind::SessionDone
        } else if has(&["question", "wait", "need", "ask", "decision", "input"])
            || light == Light::Red
        {
            Kind::QuestionWaiting
        } else {
            Kind::SessionDone
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Urgency {
    Low,
    Normal,
    Critical,
}

impl Urgency {
    fn parse(s: &str) -> Urgency {
        match s {
            "low" => Urgency::Low,
            "critical" => Urgency::Critical,
            _ => Urgency::Normal,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Sound {
    Silent,
    /// The platform's default notification sound.
    Default,
    /// A named OS sound.
    Name(String),
    /// A file played by the OS player (`paplay`/`afplay`/PowerShell).
    File(PathBuf),
}

/// What the user wants to announce. Text is redacted and clipped by [`Notifier::send`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyRequest {
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub session: Option<SessionId>,
    /// The repository it is about (`owner/name`), for `[notify] mute_repos`.
    pub repo: Option<String>,
    /// The session is muted by the person (its stored overlay mark).
    pub muted: bool,
}

impl NotifyRequest {
    pub fn new(kind: Kind, title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            kind,
            title: title.into(),
            body: body.into(),
            session: None,
            repo: None,
            muted: false,
        }
    }
    pub fn repo(mut self, repo: impl Into<String>) -> Self {
        self.repo = Some(repo.into());
        self
    }
    pub fn muted(mut self, muted: bool) -> Self {
        self.muted = muted;
        self
    }
    pub fn session(mut self, id: SessionId) -> Self {
        self.session = Some(id);
        self
    }
}

/// A notification ready for the OS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub title: String,
    pub body: String,
    pub urgency: Urgency,
    pub sound: Sound,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    Disabled,
    KindDisabled,
    Muted,
    SessionMuted,
    RepoMuted,
    Focused,
    QuietHours,
    Duplicate,
    RateLimited,
    /// Focus mode holds it until focus ends.
    Held,
}

impl Skip {
    pub fn as_str(self) -> &'static str {
        match self {
            Skip::Disabled => "notifications are off ([notify] enabled = false)",
            Skip::KindDisabled => "this kind is off ([notify.kinds.<kind>] enabled = false)",
            Skip::Muted => "muted from the palette",
            Skip::SessionMuted => "this session is muted (its mute mark or [notify] mute_sessions)",
            Skip::RepoMuted => "this repository is muted ([notify] mute_repos or until restart)",
            Skip::Focused => "neil has focus (only_when_unfocused)",
            Skip::QuietHours => "quiet hours",
            Skip::Duplicate => "same notification shown within dedupe_secs",
            Skip::Held => "focus mode is on (held until it ends)",
            Skip::RateLimited => "over max_per_minute",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Shown,
    Skipped(Skip),
}

/// The OS side. `on_click` runs when the user activates the notification, where the OS
/// reports that (freedesktop: yes; macOS/Windows: not reported — graceful no-op).
pub trait ToastBackend: Send + Sync {
    fn show(&self, t: &Toast, on_click: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError>;
}

/// Backend for builds without the `os-notify` feature: shows nothing.
pub struct NoBackend;
impl ToastBackend for NoBackend {
    fn show(&self, _: &Toast, _: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
        Err(BridgeError::NotSupported(
            "built without the `os-notify` feature",
        ))
    }
}

/// Moment the policy is evaluated at.
#[derive(Clone, Copy, Debug)]
pub struct Ctx {
    pub now: i64,
    pub minute_of_day: u32,
    pub focused: bool,
    pub muted: bool,
}

impl Ctx {
    pub fn live(cfg: &NotifyCfg) -> Ctx {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let off = cfg.quiet.utc_offset_minutes.map(i64::from).or_else(|| {
            time::OffsetDateTime::now_local()
                .ok()
                .map(|t| i64::from(t.offset().whole_seconds()) / 60)
        });
        let local = now + off.unwrap_or(0) * 60;
        Ctx {
            now,
            minute_of_day: (local.rem_euclid(86_400) / 60) as u32,
            focused: notify_rt::focused(),
            muted: notify_rt::muted(),
        }
    }
}

fn minutes(hhmm: &str) -> Option<u32> {
    let (h, m) = hhmm.split_once(':')?;
    Some(h.parse::<u32>().ok()? * 60 + m.parse::<u32>().ok()?)
}

/// `[start, end)` on a 24 h clock, wrapping midnight when `start > end`.
pub fn in_quiet(start: &str, end: &str, minute: u32) -> bool {
    let (Some(s), Some(e)) = (minutes(start), minutes(end)) else {
        return false;
    };
    match s.cmp(&e) {
        std::cmp::Ordering::Equal => false,
        std::cmp::Ordering::Less => (s..e).contains(&minute),
        std::cmp::Ordering::Greater => minute >= s || minute < e,
    }
}

/// Strip control characters, collapse whitespace, clip on a char boundary.
fn clean(s: &str, max: usize) -> String {
    let s: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        s
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// Escape `&`, `<`, `>` for freedesktop notification servers, which may render a
/// subset of HTML (`body-markup`: links, images, bold) in the body, and some (e.g. those
/// with a markup format string) in the summary too. Text is untrusted (session output,
/// PR titles): it must show as text, never as markup.
#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
fn markup_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            c => o.push(c),
        }
    }
    o
}

/// Threads that wait for a click on a shown freedesktop notification. A wait ends only
/// when the notification is closed, which some servers never report, so the number of
/// waiting threads is capped; past the cap a toast is still shown, without a click action.
#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
pub(crate) struct WaiterSlots {
    used: std::sync::atomic::AtomicUsize,
    max: usize,
}

#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
pub(crate) struct WaiterSlot(&'static WaiterSlots);

#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
impl WaiterSlots {
    pub(crate) const fn new(max: usize) -> Self {
        Self {
            used: std::sync::atomic::AtomicUsize::new(0),
            max,
        }
    }
    /// A slot, released when dropped; `None` when all are taken.
    pub(crate) fn take(&'static self) -> Option<WaiterSlot> {
        use std::sync::atomic::Ordering::SeqCst;
        let mut n = self.used.load(SeqCst);
        while n < self.max {
            match self.used.compare_exchange(n, n + 1, SeqCst, SeqCst) {
                Ok(_) => return Some(WaiterSlot(self)),
                Err(now) => n = now,
            }
        }
        None
    }
}

#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
impl Drop for WaiterSlot {
    fn drop(&mut self) {
        self.0
            .used
            .fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Arguments for the `notify-send` fallback. Text is markup-escaped like the D-Bus path
/// and comes after `--`, so a title starting with `-` is never read as an option.
#[cfg(any(test, all(feature = "os-notify", unix, not(target_os = "macos"))))]
fn notify_send_argv(t: &Toast) -> Vec<String> {
    let mut a = vec![
        "--app-name=neil".to_string(),
        format!(
            "--urgency={}",
            match t.urgency {
                Urgency::Low => "low",
                Urgency::Normal => "normal",
                Urgency::Critical => "critical",
            }
        ),
    ];
    match &t.sound {
        Sound::Silent | Sound::File(_) => a.push("--hint=boolean:suppress-sound:true".into()),
        Sound::Default => a.push("--hint=string:sound-name:message-new-instant".into()),
        Sound::Name(n) => a.push(format!("--hint=string:sound-name:{n}")),
    }
    a.push("--".into());
    a.push(markup_escape(&t.title));
    a.push(markup_escape(&t.body));
    a
}

#[derive(Default)]
struct History {
    seen: HashMap<(Kind, String), i64>,
    recent: VecDeque<i64>,
}

/// One notification for the show thread; the result goes back on `done`.
struct ShowJob {
    toast: Toast,
    on_click: Box<dyn FnOnce() + Send>,
    done: SyncSender<Result<(), BridgeError>>,
}

/// The one thread that talks to the OS. Callers wait for it at most [`Notifier::timeout`];
/// while it is stuck in a call that does not return, new notifications fail at once.
struct Shower {
    tx: SyncSender<ShowJob>,
    /// Set when a caller gave up waiting; cleared when the thread finishes that call.
    stuck: Arc<AtomicBool>,
}

impl Shower {
    fn start(backend: Arc<dyn ToastBackend>) -> Self {
        let (tx, rx) = sync_channel::<ShowJob>(SHOW_QUEUE);
        let stuck = Arc::new(AtomicBool::new(false));
        let s = stuck.clone();
        let _ = std::thread::Builder::new()
            .name("neil-notify-show".into())
            .spawn(move || {
                // Ends when the notifier is dropped (every sender gone).
                for job in rx {
                    let r = backend.show(&job.toast, job.on_click);
                    s.store(false, Ordering::Release);
                    let _ = job.done.try_send(r);
                }
            });
        Self { tx, stuck }
    }
}

pub struct Notifier {
    /// Swapped by [`Notifier::set_cfg`] when the config changes in a running app.
    cfg: RwLock<Arc<NotifyCfg>>,
    redactor: Redactor,
    backend: Arc<dyn ToastBackend>,
    hist: Mutex<History>,
    shower: OnceLock<Shower>,
    timeout: Duration,
}

impl Notifier {
    pub fn new(cfg: NotifyCfg, redactor: Redactor, backend: Arc<dyn ToastBackend>) -> Self {
        Self {
            cfg: RwLock::new(Arc::new(cfg)),
            redactor,
            backend,
            hist: Mutex::default(),
            shower: OnceLock::new(),
            timeout: SHOW_TIMEOUT,
        }
    }

    /// The longest a caller waits for one notification to be shown (default
    /// [`SHOW_TIMEOUT`]).
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Shows `toast` on the show thread; waits at most `self.timeout`, never blocks on a
    /// full queue or a stuck OS call.
    fn show(&self, toast: Toast, on_click: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
        let shower = self
            .shower
            .get_or_init(|| Shower::start(self.backend.clone()));
        if shower.stuck.load(Ordering::Acquire) {
            return Err(BridgeError::Transport(
                "the notification service is not answering".into(),
            ));
        }
        let (done, rx): (_, Receiver<_>) = sync_channel(1);
        let job = ShowJob {
            toast,
            on_click,
            done,
        };
        match shower.tx.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                return Err(BridgeError::Transport(
                    "too many notifications waiting; dropped".into(),
                ));
            }
            Err(TrySendError::Disconnected(_)) => {
                return Err(BridgeError::Transport("notification thread stopped".into()));
            }
        }
        match rx.recv_timeout(self.timeout) {
            Ok(r) => r,
            Err(RecvTimeoutError::Timeout) => {
                shower.stuck.store(true, Ordering::Release);
                Err(BridgeError::Transport(format!(
                    "the notification service did not answer in {} ms",
                    self.timeout.as_millis()
                )))
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err(BridgeError::Transport("notification thread stopped".into()))
            }
        }
    }

    /// Notifier on the real OS backend (a no-op backend without `os-notify`).
    pub fn os(cfg: NotifyCfg, redactor: Redactor) -> Self {
        #[cfg(feature = "os-notify")]
        let b: Arc<dyn ToastBackend> = Arc::new(os::OsBackend);
        #[cfg(not(feature = "os-notify"))]
        let b: Arc<dyn ToastBackend> = Arc::new(NoBackend);
        Self::new(cfg, redactor, b)
    }

    /// The settings in effect.
    pub fn cfg(&self) -> Arc<NotifyCfg> {
        self.cfg.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// New settings for the next notification (dedupe and rate history are kept).
    pub fn set_cfg(&self, cfg: NotifyCfg) {
        *self.cfg.write().unwrap_or_else(|e| e.into_inner()) = Arc::new(cfg);
    }

    fn kind_cfg(cfg: &NotifyCfg, k: Kind) -> Option<&NotifyKind> {
        cfg.kinds.get(k.as_str())
    }

    fn sound(cfg: &NotifyCfg, k: Kind) -> Sound {
        let kc = Self::kind_cfg(cfg, k);
        if !kc.and_then(|c| c.sound).unwrap_or(cfg.sound) {
            return Sound::Silent;
        }
        let pick = |kind: Option<&String>, global: &String| {
            kind.filter(|s| !s.is_empty()).cloned().or_else(|| {
                // A per-kind name overrides a global file and vice versa.
                (!global.is_empty()).then(|| global.clone())
            })
        };
        let kind_file = kc.and_then(|c| c.sound_file.as_ref());
        let kind_name = kc.and_then(|c| c.sound_name.as_ref());
        if let Some(f) = pick(kind_file, &String::new()) {
            return Sound::File(f.into());
        }
        if let Some(n) = pick(kind_name, &String::new()) {
            return Sound::Name(n);
        }
        if !cfg.sound_file.is_empty() {
            return Sound::File(cfg.sound_file.clone().into());
        }
        if !cfg.sound_name.is_empty() {
            return Sound::Name(cfg.sound_name.clone());
        }
        Sound::Default
    }

    fn hist_key(r: &NotifyRequest) -> (Kind, String) {
        (
            r.kind,
            r.session
                .as_ref()
                .map_or_else(|| clean(&r.title, MAX_TITLE), |s| s.to_string()),
        )
    }

    /// Policy only: what would happen, without showing anything or recording it. The
    /// dedupe / rate history only counts notifications that were actually shown
    /// ([`Notifier::send_with`]), so a failed send does not suppress the next ones.
    pub fn decide(&self, r: &NotifyRequest, ctx: Ctx) -> Result<Toast, Skip> {
        let cfg = self.cfg();
        let kc = Self::kind_cfg(&cfg, r.kind);
        let urgency = Urgency::parse(
            kc.and_then(|c| c.urgency.as_deref())
                .unwrap_or(&cfg.urgency),
        );
        let test = r.kind == Kind::Test;
        if !test {
            if !cfg.enabled {
                return Err(Skip::Disabled);
            }
            if !kc.and_then(|c| c.enabled).unwrap_or(true) {
                return Err(Skip::KindDisabled);
            }
            if ctx.muted {
                return Err(Skip::Muted);
            }
            let listed = |id: &SessionId| cfg.mute_sessions.iter().any(|m| m == id.as_str());
            if r.muted || r.session.as_ref().is_some_and(listed) {
                return Err(Skip::SessionMuted);
            }
            if r.repo.as_deref().is_some_and(|repo| {
                cfg.mute_repos.iter().any(|m| m.eq_ignore_ascii_case(repo))
                    || notify_rt::repo_muted(repo)
            }) {
                return Err(Skip::RepoMuted);
            }
            if cfg.only_when_unfocused && ctx.focused {
                return Err(Skip::Focused);
            }
            let q = &cfg.quiet;
            if in_quiet(&q.start, &q.end, ctx.minute_of_day)
                && !(q.allow_critical && urgency == Urgency::Critical)
            {
                return Err(Skip::QuietHours);
            }
            let h = self.hist.lock().unwrap_or_else(|e| e.into_inner());
            let win = i64::try_from(cfg.dedupe_secs).unwrap_or(i64::MAX);
            if win > 0
                && h.seen
                    .get(&Self::hist_key(r))
                    .is_some_and(|t| ctx.now - t < win)
            {
                return Err(Skip::Duplicate);
            }
            let in_last_minute = h.recent.iter().filter(|t| ctx.now - **t < 60).count();
            if cfg.max_per_minute > 0 && in_last_minute >= cfg.max_per_minute as usize {
                return Err(Skip::RateLimited);
            }
        }
        Ok(Toast {
            title: clean(&self.redactor.redact(&r.title), MAX_TITLE),
            body: clean(&self.redactor.redact(&r.body), MAX_BODY),
            urgency,
            sound: Self::sound(&cfg, r.kind),
        })
    }

    /// Show a notification if the policy allows. A click asks the GUI to show its session
    /// (a deep link to it, [`notify_rt::request_session`]), else to open the inbox.
    pub fn send(&self, r: &NotifyRequest) -> Result<Outcome, BridgeError> {
        self.send_with(r, Ctx::live(&self.cfg()), Self::click_action(r))
    }

    /// What a click on the notification of `r` asks of the GUI: its session, else the inbox.
    pub fn click_action(r: &NotifyRequest) -> Box<dyn FnOnce() + Send> {
        match r.session.as_ref() {
            Some(id) => {
                let id = id.to_string();
                Box::new(move || notify_rt::request_session(&id))
            }
            None => Box::new(notify_rt::request_inbox),
        }
    }

    pub fn send_with(
        &self,
        r: &NotifyRequest,
        ctx: Ctx,
        on_click: Box<dyn FnOnce() + Send>,
    ) -> Result<Outcome, BridgeError> {
        match self.decide(r, ctx) {
            Err(s) => Ok(Outcome::Skipped(s)),
            Ok(_) if neil_core::focus::hold(ctx.now, r.kind.as_str(), &r.title) => {
                Ok(Outcome::Skipped(Skip::Held))
            }
            Ok(t) => {
                self.show(t, on_click)?;
                if r.kind != Kind::Test {
                    self.record(r, ctx);
                    // Shown while the window was away: the stage's digest counts it.
                    if !ctx.focused {
                        notify_rt::note_missed();
                    }
                }
                Ok(Outcome::Shown)
            }
        }
    }

    /// Count a shown notification for dedupe and the per-minute rate limit.
    fn record(&self, r: &NotifyRequest, ctx: Ctx) {
        let win = i64::try_from(self.cfg().dedupe_secs).unwrap_or(i64::MAX);
        let mut h = self.hist.lock().unwrap_or_else(|e| e.into_inner());
        while h.recent.front().is_some_and(|t| ctx.now - t >= 60) {
            h.recent.pop_front();
        }
        h.recent.push_back(ctx.now);
        h.seen.retain(|_, t| ctx.now - *t < win.max(60));
        h.seen.insert(Self::hist_key(r), ctx.now);
    }
}

static GLOBAL: OnceLock<Arc<Notifier>> = OnceLock::new();

/// Install the process notifier (done once at startup by the app).
pub fn install(n: Arc<Notifier>) {
    let _ = GLOBAL.set(n);
}

/// The send API for other features (workflows, plugins). Fails with `NotSupported`
/// when no notifier is installed (headless tools, tests).
pub fn send_notification(r: &NotifyRequest) -> Result<Outcome, BridgeError> {
    GLOBAL
        .get()
        .ok_or(BridgeError::NotSupported("no notifier installed"))?
        .send(r)
}

/// Desktop notification bridge for attention rules (`notify = ["os"]`).
///
/// [`CommBridge::notify`] never waits for the OS: it queues the notification for the
/// bridge's own sender thread and returns. A full queue drops the notification.
pub struct OsNotifyBridge {
    notifier: Arc<Notifier>,
    queue: OnceLock<SyncSender<NotifyRequest>>,
}

impl Default for OsNotifyBridge {
    fn default() -> Self {
        Self::new(Redactor::default())
    }
}

impl OsNotifyBridge {
    pub fn new(redactor: Redactor) -> Self {
        Self::with_config(NotifyCfg::default(), redactor)
    }
    pub fn with_config(cfg: NotifyCfg, redactor: Redactor) -> Self {
        Self::with_notifier(Arc::new(Notifier::os(cfg, redactor)))
    }
    pub fn with_notifier(notifier: Arc<Notifier>) -> Self {
        Self {
            notifier,
            queue: OnceLock::new(),
        }
    }

    fn queue(&self) -> &SyncSender<NotifyRequest> {
        self.queue.get_or_init(|| {
            let (tx, rx) = sync_channel::<NotifyRequest>(BRIDGE_QUEUE);
            let n = self.notifier.clone();
            let _ = std::thread::Builder::new()
                .name("neil-notify-bridge".into())
                .spawn(move || {
                    for r in rx {
                        // Bounded by the notifier's timeout. Nobody waits for the result.
                        let _ = n.send(&r);
                    }
                });
            tx
        })
    }
    pub fn notifier(&self) -> Arc<Notifier> {
        self.notifier.clone()
    }
}

#[async_trait]
impl CommBridge for OsNotifyBridge {
    fn name(&self) -> &'static str {
        "os"
    }
    fn local(&self) -> bool {
        true
    }
    async fn notify(&self, m: &Outbound) -> Result<Option<String>, BridgeError> {
        // The orchestrator words `text` as "<rule>: <state>".
        let rule = m.text.split(':').next().unwrap_or_default();
        let kind = Kind::for_rule(&self.notifier.cfg(), rule, m.light);
        // Title and state word only: no question, option or command text (I10, §16).
        let body = m.text.clone();
        let r = NotifyRequest {
            kind,
            title: m.title.clone(),
            body,
            session: Some(m.session_id.clone()),
            repo: m.repo.clone(),
            muted: m.muted,
        };
        // The OS call can block (D-Bus round trip, no timeout of its own): never wait for it.
        // The caller (the orchestrator's tick) goes on at once.
        match self.queue().try_send(r) {
            Ok(()) => Ok(None),
            Err(TrySendError::Full(_)) => Err(BridgeError::Transport(
                "too many desktop notifications waiting; dropped".into(),
            )),
            Err(TrySendError::Disconnected(_)) => Err(BridgeError::Transport(
                "desktop notification thread stopped".into(),
            )),
        }
    }
    async fn inbound(&self) -> Option<mpsc::Receiver<Inbound>> {
        None
    }
}

/// Play a sound file with the platform's player. Detached, errors ignored: a missing
/// player must never break a notification. The path travels as an argument / env value,
/// never through a shell.
pub fn play_file(path: &std::path::Path) {
    use std::process::{Command, Stdio};
    #[cfg(target_os = "macos")]
    let mut c = Command::new("afplay");
    #[cfg(target_os = "windows")]
    let mut c = {
        let mut c = Command::new("powershell");
        c.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(New-Object Media.SoundPlayer $env:NEIL_SOUND_FILE).PlaySync()",
        ])
        .env("NEIL_SOUND_FILE", path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut c = Command::new("paplay");
    #[cfg(not(target_os = "windows"))]
    c.arg(path);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Ok(mut child) = c.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

#[cfg(feature = "os-notify")]
mod os {
    use super::*;

    pub struct OsBackend;

    /// Most click waiters alive at once (see [`WaiterSlots`]).
    #[cfg(all(unix, not(target_os = "macos")))]
    const MAX_CLICK_WAITERS: usize = 8;
    /// How long the `notify-send` fallback may take before it is killed.
    #[cfg(all(unix, not(target_os = "macos")))]
    const NOTIFY_SEND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

    /// `notify-send` from `PATH`, run without a shell; bounded by [`NOTIFY_SEND_TIMEOUT`].
    #[cfg(all(unix, not(target_os = "macos")))]
    fn notify_send(t: &Toast) -> Result<(), String> {
        use std::process::{Command, Stdio};
        let path = std::env::var_os("PATH").unwrap_or_default();
        let prog = std::env::split_paths(&path)
            .map(|d| d.join("notify-send"))
            .find(|p| p.is_file())
            .ok_or("not found on PATH")?;
        let mut child = Command::new(prog)
            .args(notify_send_argv(t))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        let deadline = std::time::Instant::now() + NOTIFY_SEND_TIMEOUT;
        loop {
            match child.try_wait().map_err(|e| e.to_string())? {
                Some(st) if st.success() => return Ok(()),
                Some(st) => return Err(format!("exited with {st}")),
                None if std::time::Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timed out".into());
                }
                None => std::thread::sleep(std::time::Duration::from_millis(20)),
            }
        }
    }

    fn default_sound() -> &'static str {
        if cfg!(target_os = "macos") {
            "Ping"
        } else if cfg!(target_os = "windows") {
            "Default"
        } else {
            "message-new-instant"
        }
    }

    impl ToastBackend for OsBackend {
        #[allow(unused_variables, unused_mut)]
        fn show(&self, t: &Toast, on_click: Box<dyn FnOnce() + Send>) -> Result<(), BridgeError> {
            let mut n = notify_rust::Notification::new();
            // freedesktop servers may interpret markup: escape. The Windows backend sets
            // text through the XML DOM (no markup) and macOS shows plain text.
            #[cfg(all(unix, not(target_os = "macos")))]
            n.summary(&markup_escape(&t.title))
                .body(&markup_escape(&t.body));
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            n.summary(&t.title).body(&t.body);
            n.appname("neil");
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                use notify_rust::{Hint, Urgency as U};
                n.urgency(match t.urgency {
                    Urgency::Low => U::Low,
                    Urgency::Normal => U::Normal,
                    Urgency::Critical => U::Critical,
                });
                n.action("default", "Open inbox");
                if t.sound == Sound::Silent {
                    n.hint(Hint::SuppressSound(true));
                }
            }
            match &t.sound {
                Sound::Silent | Sound::File(_) => {}
                Sound::Default => {
                    n.sound_name(default_sound());
                }
                Sound::Name(s) => {
                    n.sound_name(s);
                }
            }
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                if let Sound::File(_) = &t.sound {
                    n.hint(notify_rust::Hint::SuppressSound(true));
                }
                let h = match n.show() {
                    Ok(h) => h,
                    // No usable D-Bus session for notify-rust: try `notify-send`.
                    Err(e) => {
                        notify_send(t).map_err(|f| {
                            BridgeError::Transport(format!("{e}; notify-send: {f}"))
                        })?;
                        if let Sound::File(p) = &t.sound {
                            play_file(p);
                        }
                        return Ok(());
                    }
                };
                if let Sound::File(p) = &t.sound {
                    play_file(p);
                }
                // Blocks until the notification is closed: own thread per toast, capped.
                static WAITERS: WaiterSlots = WaiterSlots::new(MAX_CLICK_WAITERS);
                if let Some(slot) = WAITERS.take() {
                    std::thread::spawn(move || {
                        let _slot = slot;
                        h.wait_for_action(|a| {
                            if a == "default" {
                                on_click();
                            }
                        });
                    });
                }
                Ok(())
            }
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            {
                n.show()
                    .map_err(|e| BridgeError::Transport(e.to_string()))?;
                if let Sound::File(p) = &t.sound {
                    play_file(p);
                }
                // macOS / Windows: notify-rust reports no click; nothing to do.
                let _ = on_click;
                Ok(())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Sound, Toast, Urgency, WaiterSlots, markup_escape, notify_send_argv};

    #[test]
    fn notify_send_fallback_argv_ends_options_before_text() {
        let t = Toast {
            title: "--help <b>".into(),
            body: "-u critical & more".into(),
            urgency: Urgency::Critical,
            sound: Sound::Silent,
        };
        let a = notify_send_argv(&t);
        let dd = a.iter().position(|x| x == "--").expect("-- present");
        assert_eq!(&a[dd + 1..], ["--help &lt;b&gt;", "-u critical &amp; more"]);
        assert!(a[..dd].contains(&"--app-name=neil".to_string()));
        assert!(a[..dd].contains(&"--urgency=critical".to_string()));
        assert!(a[..dd].iter().any(|x| x.contains("suppress-sound")));
    }

    #[test]
    fn click_waiters_are_capped_and_freed() {
        static SLOTS: WaiterSlots = WaiterSlots::new(2);
        let a = SLOTS.take().expect("first");
        let b = SLOTS.take().expect("second");
        assert!(SLOTS.take().is_none(), "cap reached");
        drop(a);
        let c = SLOTS.take().expect("freed slot reused");
        drop((b, c));
        assert!(SLOTS.take().is_some());
    }

    #[test]
    fn markup_is_escaped_for_freedesktop() {
        assert_eq!(markup_escape(r#"<a href="x">"#), r#"&lt;a href="x"&gt;"#);
        assert_eq!(
            markup_escape("<b>hi</b> & <img src=y>"),
            "&lt;b&gt;hi&lt;/b&gt; &amp; &lt;img src=y&gt;"
        );
        assert_eq!(markup_escape("&amp;"), "&amp;amp;");
        assert_eq!(markup_escape("plain"), "plain");
    }
}
