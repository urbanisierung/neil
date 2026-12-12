//! The verdict: one sentence, a pure function of the facts (stage-spec §9.3 "Verdict";
//! §21 row 17: the round-3 brief's verdict sentence, back in the peek and the compact
//! foot). No model call, no clock, no I/O: an age is given in seconds.
//!
//! The eight templates of the table of §9.3 are the eight first variants of [`Facts`];
//! their text is the text of the table, word for word. [`of_brief`] reads the facts the
//! round-3 loader already has (`brief::VerdictFacts`) into a variant.
//!
//! Readings:
//! - **A number that is not known** leaves its part of the sentence out ("Working.",
//!   "Checks failed on #479. …", "#479 is ready for review."); the sentence never has a
//!   placeholder.
//! - **A session with failed checks that is working** says "The session is working." in
//!   the place of "is idle and does not know" (the round-3 template).
//! - **Quiet with an open pull request** is not a row of the table: "#479 is open.
//!   Nothing waits for you." (the round-3 template).
//! - **A fold or marks with no open pull request** has two parts: "9 sessions, 9 safe to
//!   archive." Several: "3 have open pull requests."
//! - **An age** is one unit: `41s`, `5m`, `2h`, `2d`.
//! - **A session that is stuck** ([`of_stuck`]) has the "CI failed" row or no verdict: a
//!   stall or a failure is no row of the table, and the peek says its reason sentence
//!   ("Stalled. No output for 2d."). It never reads "Working.".
use crate::brief::{State, VerdictFacts};

/// What a verdict is made from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Facts {
    /// Quiet, commits ahead, no pull request.
    QuietAhead { ahead: u32 },
    /// Quiet, no commits; `idle`: seconds since the last output.
    QuietNoCommits { idle: u64 },
    /// Moving; the commits of the last hour, when known.
    Moving { last_hour: Option<u32> },
    /// CI failed on pull request `pr`; `working`: the session itself is moving.
    CiFailed {
        failed: Option<u32>,
        total: Option<u32>,
        pr: u64,
        working: bool,
    },
    /// Ready for review.
    Review {
        pr: u64,
        checks: Option<u32>,
        /// Lines added and removed.
        lines: Option<(u64, u64)>,
        files: Option<u32>,
    },
    /// Merged `age` seconds ago.
    Merged { pr: u64, age: u64 },
    /// A fold, a group or the marked rows.
    Set {
        sessions: usize,
        safe: usize,
        open_pr: usize,
        /// A folded group: its sessions listed in Needs you, which the head counts too
        /// (379: the head said 3, the peek 1).
        needs: usize,
    },
    /// The head of Needs you.
    NeedsYou { asks: usize, stuck: usize },
    /// Quiet with a pull request that is not merged, not failed, not ready; `stage`: its
    /// stage in words (`open`, `draft`).
    QuietPr { pr: u64, stage: String },
}

