//! Source ages (stage-spec §7.1, I22): text made from a time and ONE clock.
//!
//! The clock is [`AgeClock`]: one value, quantised to 10 s steps, written by one timer
//! (`UiState::stage_clock`). Nothing here, and nothing in a view-model, reads the wall
//! clock: the caller passes `now`. An age under one minute is at most 10 s behind.

/// The clock step in seconds.
pub const STEP: i64 = 10;

/// The text of an age: `12s`, `5m`, `2h 10m`, `2d`. Unknown (`as_of <= 0`) is empty; a
/// time after `now` is `0s`.
pub fn age_text(as_of: i64, now: i64) -> String {
    if as_of <= 0 {
        return String::new();
    }
    let d = (now - as_of).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m", d / 60),
        3600..=86399 => format!("{}h {}m", d / 3600, d % 3600 / 60),
        _ => format!("{}d", d / 86400),
    }
}

/// An age in one unit, for a sentence: `41s`, `5m`, `1h`, `2d` (§9.3 reason words:
/// `no output for 1h`). Unknown is empty.
pub fn age_short(as_of: i64, now: i64) -> String {
    if as_of <= 0 {
        return String::new();
    }
    let d = (now - as_of).max(0);
    match d {
        0..=59 => format!("{d}s"),
        60..=3599 => format!("{}m", d / 60),
        3600..=86399 => format!("{}h", d / 3600),
        _ => format!("{}d", d / 86400),
    }
}

/// A wait: [`age_text`], prefixed `≥ ` when `at_least` (a watched ask's wait is a lower bound, §3).
///
/// Reading: a wait with no known start (`as_of <= 0`) or one that is not older than a clock
/// step ([`STEP`]; the clock is quantised, so a start in the future is the same case) is
/// unknown and is empty. It is never `0s` and never `≥ 0s`: the reader drops the age.
pub fn wait_text(as_of: i64, now: i64, at_least: bool) -> String {
    let t = if as_of > 0 && now - as_of >= STEP {
        age_text(as_of, now)
    } else {
        String::new()
    };
    if at_least && !t.is_empty() {
        format!("≥ {t}")
    } else {
        t
    }
}

/// A wait in one unit ([`age_short`]): the wait of a lens row (`2d`, `21h`). Plain: the
/// `≥` of a lower bound is not drawn in a lens (user feedback round 2); it stays only
/// where the start is unknown ([`wait_text`]).
pub fn wait_short(as_of: i64, now: i64) -> String {
    age_short(as_of, now)
}

/// Writes `text` into `slot` only when it differs; true when it was written.
pub fn set_if_changed(slot: &mut String, text: String) -> bool {
    if *slot == text {
        return false;
    }
    *slot = text;
    true
}

/// The one clock value, in unix seconds, at 10 s steps. 0 before the first tick.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AgeClock(i64);

impl AgeClock {
    /// Moves to the step of `wall`. True only when a new step was reached.
    pub fn tick(&mut self, wall: i64) -> bool {
        let step = wall - wall.rem_euclid(STEP);
        if step == self.0 {
            return false;
        }
        self.0 = step;
        true
    }

    /// The clock value.
    pub fn now(&self) -> i64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_lens_wait_is_a_plain_age() {
        assert_eq!(wait_short(1000, 1000 + 2 * 86400), "2d");
        assert_eq!(wait_short(0, 5000), "");
    }

    use super::*;

    #[test]
    fn age_text_boundaries() {
        let t = |d: i64| age_text(1000, 1000 + d);
        assert_eq!(t(0), "0s");
        assert_eq!(t(9), "9s");
        assert_eq!(t(59), "59s");
        assert_eq!(t(60), "1m");
        assert_eq!(t(3599), "59m");
        assert_eq!(t(3600), "1h 0m");
        assert_eq!(t(7800), "2h 10m");
        assert_eq!(t(86399), "23h 59m");
        assert_eq!(t(86400), "1d");
        assert_eq!(t(2 * 86400 + 5), "2d");
    }

    #[test]
    fn unknown_and_future() {
        assert_eq!(age_text(0, 100), "");
        assert_eq!(age_text(-5, 100), "");
        assert_eq!(age_text(200, 100), "0s");
    }

    #[test]
    fn wait_prefix() {
        assert_eq!(wait_text(1000, 1000 + 2 * 86400, true), "≥ 2d");
        assert_eq!(wait_text(1000, 1000 + 2 * 86400, false), "2d");
        assert_eq!(wait_text(0, 5, true), "");
    }

    #[test]
    fn a_wait_of_unknown_age_is_never_0s() {
        // No start, a start in the future, a start in this very clock step: unknown.
        for (since, now) in [(0, 100), (-1, 100), (200, 100), (100, 100), (95, 100)] {
            for at_least in [false, true] {
                assert_eq!(wait_text(since, now, at_least), "", "{since} {now}");
            }
        }
        assert_eq!(wait_text(100, 100 + STEP, true), "≥ 10s");
        assert_eq!(wait_text(100, 100 + STEP, false), "10s");
    }

    #[test]
    fn clock_steps_by_ten() {
        let mut c = AgeClock::default();
        assert_eq!(c.now(), 0);
        assert!(c.tick(1_000_003));
        assert_eq!(c.now(), 1_000_000);
        assert!(!c.tick(1_000_009));
        assert!(c.tick(1_000_010));
        assert_eq!(c.now(), 1_000_010);
    }

    #[test]
    fn set_if_changed_writes_once() {
        let mut s = String::new();
        assert!(set_if_changed(&mut s, "5s".into()));
        assert!(!set_if_changed(&mut s, "5s".into()));
        assert!(set_if_changed(&mut s, "15s".into()));
    }
}
