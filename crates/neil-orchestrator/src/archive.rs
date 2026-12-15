use neil_core::config::Thresholds;
use neil_storage::ArchiveCandidate;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};

/// How often the sweep runs when nothing ended in between.
pub const SWEEP_SECS: i64 = 60;

/// Child Exited/Terminated for >= threshold, parent known, not red, never brought back by a
/// person. Never roots. The storage query already holds the status, light and parent rules;
/// this is the time rule.
pub fn due(c: &ArchiveCandidate, now: i64, th: &Thresholds) -> bool {
    !c.unarchived
        && c.exited_at
            .is_some_and(|t| now.saturating_sub(t) >= th.auto_archive_after_secs as i64)
}

/// When the auto-archive sweep runs: when a session ended, and every [`SWEEP_SECS`] (the
/// threshold is time based, so a quiet fleet still needs the sweep).
pub struct Gate {
    ended: AtomicBool,
    last: AtomicI64,
}

impl Default for Gate {
    fn default() -> Self {
        Self {
            ended: AtomicBool::new(true),
            last: AtomicI64::new(i64::MIN),
        }
    }
}

impl Gate {
    /// A `session.exited` was recorded.
    pub fn exited(&self) {
        self.ended.store(true, Ordering::Relaxed);
    }
    /// True when the sweep should run now (and arms the next one).
    pub fn due(&self, now: i64) -> bool {
        let ended = self.ended.swap(false, Ordering::Relaxed);
        let last = self.last.load(Ordering::Relaxed);
        if ended || now.saturating_sub(last) >= SWEEP_SECS {
            self.last.store(now, Ordering::Relaxed);
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runs_first_then_on_exit_then_every_minute() {
        let g = Gate::default();
        assert!(g.due(1000));
        assert!(!g.due(1001));
        assert!(!g.due(1059));
        assert!(g.due(1060));
        g.exited();
        assert!(g.due(1061));
        assert!(!g.due(1062));
    }
}
