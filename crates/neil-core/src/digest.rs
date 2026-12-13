//! The daily digest (docs/research/round-3-plan.md §2.6): one OS notification on the first
//! activity of a day, and `neil digest` on the command line. Text only; deterministic:
//! the same [`Facts`] give the same words, and no model is involved.
use std::collections::BTreeMap;

/// What the digest says. Built by the caller from storage.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// Rows that need the person now (snoozed rows are not counted).
    pub needs_me: u32,
    /// Review loops by state (`done` and `capped` are final and not listed as open work).
    pub loops: BTreeMap<String, u32>,
    pub new_mentions: u32,
    pub failed_sessions: u32,
}

impl Facts {
    /// Nothing to say.
    pub fn quiet(&self) -> bool {
        self.needs_me == 0
            && self.new_mentions == 0
            && self.failed_sessions == 0
            && self.loops.values().all(|n| *n == 0)
    }
}

/// Title and body. The body has one line per fact that is not zero.
pub fn text(f: &Facts) -> (String, String) {
    if f.quiet() {
        return ("Neil digest".into(), "Nothing needs you.".into());
    }
    let mut lines = Vec::new();
    if f.needs_me > 0 {
        lines.push(format!("{} need you", f.needs_me));
    }
    let loops: Vec<String> = f
        .loops
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|(s, n)| format!("{n} {s}"))
        .collect();
    if !loops.is_empty() {
        lines.push(format!("Loops: {}", loops.join(", ")));
    }
    if f.new_mentions > 0 {
        lines.push(format!("{} new mentions", f.new_mentions));
    }
    if f.failed_sessions > 0 {
        lines.push(format!("{} failed sessions", f.failed_sessions));
    }
    let head = if f.needs_me > 0 {
        format!("Neil digest: {} need you", f.needs_me)
    } else {
        "Neil digest".to_string()
    };
    (head, lines.join("\n"))
}

/// Day number (days since the epoch) of `now` in a zone `offset_secs` east of UTC.
pub fn day(now: i64, offset_secs: i64) -> i64 {
    (now + offset_secs).div_euclid(86_400)
}

/// The day to remember when the digest is due: `Some(today)` when `last_day` is an earlier
/// day, so the first call of a day answers once and later calls answer `None`.
pub fn due(last_day: Option<i64>, now: i64, offset_secs: i64) -> Option<i64> {
    let today = day(now, offset_secs);
    last_day.is_none_or(|d| d < today).then_some(today)
}

/// `neil digest` output: stable lines for a script.
pub fn render(f: &Facts) -> String {
    let (head, body) = text(f);
    format!("{head}\n{body}\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            needs_me: 3,
            loops: [("waiting_copilot".to_string(), 2), ("done".to_string(), 0)].into(),
            new_mentions: 1,
            failed_sessions: 2,
        }
    }

    #[test]
    fn text_is_stable() {
        let (h, b) = text(&facts());
        assert_eq!(h, "Neil digest: 3 need you");
        assert_eq!(
            b,
            "3 need you\nLoops: 2 waiting_copilot\n1 new mentions\n2 failed sessions"
        );
        assert_eq!(text(&facts()), text(&facts()));
    }

    #[test]
    fn quiet_day() {
        assert_eq!(text(&Facts::default()).1, "Nothing needs you.");
    }

    #[test]
    fn once_per_day_in_the_local_zone() {
        let off = 3600;
        let t = 1_700_000_000;
        let today = day(t, off);
        assert_eq!(due(None, t, off), Some(today));
        assert_eq!(due(Some(today), t + 60, off), None);
        assert_eq!(due(Some(today), t + 86_400, off), Some(today + 1));
    }
}
