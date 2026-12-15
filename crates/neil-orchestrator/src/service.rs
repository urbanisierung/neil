//! Services: local processes Neil runs for an activity row (a dev server, a watcher, a test
//! run). docs/SERVICES.md, lane `tui10-service` (docs/design/tui/12-activities-r2.md S4).
//!
//! Safety (H21): a service runs on a PTY host of its own, from its argv (no shell), in its
//! folder, with the scrubbed environment every Neil child gets
//! ([`neil_core::config::process_env`]); it leads its own process group. Nothing of the
//! environment is stored. Dropping the [`Host`] stops every service (the whole process tree);
//! [`stop_on_signals`] does the same for a signal that can be caught. Output is kept in
//! memory only: the newest [`MAX_LINES`] lines, redacted before they are kept. Neil writes
//! no file anywhere for a service, least of all in its folder.
//!
//! Nothing here waits on the caller's thread: a start forks (call it off the UI loop), the
//! output and the exit are read on threads of the service's own, and the bus gets
//! `service.state` on every change and `service.out` at most every [`OUT_EVERY`].

use neil_backend::{PtyHost, PtySize};
use neil_core::commands::Notify;
use neil_core::{Event, EventBus, SessionId};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Output lines a service keeps.
pub const MAX_LINES: usize = 5_000;
/// Most restarts of a `keep` service with `on-failure`, until it is started again by hand.
pub const MAX_RESTARTS: u32 = 3;
/// Characters a kept line has at most (a longer one is cut).
pub const MAX_LINE: usize = 2_000;
/// Most often a `service.out` bus event is sent per service.
pub const OUT_EVERY: Duration = Duration::from_millis(250);
/// A new service shows `starting` until its first output, at most this long.
const STARTING: Duration = Duration::from_secs(2);
/// Time between the snapshots that drop deleted pods from a `kubectl get pods -w` watch.
pub const RECONCILE_EVERY: Duration = Duration::from_secs(30);
/// A snapshot that runs longer than this is killed.
const RECONCILE_MAX: Duration = Duration::from_secs(20);
/// Most bytes of a snapshot read.
const RECONCILE_BYTES: u64 = 1 << 20;
/// Wait before a restart after a failure.
const BACKOFF: Duration = Duration::from_millis(500);
/// The terminal size a service sees.
const SIZE: PtySize = PtySize {
    rows: 50,
    cols: 200,
};

/// Environment variables a service gets on top of the scrubbed set: where `kubectl`,
/// `docker` and `podman` find their config (docs/WATCHES.md). Locations, not secrets.
pub const PASS_THROUGH: &[&str] = &[
    "KUBECONFIG",
    "DOCKER_HOST",
    "DOCKER_CONTEXT",
    "DOCKER_CONFIG",
    "CONTAINER_HOST",
];

/// What a service does when it ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Runs until stopped (a dev server, a watcher).
    #[default]
    Keep,
    /// Runs one time (a test run): exit 0 is done, anything else needs you.
    Once,
}

/// Whether a `keep` service that fails starts again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Restart {
    No,
    /// At most [`MAX_RESTARTS`] times.
    #[default]
    OnFailure,
}

/// The work spec of a service row (`activity_spec`). Never an environment, never a secret
/// (`neil_core::plan::check_item_spec` runs on it before it is stored).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Spec {
    pub argv: Vec<String>,
    /// A folder typed by the user (`~/` allowed); else the checkout of `repo`.
    pub dir: Option<String>,
    pub repo: Option<String>,
    pub mode: Mode,
    pub restart: Restart,
    /// Start when Neil starts (off unless set; docs/SERVICES.md).
    pub autostart: bool,
    /// The saved command it came from (`[[command]]`, docs/WATCHES.md).
    pub name: Option<String>,
    /// The parser setting (`None`: `auto`, picked from the argv; `neil_core::watch`).
    pub parser: Option<String>,
    /// Patterns: a matching line means ok / failed (`neil_core::watch`).
    pub ok: Vec<String>,
    pub fail: Vec<String>,
    /// `once` only: run it again this long after the last run ended (`every = "10s"`).
    pub every: Option<Duration>,
    /// When a need is told (`notify`; the desktop asks [`View::tells`]).
    pub notify: neil_core::commands::Notify,
}

impl Spec {
    /// The spec as it is stored.
    pub fn to_json(&self) -> serde_json::Value {
        let mut v = serde_json::json!({
            "argv": self.argv,
            "mode": match self.mode { Mode::Keep => "keep", Mode::Once => "once" },
            "restart": match self.restart { Restart::No => "no", Restart::OnFailure => "on-failure" },
            "autostart": self.autostart,
        });
        if let Some(d) = &self.dir {
            v["dir"] = d.clone().into();
        }
        if let Some(r) = &self.repo {
            v["repo"] = r.clone().into();
        }
        if let Some(n) = &self.name {
            v["name"] = n.clone().into();
        }
        if let Some(p) = &self.parser {
            v["parser"] = p.clone().into();
        }
        if !self.ok.is_empty() {
            v["ok"] = self.ok.clone().into();
        }
        if !self.fail.is_empty() {
            v["fail"] = self.fail.clone().into();
        }
        if let Some(e) = self.every {
            v["every"] = if e.subsec_nanos() == 0 {
                e.as_secs().into()
            } else {
                e.as_secs_f64().into()
            };
        }
        match self.notify {
            Notify::On => {}
            Notify::Off => v["notify"] = false.into(),
            Notify::Fail => v["notify"] = "fail".into(),
        }
        v
    }

