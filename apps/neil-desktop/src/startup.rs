//! Start-phase timing (PLAN 6.1) and the first-frame gate (6.2).
//!
//! With `NEIL_PERF` set (the perf probe's switch, `scripts/perf-probe.sh`), every start step
//! prints one stderr line next to the window's `neil-perf first-frame <ms>`:
//! `neil-perf span <name> <ms the step took> at <ms since process start>`.
//! Without it nothing is measured or printed.

use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Step clock: each mark reports the time since the one before.
pub struct Spans {
    start: Instant,
    last: Mutex<Instant>,
}

impl Spans {
    /// `start`: when the process started; the first span counts from there.
    pub fn new(start: Instant) -> Self {
        Self {
            start,
            last: Mutex::new(start),
        }
    }

    /// The line for step `name` ending at `now`.
    pub fn mark_at(&self, name: &str, now: Instant) -> String {
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let took = now.saturating_duration_since(*last);
        *last = (*last).max(now);
        line(name, took, now.saturating_duration_since(self.start))
    }
}

fn line(name: &str, took: Duration, at: Duration) -> String {
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    format!("neil-perf span {name} {:.1} at {:.0}", ms(took), ms(at))
}

static SPANS: OnceLock<Option<Spans>> = OnceLock::new();

fn spans() -> Option<&'static Spans> {
    SPANS
        .get_or_init(|| {
            std::env::var_os("NEIL_PERF")
                .is_some()
                .then(|| Spans::new(process_start()))
        })
        .as_ref()
}

/// A start step ended (no-op without `NEIL_PERF`).
pub fn span(name: &str) {
    if let Some(s) = spans() {
        eprintln!("{}", s.mark_at(name, Instant::now()));
    }
}

/// When the process started (Linux: from /proc, so the time before `main` and before a
/// re-exec counts, like the window's first-frame number); elsewhere, now.
fn process_start() -> Instant {
    let up = std::fs::read_to_string("/proc/self/stat")
        .ok()
        .and_then(|t| {
            let f: Vec<&str> = t.rsplit_once(')')?.1.split_whitespace().collect();
            let ticks: f64 = f.get(19)?.parse().ok()?;
            let boot: f64 = std::fs::read_to_string("/proc/uptime")
                .ok()?
                .split_whitespace()
                .next()?
                .parse()
                .ok()?;
            Some((boot - ticks / 100.0).max(0.0))
        });
    let now = Instant::now();
    now.checked_sub(Duration::from_secs_f64(up.unwrap_or(0.0)))
        .unwrap_or(now)
}

/// After the window's first board read, the frame still has to be laid out and painted.
pub const GRACE: Duration = Duration::from_millis(250);
/// Deferred work starts this long after wiring at the latest (no window, or one that
/// never reads).
pub const MAX_WAIT: Duration = Duration::from_secs(3);

/// Opens when the window has read everything its first frame shows (PLAN 6.2). Work that
/// the first frame does not need waits on it, so it takes neither the database nor a
/// runtime worker from that frame.
pub struct FirstRead(tokio::sync::watch::Sender<bool>);

impl Default for FirstRead {
    fn default() -> Self {
        Self(tokio::sync::watch::Sender::new(false))
    }
}

impl FirstRead {
    /// The first read is done. True the first time.
    pub fn open(&self) -> bool {
        !self.0.send_replace(true)
    }

    /// Returns [`GRACE`] after the gate opened (at once when it already was), or after
    /// `max`, whichever is first.
    pub async fn wait(&self, max: Duration) {
        let mut rx = self.0.subscribe();
        if *rx.borrow() {
            return;
        }
        let opened = async {
            let _ = rx.wait_for(|open| *open).await;
            tokio::time::sleep(GRACE).await;
        };
        let _ = tokio::time::timeout(max, opened).await;
    }
}

static FIRST_READ: OnceLock<FirstRead> = OnceLock::new();

fn first() -> &'static FirstRead {
    FIRST_READ.get_or_init(FirstRead::default)
}

/// The window read its first board (or there is no window): deferred work may start.
pub fn first_read() {
    if first().open() {
        span("first-read");
    }
}

/// Wait for [`first_read`] (see [`FirstRead::wait`]).
pub async fn after_first_frame() {
    first().wait(MAX_WAIT).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// PLAN 6.2: deferred start work waits for the window's first board read, then a
    /// little longer so the frame is painted first.
    #[tokio::test(start_paused = true)]
    async fn deferred_work_waits_for_the_first_read() {
        let g = std::sync::Arc::new(FirstRead::default());
        let w = {
            let g = g.clone();
            tokio::spawn(async move { g.wait(Duration::from_secs(3)).await })
        };
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(!w.is_finished(), "nothing starts before the first read");
        assert!(g.open(), "the first read opens the gate");
        assert!(!g.open(), "once");
        tokio::time::sleep(GRACE - Duration::from_millis(1)).await;
        assert!(!w.is_finished(), "the frame is painted first");
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert!(w.is_finished());
        // already open (safe mode ended in an open window): no wait at all
        let t = tokio::time::Instant::now();
        g.wait(Duration::from_secs(3)).await;
        assert_eq!(t.elapsed(), Duration::ZERO);
    }

    /// No window ever reads (headless, a stuck toolkit): the work still starts.
    #[tokio::test(start_paused = true)]
    async fn deferred_work_starts_without_a_window() {
        let g = FirstRead::default();
        let t = tokio::time::Instant::now();
        g.wait(Duration::from_secs(3)).await;
        assert_eq!(t.elapsed(), Duration::from_secs(3));
    }

    #[test]
    fn spans_report_each_step_and_the_time_since_start() {
        let t0 = Instant::now();
        let s = Spans::new(t0);
        let ms = Duration::from_millis;
        assert_eq!(
            s.mark_at("exec", t0 + ms(40)),
            "neil-perf span exec 40.0 at 40"
        );
        assert_eq!(
            s.mark_at("wire", t0 + ms(65)),
            "neil-perf span wire 25.0 at 65"
        );
        // a mark from another thread that carries an older time never goes negative
        assert_eq!(
            s.mark_at("late", t0 + ms(50)),
            "neil-perf span late 0.0 at 50"
        );
        assert_eq!(
            s.mark_at("next", t0 + ms(70)),
            "neil-perf span next 5.0 at 70"
        );
    }
}
