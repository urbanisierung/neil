//! Status at a glance: one [`Badge`] per activity (or PR row of any list), a few glyph cells
//! for the row and the same facts in words for Details. Pure: no I/O, no `App`.
//!
//! Every state has its own glyph, so `NO_COLOR` and 16-colour terminals lose nothing; the
//! colour only repeats it. Cell 0 is the "needs you" column: `!` when something waits for
//! the user, blank otherwise. PR cells are fixed columns: state, CI, review, merge, unread.

use crate::ui::Role;
use neil_core::Light;
use neil_core::pr_status::{Ci, Merge, PrState, PrStatus, Review};
use neil_storage::ActivityEventRow;

/// One glyph and its colour.
pub type Cell = (&'static str, Role);

/// How an activity stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Badge {
    /// The row's status column, left to right (empty: this kind has no status).
    pub cells: Vec<Cell>,
    /// Something is waiting for the user.
    pub needs: bool,
    /// `label, value` lines for Details.
    pub facts: Vec<(&'static str, String)>,
}

impl Badge {
    /// The cells as plain text (what a `NO_COLOR` screen shows).
    pub fn glyphs(&self) -> String {
        self.cells.iter().map(|c| c.0).collect()
    }
}

const NEEDS: Cell = ("!", Role::Warning);
const NONE: Cell = (" ", Role::Muted);
const DOT: Cell = ("·", Role::Muted);

fn attn(needs: bool) -> Cell {
    if needs { NEEDS } else { NONE }
}

/// A pull request. `unread`: it changed since the user last looked.
pub fn pr(s: &PrStatus, unread: bool) -> Badge {
    let live = s.live();
    let (state, state_w) = match s.state {
        PrState::Open => (("○", Role::Success), "open"),
        PrState::Draft => (("◌", Role::Muted), "draft"),
        PrState::Merged => (("●", Role::Accent), "merged"),
        PrState::Closed => (("⊘", Role::Danger), "closed"),
    };
    let (ci, ci_w) = match s.ci {
        Ci::Pass => (("✓", Role::Success), "CI passing"),
        Ci::Fail => (("✗", Role::Danger), "CI failing"),
        Ci::Running => (("◔", Role::Warning), "CI running"),
        Ci::None => (DOT, "no CI"),
    };
    let (review, review_w) = match s.review {
        Review::Approved => (("✔", Role::Success), "approved"),
        Review::Changes => (("↺", Role::Danger), "changes requested"),
        Review::Required => (("?", Role::Warning), "review required"),
        Review::None => (DOT, "no review rule"),
    };
    let (merge, merge_w) = match s.merge {
        Merge::Clean => (("=", Role::Success), "mergeable"),
        Merge::Conflicts => (("≠", Role::Danger), "conflicts"),
        Merge::Unknown => (DOT, "merge state unknown"),
    };
    // Merged and closed PRs show their state only: nothing is left to do.
    let ready = s.state == PrState::Open
        && s.ci == Ci::Pass
        && s.review == Review::Approved
        && s.merge == Merge::Clean;
    let why = (s.state == PrState::Open || s.state == PrState::Draft)
        .then(|| {
            if s.ci == Ci::Fail {
                Some("CI is failing")
            } else if s.review == Review::Changes {
                Some("changes were requested")
            } else if s.merge == Merge::Conflicts {
                Some("it has conflicts")
            } else if ready {
                Some("ready to merge")
            } else {
                None
            }
        })
        .flatten()
        .or(unread.then_some("new activity"));
    let needs = why.is_some();
    let mut facts = vec![
        ("State", state_w.to_string()),
        ("CI", ci_w.to_string()),
        ("Review", review_w.to_string()),
        ("Merge", merge_w.to_string()),
    ];
    if unread {
        facts.push(("Activity", "new since you looked".into()));
    }
    facts.push((
        "Needs you",
        why.map_or("no".to_string(), |w| format!("yes: {w}")),
    ));
    let dim = |c: Cell| if live { c } else { (c.0, Role::Muted) };
    Badge {
        cells: vec![
            attn(needs),
            state,
            if live { ci } else { DOT },
            if live { review } else { DOT },
            if live { merge } else { DOT },
            if unread { ("•", Role::Info) } else { NONE },
        ]
        .into_iter()
        .enumerate()
        .map(|(i, c)| if (2..=4).contains(&i) { dim(c) } else { c })
        .collect(),
        needs,
        facts,
    }
}

/// A PR whose state is not known yet (not fetched, or `gh` could not say).
pub fn pr_unknown() -> Badge {
    Badge {
        cells: vec![NONE, ("…", Role::Muted), DOT, DOT, DOT, NONE],
        needs: false,
        facts: vec![("State", "not read yet (needs gh)".into())],
    }
}

/// A Claude session by the board's state name (`needs_me`, `working`, `cloud_waiting`, …).
/// `unread`: events the user has not seen.
pub fn session(state: &str, light: Light, unread: u32) -> Badge {
    let (glyph, word, needs) = match state {
        "needs_me" => (
            ("?", Role::Danger),
            "waiting for your input or permission",
            true,
        ),
        "maybe_waiting" | "cloud_waiting" => (("?", Role::Warning), "waiting for input", true),
        "stalled" => (("‖", Role::Warning), "stalled", true),
        "failed" => (("✗", Role::Danger), "failed", true),
        "unknown_screen" => (("?", Role::Warning), "unclear screen", true),
        "working" | "cloud_busy" | "cloud_active" | "in_cloud" => {
            (("▶", Role::Success), "working", false)
        }
        "idle" | "cloud_idle" => (("◦", Role::Info), "idle", false),
        "pending" => (("…", Role::Muted), "starting", false),
        "done" | "cloud_done" | "terminated" => (("✓", Role::Muted), "done", false),
        "discovered" => (("·", Role::Muted), "discovered", false),
        _ => match light {
            Light::Red => (("✗", Role::Danger), "needs attention", true),
            Light::Blue | Light::Yellow => (("?", Role::Warning), "needs attention", true),
            Light::Green => (("▶", Role::Success), "working", false),
            _ => (DOT, "unknown", false),
        },
    };
    let mut facts = vec![("State", word.to_string())];
    if unread > 0 {
        facts.push(("Unread", format!("{unread} new")));
    }
    facts.push(("Needs you", if needs { "yes" } else { "no" }.into()));
    Badge {
        cells: vec![
            attn(needs),
            glyph,
            if unread > 0 {
                ("•", Role::Info)
            } else {
                NONE
            },
        ],
        needs,
        facts,
    }
}

/// A command watch by its newest `start` / `exit` log rows (oldest first).
pub fn command(rows: &[ActivityEventRow], now: i64) -> Badge {
    let last = rows
        .iter()
        .rev()
        .find(|r| matches!(r.kind.as_str(), "start" | "exit"));
    let (glyph, word, needs) = match last {
        None => (DOT, "no run yet".to_string(), false),
        Some(r) if r.kind == "start" => (("◔", Role::Warning), "running".to_string(), false),
        Some(r) if r.text.starts_with("exit 0") => (
            ("✓", Role::Success),
            "last run ok (exit 0)".to_string(),
            false,
        ),
        Some(r) => (
            ("✗", Role::Danger),
            format!("last run failed ({})", r.text),
            true,
        ),
    };
    let mut facts = vec![("State", word)];
    if let Some(r) = last {
        let s = super::lanes::watchlog::ago(now - r.ts);
        facts.push((
            if r.kind == "start" {
                "Since"
            } else {
                "Last run"
            },
            format!("{s} ago"),
        ));
    }
    facts.push((
        "Needs you",
        if needs { "yes: it failed" } else { "no" }.into(),
    ));
    Badge {
        cells: vec![attn(needs), glyph],
        needs,
        facts,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(f: impl FnOnce(&mut PrStatus)) -> PrStatus {
        let mut s = PrStatus::default();
        f(&mut s);
        s
    }

    #[test]
    fn every_pr_state_has_its_own_glyph_and_failures_need_you() {
        let b = pr(&PrStatus::default(), false);
        assert_eq!(b.glyphs(), " ○···".to_string() + " ");
        assert!(!b.needs);
        let b = pr(&st(|s| s.ci = Ci::Fail), false);
        assert_eq!(b.glyphs(), "!○✗·· ");
        assert!(b.needs);
        let b = pr(
            &st(|s| {
                s.ci = Ci::Pass;
                s.review = Review::Approved;
                s.merge = Merge::Clean;
            }),
            false,
        );
        assert_eq!(b.glyphs(), "!○✓✔= ", "ready to merge needs you");
        let b = pr(&st(|s| s.review = Review::Changes), true);
        assert_eq!(b.glyphs(), "!○·↺·•");
        let b = pr(&st(|s| s.merge = Merge::Conflicts), false);
        assert_eq!(b.glyphs(), "!○··≠ ");
    }

    #[test]
    fn a_merged_pr_is_quiet() {
        let b = pr(
            &st(|s| {
                s.state = PrState::Merged;
                s.ci = Ci::Fail;
            }),
            false,
        );
        assert_eq!(b.glyphs(), " ●··· ");
        assert!(!b.needs);
        assert!(
            pr(&st(|s| s.state = PrState::Closed), false)
                .glyphs()
                .contains('⊘')
        );
        assert!(
            pr(&st(|s| s.state = PrState::Draft), false)
                .glyphs()
                .contains('◌')
        );
    }

    #[test]
    fn sessions_waiting_or_failed_need_you_working_does_not() {
        assert!(session("needs_me", Light::Red, 0).needs);
        assert!(session("cloud_waiting", Light::Blue, 0).needs);
        assert!(session("failed", Light::Red, 0).needs);
        let w = session("working", Light::Green, 2);
        assert!(!w.needs);
        assert_eq!(w.glyphs(), " ▶•");
        assert_eq!(session("done", Light::Grey, 0).glyphs(), " ✓ ");
        assert_eq!(session("cloud_idle", Light::Blue, 0).glyphs(), " ◦ ");
    }

    fn ev(ts: i64, kind: &str, text: &str) -> ActivityEventRow {
        ActivityEventRow {
            id: ts,
            activity_id: 1,
            ts,
            kind: kind.into(),
            text: text.into(),
        }
    }

    #[test]
    fn a_command_is_running_ok_or_failed() {
        assert_eq!(command(&[], 0).glyphs(), " ·");
        assert_eq!(command(&[ev(1, "start", "")], 5).glyphs(), " ◔");
        let ok = command(&[ev(1, "start", ""), ev(2, "exit", "exit 0")], 9);
        assert_eq!((ok.glyphs().as_str(), ok.needs), (" ✓", false));
        let bad = command(&[ev(1, "exit", "exit 3")], 9);
        assert_eq!((bad.glyphs().as_str(), bad.needs), ("!✗", true));
        assert!(command(&[ev(1, "exit", "timed out")], 9).needs);
    }
}
