//! PR watch (`[[source]] kind = "pr_watch"`): open PRs of configured repositories that carry
//! one label, with whether each is ready to approve and why not. Read through compiled
//! shapes only; titles pass the redactor before storage. The poll writes nothing to GitHub.
//!
//! Approve is a separate, deliberate call ([`approve`]): only on a confirmed user request,
//! only for PRs that are not the user's own, and only through the CAS writer, which reads
//! the head and readiness again right before the write.
use crate::ext_prs::{self, KV_PAUSED, KV_SIGNED_OUT, PAUSE_SECS};
use crate::policy::{GhAction, permits_repo};
use neil_core::{
    PrRef, RepoSlug,
    config::{Config, Repo, schema::Source},
};
use neil_runner::{
    Exec, Label, Login, Precondition, Redactor, Runner, Shape, Verify, WriteJournal, WriteOp,
    WriteOutcome,
    ready::{self, Facts},
    shape::CommitSha,
};
use neil_storage::{Db, WatchPrRow};
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// Name of the approve write in the journal and in reports.
pub const OP_APPROVE: &str = "approve";

/// One enabled, valid `pr_watch` source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Watch {
    pub id: String,
    pub repos: Vec<RepoSlug>,
    pub label: Label,
    pub every_secs: u64,
}

impl Watch {
    /// `None` for another kind, a disabled source or an invalid label (validation reports it).
    pub fn of(s: &Source) -> Option<Self> {
        if s.kind != "pr_watch" || !s.enabled {
            return None;
        }
        let repos: Vec<RepoSlug> = s.repos.iter().filter_map(|r| r.parse().ok()).collect();
        if repos.is_empty() {
            return None;
        }
        Some(Self {
            id: s.id.clone(),
            repos,
            label: Label::new(&s.label).ok()?,
            every_secs: s.every_secs.max(60),
        })
    }
}

/// Every enabled `pr_watch` source of `cfg`.
pub fn watches(cfg: &Config) -> Vec<Watch> {
    cfg.source.iter().filter_map(Watch::of).collect()
}

/// Every repository any watch lists (for pruning rows of removed watches).
pub fn watched_repos(ws: &[Watch]) -> Vec<String> {
    let mut v: Vec<String> = ws
        .iter()
        .flat_map(|w| w.repos.iter().map(|r| r.to_string()))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// The signed-in `gh` login (validated), or `None` when `gh` cannot tell. Neil reads no
/// token: `gh` answers with its own login.
pub async fn login<E: Exec>(runner: &Runner<E>) -> Option<String> {
    let o = runner.run(Shape::GhApiUser).await.ok()?;
    let v: Value = serde_json::from_str(&o.stdout).ok()?;
    let l = v["login"].as_str()?;
    Login::new(l).ok().map(|l| l.as_str().to_string())
}

/// Facts from one `gh pr list` row (the list carries the PR-level fields already).
fn list_facts(v: &Value) -> Facts {
    ready::facts_from_view(v)
}

pub(crate) fn clean_title(t: &str, red: &Redactor) -> String {
    let c: String = t
        .chars()
        .filter(|c| !c.is_control() && !neil_core::text::is_invisible(*c))
        .take(300)
        .collect();
    red.redact(&c)
}

/// The ready verdict of one PR: the list row's facts, plus required checks and review
/// threads, read only when nothing else already rules the PR out (fewer API calls).
pub(crate) async fn assess<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
    number: u64,
    v: &Value,
) -> Vec<String> {
    let mut f = list_facts(v);
    let base = ready::not_ready(&f);
    if !base.is_empty() {
        return base.iter().map(|r| r.label()).collect();
    }
    let r = repo.clone();
    match runner
        .run(Shape::GhPrChecksRequired {
            repo: r.clone(),
            number,
        })
        .await
    {
        Ok(o) => match ready::required_buckets(&o.stdout) {
            Ok(b) => f.required_checks = b,
            Err(_) => return vec!["checks unreadable".into()],
        },
        Err(_) => return vec!["checks unreadable".into()],
    }
    if ready::not_ready(&f).is_empty() {
        match runner.run(Shape::GhPrThreads { repo: r, number }).await {
            Ok(o) => match serde_json::from_str::<Value>(&o.stdout)
                .map_err(|e| e.to_string())
                .and_then(|t| ready::unresolved_threads(&t))
            {
                Ok(u) => f.unresolved = u,
                Err(_) => return vec!["conversations unreadable".into()],
            },
            Err(_) => return vec!["conversations unreadable".into()],
        }
    }
    ready::not_ready(&f).iter().map(|r| r.label()).collect()
}

/// Rows of one `gh pr list --label` answer (`None` when it is not the JSON asked for).
/// PRs whose address does not match the repository are dropped.
pub fn parse_list(json: &str, repo: &RepoSlug) -> Option<Vec<Value>> {
    let a: Vec<Value> = serde_json::from_str(json).ok()?;
    Some(
        a.into_iter()
            .filter(|v| {
                let n = v["number"].as_u64().unwrap_or(0);
                n > 0
                    && v["url"].as_str() == Some(&format!("https://github.com/{repo}/pull/{n}"))
                    && v["headRefOid"]
                        .as_str()
                        .is_some_and(|h| CommitSha::new(h).is_ok())
            })
            .collect(),
    )
}

