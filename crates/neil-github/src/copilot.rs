//! Copilot review rounds (round-3 plan §2.2; rules H23 to H29). Pure parsing of the
//! `gh_pr_review_rounds` GraphQL answer and the decisions drawn from it. No process, no clock.
//!
//! A review bot is told by the `__typename == "Bot"` field of the `gh` JSON plus a login listed
//! in `review_loop.bot_logins` (case-insensitive, a trailing `[bot]` ignored on both sides). A
//! user named like the bot is not a bot (H26). With no logins configured nothing is a bot.
use serde_json::Value;

/// One review a bot left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BotReview {
    pub id: u64,
    pub login: String,
    pub state: String,
    /// Commit the review was made on.
    pub commit: String,
    pub submitted_at: String,
    /// Inline comments in the review (0: a clean review).
    pub comments: u32,
}

/// What `gh_pr_review_rounds` said, reduced to what the loop needs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewRounds {
    /// Login of the viewer (`gh` user).
    pub me: String,
    /// Login of the PR author.
    pub author: String,
    /// The PR is open.
    pub open: bool,
    /// PR state as GitHub names it (`OPEN`, `CLOSED`, `MERGED`).
    pub state: String,
    pub head: String,
    /// Bots with a pending review request.
    pub pending_bots: Vec<String>,
    /// Reviews by bots, oldest first.
    pub bot_reviews: Vec<BotReview>,
}

/// What the bot did for the current head.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RoundVerdict {
    /// No request pending and no review of this head.
    #[default]
    NotRequested,
    Pending,
    /// Reviewed this head, nothing to fix.
    Clean {
        review: u64,
    },
    Findings {
        review: u64,
        comments: u32,
    },
}

/// Outcome of asking for a review.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RequestResult {
    Requested,
    Capped(String),
    Failed(String),
}

fn norm(login: &str) -> String {
    let l = login.trim().to_ascii_lowercase();
    l.strip_suffix("[bot]").unwrap_or(&l).trim().to_string()
}

fn is_listed(login: &str, bots: &[String]) -> bool {
    let l = norm(login);
    !l.is_empty() && bots.iter().any(|b| norm(b) == l)
}

fn bot_login<'a>(who: &'a Value, bots: &[String]) -> Option<&'a str> {
    if who["__typename"].as_str() != Some("Bot") {
        return None;
    }
    let l = who["login"].as_str()?;
    is_listed(l, bots).then_some(l)
}

