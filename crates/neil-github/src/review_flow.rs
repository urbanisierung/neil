//! Review flow driver. Event steps (self review, address comments) only emit an
//! event for the session; writes go through compiled shapes, auto-merge via the
//! CAS verifier. Unsure or failed writes are never retried automatically.
use crate::{
    gh::{GhClient, GhError, PrSnapshot},
    policy::{ActionArgs, GhAction, permits_repo, shape_for},
};
use neil_core::{
    PrRef,
    config::{Repo, ReviewFlow},
};
use neil_runner::{
    Exec, Login, Precondition, Shape, Verify, WriteJournal, WriteOp, WriteOutcome, WriteState,
    shape::CommitSha,
};
use serde_json::{Value, json};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ReviewStep {
    SelfReview,
    RequestReview,
    AddressComments,
    EnableAutoMerge,
}
impl ReviewStep {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "self_review" => Self::SelfReview,
            "request_review" => Self::RequestReview,
            "address_comments" => Self::AddressComments,
            "enable_auto_merge" => Self::EnableAutoMerge,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::SelfReview => "self_review",
            Self::RequestReview => "request_review",
            Self::AddressComments => "address_comments",
            Self::EnableAutoMerge => "enable_auto_merge",
        }
    }
    /// Journal op name for this step.
    pub fn op(self) -> String {
        format!("review_flow.{}", self.name())
    }
}

/// Journal key for event/request steps of a PR.
pub fn step_key(pr: &PrRef) -> String {
    format!("{}#{}", pr.repo, pr.number)
}

/// Marks an event step (self review / address comments) as completed by the session.
pub fn complete_step(journal: &dyn WriteJournal, pr: &PrRef, step: ReviewStep) {
    journal.record(&step.op(), &step_key(pr), &WriteState::Verified);
}

/// First configured step that is neither done nor already satisfied by the PR.
/// Unknown step names are ignored. Non-open PRs have no next step.
pub fn next_step(flow: &ReviewFlow, snap: &PrSnapshot, done: &[ReviewStep]) -> Option<ReviewStep> {
    if snap.state != "OPEN" {
        return None;
    }
    flow.steps
        .iter()
        .filter_map(|s| ReviewStep::parse(s))
        .filter(|s| !done.contains(s))
        .find(|s| match s {
            ReviewStep::SelfReview => true,
            ReviewStep::RequestReview => {
                !flow.reviewers.is_empty() && !snap.review_requested && !snap.approved
            }
            ReviewStep::AddressComments => {
                snap.review_decision.as_deref() == Some("CHANGES_REQUESTED")
            }
            ReviewStep::EnableAutoMerge => flow.auto_merge && !snap.auto_merge,
        })
}

#[derive(Clone, Debug, PartialEq)]
pub enum Advance {
    /// Nothing to do.
    Done,
    /// Waiting for the session to finish an event step.
    Waiting {
        step: ReviewStep,
    },
    /// Event for the session (no GitHub write).
    Event {
        step: ReviewStep,
        kind: String,
        data: Value,
    },
    /// A write ran (or was confirmed) with this outcome.
    Wrote {
        step: ReviewStep,
        outcome: WriteOutcome,
    },
    NeedsHuman {
        step: ReviewStep,
        reason: String,
    },
    Denied {
        step: ReviewStep,
        reason: String,
    },
}

fn unsure(st: &Option<WriteState>) -> bool {
    matches!(
        st,
        Some(
            WriteState::Writing
                | WriteState::Checking
                | WriteState::Unknown
                | WriteState::Failed { .. }
        )
    )
}

/// The one way to build an auto-merge write (review flow, PR view, workflow `gh` step):
/// repo policy, a valid head commit to bind to, and the approved-and-green precondition
/// (SA-10) with the repo's `auto_merge_without_review` opt-out. The writer refuses an
/// auto-merge op with any other precondition.
pub fn auto_merge_op(
    repo: &Repo,
    pr: &PrRef,
    head: &str,
    name: &str,
) -> Result<WriteOp, &'static str> {
    if pr.repo != repo.slug || !permits_repo(repo, GhAction::EnableAutoMerge) {
        return Err("policy does not allow auto-merge");
    }
    // Bound to the head commit the decision was made on: a push after it makes GitHub
    // refuse the write. No valid head ⇒ no write.
    let head = CommitSha::new(head).map_err(|_| "no valid head commit")?;
    Ok(WriteOp {
        name: name.into(),
        shape: Shape::GhPrAutoMerge {
            repo: pr.repo.clone(),
            number: pr.number,
            head,
        },
        verify: Verify::GhPrAutoMergeEnabled,
        expect: Precondition::ApprovedAndGreen {
            without_review: repo
                .review_flow
                .as_ref()
                .is_some_and(|f| f.auto_merge_without_review),
        },
    })
}

