//! Look schedule of a watched Slack thread (docs/research/round-3-plan.md §2.3, H28).
//! Pure: the caller passes the clock. Backoff 5, 15, 60 min (then 60 min), stop after 24 h,
//! a cap of looks per day. "Look now" skips the wait, never the cap (H28).

/// Wait before the next look, by number of looks without a finding: 5, 15, then 60 min.
pub const BACKOFF_SECS: [i64; 3] = [300, 900, 3600];
/// A watch ends 24 h after it started.
pub const STOP_AFTER_SECS: i64 = 86_400;
/// Default looks per thread per day (plan §6).
pub const DEFAULT_DAILY_CAP: u32 = 24;

/// Poll state of one thread (the stored row, without the cursor text).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch {
    /// When the watch began (unix seconds).
    pub started: i64,
    /// Looks since the last finding; picks the backoff step.
    pub attempt: u32,
    /// Earliest time of the next look.
    pub next_look: i64,
    pub looks_today: u32,
    /// Day number (`now / 86400`) that `looks_today` counts for.
    pub day: i64,
}

/// What to do with a watch now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    Look,
    /// Not yet; the time of the next look.
    Wait(i64),
    /// The day's look cap is spent: the state reads `capped`.
    Capped,
    /// 24 h passed: stop watching.
    Expired,
}

pub fn day_of(now: i64) -> i64 {
    now.div_euclid(86_400)
}

impl Watch {
    /// A new watch: first look after the first backoff step.
    pub fn new(now: i64) -> Self {
        Self {
            started: now,
            attempt: 0,
            next_look: now + BACKOFF_SECS[0],
            looks_today: 0,
            day: day_of(now),
        }
    }

    /// Looks counted for today (zero after midnight).
    pub fn looks(&self, now: i64) -> u32 {
        if self.day == day_of(now) {
            self.looks_today
        } else {
            0
        }
    }

    pub fn decide(&self, now: i64, cap: u32) -> Decision {
        if now - self.started >= STOP_AFTER_SECS {
            Decision::Expired
        } else if self.looks(now) >= cap {
            Decision::Capped
        } else if now < self.next_look {
            Decision::Wait(self.next_look)
        } else {
            Decision::Look
        }
    }

    /// Records one look. A finding restarts the backoff; none steps it up.
    pub fn after_look(&mut self, now: i64, found: bool) {
        self.looks_today = self.looks(now) + 1;
        self.day = day_of(now);
        self.attempt = if found {
            0
        } else {
            self.attempt.saturating_add(1)
        };
        self.next_look = now + BACKOFF_SECS[(self.attempt as usize).min(BACKOFF_SECS.len() - 1)];
    }

    /// "Look now": due at once. `decide` still applies the cap and the 24 h stop.
    pub fn look_now(&mut self, now: i64) {
        self.next_look = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: i64 = 1_700_000_000;

    #[test]
    fn backoff_steps_5_15_60_60() {
        let mut w = Watch::new(T0);
        assert_eq!(w.decide(T0 + 299, 24), Decision::Wait(T0 + 300));
        let mut t = T0 + 300;
        let mut gaps = vec![];
        for _ in 0..4 {
            assert_eq!(w.decide(t, 24), Decision::Look);
            w.after_look(t, false);
            gaps.push(w.next_look - t);
            t = w.next_look;
        }
        assert_eq!(gaps, [900, 3600, 3600, 3600]);
    }

    #[test]
    fn finding_restarts_backoff() {
        let mut w = Watch::new(T0);
        w.after_look(T0 + 300, false);
        w.after_look(T0 + 1200, true);
        assert_eq!(w.next_look, T0 + 1200 + 300);
        assert_eq!(w.attempt, 0);
    }

    #[test]
    fn stops_after_24h() {
        let w = Watch::new(T0);
        assert_eq!(w.decide(T0 + STOP_AFTER_SECS - 1, 24), Decision::Look);
        assert_eq!(w.decide(T0 + STOP_AFTER_SECS, 24), Decision::Expired);
    }

    #[test]
    fn cap_stops_looks_and_look_now_does_not_raise_it() {
        let mut w = Watch::new(day_of(T0) * 86_400 + 100);
        let mut t = w.started;
        for _ in 0..3 {
            w.look_now(t);
            assert_eq!(w.decide(t, 3), Decision::Look);
            w.after_look(t, false);
            t += 10;
        }
        w.look_now(t);
        assert_eq!(w.decide(t, 3), Decision::Capped);
    }

    #[test]
    fn counter_restarts_on_a_new_day() {
        let mut w = Watch::new(day_of(T0) * 86_400 + 86_000);
        w.look_now(w.started);
        w.after_look(w.started, false);
        let next_day = w.started + 500;
        assert_eq!(w.looks(next_day), 0);
        assert_eq!(w.looks(w.started), 1);
    }

    #[test]
    fn look_now_skips_the_wait() {
        let mut w = Watch::new(T0);
        w.look_now(T0 + 5);
        assert_eq!(w.decide(T0 + 5, 24), Decision::Look);
    }
}