    /// The spec of a saved command (`[[command]]`); `dir` is its folder, `repo` the project's.
    pub fn of_command(c: &neil_core::commands::Command, repo: Option<String>) -> Self {
        Self {
            argv: c.argv.clone(),
            dir: c.cwd.clone(),
            repo,
            mode: match c.mode {
                neil_core::commands::Mode::Watch => Mode::Keep,
                neil_core::commands::Mode::Once => Mode::Once,
            },
            restart: Restart::OnFailure,
            autostart: false,
            name: Some(c.name.clone()),
            parser: c.parser.clone(),
            ok: c.ok.clone(),
            fail: c.fail.clone(),
            every: c.every.map(Duration::from_secs),
            notify: c.notify,
        }
    }

    /// The parser this spec runs its output through (`neil_core::watch::Parser::None` when
    /// the setting is unknown).
    pub fn parser(&self) -> neil_core::watch::Parser {
        let rules = !self.ok.is_empty() || !self.fail.is_empty();
        neil_core::watch::Parser::resolve(self.parser.as_deref(), &self.argv, rules)
            .unwrap_or_default()
    }

    /// A watcher for this spec's output (`None`: exit code only, or a pattern that does not
    /// compile).
    fn watcher(&self) -> Option<neil_core::watch::Watcher> {
        let p = self.parser();
        if p == neil_core::watch::Parser::None {
            return None;
        }
        neil_core::watch::Watcher::new(p, &self.ok, &self.fail, self.mode == Mode::Once).ok()
    }

    /// A stored spec; unknown keys are ignored, a missing argv is an error.
    pub fn parse(v: &serde_json::Value) -> Result<Self, String> {
        let argv: Vec<String> = (v["argv"].as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if argv.is_empty() || argv[0].trim().is_empty() {
            return Err("the service has no command".into());
        }
        let s = |k: &str| v[k].as_str().map(String::from);
        Ok(Self {
            argv,
            dir: s("dir").filter(|d| !d.trim().is_empty()),
            repo: s("repo"),
            mode: if v["mode"] == "once" {
                Mode::Once
            } else {
                Mode::Keep
            },
            restart: if v["restart"] == "no" {
                Restart::No
            } else {
                Restart::OnFailure
            },
            autostart: v["autostart"].as_bool().unwrap_or(false),
            name: s("name").filter(|n| !n.trim().is_empty()),
            parser: s("parser"),
            ok: strings(&v["ok"]),
            fail: strings(&v["fail"]),
            every: (v["every"].as_f64())
                .filter(|e| e.is_finite() && *e > 0.0 && *e <= 86_400.0)
                .map(Duration::from_secs_f64),
            notify: match &v["notify"] {
                serde_json::Value::Bool(false) => Notify::Off,
                serde_json::Value::String(w) if w == "fail" => Notify::Fail,
                _ => Notify::On,
            },
        })
    }

    /// The field text of the add form: `[once:] command [@ folder]`. Words split like a
    /// shell would (quotes, backslash), but nothing is expanded and no shell runs.
    pub fn from_text(text: &str, repo: Option<String>) -> Result<Self, String> {
        let mut t = text.trim();
        let mut mode = Mode::Keep;
        if let Some(rest) = t.strip_prefix("once:") {
            mode = Mode::Once;
            t = rest.trim_start();
        }
        let (cmd, dir) = match t.rsplit_once(" @ ") {
            Some((c, d)) => (c, Some(d.trim().to_string())),
            None => (t, None),
        };
        let argv = words(cmd)?;
        if argv.is_empty() {
            return Err("Type a command first".into());
        }
        Ok(Self {
            argv,
            dir: dir.filter(|d| !d.is_empty()),
            repo,
            mode,
            restart: Restart::OnFailure,
            autostart: false,
            ..Self::default()
        })
    }

    /// The command as one line (`$ …` in Details, the row title).
    pub fn line(&self) -> String {
        (self.argv.iter())
            .map(|a| {
                if a.is_empty() || a.chars().any(|c| c.is_whitespace() || "'\"\\".contains(c)) {
                    format!("'{}'", a.replace('\'', "'\\''"))
                } else {
                    a.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn strings(v: &serde_json::Value) -> Vec<String> {
    (v.as_array().into_iter().flatten())
        .filter_map(|x| x.as_str().map(String::from))
        .collect()
}

/// `s` split into words as a POSIX shell would split them (single and double quotes,
/// backslash), with no expansion. An open quote is an error.
pub fn words(s: &str) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut cur = String::new();
    let mut has = false;
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match c {
            '\'' => {
                has = true;
                loop {
                    match it.next() {
                        Some('\'') => break,
                        Some(x) => cur.push(x),
                        None => return Err("a quote is not closed".into()),
                    }
                }
            }
            '"' => {
                has = true;
                loop {
                    match it.next() {
                        Some('"') => break,
                        Some('\\') => match it.next() {
                            Some(x @ ('"' | '\\' | '$' | '`')) => cur.push(x),
                            Some(x) => {
                                cur.push('\\');
                                cur.push(x);
                            }
                            None => return Err("a quote is not closed".into()),
                        },
                        Some(x) => cur.push(x),
                        None => return Err("a quote is not closed".into()),
                    }
                }
            }
            '\\' => {
                has = true;
                if let Some(x) = it.next() {
                    cur.push(x);
                }
            }
            c if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            c => {
                has = true;
                cur.push(c);
            }
        }
    }
    if has {
        out.push(cur);
    }
    Ok(out)
}

/// The key a running service has in the instance registry (`Peer::sessions`), so other
/// instances show it as running elsewhere.
pub fn registry_key(activity: i64) -> String {
    format!("service:{activity}")
}

/// What the keys of a service row ask (`s`, `r`, `b`, `t`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Start it, or stop it when it runs.
    Toggle,
    Restart,
    /// Open `http://localhost:<port>` in the browser.
    Browse,
    /// Turn "start with Neil" on or off.
    Autostart,
}

/// Where a service is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Not running (never started here, or stopped).
    #[default]
    Stopped,
    /// Started, no output yet.
    Starting,
    Up,
    /// Ended by itself with this exit code (`-1`: no code, e.g. a signal).
    Exited(i32),
    /// Could not start (the reason).
    Failed(String),
}

/// What the views show of one service: a copy taken under the host's lock.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct View {
    pub phase: Phase,
    pub mode: Mode,
    /// Restarts since it was last started by hand.
    pub restarts: u32,
    /// The first local port its output named (`neil_core::port_hint`).
    pub port: Option<u16>,
    /// Unix seconds of the current run's start.
    pub started_at: Option<i64>,
    /// The folder it runs in.
    pub dir: String,
    /// The newest output, redacted, oldest first.
    pub lines: Arc<[String]>,
    /// What its parser reads from the output (`None`: no parser, or nothing read yet).
    pub watch: Option<neil_core::watch::Summary>,
    /// The saved command's name, if it came from one.
    pub name: Option<String>,
    /// The command as one line (`Spec::line`).
    pub line: String,
    /// `notify` of the saved command.
    pub notify: Notify,
    /// A run again (`every`) is on and the run before needed you: it still does until this
    /// one says otherwise (no flash between runs).
    pub held: bool,
}

impl View {
    /// It waits for you: a `once` run (or any service) ended with a failure, or it could not
    /// start.
    pub fn needs(&self) -> bool {
        matches!(&self.phase, Phase::Exited(c) if *c != 0)
            || matches!(self.phase, Phase::Failed(_))
            || (self.held && self.running())
            || (self.watch.as_ref()).is_some_and(|w| w.needs && self.phase != Phase::Stopped)
    }

