//! Focus mode (docs/research/round-3-plan.md §2.6): for a while only what needs the person
//! gets through. Every notify kind except `question_waiting` (and `test`) is held; when focus
//! ends the held items come out as one summary.
//!
//! Pure state plus a process-wide instance. No I/O, no clock: callers pass `now` (unix s).
//! Memory only: a restart ends focus and drops what was held.
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Longest focus, in minutes (same bound as `[focus] default_minutes`).
pub const MAX_MINUTES: u32 = 1440;
/// The most held items kept; the rest are only counted.
pub const MAX_HELD: usize = 200;
/// Kinds that pass while focus is on.
pub const PASS: [&str; 2] = ["question_waiting", "test"];

/// One notification that was held.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub kind: String,
    pub title: String,
}

/// What comes out when focus ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Summary {
    pub title: String,
    pub body: String,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Focus {
    until: Option<i64>,
    held: Vec<Held>,
    dropped: usize,
}

impl Focus {
    /// Starts focus for `minutes` (clamped to 1..=[`MAX_MINUTES`]); returns its end. A start
    /// while on moves the end and keeps what was held.
    pub fn start(&mut self, now: i64, minutes: u32) -> i64 {
        let end = now + i64::from(minutes.clamp(1, MAX_MINUTES)) * 60;
        self.until = Some(end);
        end
    }

    pub fn until(&self) -> Option<i64> {
        self.until
    }

    /// On at `now`.
    pub fn active(&self, now: i64) -> bool {
        self.until.is_some_and(|t| now < t)
    }

    /// Whether a notification of `kind` is held at `now`: `true` means do not show it (it is
    /// kept for the summary). After the end time nothing is held; [`Focus::end_if_due`]
    /// gives the summary.
    pub fn hold(&mut self, now: i64, kind: &str, title: &str) -> bool {
        if !self.active(now) || PASS.contains(&kind) {
            return false;
        }
        if self.held.len() < MAX_HELD {
            self.held.push(Held {
                kind: kind.to_string(),
                title: title.chars().take(120).collect(),
            });
        } else {
            self.dropped += 1;
        }
        true
    }

    /// Ends focus now (early). The summary when anything was held.
    pub fn stop(&mut self) -> Option<Summary> {
        self.until = None;
        self.summary()
    }

    /// Ends focus when its time has come; the summary when anything was held. `None` while
    /// it runs, when it is off, and after the summary was taken (so it comes once).
    pub fn end_if_due(&mut self, now: i64) -> Option<Summary> {
        match self.until {
            Some(t) if now >= t => self.stop(),
            _ => None,
        }
    }

    fn summary(&mut self) -> Option<Summary> {
        let held = std::mem::take(&mut self.held);
        let dropped = std::mem::take(&mut self.dropped);
        let count = held.len() + dropped;
        if count == 0 {
            return None;
        }
        let mut by: BTreeMap<&str, usize> = BTreeMap::new();
        for h in &held {
            *by.entry(h.kind.as_str()).or_default() += 1;
        }
        let mut parts: Vec<String> = by.iter().map(|(k, n)| format!("{n} {k}")).collect();
        if dropped > 0 {
            parts.push(format!("{dropped} more"));
        }
        Some(Summary {
            title: format!("Focus ended: {count} held"),
            body: parts.join(", "),
            count,
        })
    }
}

fn global() -> &'static Mutex<Focus> {
    static G: OnceLock<Mutex<Focus>> = OnceLock::new();
    G.get_or_init(|| Mutex::new(Focus::default()))
}

fn with<T>(f: impl FnOnce(&mut Focus) -> T) -> T {
    f(&mut global().lock().unwrap_or_else(|e| e.into_inner()))
}

/// Process focus: start (returns the end time).
pub fn start(now: i64, minutes: u32) -> i64 {
    with(|f| f.start(now, minutes))
}
/// Process focus: end early; the summary to show.
pub fn stop() -> Option<Summary> {
    with(Focus::stop)
}
/// Process focus: the summary when the time is up (call from a tick).
pub fn end_if_due(now: i64) -> Option<Summary> {
    with(|f| f.end_if_due(now))
}
/// Process focus: the notifier asks before it shows a notification.
pub fn hold(now: i64, kind: &str, title: &str) -> bool {
    with(|f| f.hold(now, kind, title))
}
/// Process focus: the end time while on.
pub fn until(now: i64) -> Option<i64> {
    with(|f| f.until().filter(|_| f.active(now)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_all_but_questions_and_delivers_one_summary() {
        let mut f = Focus::default();
        assert!(!f.hold(0, "session_done", "x"), "off: nothing held");
        assert_eq!(f.start(0, 30), 1800);
        assert!(f.hold(10, "session_done", "a"));
        assert!(f.hold(11, "session_done", "b"));
        assert!(f.hold(12, "ci_failed", "c"));
        assert!(!f.hold(13, "question_waiting", "q"));
        assert!(!f.hold(13, "test", "t"));
        assert_eq!(f.end_if_due(1799), None);
        let s = f.end_if_due(1800).unwrap();
        assert_eq!(s.count, 3);
        assert_eq!(s.body, "1 ci_failed, 2 session_done");
        assert_eq!(f.end_if_due(1900), None, "once");
        assert!(!f.active(1800));
    }

    #[test]
    fn early_stop_and_empty_focus() {
        let mut f = Focus::default();
        f.start(0, 5);
        assert_eq!(f.stop(), None);
        f.start(0, 5);
        f.hold(1, "digest", "d");
        assert_eq!(f.stop().unwrap().count, 1);
    }

    #[test]
    fn minutes_are_clamped_and_extra_items_only_counted() {
        let mut f = Focus::default();
        assert_eq!(f.start(0, 0), 60);
        assert_eq!(f.start(0, 99_999), 86_400);
        for _ in 0..MAX_HELD + 5 {
            f.hold(1, "mention", "m");
        }
        let s = f.stop().unwrap();
        assert_eq!(s.count, MAX_HELD + 5);
        assert!(s.body.ends_with("5 more"));
    }
}
