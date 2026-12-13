//! CAS-verified writes. A write whose outcome is unsure (`Writing`/`Checking`/
//! `Unknown` in the journal) is never re-executed: only its verify read reruns.
use crate::{
    exec::Exec,
    runner::Runner,
    shape::{Shape, bot_login_matches, deny_scan},
};
use neil_core::PrRef;
use serde_json::Value;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteState {
    Idle,
    Writing,
    Checking,
    Verified,
    Failed { reason: String },
    Unknown,
}

/// Compare-and-set precondition, read before anything is written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Precondition {
    HeadSha(String),
    CommentCount(u32),
    /// Auto-merge (SA-10), the only precondition an auto-merge write accepts: auto-merge is
    /// still off, every check is green (none reported is not green) and the PR has an
    /// approving review. `without_review` (the repo's `auto_merge_without_review`) skips
    /// the approval test only.
    ApprovedAndGreen {
        without_review: bool,
    },
    /// Approve: the head is still `head`, the PR is not `me`'s (author) and it is ready
    /// ([`crate::ready::not_ready`] empty), all read again right before the write.
    ApproveReady {
        head: String,
        me: String,
    },
    /// Comment: `login` has not already posted a comment with this body hash (read right
    /// before the write, over every comment). A hit means another machine got there first:
    /// the journal says `Verified` and nothing is written.
    NoCommentByMe {
        login: String,
        sha256: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verify {
    GhPrLastCommentMatches {
        sha256: String,
    },
    GhPrAutoMergeEnabled,
    /// `login`'s latest review is an approval of commit `head`.
    GhPrApprovedBy {
        login: String,
        head: String,
    },
    /// A review bot (`__typename` Bot; login in `bots`, or any when `bots` is empty) is a
    /// pending requested reviewer, or has reviewed commit `head`.
    CopilotRequested {
        bots: Vec<String>,
        head: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteOp {
    pub name: String,
    pub shape: Shape,
    pub verify: Verify,
    pub expect: Precondition,
}

impl WriteOp {
    /// Journal key: target PR + verify fingerprint.
    pub fn key(&self) -> String {
        let pr = self
            .shape
            .pr()
            .map(|p| format!("{}#{}", p.repo, p.number))
            .unwrap_or_default();
        match &self.verify {
            Verify::GhPrLastCommentMatches { sha256 } => format!("{pr}:comment:{sha256}"),
            Verify::GhPrAutoMergeEnabled => format!("{pr}:auto_merge"),
            Verify::GhPrApprovedBy { head, .. } => format!("{pr}:approve:{head}"),
            Verify::CopilotRequested { head, .. } => format!("{pr}:copilot:{head}"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteOutcome {
    Verified,
    Failed { reason: String },
    NeedsHuman { reason: String },
}

pub trait WriteJournal: Send + Sync {
    fn record(&self, op: &str, key: &str, st: &WriteState);
    fn last(&self, op: &str, key: &str) -> Option<WriteState>;
}

/// SHA-256 (hex) of a comment body with trailing whitespace trimmed.
pub fn body_sha256(body: &str) -> String {
    hex::encode(Sha256::digest(body.trim_end().as_bytes()))
}

fn pr_view(pr: &PrRef) -> Shape {
    Shape::GhPrView {
        repo: pr.repo.clone(),
        number: pr.number,
    }
}

fn json(s: &str) -> Result<Value, String> {
    serde_json::from_str(s).map_err(|e| format!("bad json: {e}"))
}

impl<E: Exec> Runner<E> {
    /// Reads are parsed from unredacted stdout (redaction could corrupt JSON or
    /// hashes); the raw text is never logged or returned.
    async fn read_json(&self, s: Shape) -> Result<Value, String> {
        let o = self.run_unredacted(s).await.map_err(|e| e.to_string())?;
        json(&o.stdout)
    }

    /// `Ok(None)` holds, `Ok(Some(why))` does not, `Err` the read failed.
    async fn precondition_holds(
        &self,
        pr: &PrRef,
        p: &Precondition,
    ) -> Result<Option<String>, String> {
        let v = self.read_json(pr_view(pr)).await?;
        let ok = match p {
            Precondition::HeadSha(sha) => v["headRefOid"].as_str() == Some(sha.as_str()),
            Precondition::CommentCount(n) => {
                let a = v["comments"].as_array().ok_or("missing comments")?;
                a.len() == *n as usize
            }
            Precondition::ApprovedAndGreen { without_review } => {
                return self.approved_and_green(pr, &v, *without_review).await;
            }
            Precondition::ApproveReady { head, me } => {
                return self.approve_ready(pr, &v, head, me).await;
            }
            Precondition::NoCommentByMe { login, sha256 } => {
                return Ok(
                    Self::comment_by(&v, login, sha256)?.then(|| "comment already posted".into())
                );
            }
        };
        Ok((!ok).then(|| "precondition mismatch".into()))
    }

    /// True when `login` already has a comment whose body hashes to `sha256`.
    fn comment_by(v: &Value, login: &str, sha256: &str) -> Result<bool, String> {
        let a = v["comments"].as_array().ok_or("missing comments")?;
        Ok(a.iter().any(|c| {
            c["author"]["login"]
                .as_str()
                .is_some_and(|l| l.eq_ignore_ascii_case(login))
                && c["body"].as_str().is_some_and(|b| body_sha256(b) == sha256)
        }))
    }

    /// The auto-merge gate ([`Precondition::ApprovedAndGreen`]). `Ok(None)` ⇒ may be enabled.
    /// Public so a caller can show the refusal before it journals a write; the write itself
    /// always checks again.
    pub async fn auto_merge_blocked(
        &self,
        pr: &PrRef,
        without_review: bool,
    ) -> Result<Option<String>, String> {
        let v = self.read_json(pr_view(pr)).await?;
        self.approved_and_green(pr, &v, without_review).await
    }

    async fn approved_and_green(
        &self,
        pr: &PrRef,
        v: &Value,
        without_review: bool,
    ) -> Result<Option<String>, String> {
        let am = v
            .get("autoMergeRequest")
            .ok_or("missing autoMergeRequest")?;
        if !am.is_null() {
            return Ok(Some("precondition mismatch".into()));
        }
        if !without_review && v["reviewDecision"].as_str() != Some("APPROVED") {
            return Ok(Some("auto-merge needs an approving review".into()));
        }
        let checks = self
            .run_unredacted(Shape::GhPrChecks {
                repo: pr.repo.clone(),
                number: pr.number,
            })
            .await
            .map_err(|e| e.to_string())?;
        // Green = at least one check and every bucket `pass` or `skipping`.
        let b = crate::ready::required_buckets(&checks.stdout)?;
        let green = !b.is_empty() && b.iter().all(|b| matches!(b.as_str(), "pass" | "skipping"));
        Ok((!green).then(|| "auto-merge needs all checks green".into()))
    }

    async fn approve_ready(
        &self,
        pr: &PrRef,
        v: &Value,
        head: &str,
        me: &str,
    ) -> Result<Option<String>, String> {
        if v["headRefOid"].as_str() != Some(head) {
            return Ok(Some("head changed since it was checked".into()));
        }
        // Mine = author or assignee; GitHub refuses a self-approve anyway.
        if crate::ready::author_login(v).is_empty() || crate::ready::is_mine(v, me) || me.is_empty()
        {
            return Ok(Some("own pull request (or author unknown)".into()));
        }
        let mut f = crate::ready::facts_from_view(v);
        let checks = self
            .run_unredacted(Shape::GhPrChecksRequired {
                repo: pr.repo.clone(),
                number: pr.number,
            })
            .await
            .map_err(|e| e.to_string())?;
        f.required_checks = crate::ready::required_buckets(&checks.stdout)?;
        let t = self
            .read_json(Shape::GhPrThreads {
                repo: pr.repo.clone(),
                number: pr.number,
            })
            .await?;
        f.unresolved = crate::ready::unresolved_threads(&t)?;
        let why = crate::ready::not_ready(&f);
        Ok((!why.is_empty()).then(|| {
            format!(
                "not ready: {}",
                why.iter().map(|w| w.label()).collect::<Vec<_>>().join(", ")
            )
        }))
    }

    /// `Ok(true)` verified, `Ok(false)` definitely not, `Err` inconclusive.
    async fn verify(&self, pr: &PrRef, v: &Verify) -> Result<bool, String> {
        match v {
            Verify::GhPrLastCommentMatches { sha256 } => {
                let j = self
                    .read_json(Shape::GhPrLastComment {
                        repo: pr.repo.clone(),
                        number: pr.number,
                    })
                    .await?;
                let a = j["comments"].as_array().ok_or("missing comments")?;
                Ok(a.last()
                    .and_then(|c| c["body"].as_str())
                    .is_some_and(|b| body_sha256(b) == *sha256))
            }
            Verify::GhPrAutoMergeEnabled => {
                let j = self.read_json(pr_view(pr)).await?;
                let am = j
                    .get("autoMergeRequest")
                    .ok_or("missing autoMergeRequest")?;
                Ok(!am.is_null())
            }
            Verify::CopilotRequested { bots, head } => {
                let j = self
                    .read_json(Shape::GhPrReviewRounds {
                        repo: pr.repo.clone(),
                        number: pr.number,
                    })
                    .await?;
                let p = j["data"]["repository"]["pullRequest"]
                    .as_object()
                    .ok_or("missing pullRequest")?;
                let is_bot = |who: &Value| {
                    who["__typename"].as_str() == Some("Bot")
                        && who["login"]
                            .as_str()
                            .is_some_and(|l| bots.is_empty() || bot_login_matches(l, bots))
                };
                let pending = p
                    .get("reviewRequests")
                    .and_then(|r| r["nodes"].as_array())
                    .ok_or("missing reviewRequests")?
                    .iter()
                    .any(|n| is_bot(&n["requestedReviewer"]));
                let reviewed = p
                    .get("reviews")
                    .and_then(|r| r["nodes"].as_array())
                    .ok_or("missing reviews")?
                    .iter()
                    .any(|r| is_bot(&r["author"]) && r["commit"]["oid"].as_str() == Some(head));
                Ok(pending || reviewed)
            }
            Verify::GhPrApprovedBy { login, head } => {
                let j = self
                    .read_json(Shape::GhPrReviews {
                        repo: pr.repo.clone(),
                        number: pr.number,
                    })
                    .await?;
                let a = j["latestReviews"]
                    .as_array()
                    .ok_or("missing latestReviews")?;
                Ok(a.iter().any(|r| {
                    r["author"]["login"]
                        .as_str()
                        .is_some_and(|l| l.eq_ignore_ascii_case(login))
                        && r["state"].as_str() == Some("APPROVED")
                        && r["commit"]["oid"].as_str() == Some(head.as_str())
                }))
            }
        }
    }

    /// Static consistency of an op; any problem ⇒ refuse before executing.
    fn op_sane(&self, op: &WriteOp) -> Result<PrRef, String> {
        if !op.shape.is_write() {
            return Err("not a write shape".into());
        }
        let pr = op.shape.pr().ok_or("write shape has no PR")?;
        match (&op.shape, &op.verify) {
            (Shape::GhPrComment { body, .. }, Verify::GhPrLastCommentMatches { sha256 }) => {
                if body_sha256(body.as_str()) != *sha256 {
                    return Err("verify hash does not match body".into());
                }
                if let Precondition::NoCommentByMe { login, sha256: ps } = &op.expect
                    && (login.is_empty() || ps != sha256)
                {
                    return Err("comment dedup needs a login and the same hash".into());
                }
            }
            (Shape::GhPrAutoMerge { .. }, Verify::GhPrAutoMergeEnabled) => {
                if !matches!(op.expect, Precondition::ApprovedAndGreen { .. }) {
                    return Err("auto-merge must check approval and checks".into());
                }
            }
            (Shape::GhPrApprove { head, .. }, Verify::GhPrApprovedBy { login, head: vh }) => {
                let pinned = matches!(&op.expect,
                    Precondition::ApproveReady { head: ph, me } if ph == vh && me == login);
                if head.as_str() != vh || !pinned || login.is_empty() {
                    return Err("approve must pin one head and one login".into());
                }
            }
            (Shape::GhCopilotReviewRequest { .. }, Verify::CopilotRequested { head, .. }) => {
                if !matches!(&op.expect, Precondition::HeadSha(h) if h == head) {
                    return Err("copilot request must pin the head it verifies".into());
                }
            }
            _ => return Err("verify does not fit shape".into()),
        }
        self.check(&op.shape).map_err(|e| e.to_string())?;
        deny_scan(&op.shape.render()).map_err(|e| e.to_string())?;
        Ok(pr)
    }

    pub async fn write(&self, op: WriteOp, journal: &dyn WriteJournal) -> WriteOutcome {
        let key = op.key();
        let rec = |st: &WriteState| journal.record(&op.name, &key, st);
        let fail = |reason: String| {
            rec(&WriteState::Failed {
                reason: reason.clone(),
            });
            WriteOutcome::Failed { reason }
        };
        // Refused before anything runs: report, but never overwrite journal state.
        let pr = match self.op_sane(&op) {
            Ok(pr) => pr,
            Err(reason) => return WriteOutcome::Failed { reason },
        };

        match journal.last(&op.name, &key) {
            Some(WriteState::Verified) => return WriteOutcome::Verified,
            Some(WriteState::Writing | WriteState::Checking | WriteState::Unknown) => {
                // Outcome unsure: never re-execute; verify only.
                return match self.verify(&pr, &op.verify).await {
                    Ok(true) => {
                        rec(&WriteState::Verified);
                        WriteOutcome::Verified
                    }
                    Ok(false) => {
                        rec(&WriteState::Unknown);
                        WriteOutcome::NeedsHuman {
                            reason: "earlier write unconfirmed; not retried".into(),
                        }
                    }
                    Err(e) => WriteOutcome::NeedsHuman {
                        reason: format!("verify inconclusive: {e}"),
                    },
                };
            }
            _ => {}
        }

        match self.precondition_holds(&pr, &op.expect).await {
            Ok(None) => {}
            Ok(Some(_)) if matches!(op.expect, Precondition::NoCommentByMe { .. }) => {
                rec(&WriteState::Verified);
                return WriteOutcome::Verified;
            }
            Ok(Some(why)) => return fail(why),
            Err(e) => return fail(format!("precondition read failed: {e}")),
        }

        rec(&WriteState::Writing);
        let exec = self.run(op.shape.clone()).await;
        rec(&WriteState::Checking);
        match self.verify(&pr, &op.verify).await {
            Ok(true) => {
                rec(&WriteState::Verified);
                WriteOutcome::Verified
            }
            // The write may have run (timeout, lagging read): journal stays unsure
            // (`Unknown`) so it is never re-executed automatically.
            Ok(false) => {
                rec(&WriteState::Unknown);
                WriteOutcome::Failed {
                    reason: match exec {
                        Err(e) => format!("write failed: {e}"),
                        Ok(_) => "verify mismatch".into(),
                    },
                }
            }
            Err(e) => WriteOutcome::NeedsHuman {
                reason: format!("verify inconclusive: {e}"),
            },
        }
    }
}