    /// Whether a notification of this need is sent: `notify` says so (`fail`: only when the
    /// run or the watch really failed, not while it only waits).
    pub fn tells(&self) -> bool {
        match self.notify {
            Notify::On => true,
            Notify::Off => false,
            Notify::Fail => {
                matches!(&self.phase, Phase::Exited(c) if *c != 0)
                    || matches!(self.phase, Phase::Failed(_))
                    || (self.watch.as_ref())
                        .is_some_and(|w| w.state == neil_core::kind::State::Failed)
            }
        }
    }

    /// Running now (starting or up).
    pub fn running(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Up)
    }

    /// The state in words (Details).
    pub fn word(&self) -> String {
        match &self.phase {
            Phase::Stopped => "stopped".into(),
            Phase::Starting => "starting".into(),
            Phase::Up => "up".into(),
            Phase::Exited(0) => "exited 0".into(),
            Phase::Exited(c) if *c < 0 => "ended without an exit code".into(),
            Phase::Exited(c) => format!("exited {c}"),
            Phase::Failed(e) => format!("did not start: {e}"),
        }
    }
}

struct Svc {
    spec: Spec,
    dir: PathBuf,
    phase: Phase,
    restarts: u32,
    port: Option<u16>,
    started: Option<(i64, Instant)>,
    seen_output: bool,
    lines: VecDeque<String>,
    partial: String,
    /// Moves on every start and stop: a reader or waiter of an older run changes nothing.
    run: u64,
    pty: Option<SessionId>,
    out_at: Option<Instant>,
    dirty: bool,
    /// Reads the output (a parser of `neil_core::watch`).
    watcher: Option<neil_core::watch::Watcher>,
    /// `service.needs` was sent and it still needs you (sent again only after it was fine).
    told: bool,
    /// The run before needed you and this one is an `every` rerun that has not ended yet.
    held: bool,
}

