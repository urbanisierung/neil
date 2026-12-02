//! CAS-verified writes. A write whose outcome is unsure (`Writing`/`Checking`/
//! `Unknown` in the journal) is never re-executed: only its verify read reruns.
use crate::{
    exec::Exec,
    runner::Runner,
    shape::{Shape, deny_scan},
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
    AutoMergeOff,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verify {
    GhPrLastCommentMatches { sha256: String },
    GhPrAutoMergeEnabled,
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

    async fn precondition_holds(&self, pr: &PrRef, p: &Precondition) -> Result<bool, String> {
        let v = self.read_json(pr_view(pr)).await?;
        Ok(match p {
            Precondition::HeadSha(sha) => v["headRefOid"].as_str() == Some(sha.as_str()),
            Precondition::CommentCount(n) => {
                let a = v["comments"].as_array().ok_or("missing comments")?;
                a.len() == *n as usize
            }
            Precondition::AutoMergeOff => v
                .get("autoMergeRequest")
                .ok_or("missing autoMergeRequest")?
                .is_null(),
        })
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
            }
            (Shape::GhPrAutoMerge { .. }, Verify::GhPrAutoMergeEnabled) => {}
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
            Ok(true) => {}
            Ok(false) => return fail("precondition mismatch".into()),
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
