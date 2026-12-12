//! Whether the window is in front (focused) and visible. The UI writes it on change; the
//! background pollers read it to back off while nobody looks, and wait on [`changed`] to
//! catch up at once when the window comes back.

use std::sync::OnceLock;
use std::sync::atomic::Ordering::Relaxed;
use tokio::sync::watch;

/// Window state as the pollers see it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Activity {
    /// The window has keyboard focus.
    pub focused: bool,
    /// The window is shown (not minimised or occluded).
    pub visible: bool,
}

impl Default for Activity {
    /// Until the UI says otherwise (or with no UI at all) everything counts as active, so a
    /// headless run polls at the normal rate.
    fn default() -> Self {
        Self {
            focused: true,
            visible: true,
        }
    }
}

fn chan() -> &'static watch::Sender<Activity> {
    static C: OnceLock<watch::Sender<Activity>> = OnceLock::new();
    C.get_or_init(|| watch::channel(Activity::default()).0)
}

/// Record the window state; wakes waiters only when it changed.
pub fn set(a: Activity) {
    chan().send_if_modified(|cur| {
        let changed = *cur != a;
        *cur = a;
        changed
    });
}

/// The current window state.
pub fn get() -> Activity {
    *chan().borrow()
}

/// A receiver that wakes when the window state changes.
pub fn changed() -> watch::Receiver<Activity> {
    chan().subscribe()
}

/// The poll period for a background job: `base` while the window is visible and focused,
/// `base * 4` while it is visible but unfocused, `base * 20` while hidden.
pub fn period(base: std::time::Duration) -> std::time::Duration {
    let a = get();
    match (a.visible, a.focused) {
        (true, true) => base,
        (true, false) => base * 4,
        (false, _) => base * 20,
    }
}

/// Sleep for [`period`]`(base)`, but return early when the window becomes active again
/// (a hidden window that comes back gets fresh data at once).
pub async fn sleep(base: std::time::Duration) {
    let mut rx = changed();
    let start = tokio::time::Instant::now();
    loop {
        let left = period(base).saturating_sub(start.elapsed());
        if left.is_zero() {
            return;
        }
        tokio::select! {
            _ = tokio::time::sleep(left) => return,
            r = rx.changed() => {
                if r.is_err() {
                    tokio::time::sleep(left).await;
                    return;
                }
                let a = *rx.borrow_and_update();
                if a.visible && a.focused {
                    return;
                }
            }
        }
    }
}

/// Terminal output arrived (any session). The PTY readers call [`output`] after each feed;
/// the UI waits on [`output_ready`] instead of polling the terminal. Pings coalesce.
fn out() -> &'static tokio::sync::Notify {
    static N: tokio::sync::Notify = tokio::sync::Notify::const_new();
    &N
}

/// Note that terminal output was fed (cheap; never blocks).
pub fn output() {
    if FEED_PROBE.load(std::sync::atomic::Ordering::Relaxed) {
        let t = probe_ns().max(1);
        let _ = FEED_NS.compare_exchange(0, t, Relaxed, Relaxed);
    }
    out().notify_one();
}

/// Latency probe (`NEIL_PERF=probe`): the time of the oldest output not yet taken by a
/// terminal read ([`take_feed`]); 0 = none. Off, [`output`] costs one relaxed load more.
static FEED_PROBE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static FEED_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Nanoseconds since the first call (a process clock for the probe).
pub fn probe_ns() -> u64 {
    static T0: OnceLock<std::time::Instant> = OnceLock::new();
    u64::try_from(T0.get_or_init(std::time::Instant::now).elapsed().as_nanos()).unwrap_or(u64::MAX)
}

/// A terminal view was held for a synchronized update (DEC 2026) until `at`: the window
/// reads the terminal again then, if no output wakes it first. Keeps the earliest.
static HOLD_AT: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);

/// See [`HOLD_AT`].
pub fn hold_until(at: std::time::Instant) {
    let mut h = HOLD_AT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if h.is_none_or(|t| at < t) {
        *h = Some(at);
    }
}

/// The pending hold's end, taken (`None`: no view is held).
pub fn take_hold() -> Option<std::time::Instant> {
    HOLD_AT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}

/// Start stamping output for the latency probe.
pub fn probe_feeds() {
    probe_ns();
    FEED_PROBE.store(true, Relaxed);
}

/// The stamp of the oldest output since the last call (0 = none), and clear it.
pub fn take_feed() -> u64 {
    FEED_NS.swap(0, Relaxed)
}

/// Threads that drain terminal output (the orchestrator's pump). The backends' readers
/// call [`output_pending`] when they hand over a chunk, so a pump parks until output
/// arrives instead of polling the queues.
fn pumps() -> &'static std::sync::RwLock<Vec<std::thread::Thread>> {
    static P: std::sync::RwLock<Vec<std::thread::Thread>> = std::sync::RwLock::new(Vec::new());
    &P
}

/// Register the calling thread as a pump (woken by [`output_pending`]).
pub fn register_pump() {
    let me = std::thread::current();
    let mut p = pumps()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if !p.iter().any(|t| t.id() == me.id()) {
        p.push(me);
    }
}

/// Undo [`register_pump`] for the calling thread.
pub fn unregister_pump() {
    let id = std::thread::current().id();
    pumps()
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .retain(|t| t.id() != id);
}

/// A backend queued terminal output for a pump (cheap; never blocks on the pump).
pub fn output_pending() {
    for t in pumps()
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .iter()
    {
        t.unpark();
    }
}

/// Data the board shows changed outside the bus: a write to the database (this process or
/// another one), a registry or config file, a deep link, a workflow log line. The GUI
/// re-reads the board on it instead of every second. Pings coalesce.
fn data() -> &'static tokio::sync::Notify {
    static N: tokio::sync::Notify = tokio::sync::Notify::const_new();
    &N
}

/// Note a change of board data (cheap; never blocks).
pub fn data_changed() {
    data().notify_one();
}

/// Wait until board data changed since the last wait returned.
pub async fn data_changed_ready() {
    data().notified().await;
}

static DATA_WATCH: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The file watcher behind [`data_changed`] is running. Until it is (or when it failed),
/// the GUI keeps reading the board every second.
pub fn set_data_watch(ok: bool) {
    DATA_WATCH.store(ok, std::sync::atomic::Ordering::Relaxed);
}

/// See [`set_data_watch`].
pub fn data_watch() -> bool {
    DATA_WATCH.load(std::sync::atomic::Ordering::Relaxed)
}

/// Wait until terminal output was fed since the last wait returned.
pub async fn output_ready() {
    out().notified().await;
}

static PTY_RESIZES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A PTY was asked to change size (a session's grid or a shell's). One relaxed add; the
/// stage probe (`NEIL_PERF=1`, PLAN 13.6) reads the total: no app event may move it
/// (stage-spec §8, I14).
pub fn pty_resized() {
    PTY_RESIZES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// How many PTY resizes were asked since the process started.
pub fn pty_resizes() -> u64 {
    PTY_RESIZES.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn period_backs_off() {
        let b = Duration::from_secs(10);
        set(Activity {
            focused: true,
            visible: true,
        });
        assert_eq!(period(b), b);
        set(Activity {
            focused: false,
            visible: true,
        });
        assert_eq!(period(b), b * 4);
        set(Activity {
            focused: false,
            visible: false,
        });
        assert_eq!(period(b), b * 20);
        set(Activity::default());
    }
}
