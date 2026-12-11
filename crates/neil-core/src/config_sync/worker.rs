//! The background syncer: one thread per process. It looks at the allowlisted files every
//! 2 s, commits and pushes 10 s after the last change, and pulls on start and every 5 min.
//! The UI only reads [`status`] and sends [`poke`]; nothing here runs on the UI thread.

use super::engine::{self, Problem, Report};
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    time::Duration,
};

/// Quiet time after the last change before a commit + push.
pub const DEBOUNCE_SECS: i64 = 10;
/// Pull interval while all is well.
pub const PERIOD_SECS: i64 = 300;
/// Retry interval after the remote could not be reached.
pub const RETRY_SECS: i64 = 60;
const TICK: Duration = Duration::from_secs(2);

/// What the UI shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The config folder (`None`: no worker in this process).
    pub dir: Option<PathBuf>,
    pub on: bool,
    pub remote: Option<String>,
    /// A round runs now.
    pub busy: bool,
    /// Local changes wait for the debounce.
    pub pending: bool,
    pub last_ok: Option<i64>,
    pub ahead: u32,
    pub behind: u32,
    pub problem: Option<Problem>,
}

impl Status {
    /// Reads the folder's settings (cheap git calls; never the network).
    pub fn read(dir: &Path) -> Self {
        Self {
            dir: Some(dir.to_path_buf()),
            on: engine::enabled(dir),
            remote: engine::remote(dir),
            last_ok: engine::last_ok(dir),
            problem: engine::conflict(dir).map(Problem::Conflict),
            ..Self::default()
        }
    }

    fn apply(&mut self, r: &Report, now: i64) {
        self.ahead = r.ahead;
        self.behind = r.behind;
        if r.problem.is_none() {
            self.last_ok = Some(now);
        }
        self.problem = r.problem.clone();
    }
}

/// When the next round is due (pure; the worker's clock is the caller's).
#[derive(Clone, Debug, Default)]
pub struct Timer {
    fp: Option<u64>,
    dirty_since: Option<i64>,
    next_pull: i64,
}

impl Timer {
    /// Sees the files' fingerprint at `now`; `true` when a round is due.
    pub fn due(&mut self, fp: u64, now: i64) -> bool {
        match self.fp {
            None => self.fp = Some(fp),
            Some(old) if old != fp => {
                self.fp = Some(fp);
                self.dirty_since = Some(now);
            }
            _ => {}
        }
        self.dirty_since
            .is_some_and(|d| now - d >= DEBOUNCE_SECS)
            || now >= self.next_pull
    }

    pub fn pending(&self) -> bool {
        self.dirty_since.is_some()
    }

    /// A round ran at `now`; `fp` is the fingerprint after it (a merge may change files).
    pub fn ran(&mut self, fp: u64, now: i64, r: &Report) {
        self.fp = Some(fp);
        self.dirty_since = None;
        self.next_pull = now
            + match r.problem {
                Some(Problem::Offline(_) | Problem::Error(_)) => RETRY_SECS,
                _ => PERIOD_SECS,
            };
    }
}

/// What the UI asks of the worker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmd {
    /// Run a round now.
    Now,
    /// The settings changed (turned on/off, repository, resolved): re-read them, then a round.
    Reload,
}

type Notify = Box<dyn Fn() + Send>;

static STATUS: Mutex<Option<Status>> = Mutex::new(None);
static TX: Mutex<Option<Sender<Cmd>>> = Mutex::new(None);
static NOTIFY: Mutex<Option<Notify>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The worker's status (default: no worker in this process).
pub fn status() -> Status {
    lock(&STATUS).clone().unwrap_or_default()
}

/// Asks the worker; `false` when there is none.
pub fn poke(c: Cmd) -> bool {
    lock(&TX).as_ref().is_some_and(|t| t.send(c).is_ok())
}

/// Called (on the worker thread) after each status change, e.g. to wake the UI loop.
pub fn on_change(f: impl Fn() + Send + 'static) {
    *lock(&NOTIFY) = Some(Box::new(f));
}

fn set(s: &Status) {
    let changed = {
        let mut g = lock(&STATUS);
        let c = g.as_ref() != Some(s);
        *g = Some(s.clone());
        c
    };
    if changed && let Some(f) = lock(&NOTIFY).as_ref() {
        f();
    }
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Starts the worker for `dir` (once per process; later calls do nothing).
pub fn start(dir: PathBuf) {
    let mut tx = lock(&TX);
    if tx.is_some() {
        return;
    }
    let (t, rx) = mpsc::channel();
    *tx = Some(t);
    drop(tx);
    let _ = std::thread::Builder::new()
        .name("neil-config-sync".into())
        .spawn(move || {
            let mut st = Status::read(&dir);
            set(&st);
            let mut timer = Timer::default();
            loop {
                let mut force = false;
                match rx.recv_timeout(TICK) {
                    Ok(Cmd::Now) => force = true,
                    Ok(Cmd::Reload) => {
                        let keep = (st.ahead, st.behind);
                        st = Status::read(&dir);
                        (st.ahead, st.behind) = keep;
                        force = true;
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
                if !st.on {
                    set(&st);
                    continue;
                }
                let t = now();
                let due = timer.due(engine::fingerprint(&dir), t);
                st.pending = timer.pending();
                if !(due || force) || matches!(st.problem, Some(Problem::Conflict(_))) {
                    set(&st);
                    continue;
                }
                st.busy = true;
                set(&st);
                let r = engine::sync(&dir, t);
                st.busy = false;
                st.apply(&r, t);
                timer.ran(engine::fingerprint(&dir), t, &r);
                st.pending = false;
                set(&st);
            }
        });
}