/// Parses the `gh_pr_review_rounds` JSON; only listed `Bot` identities count.
pub fn parse_rounds(json: &str, bots: &[String]) -> Result<ReviewRounds, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("not JSON: {e}"))?;
    let pr = &v["data"]["repository"]["pullRequest"];
    if !pr.is_object() {
        return Err("no pull request in the answer".into());
    }
    let state = pr["state"].as_str().unwrap_or_default().to_string();
    let pending_bots = pr["reviewRequests"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| bot_login(&n["requestedReviewer"], bots))
        .map(str::to_string)
        .collect();
    let bot_reviews = pr["reviews"]["nodes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| {
            let login = bot_login(&n["author"], bots)?;
            Some(BotReview {
                id: n["databaseId"].as_u64().unwrap_or(0),
                login: login.to_string(),
                state: n["state"].as_str().unwrap_or_default().to_string(),
                commit: n["commit"]["oid"].as_str().unwrap_or_default().to_string(),
                submitted_at: n["submittedAt"].as_str().unwrap_or_default().to_string(),
                comments: n["comments"]["totalCount"]
                    .as_u64()
                    .unwrap_or(0)
                    .min(u32::MAX as u64) as u32,
            })
        })
        .collect();
    Ok(ReviewRounds {
        me: v["data"]["viewer"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        author: pr["author"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        open: state == "OPEN",
        state,
        head: pr["headRefOid"].as_str().unwrap_or_default().to_string(),
        pending_bots,
        bot_reviews,
    })
}

/// The verdict for the current head.
pub fn verdict(r: &ReviewRounds) -> RoundVerdict {
    if !r.pending_bots.is_empty() {
        return RoundVerdict::Pending;
    }
    if r.head.is_empty() {
        return RoundVerdict::NotRequested;
    }
    // the latest by time; equal or empty times keep list order (oldest first)
    let latest = r
        .bot_reviews
        .iter()
        .enumerate()
        .filter(|(_, b)| b.commit == r.head)
        .max_by(|(i, a), (j, b)| (&a.submitted_at, i).cmp(&(&b.submitted_at, j)))
        .map(|(_, b)| b);
    match latest {
        None => RoundVerdict::NotRequested,
        Some(b) if b.comments > 0 || b.state.eq_ignore_ascii_case("CHANGES_REQUESTED") => {
            RoundVerdict::Findings {
                review: b.id,
                comments: b.comments,
            }
        }
        Some(b) => RoundVerdict::Clean { review: b.id },
    }
}

/// Number of bot reviews seen on the PR (all heads).
pub fn rounds_seen(r: &ReviewRounds) -> u32 {
    r.bot_reviews.len().min(u32::MAX as usize) as u32
}

/// The viewer wrote the PR (H25).
pub fn mine(r: &ReviewRounds) -> bool {
    !r.me.is_empty() && r.author.eq_ignore_ascii_case(&r.me)
}

/// Reads the failure text of `gh_copilot_review_request`: 409 means a review is already
/// requested (fine), 422 and 429 mean a cap or rate limit, anything else failed.
pub fn classify_request(reason: &str) -> RequestResult {
    if reason.contains("HTTP 409") {
        RequestResult::Requested
    } else if reason.contains("HTTP 429") {
        RequestResult::Capped("rate limit reached (HTTP 429)".into())
    } else if reason.contains("HTTP 422") {
        RequestResult::Capped("review not allowed or quota used (HTTP 422)".into())
    } else {
        RequestResult::Failed(reason.chars().take(200).collect())
    }
}

/// The keyed write that re-requests a Copilot review of `head` (H24): refused unless the
/// repository's policy permits [`crate::GhAction::RequestCopilot`]; pinned to `head`
/// (`Precondition::HeadSha`) and verified by a pending or finished bot review of it.
pub fn request_op(
    repo: &neil_core::config::Repo,
    pr: &neil_core::PrRef,
    head: &str,
    bots: &[String],
) -> Result<neil_runner::WriteOp, String> {
    use crate::policy::{ActionArgs, GhAction, permits_repo, shape_for};
    if head.is_empty() {
        return Err("head commit unknown".into());
    }
    if !permits_repo(repo, GhAction::RequestCopilot) {
        return Err("not permitted by the repository's policy".into());
    }
    let shape = shape_for(GhAction::RequestCopilot, pr, ActionArgs::default())
        .map_err(|e| e.to_string())?;
    Ok(neil_runner::WriteOp {
        name: "review_loop.copilot".into(),
        shape,
        verify: neil_runner::Verify::CopilotRequested {
            bots: bots.to_vec(),
            head: head.into(),
        },
        expect: neil_runner::Precondition::HeadSha(head.into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HEAD: &str = "aaa111";

    fn bots() -> Vec<String> {
        vec!["Review-Bot[bot]".into()]
    }

    fn rounds(requests: Value, reviews: Value) -> String {
        json!({"data": {"viewer": {"login": "octo-dev"}, "repository": {"pullRequest": {
            "state": "OPEN", "author": {"login": "Octo-Dev"}, "headRefOid": HEAD,
            "reviewRequests": {"nodes": requests},
            "reviews": {"nodes": reviews}}}}})
        .to_string()
    }

    fn review(id: u64, typ: &str, login: &str, state: &str, oid: &str, at: &str, n: u32) -> Value {
        json!({"databaseId": id, "author": {"__typename": typ, "login": login}, "state": state,
               "submittedAt": at, "commit": {"oid": oid}, "comments": {"totalCount": n}})
    }

    fn request(typ: &str, login: &str) -> Value {
        json!({"requestedReviewer": {"__typename": typ, "login": login}})
    }

    fn v(requests: Value, reviews: Value) -> RoundVerdict {
        verdict(&parse_rounds(&rounds(requests, reviews), &bots()).unwrap())
    }

    #[test]
    fn parses_basics() {
        let r = parse_rounds(&rounds(json!([]), json!([])), &bots()).unwrap();
        assert_eq!(r.me, "octo-dev");
        assert!(mine(&r) && r.open);
        assert_eq!((r.head.as_str(), r.state.as_str()), (HEAD, "OPEN"));
        assert_eq!(rounds_seen(&r), 0);
    }

    #[test]
    fn closed_and_foreign_pr() {
        let j = rounds(json!([]), json!([]))
            .replace("\"OPEN\"", "\"MERGED\"")
            .replace("Octo-Dev", "someone");
        let r = parse_rounds(&j, &bots()).unwrap();
        assert!(!r.open && !mine(&r));
        let empty_me = ReviewRounds {
            author: "".into(),
            ..Default::default()
        };
        assert!(!mine(&empty_me));
    }

    #[test]
    fn bad_json_is_an_error() {
        assert!(parse_rounds("nope", &bots()).is_err());
        assert!(
            parse_rounds(
                "{\"data\":{\"repository\":{\"pullRequest\":null}}}",
                &bots()
            )
            .is_err()
        );
    }

    #[test]
    fn verdict_table() {
        let bot = |id, st, oid, at, n| review(id, "Bot", "review-bot", st, oid, at, n);
        let cases: Vec<(&str, Value, Value, RoundVerdict)> = vec![
            ("nothing", json!([]), json!([]), RoundVerdict::NotRequested),
            (
                "pending bot",
                json!([request("Bot", "review-bot")]),
                json!([]),
                RoundVerdict::Pending,
            ),
            (
                "pending beats an old review",
                json!([request("Bot", "review-bot[bot]")]),
                json!([bot(1, "COMMENTED", HEAD, "t1", 2)]),
                RoundVerdict::Pending,
            ),
            (
                "zero-comment review is clean",
                json!([]),
                json!([bot(1, "COMMENTED", HEAD, "t1", 0)]),
                RoundVerdict::Clean { review: 1 },
            ),
            (
                "comments are findings",
                json!([]),
                json!([bot(2, "COMMENTED", HEAD, "t1", 3)]),
                RoundVerdict::Findings {
                    review: 2,
                    comments: 3,
                },
            ),
            (
                "changes requested without comments",
                json!([]),
                json!([bot(3, "CHANGES_REQUESTED", HEAD, "t1", 0)]),
                RoundVerdict::Findings {
                    review: 3,
                    comments: 0,
                },
            ),
            (
                "review of an older head is not requested",
                json!([]),
                json!([bot(4, "COMMENTED", "old000", "t1", 5)]),
                RoundVerdict::NotRequested,
            ),
            (
                "latest of the head wins",
                json!([]),
                json!([
                    bot(5, "COMMENTED", HEAD, "t1", 4),
                    bot(6, "COMMENTED", HEAD, "t2", 0)
                ]),
                RoundVerdict::Clean { review: 6 },
            ),
            (
                "a user named like the bot is no bot",
                json!([request("User", "review-bot")]),
                json!([review(7, "User", "review-bot", "COMMENTED", HEAD, "t1", 4)]),
                RoundVerdict::NotRequested,
            ),
            (
                "an unlisted bot is ignored",
                json!([request("Bot", "other-bot")]),
                json!([review(8, "Bot", "other-bot", "COMMENTED", HEAD, "t1", 4)]),
                RoundVerdict::NotRequested,
            ),
        ];
        for (name, req, rev, want) in cases {
            assert_eq!(v(req, rev), want, "{name}");
        }
    }

    #[test]
    fn no_listed_bots_means_no_bot() {
        let j = rounds(
            json!([request("Bot", "review-bot")]),
            json!([review(1, "Bot", "review-bot", "COMMENTED", HEAD, "t", 1)]),
        );
        let r = parse_rounds(&j, &[]).unwrap();
        assert_eq!(verdict(&r), RoundVerdict::NotRequested);
        assert_eq!(rounds_seen(&r), 0);
    }

    #[test]
    fn rounds_seen_counts_all_heads() {
        let j = rounds(
            json!([]),
            json!([
                review(1, "Bot", "REVIEW-BOT", "COMMENTED", "old", "t1", 1),
                review(2, "Bot", "review-bot[bot]", "COMMENTED", HEAD, "t2", 0),
                review(3, "User", "octo-dev", "APPROVED", HEAD, "t3", 0)
            ]),
        );
        assert_eq!(rounds_seen(&parse_rounds(&j, &bots()).unwrap()), 2);
    }

    #[test]
    fn classify_table() {
        let cases = [
            ("gh: Conflict (HTTP 409)", RequestResult::Requested),
            (
                "Unprocessable (HTTP 422)",
                RequestResult::Capped("review not allowed or quota used (HTTP 422)".into()),
            ),
            (
                "gh: rate limited (HTTP 429)",
                RequestResult::Capped("rate limit reached (HTTP 429)".into()),
            ),
            (
                "boom (HTTP 500)",
                RequestResult::Failed("boom (HTTP 500)".into()),
            ),
            ("", RequestResult::Failed(String::new())),
        ];
        for (t, want) in cases {
            assert_eq!(classify_request(t), want, "{t}");
        }
    }
}