struct Inner {
    pty: PtyHost,
    bus: Option<EventBus>,
    redactor: neil_runner::Redactor,
    /// The environment a service gets (scrubbed once; never stored).
    env: Vec<(String, String)>,
    map: Mutex<HashMap<i64, Svc>>,
    /// Processes started and not yet ended (stop waits for them).
    alive: Mutex<HashSet<SessionId>>,
    ended: Condvar,
    /// Milliseconds between the one-shot `kubectl get pods` snapshots of a pods watch.
    reconcile_ms: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn now_s() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Runs services. One per Neil process; dropping it stops every service it runs.
pub struct Host {
    inner: Arc<Inner>,
}

impl Default for Host {
    fn default() -> Self {
        Self::new(None)
    }
}

impl Host {
    /// A host that announces changes on `bus` (none: tests read [`Host::view`]).
    pub fn new(bus: Option<EventBus>) -> Self {
        // Where kubectl and docker find their cluster or daemon: paths and names, passed
        // through as they are. Neil never reads the files they name.
        let extra: Vec<(String, String)> = (PASS_THROUGH.iter())
            .filter_map(|k| std::env::var(k).ok().map(|v| ((*k).to_string(), v)))
            .collect();
        let env = neil_core::config::process_env(std::env::vars(), &[], &extra);
        Self::with_env(bus, env)
    }

    /// A host whose services get exactly `env` (tests).
    pub fn with_env(bus: Option<EventBus>, env: Vec<(String, String)>) -> Self {
        let inner = Arc::new(Inner {
            pty: PtyHost::new(),
            bus,
            redactor: neil_runner::Redactor::default(),
            env,
            map: Mutex::default(),
            alive: Mutex::default(),
            ended: Condvar::new(),
            reconcile_ms: AtomicU64::new(RECONCILE_EVERY.as_millis() as u64),
        });
        flusher(Arc::downgrade(&inner));
        Self { inner }
    }

    /// Changes the time between pod snapshots (tests; takes effect at the next wait).
    pub fn set_reconcile_every(&self, every: Duration) {
        let ms = every.as_millis().clamp(1, u128::from(u64::MAX)) as u64;
        self.inner.reconcile_ms.store(ms, Ordering::Relaxed);
    }

    /// Starts service `id` from `spec` in `dir`. Refused while it runs. BLOCKS for the fork:
    /// call it off the UI loop.
    pub fn start(&self, id: i64, spec: Spec, dir: &Path) -> Result<(), String> {
        start_in(&self.inner, id, spec, dir)
    }

    /// Stops service `id` (its whole process tree); `false` when it was not running.
    pub fn stop(&self, id: i64) -> bool {
        stop_in(&self.inner, id).is_some()
    }

    /// Stops `id`, waits (at most 3 s, on a thread of its own) until it has ended, then
    /// starts it again with the spec it ran with. Never blocks the caller.
    pub fn restart(&self, id: i64) -> Result<(), String> {
        let (spec, dir) = {
            let m = lock(&self.inner.map);
            let s = m.get(&id).ok_or("it was not started here")?;
            (s.spec.clone(), s.dir.clone())
        };
        let was = stop_in(&self.inner, id);
        let inner = self.inner.clone();
        std::thread::spawn(move || {
            if let Some(sid) = was {
                wait_ended(&inner, Duration::from_secs(3), |a| !a.contains(&sid));
            }
            if let Err(e) = start_in(&inner, id, spec, &dir) {
                tracing::debug!(id, "service restart failed: {e}");
            }
        });
        Ok(())
    }

    /// What the views show of `id` (`None`: never started by this host).
    pub fn view(&self, id: i64) -> Option<View> {
        let m = lock(&self.inner.map);
        m.get(&id).map(view_of)
    }

    /// Every service this host knows, with its view.
    pub fn views(&self) -> Vec<(i64, View)> {
        let m = lock(&self.inner.map);
        let mut v: Vec<_> = m.iter().map(|(k, s)| (*k, view_of(s))).collect();
        v.sort_by_key(|(k, _)| *k);
        v
    }

    /// The services running now.
    pub fn running(&self) -> Vec<i64> {
        let m = lock(&self.inner.map);
        let mut v: Vec<i64> = (m.iter())
            .filter(|(_, s)| s.pty.is_some())
            .map(|(k, _)| *k)
            .collect();
        v.sort_unstable();
        v
    }

    /// Forgets a stopped service (its row was archived).
    pub fn forget(&self, id: i64) {
        self.stop(id);
        lock(&self.inner.map).remove(&id);
    }

