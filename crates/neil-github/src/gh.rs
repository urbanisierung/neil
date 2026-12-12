use crate::policy::PolicyError;
use neil_core::{PrRef, RepoSlug};
use neil_runner::{BranchName, Exec, Runner, RunnerError, Shape};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GhError {
    #[error(transparent)]
    Runner(#[from] RunnerError),
    #[error("parse: {0}")]
    Parse(String),
    #[error(transparent)]
    Policy(#[from] PolicyError),
}

impl GhError {
    /// `Some(reason)` when no `gh` call can work until the user acts: `gh` is not
    /// installed / not on `PATH`, or has no login. Other errors are per call.
    pub fn unavailable(&self) -> Option<&'static str> {
        match self {
            GhError::Runner(RunnerError::Io(e))
                if e.contains("No such file") || e.contains("not found") =>
            {
                Some("gh not found on PATH: install the GitHub CLI")
            }
            GhError::Runner(RunnerError::Exit { stderr, .. })
                if [
                    "gh auth login",
                    "not logged in",
                    "authentication required",
                    "HTTP 401",
                ]
                .iter()
                .any(|m| stderr.contains(m)) =>
            {
                Some("gh is not authenticated: run `gh auth login`")
            }
            _ => None,
        }
    }
}

/// Pull request links `https://github.com/<owner>/<repo>/pull/<n>` in `text`, first
/// mention first, each PR once. Only exact links count (no issue links, other hosts or
/// trailing garbage after the number).
pub fn pr_refs_in(text: &str) -> Vec<PrRef> {
    const P: &str = "https://github.com/";
    let mut out: Vec<PrRef> = vec![];
    for (i, _) in text.match_indices(P) {
        let rest = &text[i + P.len()..];
        let mut it = rest.splitn(4, '/');
        let (Some(o), Some(r), Some("pull"), Some(tail)) =
            (it.next(), it.next(), it.next(), it.next())
        else {
            continue;
        };
        let digits: &str = &tail[..tail
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(tail.len())];
        let after = tail[digits.len()..].chars().next();
        if digits.is_empty() || after.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let (Ok(repo), Ok(number)) = (
            format!("{o}/{r}").parse::<RepoSlug>(),
            digits.parse::<u64>(),
        ) else {
            continue;
        };
        let pr = PrRef { repo, number };
        if !out.contains(&pr) {
            out.push(pr);
        }
    }
    out
}

/// One CI check: display name and `gh` bucket (pass|fail|pending|skipping|cancel).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRun {
    pub name: String,
    pub bucket: String,
}

const MAX_CHECK_RUNS: usize = 50;
const MAX_CHECK_NAME: usize = 80;