/// One watch over all its repositories. Rate limit / signed out: like the PRs poller
/// (pause, keep old rows). Rows of a repository that answered and no longer list a PR are
/// pruned.
pub async fn poll<E: Exec>(
    db: &Db,
    runner: &Runner<E>,
    red: &Redactor,
    w: &Watch,
    me: &str,
    now: i64,
) -> ext_prs::Outcome {
    if let Some(until) = ext_prs::paused_until(db, now) {
        return ext_prs::Outcome::Paused { until };
    }
    for repo in &w.repos {
        let o = match runner
            .run(Shape::GhPrListLabeled {
                repo: repo.clone(),
                label: w.label.clone(),
            })
            .await
        {
            Ok(o) => o,
            Err(e) => {
                let t = e.to_string().to_lowercase();
                if t.contains("rate limit") {
                    let until = now + PAUSE_SECS;
                    let _ = db.ui_kv_set(KV_PAUSED, &until.to_string());
                    return ext_prs::Outcome::Paused { until };
                }
                if matches!(e, neil_runner::RunnerError::Io(_))
                    || t.contains("gh auth login")
                    || t.contains("not logged in")
                {
                    let _ = db.ui_kv_set(KV_SIGNED_OUT, "1");
                    return ext_prs::Outcome::SignedOut;
                }
                continue; // keep this repository's old rows
            }
        };
        let Some(rows) = parse_list(&o.stdout, repo) else {
            continue;
        };
        let mut stored = true;
        for v in &rows {
            let n = v["number"].as_u64().unwrap_or(0);
            let reasons = assess(runner, repo, n, v).await;
            let updated = v["updatedAt"]
                .as_str()
                .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
                .map_or(now, OffsetDateTime::unix_timestamp);
            let row = WatchPrRow {
                repo: repo.to_string(),
                number: n,
                source: w.id.clone(),
                title: clean_title(v["title"].as_str().unwrap_or_default(), red),
                url: v["url"].as_str().unwrap_or_default().into(),
                author: Login::new(ready::author_login(v))
                    .map(|l| l.as_str().to_string())
                    .unwrap_or_default(),
                mine: ready::is_mine(v, me),
                draft: v["isDraft"].as_bool().unwrap_or(false),
                head_sha: v["headRefOid"].as_str().unwrap_or_default().into(),
                ready: reasons.is_empty(),
                reasons: reasons.join("; "),
                updated_at: updated,
                fetched_at: now,
            };
            stored &= db.upsert_watch_pr(&row).is_ok();
        }
        if stored {
            let _ = db.prune_watch_prs(repo.as_str(), now);
        }
    }
    let _ = db.ui_kv_set(KV_SIGNED_OUT, "");
    ext_prs::Outcome::Updated
}

/// One PR the user chose to approve, as it was listed (head pinned).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApproveTarget {
    pub pr: PrRef,
    pub head: String,
    pub title: String,
}

/// Why an approve did not happen, or that it did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApproveResult {
    Approved,
    /// Not written: policy, own PR, head moved, no longer ready, … (fixed wording).
    Skipped(String),
    /// Written but not confirmed, or the outcome is unsure: a human looks.
    NeedsHuman(String),
}

/// Of the listed rows, the ones "approve all" may touch: ready and not mine. Never mine.
pub fn approvable(rows: &[WatchPrRow]) -> Vec<&WatchPrRow> {
    rows.iter().filter(|r| r.ready && !r.mine).collect()
}

/// Approve one PR. Gates, in order: the repository is configured and its policy allows
/// approve (`review_flow.approve`), the login is known, then the CAS writer (runner policy
/// `[write.approve]`, head still `head`, not mine, still ready, verify the review).
pub async fn approve<E: Exec>(
    runner: &Runner<E>,
    journal: &dyn WriteJournal,
    repos: &[Repo],
    t: &ApproveTarget,
    me: &str,
) -> ApproveResult {
    let Some(repo) = repos.iter().find(|r| r.slug == t.pr.repo) else {
        return ApproveResult::Skipped("repository not configured".into());
    };
    if !permits_repo(repo, GhAction::Approve) {
        return ApproveResult::Skipped("policy does not allow approve".into());
    }
    if Login::new(me).is_err() {
        return ApproveResult::Skipped("GitHub login unknown".into());
    }
    let Ok(head) = CommitSha::new(&t.head) else {
        return ApproveResult::Skipped("no valid head commit".into());
    };
    let op = WriteOp {
        name: OP_APPROVE.into(),
        shape: Shape::GhPrApprove {
            repo: t.pr.repo.clone(),
            number: t.pr.number,
            head,
        },
        verify: Verify::GhPrApprovedBy {
            login: me.into(),
            head: t.head.clone(),
        },
        expect: Precondition::ApproveReady {
            head: t.head.clone(),
            me: me.into(),
        },
    };
    match runner.write(op, journal).await {
        WriteOutcome::Verified => ApproveResult::Approved,
        WriteOutcome::Failed { reason } => ApproveResult::Skipped(reason),
        WriteOutcome::NeedsHuman { reason } => ApproveResult::NeedsHuman(reason),
    }
}

/// Approve several PRs one after the other (each re-checked on its own). Mine and not-ready
/// rows never reach this: callers pass [`approvable`] rows only, and the writer checks again.
pub async fn approve_many<E: Exec>(
    runner: &Runner<E>,
    journal: &dyn WriteJournal,
    repos: &[Repo],
    ts: &[ApproveTarget],
    me: &str,
) -> Vec<(ApproveTarget, ApproveResult)> {
    let mut out = Vec::with_capacity(ts.len());
    for t in ts {
        out.push((t.clone(), approve(runner, journal, repos, t, me).await));
    }
    out
}
