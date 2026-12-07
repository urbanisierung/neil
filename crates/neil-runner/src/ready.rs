//! "Ready to approve": one pure rule, used by the PR watch list (to show why a PR is not
//! ready) and by the approve write's compare-and-set precondition (re-checked right before
//! the write). Inputs come from `gh pr view`, `gh pr checks --required` and the review
//! threads; nothing here runs a command.
use serde_json::Value;

/// Why a PR is not ready. Fixed wording only (no repository text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotReady {
    /// Not open (merged or closed).
    NotOpen,
    Draft,
    /// Merge conflicts with the base branch.
    Conflicts,
    /// GitHub has not computed mergeability yet.
    MergeUnknown,
    /// The head branch is behind the base branch.
    Behind,
    /// Required checks failed or were cancelled.
    ChecksFailing(u32),
    /// Required checks still running (or not started).
    ChecksPending(u32),
    /// A reviewer requested changes.
    ChangesRequested,
    /// Review conversations not resolved yet.
    Unresolved(u32),
}

impl NotReady {
    pub fn label(&self) -> String {
        match self {
            Self::NotOpen => "not open".into(),
            Self::Draft => "draft".into(),
            Self::Conflicts => "merge conflicts".into(),
            Self::MergeUnknown => "mergeability unknown".into(),
            Self::Behind => "behind base".into(),
            Self::ChecksFailing(n) => format!("{n} required check(s) failing"),
            Self::ChecksPending(n) => format!("{n} required check(s) pending"),
            Self::ChangesRequested => "changes requested".into(),
            Self::Unresolved(n) => format!("{n} unresolved conversation(s)"),
        }
    }
}

/// The facts the rule reads, as GitHub reports them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    /// `state` (`OPEN`, `MERGED`, `CLOSED`).
    pub state: String,
    pub draft: bool,
    /// `mergeable` (`MERGEABLE`, `CONFLICTING`, `UNKNOWN`).
    pub mergeable: String,
    /// `mergeStateStatus` (`CLEAN`, `BEHIND`, `DIRTY`, `BLOCKED`, …). `BLOCKED` alone is not
    /// a reason: a missing approval (the one being given) blocks too.
    pub merge_state: String,
    pub review_decision: String,
    /// Buckets of the required checks (`pass`, `fail`, `pending`, `skipping`, `cancel`).
    pub required_checks: Vec<String>,
    /// Review threads not resolved.
    pub unresolved: u32,
}

/// Every reason the PR is not ready; empty ⇒ ready.
pub fn not_ready(f: &Facts) -> Vec<NotReady> {
    let mut v = vec![];
    if !f.state.eq_ignore_ascii_case("OPEN") {
        v.push(NotReady::NotOpen);
    }
    if f.draft {
        v.push(NotReady::Draft);
    }
    match f.mergeable.as_str() {
        "MERGEABLE" => {}
        "CONFLICTING" => v.push(NotReady::Conflicts),
        _ => v.push(NotReady::MergeUnknown),
    }
    if f.merge_state == "DIRTY" && !v.contains(&NotReady::Conflicts) {
        v.push(NotReady::Conflicts);
    }
    if f.merge_state == "BEHIND" {
        v.push(NotReady::Behind);
    }
    let fail = f
        .required_checks
        .iter()
        .filter(|b| matches!(b.as_str(), "fail" | "cancel"))
        .count() as u32;
    let pending = f
        .required_checks
        .iter()
        .filter(|b| !matches!(b.as_str(), "pass" | "skipping" | "fail" | "cancel"))
        .count() as u32;
    if fail > 0 {
        v.push(NotReady::ChecksFailing(fail));
    }
    if pending > 0 {
        v.push(NotReady::ChecksPending(pending));
    }
    if f.review_decision == "CHANGES_REQUESTED" {
        v.push(NotReady::ChangesRequested);
    }
    if f.unresolved > 0 {
        v.push(NotReady::Unresolved(f.unresolved));
    }
    v
}

fn s(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_string()
}

/// Fills the PR fields of [`Facts`] from `gh pr view --json PR_VIEW_FIELDS`.
pub fn facts_from_view(v: &Value) -> Facts {
    Facts {
        state: s(&v["state"]),
        draft: v["isDraft"].as_bool().unwrap_or(false),
        mergeable: s(&v["mergeable"]),
        merge_state: s(&v["mergeStateStatus"]),
        review_decision: s(&v["reviewDecision"]),
        ..Facts::default()
    }
}

/// Buckets from `gh pr checks --required --json name,bucket`. Empty output (no required
/// checks on the base branch) ⇒ none. Unparsable ⇒ `Err`.
pub fn required_buckets(stdout: &str) -> Result<Vec<String>, String> {
    let t = stdout.trim();
    if t.is_empty() {
        return Ok(vec![]);
    }
    let v: Value = serde_json::from_str(t).map_err(|e| format!("bad checks json: {e}"))?;
    let a = v.as_array().ok_or("checks: not an array")?;
    Ok(a.iter().map(|c| s(&c["bucket"])).collect())
}

/// Unresolved review threads from the `GhPrThreads` GraphQL answer. Unparsable ⇒ `Err`.
pub fn unresolved_threads(v: &Value) -> Result<u32, String> {
    let n = v["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"]
        .as_array()
        .ok_or("threads: missing nodes")?;
    Ok(n.iter()
        .filter(|t| !t["isResolved"].as_bool().unwrap_or(false))
        .count() as u32)
}

/// Login of a PR's author from `gh pr view` / `gh pr list` JSON.
pub fn author_login(v: &Value) -> &str {
    v["author"]["login"].as_str().unwrap_or_default()
}

/// `true` when `me` authored the PR or is one of its assignees (GitHub logins compare
/// case-insensitively). An empty `me` (unknown) never matches.
pub fn is_mine(v: &Value, me: &str) -> bool {
    if me.is_empty() {
        return false;
    }
    author_login(v).eq_ignore_ascii_case(me)
        || v["assignees"].as_array().is_some_and(|a| {
            a.iter().any(|x| {
                x["login"]
                    .as_str()
                    .is_some_and(|l| l.eq_ignore_ascii_case(me))
            })
        })
}
