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

#[cfg(test)]
mod tests {
    use super::*;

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
