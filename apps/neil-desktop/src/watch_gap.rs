//! Leading-edge throttle for the data-folder watcher (plan 5.4): the first change after a
//! quiet spell wakes the board at once; a storm wakes it at most once per `gap`, and the
//! change that ends the storm still gets one last read.
use std::time::{Duration, Instant};

/// Smallest time between two board wake-ups caused by file events.
pub const MIN_GAP: Duration = Duration::from_millis(100);

#[derive(Debug)]
pub struct Gap {
    gap: Duration,
    last: Option<Instant>,
}

impl Gap {
    pub fn new(gap: Duration) -> Self {
        Self { gap, last: None }
    }
    /// How long to hold an event seen at `now` before waking the board.
    pub fn wait(&self, now: Instant) -> Duration {
        self.last.map_or(Duration::ZERO, |l| {
            self.gap.saturating_sub(now.saturating_duration_since(l))
        })
    }
    /// The board was woken at `now`.
    pub fn fired(&mut self, now: Instant) {
        self.last = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_event_after_quiet_is_not_delayed() {
        let mut g = Gap::new(MIN_GAP);
        let t0 = Instant::now();
        assert_eq!(g.wait(t0), Duration::ZERO);
        g.fired(t0);
        assert_eq!(g.wait(t0 + Duration::from_secs(1)), Duration::ZERO);
        assert_eq!(
            g.wait(t0 + Duration::from_millis(30)),
            Duration::from_millis(70)
        );
    }

    /// An event every millisecond for 10 s: at most 10 reads a second.
    #[test]
    fn storm_reads_at_most_ten_per_second() {
        let mut g = Gap::new(MIN_GAP);
        let t0 = Instant::now();
        let (mut now, end) = (t0, t0 + Duration::from_secs(10));
        let mut fired = 0u32;
        while now < end {
            // first pending event is seen at `now`; hold it, drain the rest, wake
            now += g.wait(now);
            g.fired(now);
            fired += 1;
            now += Duration::from_millis(1); // next event after the wake
        }
        assert!(fired <= 100 + 1, "{fired} reads in 10 s");
        assert!(fired >= 90, "{fired}: throttle too slow");
    }
}