    /// Stops every service and waits until their processes have ended, at most `max`.
    /// `true` when all ended in time.
    pub fn shutdown(&self, max: Duration) -> bool {
        let ids: Vec<i64> = lock(&self.inner.map).keys().copied().collect();
        for id in ids {
            self.stop(id);
        }
        wait_ended(&self.inner, max, HashSet::is_empty)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // The PTY host's hard kill follows 2 s after the hangup; wait a little longer.
        self.shutdown(Duration::from_millis(2_500));
    }
}

fn start_in(inner: &Arc<Inner>, id: i64, spec: Spec, dir: &Path) -> Result<(), String> {
    if !dir.is_dir() {
        return Err(format!("{} is not a folder", dir.display()));
    }
    {
        let mut m = lock(&inner.map);
        if m.get(&id).is_some_and(|s| s.pty.is_some()) {
            return Err("it is running already".into());
        }
        let s = m.entry(id).or_insert_with(|| Svc {
            spec: spec.clone(),
            dir: dir.to_path_buf(),
            phase: Phase::Stopped,
            restarts: 0,
            port: None,
            started: None,
            seen_output: false,
            lines: VecDeque::new(),
            partial: String::new(),
            run: 0,
            pty: None,
            out_at: None,
            dirty: false,
            watcher: None,
            told: false,
            held: false,
        });
        if s.spec != spec || s.watcher.is_none() {
            s.watcher = spec.watcher();
        }
        s.spec = spec;
        s.dir = dir.to_path_buf();
        s.restarts = 0;
    }
    spawn(inner, id, false)
}

/// Stops `id`; the process it stopped, if one ran.
fn stop_in(inner: &Inner, id: i64) -> Option<SessionId> {
    let sid = {
        let mut m = lock(&inner.map);
        let s = m.get_mut(&id)?;
        s.run += 1;
        let sid = s.pty.take();
        s.held = false;
        if sid.is_some() {
            s.phase = Phase::Stopped;
        }
        sid
    }?;
    let _ = inner.pty.terminate(&sid);
    announce(inner, id, "service.state");
    Some(sid)
}

/// Waits until `done(alive)` holds for the processes still alive, at most `max`.
fn wait_ended(inner: &Inner, max: Duration, done: impl Fn(&HashSet<SessionId>) -> bool) -> bool {
    let until = Instant::now() + max;
    let mut n = lock(&inner.alive);
    while !done(&n) {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        n = inner
            .ended
            .wait_timeout(n, left)
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .0;
    }
    true
}

fn view_of(s: &Svc) -> View {
    let phase = match (&s.phase, s.started) {
        (Phase::Up, Some((_, at))) if !s.seen_output && at.elapsed() < STARTING => Phase::Starting,
        (p, _) => p.clone(),
    };
    View {
        phase,
        mode: s.spec.mode,
        restarts: s.restarts,
        port: s.port,
        started_at: s.started.map(|(t, _)| t),
        dir: s.dir.display().to_string(),
        lines: s.lines.iter().cloned().collect::<Vec<_>>().into(),
        watch: s
            .watcher
            .as_ref()
            .and_then(neil_core::watch::Watcher::summary),
        name: s.spec.name.clone(),
        line: s.spec.line(),
        notify: s.spec.notify,
        held: s.held,
    }
}

/// Starts the current run of `id` (its spec and folder are in the map).
/// `rerun`: an `every` run again (the reading, the need and the told flag carry over, so
/// nothing flashes and a failure is told once).
fn spawn(inner: &Arc<Inner>, id: i64, rerun: bool) -> Result<(), String> {
    let (spec, dir, run) = {
        let mut m = lock(&inner.map);
        let s = m.get_mut(&id).ok_or("unknown service")?;
        s.held = rerun && view_needs(s);
        s.run += 1;
        s.phase = Phase::Starting;
        if let Some(w) = &mut s.watcher {
            w.reset();
        }
        if !rerun {
            s.told = false;
        }
        (s.spec.clone(), s.dir.clone(), s.run)
    };
    let (prog, args) = spec
        .argv
        .split_first()
        .ok_or("the service has no command")?;
    let cl = neil_backend::CommandLine {
        program: prog.clone(),
        args: args.to_vec(),
        env: inner.env.clone(),
    };
    let cmd = neil_backend::shell_builder(&cl, &dir);
    let sid = SessionId::new();
    let r = inner.pty.spawn_command(&sid, cmd, SIZE);
    let spawned = match r {
        Ok(s) => s,
        Err(e) => {
            let msg = format!("{prog}: {e}");
            if let Some(s) = lock(&inner.map).get_mut(&id).filter(|s| s.run == run) {
                s.phase = Phase::Failed(msg.clone());
                s.held = false;
            }
            announce(inner, id, "service.state");
            return Err(msg);
        }
    };
    lock(&inner.alive).insert(sid.clone());
    let stale = {
        let mut m = lock(&inner.map);
        match m.get_mut(&id).filter(|s| s.run == run) {
            Some(s) => {
                s.pty = Some(sid.clone());
                s.phase = Phase::Up;
                s.port = None;
                s.seen_output = false;
                s.partial.clear();
                s.started = Some((now_s(), Instant::now()));
                false
            }
            // Stopped while it forked.
            None => true,
        }
    };
    if stale {
        let _ = inner.pty.terminate(&sid);
    }
    announce(inner, id, "service.state");
    if !stale
        && spec.mode == Mode::Keep
        && (neil_core::watch::reconcile_argv(&spec.argv)).is_some()
        && spec.parser() == neil_core::watch::Parser::KubectlPods
    {
        reconcile_loop(inner, id, run);
    }
    let neil_backend::SpawnedSession {
        mut output, exit, ..
    } = spawned;
    let w = Arc::downgrade(inner);
    // The reader says when it has drained the output, so the last lines land before the
    // exit is recorded (bounded: a grandchild holding the pty open cannot hold the exit back).
    let (drained_tx, drained) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        while let Some(b) = output.blocking_recv() {
            let Some(inner) = w.upgrade() else { break };
            take_output(&inner, id, run, &b);
        }
        let _ = drained_tx.send(());
    });
    let w = Arc::downgrade(inner);
    let alive = inner.clone();
    let ended_sid = sid;
    std::thread::spawn(move || {
        let code = exit.blocking_recv().ok().and_then(|e| e.code).unwrap_or(-1);
        let _ = drained.recv_timeout(DRAIN_WAIT);
        lock(&alive.alive).remove(&ended_sid);
        alive.ended.notify_all();
        drop(alive);
        let Some(inner) = w.upgrade() else { return };
        ended(&inner, id, run, code);
    });
    Ok(())
}