pub async fn advance<E: Exec>(
    c: &GhClient<E>,
    repo: &Repo,
    pr: &PrRef,
    journal: &dyn WriteJournal,
) -> Result<Advance, GhError> {
    let Some(flow) = repo.review_flow.as_ref() else {
        return Ok(Advance::Done);
    };
    if pr.repo != repo.slug {
        return Err(GhError::Parse(format!(
            "PR repo {} is not {}",
            pr.repo, repo.slug
        )));
    }
    let snap = c.snapshot(pr).await?;
    let key = step_key(pr);
    let done: Vec<ReviewStep> = [
        ReviewStep::SelfReview,
        ReviewStep::RequestReview,
        ReviewStep::AddressComments,
    ]
    .into_iter()
    .filter(|s| journal.last(&s.op(), &key) == Some(WriteState::Verified))
    .collect();
    let Some(step) = next_step(flow, &snap, &done) else {
        return Ok(Advance::Done);
    };
    let last = journal.last(&step.op(), &key);
    let denied = |reason: &str| {
        Ok(Advance::Denied {
            step,
            reason: reason.into(),
        })
    };

    match step {
        ReviewStep::SelfReview | ReviewStep::AddressComments => {
            if last == Some(WriteState::Checking) {
                return Ok(Advance::Waiting { step });
            }
            journal.record(&step.op(), &key, &WriteState::Checking);
            Ok(Advance::Event {
                step,
                kind: format!("review.{}", step.name()),
                data: json!({"repo": pr.repo, "number": pr.number, "url": snap.url}),
            })
        }
        ReviewStep::RequestReview => {
            if !permits_repo(repo, GhAction::RequestReview) {
                return denied("policy");
            }
            if unsure(&last) {
                return Ok(Advance::NeedsHuman {
                    step,
                    reason: "earlier review request unconfirmed".into(),
                });
            }
            let Ok(reviewers) = flow
                .reviewers
                .iter()
                .map(|r| Login::new(r))
                .collect::<Result<Vec<_>, _>>()
            else {
                return denied("invalid reviewer login");
            };
            let shape = shape_for(
                GhAction::RequestReview,
                pr,
                ActionArgs {
                    body: None,
                    reviewers,
                    head: None,
                },
            )?;
            if let Err(e) = c.runner().check(&shape) {
                return denied(&e.to_string());
            }
            journal.record(&step.op(), &key, &WriteState::Writing);
            match c.runner().run(shape).await {
                Ok(_) => {
                    journal.record(&step.op(), &key, &WriteState::Verified);
                    Ok(Advance::Wrote {
                        step,
                        outcome: WriteOutcome::Verified,
                    })
                }
                Err(e) => {
                    journal.record(&step.op(), &key, &WriteState::Unknown);
                    Ok(Advance::NeedsHuman {
                        step,
                        reason: e.to_string(),
                    })
                }
            }
        }
        ReviewStep::EnableAutoMerge => {
            let op = match auto_merge_op(repo, pr, &snap.head_sha, &step.op()) {
                Ok(op) => op,
                Err(why) => return denied(why),
            };
            if let Some(WriteState::Failed { reason }) = journal.last(&op.name, &op.key()) {
                return Ok(Advance::NeedsHuman {
                    step,
                    reason: format!("earlier attempt failed: {reason}"),
                });
            }
            // Nothing tried yet: show the gate's refusal (SA-10) without a journal entry, so
            // a PR that is not approved or green yet is tried again later. The write checks
            // the same gate again right before it runs.
            if journal.last(&op.name, &op.key()).is_none() {
                let without_review = flow.auto_merge_without_review;
                match c.runner().auto_merge_blocked(pr, without_review).await {
                    Ok(None) => {}
                    Ok(Some(why)) => return denied(&why),
                    Err(e) => return Err(GhError::Parse(e)),
                }
            }
            Ok(match c.runner().write(op, journal).await {
                WriteOutcome::NeedsHuman { reason } => Advance::NeedsHuman { step, reason },
                outcome => Advance::Wrote { step, outcome },
            })
        }
    }
}
