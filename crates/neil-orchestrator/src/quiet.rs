//! Quiet-edge bookkeeping: when a session's output last reached its terminal, and when its
//! screen is next worth reading. The 5 s tick reads every screen; this lets one session be
//! read [`QUIET`] after its output stops (a quiet frame is a complete frame), so an ask is
//! seen in well under a second. Lock-free: written by the pump, read by the prober.
use std::{
    sync::{
        OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// Output must stop for this long before the screen is read.
pub const QUIET: Duration = Duration::from_millis(200);
/// Least time between two reads of one session's screen (at most 2 a second).
pub const MIN_GAP: Duration = Duration::from_millis(500);

/// Milliseconds on a process-wide monotonic clock, never 0 (0 means "none" below).
pub(crate) fn now_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

#[derive(Default)]
pub(crate) struct Quiet {
    /// When output was last fed and not yet read by a probe; 0 = none.
    out: AtomicU64,
    /// When the screen was last read; 0 = never.
    probed: AtomicU64,
    /// A read asked for at this time whatever the output does (idle confirmation); 0 = none.
    recheck: AtomicU64,
    /// A hook asked for the next read.
    hook: AtomicBool,
    /// When a hook said a permission prompt is up, until a read settles it; 0 = none.
    hint: AtomicU64,
    /// When output or a hook last came from the session; 0 = not yet looked at.
    signal: AtomicU64,
}

impl Quiet {
    /// Output reached the terminal.
    pub(crate) fn output(&self, now: u64) {
        self.out.store(now, Relaxed);
        self.signal.store(now, Relaxed);
    }

    /// When output or a hook last came; the first call starts the clock at `now`.
    pub(crate) fn last_signal(&self, now: u64) -> u64 {
        match self.signal.compare_exchange(0, now, Relaxed, Relaxed) {
            Ok(_) => now,
            Err(t) => t,
        }
    }

    /// The unread-output mark, taken before a probe reads the screen ([`Self::probed`]).
    pub(crate) fn mark(&self) -> u64 {
        self.out.load(Relaxed)
    }

    /// A probe read the screen as it was at `mark`. Output fed since keeps the session due.
    pub(crate) fn probed(&self, now: u64, mark: u64) {
        let _ = self.out.compare_exchange(mark, 0, Relaxed, Relaxed);
        self.recheck.store(0, Relaxed);
        self.probed.store(now, Relaxed);
    }

    /// Read the screen again at `at` even if no output comes.
    /// The earliest time asked for since the last read wins.
    pub(crate) fn recheck_at(&self, at: u64) {
        // CAS loop (`fetch_update` is deprecated on newer toolchains, `try_update` not on ours).
        let mut cur = self.recheck.load(Relaxed);
        while cur == 0 || at < cur {
            match self
                .recheck
                .compare_exchange_weak(cur, at, Relaxed, Relaxed)
            {
                Ok(_) => break,
                Err(now) => cur = now,
            }
        }
    }

    /// A hook of the session's claude fired (`event`, one of `crate::hooks::EVENTS`): read
    /// the screen now, or as soon as [`MIN_GAP`] allows. A hint, never a state.
    pub(crate) fn hook_wake(&self, now: u64, event: &'static str) {
        if event == "permission" {
            // The first hint stands until a read settles it.
            let _ = self.hint.compare_exchange(0, now, Relaxed, Relaxed);
        }
        self.hook.store(true, Relaxed);
        self.recheck.store(now, Relaxed);
        self.signal.store(now, Relaxed);
    }

    /// When the pending permission hint came.
    pub(crate) fn hint(&self) -> Option<u64> {
        Some(self.hint.load(Relaxed)).filter(|t| *t != 0)
    }

    /// The hint of time `at` is settled (a newer one stays).
    pub(crate) fn clear_hint(&self, at: u64) {
        let _ = self.hint.compare_exchange(at, 0, Relaxed, Relaxed);
    }

    /// Whether a hook asked for the read that starts now (taken before the screen is read).
    pub(crate) fn take_hook(&self) -> bool {
        self.hook.swap(false, Relaxed)
    }

    /// When the screen should next be read; `None` while there is nothing new to read.
    pub(crate) fn due(&self) -> Option<u64> {
        let quiet = match self.out.load(Relaxed) {
            0 => None,
            t => Some(t + QUIET.as_millis() as u64),
        };
        let recheck = match self.recheck.load(Relaxed) {
            0 => None,
            t => Some(t),
        };
        let want = match (quiet, recheck) {
            (Some(a), Some(b)) => a.min(b),
            (a, b) => a.or(b)?,
        };
        Some(match self.probed.load(Relaxed) {
            0 => want,
            p => want.max(p + MIN_GAP.as_millis() as u64),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn due_after_the_quiet_window_and_only_with_unread_output() {
        let q = Quiet::default();
        assert_eq!(q.due(), None);
        q.output(1000);
        assert_eq!(q.due(), Some(1200));
        // More output moves the edge.
        q.output(1150);
        assert_eq!(q.due(), Some(1350));
        let mark = q.mark();
        q.probed(1350, mark);
        assert_eq!(q.due(), None, "read: nothing new");
    }

    #[test]
    fn output_during_a_probe_keeps_it_due() {
        let q = Quiet::default();
        q.output(1000);
        let mark = q.mark();
        q.output(1201);
        q.probed(1202, mark);
        assert_eq!(
            q.due(),
            Some(1702),
            "fed after the mark; not before the gap"
        );
    }

    #[test]
    fn at_most_two_probes_a_second() {
        let q = Quiet::default();
        let (mut now, mut probes) = (1u64, 0);
        // A burst every 250 ms (each followed by 200 ms of quiet) for 10 s.
        while now < 10_001 {
            if (now - 1) % 250 == 0 {
                q.output(now);
            }
            if q.due().is_some_and(|d| d <= now) {
                let mark = q.mark();
                q.probed(now, mark);
                probes += 1;
            }
            now += 1;
        }
        assert!((18..=20).contains(&probes), "{probes} probes in 10 s");
    }

    #[test]
    fn hook_wakes_are_rate_limited_like_output() {
        let q = Quiet::default();
        q.probed(1000, 0);
        let mut reads = 0;
        // A datagram every millisecond for 3 s.
        for now in 1001..4001u64 {
            q.hook_wake(now, "stop");
            if q.due().is_some_and(|d| d <= now) {
                assert!(q.take_hook());
                q.probed(now, q.mark());
                reads += 1;
            }
        }
        assert!((5..=6).contains(&reads), "{reads} reads in 3 s");
        assert!(!q.take_hook() || q.due().is_some());
    }

    #[test]
    fn permission_hint_stands_until_settled_and_rechecks_merge() {
        let q = Quiet::default();
        q.hook_wake(1000, "stop");
        assert_eq!(q.hint(), None);
        q.hook_wake(1100, "permission");
        q.hook_wake(1200, "permission");
        assert_eq!(q.hint(), Some(1100), "the first one");
        q.clear_hint(1200);
        assert_eq!(q.hint(), Some(1100));
        q.clear_hint(1100);
        assert_eq!(q.hint(), None);
        q.probed(1300, q.mark());
        q.recheck_at(3100);
        q.recheck_at(2020);
        q.recheck_at(2500);
        assert_eq!(q.due(), Some(2020), "the earliest");
    }

    #[test]
    fn recheck_is_due_without_output_and_cleared_by_a_probe() {
        let q = Quiet::default();
        q.probed(1000, 0);
        q.recheck_at(1700);
        assert_eq!(q.due(), Some(1700));
        q.probed(1700, q.mark());
        assert_eq!(q.due(), None);
    }
}
