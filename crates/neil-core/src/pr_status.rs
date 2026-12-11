//! The status of one pull request at a glance: state, CI, review, mergeability and the time
//! of its newest activity. A plain value, parsed from a small `gh pr view --json … --jq`
//! answer ([`GH_JQ`]); the lanes (and any other list of PRs) render it with one function.
//! Every text came from GitHub: only the closed enums below leave the parser.

/// `gh pr view --json` fields [`parse`] reads.
pub const GH_FIELDS: &str = "state,isDraft,reviewDecision,mergeable,updatedAt,statusCheckRollup";
/// Shrinks the answer (a rollup can be large) to what [`parse`] reads.
pub const GH_JQ: &str = r#"{state,isDraft,reviewDecision,mergeable,updatedAt,checks:([(.statusCheckRollup // [])[]|(if (.conclusion // "") != "" then .conclusion else (.state // .status // "") end)]|unique)}"#;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrState {
    #[default]
    Open,
    Draft,
    Merged,
    Closed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ci {
    /// No checks.
    #[default]
    None,
    Pass,
    Fail,
    Running,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Review {
    /// No review rule or none asked yet.
    #[default]
    None,
    Approved,
    Changes,
    Required,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Merge {
    #[default]
    Unknown,
    Clean,
    Conflicts,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrStatus {
    pub state: PrState,
    pub ci: Ci,
    pub review: Review,
    pub merge: Merge,
    /// RFC 3339 time of the newest activity (UTC strings sort in time order); `""` unknown.
    pub updated: String,
}

impl PrStatus {
    /// Still to be merged or closed.
    pub fn live(&self) -> bool {
        matches!(self.state, PrState::Open | PrState::Draft)
    }
}

/// Reads the answer of `gh pr view --json {GH_FIELDS} --jq {GH_JQ}`. `None`: not that shape.
pub fn parse(json: &str) -> Option<PrStatus> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let s = |k: &str| v[k].as_str().unwrap_or("");
    let state = match (s("state"), v["isDraft"].as_bool().unwrap_or(false)) {
        ("OPEN", true) => PrState::Draft,
        ("OPEN", false) => PrState::Open,
        ("MERGED", _) => PrState::Merged,
        ("CLOSED", _) => PrState::Closed,
        _ => return None,
    };
    let mut ci = Ci::None;
    for c in v["checks"].as_array().into_iter().flatten() {
        let c = match c.as_str().unwrap_or("") {
            "FAILURE" | "ERROR" | "TIMED_OUT" | "CANCELLED" | "ACTION_REQUIRED"
            | "STARTUP_FAILURE" => Ci::Fail,
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => Ci::Pass,
            _ => Ci::Running,
        };
        // Worst wins: fail, then running, then pass.
        ci = match (ci, c) {
            (Ci::Fail, _) | (_, Ci::Fail) => Ci::Fail,
            (Ci::Running, _) | (_, Ci::Running) => Ci::Running,
            _ => Ci::Pass,
        };
    }
    Some(PrStatus {
        state,
        ci,
        review: match s("reviewDecision") {
            "APPROVED" => Review::Approved,
            "CHANGES_REQUESTED" => Review::Changes,
            "REVIEW_REQUIRED" => Review::Required,
            _ => Review::None,
        },
        merge: match s("mergeable") {
            "MERGEABLE" => Merge::Clean,
            "CONFLICTING" => Merge::Conflicts,
            _ => Merge::Unknown,
        },
        updated: s("updatedAt")
            .chars()
            .filter(|c| c.is_ascii_digit() || "-:TZ.+".contains(*c))
            .take(40)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_axis() {
        let j = r#"{"state":"OPEN","isDraft":false,"reviewDecision":"CHANGES_REQUESTED","mergeable":"CONFLICTING","updatedAt":"2026-01-02T03:04:05Z","checks":["SUCCESS","FAILURE","IN_PROGRESS"]}"#;
        let p = parse(j).unwrap();
        assert_eq!(p.state, PrState::Open);
        assert_eq!(p.ci, Ci::Fail, "fail beats running beats pass");
        assert_eq!(p.review, Review::Changes);
        assert_eq!(p.merge, Merge::Conflicts);
        assert_eq!(p.updated, "2026-01-02T03:04:05Z");
        assert!(p.live());
    }

    #[test]
    fn draft_merged_closed_and_empty_checks() {
        let p = parse(r#"{"state":"OPEN","isDraft":true,"reviewDecision":"","mergeable":"UNKNOWN","checks":[]}"#)
            .unwrap();
        assert_eq!(
            (p.state, p.ci, p.review, p.merge),
            (PrState::Draft, Ci::None, Review::None, Merge::Unknown)
        );
        let p =
            parse(r#"{"state":"MERGED","isDraft":false,"checks":["SUCCESS","NEUTRAL"]}"#).unwrap();
        assert_eq!((p.state, p.ci), (PrState::Merged, Ci::Pass));
        assert!(!p.live());
        assert_eq!(
            parse(r#"{"state":"CLOSED"}"#).unwrap().state,
            PrState::Closed
        );
        let p = parse(r#"{"state":"OPEN","checks":["PENDING"]}"#).unwrap();
        assert_eq!(p.ci, Ci::Running);
    }

    #[test]
    fn junk_is_none() {
        assert!(parse("nope").is_none());
        assert!(parse(r#"{"state":"WAT"}"#).is_none());
    }
}