/// Per-check names and buckets from `gh pr checks --json name,state,bucket`.
/// Control chars stripped, names clipped to 80 chars, at most 50 entries.
/// Bad or empty input gives an empty list.
pub fn parse_check_runs(json: &str) -> Vec<CheckRun> {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let Some(a) = v.as_array() else {
        return vec![];
    };
    a.iter()
        .take(MAX_CHECK_RUNS)
        .map(|c| CheckRun {
            name: c["name"]
                .as_str()
                .unwrap_or_default()
                .chars()
                .filter(|c| !c.is_control() && !neil_core::text::is_invisible(*c))
                .take(MAX_CHECK_NAME)
                .collect(),
            bucket: c["bucket"].as_str().unwrap_or("pending").to_string(),
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrSnapshot {
    pub number: u64,
    pub url: String,
    pub state: String,
    pub is_draft: bool,
    pub review_decision: Option<String>,
    pub review_requested: bool,
    pub approved: bool,
    /// success | failure | pending | none
    pub checks: String,
    pub auto_merge: bool,
    pub mergeable: Option<String>,
    pub head_sha: String,
    pub comments: u32,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub additions: Option<u64>,
    #[serde(default)]
    pub deletions: Option<u64>,
    /// Head branch name (`headRefName`).
    #[serde(default)]
    pub head_ref: Option<String>,
    /// Number of failing/cancelled checks; `None` until checks are parsed.
    #[serde(default)]
    pub checks_failing: Option<u32>,
    /// Per-check name and bucket; empty until checks are parsed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub check_runs: Vec<CheckRun>,
}

fn parse(json: &str) -> Result<Value, GhError> {
    serde_json::from_str(json).map_err(|e| GhError::Parse(e.to_string()))
}
fn opt_str(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Parses `gh pr view --json PR_VIEW_FIELDS`. `checks` is `"none"` until filled
/// from `gh pr checks`.
pub fn parse_pr_view(json: &str) -> Result<PrSnapshot, GhError> {
    let v = parse(json)?;
    let req = |k: &str| {
        v.get(k)
            .ok_or_else(|| GhError::Parse(format!("missing {k}")))
    };
    let review_decision = opt_str(&v["reviewDecision"]);
    Ok(PrSnapshot {
        number: req("number")?
            .as_u64()
            .ok_or_else(|| GhError::Parse("number".into()))?,
        url: v["url"].as_str().unwrap_or_default().into(),
        state: req("state")?
            .as_str()
            .ok_or_else(|| GhError::Parse("state".into()))?
            .into(),
        is_draft: v["isDraft"].as_bool().unwrap_or(false),
        approved: review_decision.as_deref() == Some("APPROVED"),
        review_decision,
        review_requested: v["reviewRequests"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        checks: "none".into(),
        auto_merge: !req("autoMergeRequest")?.is_null(),
        mergeable: opt_str(&v["mergeable"]),
        head_sha: v["headRefOid"].as_str().unwrap_or_default().into(),
        comments: v["comments"].as_array().map_or(0, |a| a.len() as u32),
        title: v["title"].as_str().unwrap_or_default().into(),
        additions: v["additions"].as_u64(),
        deletions: v["deletions"].as_u64(),
        head_ref: opt_str(&v["headRefName"]),
        checks_failing: None,
        check_runs: vec![],
    })
}

/// Aggregates `gh pr checks --json name,state,bucket`: any fail/cancel ⇒ failure,
/// else any pending ⇒ pending, else success; empty ⇒ none.
pub fn parse_checks(json: &str) -> Result<String, GhError> {
    parse_checks_detail(json).map(|(s, _)| s)
}

/// Like [`parse_checks`], also returning the number of fail/cancel checks
/// (`None` for empty input or an empty array).
pub fn parse_checks_detail(json: &str) -> Result<(String, Option<u32>), GhError> {
    if json.trim().is_empty() {
        return Ok(("none".into(), None));
    }
    let v = parse(json)?;
    let a = v
        .as_array()
        .ok_or_else(|| GhError::Parse("checks not an array".into()))?;
    let buckets: Vec<&str> = a
        .iter()
        .map(|c| c["bucket"].as_str().unwrap_or("pending"))
        .collect();
    let failing = buckets
        .iter()
        .filter(|b| matches!(**b, "fail" | "cancel"))
        .count() as u32;
    let agg = if buckets.is_empty() {
        "none"
    } else if failing > 0 {
        "failure"
    } else if buckets.iter().any(|b| !matches!(*b, "pass" | "skipping")) {
        "pending"
    } else {
        "success"
    };
    Ok((agg.into(), (!buckets.is_empty()).then_some(failing)))
}

pub struct GhClient<E: Exec> {
    runner: Arc<Runner<E>>,
}

impl<E: Exec> GhClient<E> {
    pub fn new(runner: Arc<Runner<E>>) -> Self {
        Self { runner }
    }
    pub fn runner(&self) -> &Arc<Runner<E>> {
        &self.runner
    }

    pub async fn snapshot(&self, pr: &PrRef) -> Result<PrSnapshot, GhError> {
        let (repo, number) = (pr.repo.clone(), pr.number);
        let o = self
            .runner
            .run(Shape::GhPrView {
                repo: repo.clone(),
                number,
            })
            .await?;
        let mut s = parse_pr_view(&o.stdout)?;
        let c = self.runner.run(Shape::GhPrChecks { repo, number }).await?;
        // Exit 1 with no JSON is only "none" when gh says so; else (auth/network) error.
        if c.stdout.trim().is_empty() && c.code != 0 && !c.stderr.contains("no checks") {
            return Err(GhError::Runner(RunnerError::Exit {
                code: c.code,
                stderr: c.stderr,
            }));
        }
        (s.checks, s.checks_failing) = parse_checks_detail(&c.stdout)?;
        s.check_runs = parse_check_runs(&c.stdout);
        Ok(s)
    }

    /// The lowest-numbered PR (any state) that mentions cloud session `session`.
    pub async fn find_session_pr(
        &self,
        repo: &RepoSlug,
        session: &neil_runner::CloudSessionRef,
    ) -> Result<Option<u64>, GhError> {
        let o = self
            .runner
            .run(Shape::GhPrSearch {
                repo: repo.clone(),
                session: session.clone(),
            })
            .await?;
        let v = parse(&o.stdout)?;
        let a = v
            .as_array()
            .ok_or_else(|| GhError::Parse("list not an array".into()))?;
        Ok(a.iter().filter_map(|p| p["number"].as_u64()).min())
    }

    pub async fn find_pr(
        &self,
        repo: &RepoSlug,
        head: &BranchName,
    ) -> Result<Option<u64>, GhError> {
        let o = self
            .runner
            .run(Shape::GhPrList {
                repo: repo.clone(),
                head: head.clone(),
            })
            .await?;
        let v = parse(&o.stdout)?;
        let a = v
            .as_array()
            .ok_or_else(|| GhError::Parse("list not an array".into()))?;
        Ok(a.first().and_then(|p| p["number"].as_u64()))
    }
}

#[cfg(test)]
mod check_run_tests {
    use super::*;

    #[test]
    fn names_buckets_clean_and_capped() {
        let long = "x".repeat(100);
        let j = format!(
            r#"[{{"name":"build\u001b[0m","bucket":"pass","state":"SUCCESS"}},{{"name":"{long}","bucket":"fail"}},{{"name":"p"}}]"#
        );
        let r = parse_check_runs(&j);
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].name, "build[0m");
        assert_eq!(r[1].name.chars().count(), 80);
        assert_eq!(r[1].bucket, "fail");
        assert_eq!(r[2].bucket, "pending");
        let many = format!(
            "[{}]",
            vec![r#"{"name":"a","bucket":"pass"}"#; 60].join(",")
        );
        assert_eq!(parse_check_runs(&many).len(), 50);
        assert!(parse_check_runs("").is_empty());
        assert!(parse_check_runs("nope").is_empty());
    }

    #[test]
    fn empty_runs_not_serialized() {
        let mut s =
            parse_pr_view(r#"{"number":1,"state":"OPEN","autoMergeRequest":null}"#).unwrap();
        assert!(
            serde_json::to_value(&s)
                .unwrap()
                .get("check_runs")
                .is_none()
        );
        s.check_runs = parse_check_runs(r#"[{"name":"a","bucket":"fail"}]"#);
        assert_eq!(
            serde_json::to_value(&s).unwrap()["check_runs"][0]["name"],
            "a"
        );
    }
}