/// Run `run` of `id` ended with `code`: the phase, then a restart when the spec says so.
fn ended(inner: &Arc<Inner>, id: i64, run: u64, code: i32) {
    let again = {
        let mut m = lock(&inner.map);
        let Some(s) = m.get_mut(&id).filter(|s| s.run == run) else {
            return;
        };
        if !s.partial.is_empty() {
            let p = std::mem::take(&mut s.partial);
            let red = inner.redactor.redact(&p);
            push_line(s, red);
        }
        s.pty = None;
        s.phase = Phase::Exited(code);
        s.held = false;
        if let Some(w) = &mut s.watcher {
            w.finish(code);
        }
        let every = (s.spec.mode == Mode::Once)
            .then_some(s.spec.every)
            .flatten();
        let again = s.spec.mode == Mode::Keep
            && s.spec.restart == Restart::OnFailure
            && code != 0
            && s.restarts < MAX_RESTARTS;
        if again {
            s.restarts += 1;
        }
        (again, newly_needs(s), every)
    };
    let (again, needs, every) = again;
    announce(inner, id, "service.state");
    if needs {
        announce(inner, id, "service.needs");
    }
    if again {
        std::thread::sleep(BACKOFF);
        // Still this run's turn (nobody stopped or started it meanwhile).
        let ok = lock(&inner.map).get(&id).is_some_and(|s| s.run == run);
        if ok && let Err(e) = spawn(inner, id, false) {
            tracing::debug!(id, "service restart failed: {e}");
        }
    }
    if let Some(every) = every {
        rerun_loop(inner, id, run, every);
    }
}

/// Run `run` of a `once` service with `every` ended: after `every` start it again, unless it
/// was stopped or started meanwhile (the run number moved) or Neil is quitting. One thread
/// that waits, never overlapping: the next wait starts when the run it started ends.
fn rerun_loop(inner: &Arc<Inner>, id: i64, run: u64, every: Duration) {
    let w = Arc::downgrade(inner);
    std::thread::spawn(move || {
        let mut run = run;
        loop {
            if !nap(&w, id, run, every) {
                return;
            }
            let Some(inner) = w.upgrade() else { return };
            match spawn(&inner, id, true) {
                // The new run's end schedules the next one.
                Ok(()) => return,
                Err(e) => {
                    tracing::debug!(id, "service rerun failed: {e}");
                    match lock(&inner.map).get(&id) {
                        Some(s) => run = s.run,
                        None => return,
                    }
                }
            }
        }
    });
}

/// Sleeps `d` in short steps; `false` when `run` of `id` is no longer the current, ended one
/// (stopped, started again, forgotten) or the host is gone.
fn nap(w: &Weak<Inner>, id: i64, run: u64, d: Duration) -> bool {
    let until = Instant::now() + d;
    loop {
        {
            let Some(inner) = w.upgrade() else {
                return false;
            };
            let m = lock(&inner.map);
            if !m.get(&id).is_some_and(|s| s.run == run && s.pty.is_none()) {
                return false;
            }
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return true;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// Every [`RECONCILE_EVERY`] while `run` of `id` runs: a one-shot `kubectl get pods` with the
/// watch's selectors, its table handed to the watcher as a snapshot, so a deleted pod (a `-w`
/// table never says so) leaves the reading. One thread per run, no overlap (the next wait
/// starts after the last snapshot), argv only, output bounded and redacted, never in the log.
fn reconcile_loop(inner: &Arc<Inner>, id: i64, run: u64) {
    let w = Arc::downgrade(inner);
    std::thread::spawn(move || {
        loop {
            let ms = match w.upgrade() {
                Some(i) => i.reconcile_ms.load(Ordering::Relaxed),
                None => return,
            };
            let until = Instant::now() + Duration::from_millis(ms);
            while Instant::now() < until {
                if !current(&w, id, run) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(50).min(Duration::from_millis(ms)));
            }
            let Some(inner) = w.upgrade() else { return };
            let (argv, dir, env, since) = {
                let m = lock(&inner.map);
                let Some(s) = m.get(&id).filter(|s| s.run == run && s.pty.is_some()) else {
                    return;
                };
                let since = s
                    .watcher
                    .as_ref()
                    .map_or(0, neil_core::watch::Watcher::mark);
                (
                    neil_core::watch::reconcile_argv(&s.spec.argv),
                    s.dir.clone(),
                    inner.env.clone(),
                    since,
                )
            };
            let Some(argv) = argv else { return };
            let Some(text) = snapshot(&w, id, run, &argv, &dir, &env) else {
                continue;
            };
            let text = inner.redactor.redact(&text);
            let lines: Vec<&str> = text.lines().collect();
            let (changed, needs) = {
                let mut m = lock(&inner.map);
                let Some(s) = m.get_mut(&id).filter(|s| s.run == run) else {
                    return;
                };
                let changed = (s.watcher.as_mut()).is_some_and(|w| w.reconcile(&lines, since));
                if changed {
                    s.out_at = None;
                }
                (changed, changed && newly_needs(s))
            };
            if changed {
                announce(&inner, id, "service.out");
            }
            if needs {
                announce(&inner, id, "service.needs");
            }
        }
    });
}

fn current(w: &Weak<Inner>, id: i64, run: u64) -> bool {
    let Some(inner) = w.upgrade() else {
        return false;
    };
    let m = lock(&inner.map);
    m.get(&id).is_some_and(|s| s.run == run && s.pty.is_some())
}

/// Runs `argv` once (no shell, the service's scrubbed environment, no input, errors dropped)
/// and returns its first [`RECONCILE_BYTES`] of output. `None`: it did not run, failed, took
/// longer than [`RECONCILE_MAX`], or the row was stopped meanwhile (the child is killed).
fn snapshot(
    w: &Weak<Inner>,
    id: i64,
    run: u64,
    argv: &[String],
    dir: &Path,
    env: &[(String, String)],
) -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let (prog, args) = argv.split_first()?;
    let mut c = Command::new(prog);
    c.args(args)
        .current_dir(dir)
        .env_clear()
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = c.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = vec![];
        let _ = (&mut out).take(RECONCILE_BYTES).read_to_end(&mut buf);
        buf
    });
    let start = Instant::now();
    let ok = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st.success(),
            Ok(None) => {}
            Err(_) => break false,
        }
        if start.elapsed() > RECONCILE_MAX || !current(w, id, run) {
            let _ = child.kill();
            let _ = child.wait();
            break false;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let buf = reader.join().ok()?;
    ok.then(|| plain(&String::from_utf8_lossy(&buf)))
}