/// `41s`, `5m`, `2h`, `2d`.
fn age(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

fn n(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// The verdict sentence of `f` (§9.3 "Verdict").
pub fn verdict(f: &Facts) -> String {
    match f {
        Facts::QuietAhead { ahead } => format!(
            "{} ahead of main, no pull request. Nothing waits for you.",
            n(u64::from(*ahead), "commit", "commits")
        ),
        Facts::QuietNoCommits { idle } => {
            format!("No commits yet. Last output {} ago.", age(*idle))
        }
        Facts::Moving { last_hour } => match last_hour {
            Some(c) if *c > 0 => format!(
                "Working. {} in the last hour.",
                n(u64::from(*c), "commit", "commits")
            ),
            _ => "Working.".into(),
        },
        Facts::CiFailed {
            failed,
            total,
            pr,
            working,
        } => {
            let who = match working {
                true => "The session is working.",
                false => "The session is idle and does not know.",
            };
            match (failed, total) {
                (Some(x), Some(t)) if *t > 0 => format!(
                    "{x} of {} failed on #{pr}. {who}",
                    n(u64::from(*t), "check", "checks")
                ),
                _ => format!("Checks failed on #{pr}. {who}"),
            }
        }
        Facts::Review {
            pr,
            checks,
            lines,
            files,
        } => {
            let mut parts = vec![];
            if let Some(c) = checks.filter(|c| *c > 0) {
                parts.push(format!("{} passed", n(u64::from(c), "check", "checks")));
            }
            if let Some((add, del)) = lines {
                let files = files
                    .map(|f| format!(" in {}", n(u64::from(f), "file", "files")))
                    .unwrap_or_default();
                parts.push(format!("+{add} −{del}{files}"));
            }
            match parts.is_empty() {
                true => format!("#{pr} is ready for review."),
                false => format!("#{pr} is ready for review: {}.", parts.join(", ")),
            }
        }
        Facts::Merged { pr, age: a } => format!("#{pr} merged {} ago. Safe to archive.", age(*a)),
        Facts::Set {
            sessions,
            safe,
            open_pr,
            needs: 0,
        } => {
            let head = format!(
                "{}, {safe} safe to archive.",
                n(*sessions as u64, "session", "sessions")
            );
            match open_pr {
                0 => head,
                1 => format!("{head} 1 has an open pull request."),
                k => format!("{head} {k} have open pull requests."),
            }
        }
        Facts::Set {
            sessions,
            safe,
            open_pr,
            needs,
        } => {
            let head = format!(
                "{} · {needs} in Needs you. Of the {sessions} below, {safe} safe to archive.",
                n((sessions + needs) as u64, "session", "sessions")
            );
            match open_pr {
                0 => head,
                1 => format!("{head} 1 has an open pull request."),
                k => format!("{head} {k} have open pull requests."),
            }
        }
        Facts::NeedsYou { asks, stuck } => {
            let all = asks + stuck;
            format!(
                "{} for you. {asks} {}, {stuck} {} stuck.",
                match all {
                    1 => "1 session waits".to_string(),
                    k => format!("{k} sessions wait"),
                },
                if *asks == 1 { "asks" } else { "ask" },
                if *stuck == 1 { "is" } else { "are" },
            )
        }
        Facts::QuietPr { pr, stage } => format!("#{pr} is {stage}. Nothing waits for you."),
    }
}

/// The facts of the round-3 loader as a verdict (`brief::verdict_facts`). `None`: a
/// session that asks (its reason is the line, §9.3 peek), one that starts, and an ended
/// session (its sentence is "Ended ok after 41 min.", `brief::verdict`).
pub fn of_brief(s: State, f: &VerdictFacts) -> Option<Facts> {
    Some(match (s, f.pr) {
        (State::Asks { .. } | State::Starting | State::Exited, _) => return None,
        (State::CiFailed, Some(pr)) => Facts::CiFailed {
            failed: f.checks_failed,
            total: f.checks_total,
            pr,
            working: f.moving,
        },
        (State::Ready, Some(pr)) => Facts::Review {
            pr,
            checks: f.checks_total,
            lines: f.add.zip(f.del),
            files: f.files,
        },
        (State::Merged, Some(pr)) => Facts::Merged { pr, age: f.pr_age },
        (State::Moving, _) => Facts::Moving {
            last_hour: f.last_hour,
        },
        (_, Some(pr)) => Facts::QuietPr {
            pr,
            stage: f.pr_stage.clone(),
        },
        (_, None) => match f.ahead {
            Some(ahead) if ahead > 0 => Facts::QuietAhead { ahead },
            _ => Facts::QuietNoCommits { idle: f.idle },
        },
    })
}

/// The verdict of a session that is stuck (§3), from the one its other facts give: the
/// "CI failed" row when its checks failed (`failed_pr`), else none. A stall or a failure
/// is no row of the table: the reason of the session is then the sentence ("Stalled. No
/// output for 2d."). Never "Working." and never "Nothing waits for you.".
pub fn of_stuck(from_facts: Option<Facts>, failed_pr: Option<u64>) -> Option<Facts> {
    match from_facts {
        Some(f @ Facts::CiFailed { .. }) => Some(f),
        _ => failed_pr.map(|pr| Facts::CiFailed {
            failed: None,
            total: None,
            pr,
            working: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The eight rows of the table of §9.3, word for word.
    #[test]
    fn quiet_commits_ahead_no_pull_request() {
        assert_eq!(
            verdict(&Facts::QuietAhead { ahead: 12 }),
            "12 commits ahead of main, no pull request. Nothing waits for you."
        );
        assert!(verdict(&Facts::QuietAhead { ahead: 1 }).starts_with("1 commit ahead"));
    }

    #[test]
    fn quiet_no_commits() {
        assert_eq!(
            verdict(&Facts::QuietNoCommits { idle: 2 * 3600 + 5 }),
            "No commits yet. Last output 2h ago."
        );
    }

    #[test]
    fn moving() {
        assert_eq!(
            verdict(&Facts::Moving { last_hour: Some(4) }),
            "Working. 4 commits in the last hour."
        );
        assert_eq!(verdict(&Facts::Moving { last_hour: None }), "Working.");
        assert_eq!(verdict(&Facts::Moving { last_hour: Some(0) }), "Working.");
    }

    #[test]
    fn ci_failed() {
        let f = |working| Facts::CiFailed {
            failed: Some(1),
            total: Some(5),
            pr: 479,
            working,
        };
        assert_eq!(
            verdict(&f(false)),
            "1 of 5 checks failed on #479. The session is idle and does not know."
        );
        assert_eq!(
            verdict(&f(true)),
            "1 of 5 checks failed on #479. The session is working."
        );
        let unknown = Facts::CiFailed {
            failed: None,
            total: None,
            pr: 479,
            working: false,
        };
        assert_eq!(
            verdict(&unknown),
            "Checks failed on #479. The session is idle and does not know."
        );
    }

    #[test]
    fn review() {
        let f = Facts::Review {
            pr: 479,
            checks: Some(5),
            lines: Some((230, 41)),
            files: Some(6),
        };
        assert_eq!(
            verdict(&f),
            "#479 is ready for review: 5 checks passed, +230 −41 in 6 files."
        );
        let bare = Facts::Review {
            pr: 479,
            checks: None,
            lines: None,
            files: None,
        };
        assert_eq!(verdict(&bare), "#479 is ready for review.");
    }

    #[test]
    fn merged() {
        let f = Facts::Merged {
            pr: 479,
            age: 2 * 86400 + 60,
        };
        assert_eq!(verdict(&f), "#479 merged 2d ago. Safe to archive.");
    }

    #[test]
    fn a_fold_or_marks() {
        let f = |open_pr| Facts::Set {
            sessions: 9,
            safe: 8,
            open_pr,
            needs: 0,
        };
        assert_eq!(
            verdict(&f(1)),
            "9 sessions, 8 safe to archive. 1 has an open pull request."
        );
        assert_eq!(verdict(&f(0)), "9 sessions, 8 safe to archive.");
        // A folded group counts what is in Needs you, as its head does (379).
        let g = Facts::Set {
            sessions: 1,
            safe: 0,
            open_pr: 0,
            needs: 2,
        };
        assert_eq!(
            verdict(&g),
            "3 sessions · 2 in Needs you. Of the 1 below, 0 safe to archive."
        );
        assert!(verdict(&f(3)).ends_with("3 have open pull requests."));
    }

    #[test]
    fn needs_you_head() {
        let f = Facts::NeedsYou {
            asks: 247,
            stuck: 65,
        };
        assert_eq!(
            verdict(&f),
            "312 sessions wait for you. 247 ask, 65 are stuck."
        );
        let one = Facts::NeedsYou { asks: 1, stuck: 0 };
        assert_eq!(
            verdict(&one),
            "1 session waits for you. 1 asks, 0 are stuck."
        );
    }

    #[test]
    fn a_stuck_session_never_reads_as_moving_or_quiet() {
        let ci = Facts::CiFailed {
            failed: Some(1),
            total: Some(5),
            pr: 479,
            working: true,
        };
        assert_eq!(of_stuck(Some(ci.clone()), Some(479)), Some(ci));
        // A stall, a failure: every other template is dropped.
        for f in [
            Facts::Moving { last_hour: Some(4) },
            Facts::QuietAhead { ahead: 3 },
            Facts::QuietNoCommits { idle: 60 },
            Facts::QuietPr {
                pr: 7,
                stage: "open".into(),
            },
            Facts::Review {
                pr: 7,
                checks: None,
                lines: None,
                files: None,
            },
        ] {
            assert_eq!(of_stuck(Some(f.clone()), None), None, "{f:?}");
            let v = of_stuck(Some(f), Some(479)).map(|f| verdict(&f));
            assert_eq!(
                v.as_deref(),
                Some("Checks failed on #479. The session is idle and does not know.")
            );
        }
        assert_eq!(of_stuck(None, None), None);
    }

    #[test]
    fn the_brief_facts_are_read_into_a_template() {
        let f = VerdictFacts {
            ahead: Some(12),
            idle: 7200,
            ..VerdictFacts::default()
        };
        assert_eq!(
            of_brief(State::Quiet, &f),
            Some(Facts::QuietAhead { ahead: 12 })
        );
        let none = VerdictFacts {
            idle: 7200,
            ..VerdictFacts::default()
        };
        assert_eq!(
            of_brief(State::Quiet, &none),
            Some(Facts::QuietNoCommits { idle: 7200 })
        );
        assert_eq!(of_brief(State::Asks { channel: true }, &f), None);
        let pr = VerdictFacts {
            pr: Some(479),
            pr_stage: "draft".into(),
            checks_total: Some(5),
            checks_failed: Some(1),
            pr_age: 2 * 86400,
            ..VerdictFacts::default()
        };
        let text = |s| of_brief(s, &pr).map(|f| verdict(&f)).unwrap();
        assert_eq!(
            text(State::CiFailed),
            "1 of 5 checks failed on #479. The session is idle and does not know."
        );
        assert_eq!(text(State::Merged), "#479 merged 2d ago. Safe to archive.");
        assert_eq!(
            text(State::Ready),
            "#479 is ready for review: 5 checks passed."
        );
        assert_eq!(text(State::Quiet), "#479 is draft. Nothing waits for you.");
    }
}