/// How long the exit waits for the output reader to drain after the process ended.
const DRAIN_WAIT: std::time::Duration = std::time::Duration::from_millis(500);

/// Whether `s` needs you now and did not before (the rising edge of [`View::needs`]).
fn newly_needs(s: &mut Svc) -> bool {
    let now = view_needs(s);
    let edge = now && !s.told;
    s.told = now;
    edge
}

fn view_needs(s: &Svc) -> bool {
    let failed =
        matches!(&s.phase, Phase::Exited(c) if *c != 0) || matches!(s.phase, Phase::Failed(_));
    failed
        || s.held
        || (s.phase != Phase::Stopped
            && (s.watcher.as_ref())
                .and_then(neil_core::watch::Watcher::summary)
                .is_some_and(|w| w.needs))
}

fn push_line(s: &mut Svc, line: String) {
    if s.port.is_none() {
        s.port = neil_core::port_hint::find(&line);
    }
    if let Some(w) = &mut s.watcher {
        w.feed(&line);
    }
    let line = match line.char_indices().nth(MAX_LINE) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line,
    };
    if s.lines.len() == MAX_LINES {
        s.lines.pop_front();
    }
    s.lines.push_back(line);
}

/// One chunk of output of run `run`: plain text, split into lines, the newest
/// [`MAX_LINES`] redacted and kept.
fn take_output(inner: &Inner, id: i64, run: u64, b: &[u8]) {
    let text = plain(&String::from_utf8_lossy(b));
    // Redaction is the costly part: it runs outside the lock, on whole lines only.
    let carry = {
        let mut m = lock(&inner.map);
        let Some(s) = m.get_mut(&id).filter(|s| s.run == run) else {
            return;
        };
        s.seen_output = true;
        std::mem::take(&mut s.partial)
    };
    let all = carry + &text;
    let (done, rest) = match all.rfind('\n') {
        Some(i) => (&all[..i], &all[i + 1..]),
        None => ("", all.as_str()),
    };
    let mut rest = rest.to_string();
    // A line that never ends is kept in pieces.
    if rest.len() > MAX_LINE * 4 {
        let cut = (0..=MAX_LINE * 4).rev().find(|i| rest.is_char_boundary(*i));
        rest = rest[..cut.unwrap_or(0)].to_string();
    }
    let lines: Vec<&str> = if done.is_empty() && !all.contains('\n') {
        vec![]
    } else {
        done.split('\n').collect()
    };
    let tail = &lines[lines.len().saturating_sub(MAX_LINES)..];
    let red = if tail.is_empty() {
        String::new()
    } else {
        inner.redactor.redact(&tail.join("\n"))
    };
    let (publish, needs) = {
        let mut m = lock(&inner.map);
        let Some(s) = m.get_mut(&id).filter(|s| s.run == run) else {
            return;
        };
        if !tail.is_empty() {
            for l in red.split('\n') {
                push_line(s, l.to_string());
            }
        }
        s.partial = rest;
        let needs = !tail.is_empty() && s.watcher.is_some() && newly_needs(s);
        if needs {
            // A state change: the views reload now, not on the next output tick.
            s.out_at = None;
        }
        let due = s.out_at.is_none_or(|t| t.elapsed() >= OUT_EVERY);
        if due {
            s.out_at = Some(Instant::now());
            s.dirty = false;
        } else {
            s.dirty = true;
        }
        (due, needs)
    };
    if publish {
        announce(inner, id, "service.out");
    }
    if needs {
        announce(inner, id, "service.needs");
    }
}

/// Sends the `service.out` a busy service held back (one thread per host, ends with it).
fn flusher(w: Weak<Inner>) {
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(OUT_EVERY);
            let Some(inner) = w.upgrade() else { return };
            let due: Vec<i64> = {
                let mut m = lock(&inner.map);
                (m.iter_mut())
                    .filter(|(_, s)| s.dirty)
                    .map(|(k, s)| {
                        s.dirty = false;
                        s.out_at = Some(Instant::now());
                        *k
                    })
                    .collect()
            };
            for id in due {
                announce(&inner, id, "service.out");
            }
        }
    });
}

/// A bus event for the views (in memory: never stored, no session of its own).
fn announce(inner: &Inner, id: i64, kind: &str) {
    let Some(bus) = &inner.bus else { return };
    bus.publish(Event {
        id: 0,
        session_id: format!("service-{id}").parse().unwrap_or_default(),
        ts: time::OffsetDateTime::now_utc(),
        kind: kind.into(),
        data: serde_json::json!({ "activity": id }),
    });
}

/// `s` as plain text: escape sequences dropped, a carriage return keeps only what follows
/// it on its line (progress bars), other control characters dropped (tabs become spaces).
pub fn plain(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut line_start = 0;
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => match it.next() {
                Some('[') => {
                    // CSI: parameters, then one final byte in `@`..=`~`.
                    for x in it.by_ref() {
                        if ('@'..='~').contains(&x) {
                            break;
                        }
                    }
                }
                Some(']' | 'P' | '_' | '^') => {
                    // OSC / DCS / APC / PM: up to BEL or ESC `\`.
                    while let Some(x) = it.next() {
                        if x == '\x07' {
                            break;
                        }
                        if x == '\x1b' {
                            it.next();
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' => {
                if it.peek() == Some(&'\n') {
                    continue;
                }
                out.truncate(line_start);
            }
            '\n' => {
                out.push('\n');
                line_start = out.len();
            }
            '\t' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Stops every service of `host` when Neil gets a signal that ends it (`SIGTERM`, `SIGHUP`,
/// `SIGQUIT`), then ends the process with the signal's usual code. Needs a tokio runtime.
/// `SIGINT` is the app's own quit (it drops the host on the way out).
#[cfg(unix)]
pub fn stop_on_signals(host: Arc<Host>) {
    use tokio::signal::unix::{SignalKind, signal};
    let kinds = [
        (SignalKind::terminate(), 15),
        (SignalKind::hangup(), 1),
        (SignalKind::quit(), 3),
    ];
    for (k, n) in kinds {
        let Ok(mut s) = signal(k) else { continue };
        let host = host.clone();
        tokio::spawn(neil_core::task::boxed(async move {
            if s.recv().await.is_some() {
                let h = host.clone();
                let _ =
                    tokio::task::spawn_blocking(move || h.shutdown(Duration::from_millis(2_500)))
                        .await;
                std::process::exit(128 + n);
            }
        }));
    }
}

#[cfg(not(unix))]
pub fn stop_on_signals(_host: Arc<Host>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_split_like_a_shell_without_expanding() {
        assert_eq!(
            words(r#"npm run dev -- --host "my box" 'a b' c\ d $HOME"#).unwrap(),
            [
                "npm", "run", "dev", "--", "--host", "my box", "a b", "c d", "$HOME"
            ]
        );
        assert_eq!(words("  ").unwrap(), Vec::<String>::new());
        assert_eq!(words("''").unwrap(), [""]);
        assert!(words("echo 'open").is_err());
    }

    #[test]
    fn the_field_text_names_mode_and_folder() {
        let s = Spec::from_text("once: cargo test -p core @ ~/src/widgets", None).unwrap();
        assert_eq!(s.mode, Mode::Once);
        assert_eq!(s.argv, ["cargo", "test", "-p", "core"]);
        assert_eq!(s.dir.as_deref(), Some("~/src/widgets"));
        let k = Spec::from_text("npm run dev", Some("acme/widgets".into())).unwrap();
        assert_eq!((k.mode, k.restart), (Mode::Keep, Restart::OnFailure));
        assert_eq!(k.dir, None);
        assert!(Spec::from_text("once:", None).is_err());
    }

    #[test]
    fn a_spec_round_trips_and_holds_no_environment() {
        let s = Spec {
            argv: vec!["npm".into(), "run".into(), "dev".into()],
            dir: Some("~/w".into()),
            repo: Some("acme/widgets".into()),
            mode: Mode::Once,
            restart: Restart::No,
            autostart: true,
            ..Default::default()
        };
        let v = s.to_json();
        assert_eq!(Spec::parse(&v).unwrap(), s);
        assert!(v.get("env").is_none());
        neil_core::plan::check_item_spec(&v).unwrap();
        assert_eq!(s.line(), "npm run dev");
        let q = Spec {
            argv: vec!["echo".into(), "a b".into(), "it's".into()],
            ..Default::default()
        };
        assert_eq!(q.line(), r#"echo 'a b' 'it'\''s'"#);
    }

    #[test]
    fn plain_drops_escapes_and_keeps_the_last_redraw() {
        assert_eq!(plain("\x1b[32mok\x1b[0m\r\n"), "ok\n");
        assert_eq!(plain("10%\r50%\r100%\ndone"), "100%\ndone");
        assert_eq!(plain("\x1b]0;title\x07a\tb"), "a b");
        assert_eq!(plain("x\x1b]8;;https://e\x1b\\y"), "xy");
    }
}
