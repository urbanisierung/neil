use neil_core::{PrRef, config::Repo};
use neil_runner::{Body, Login, Shape, shape::CommitSha};

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PolicyKind {
    Keelstack,
    Bosun,
    None,
}
impl PolicyKind {
    /// Unknown names fail closed to `None` (read-only).
    pub fn parse(s: &str) -> Self {
        match s {
            "keelstack" => Self::Keelstack,
            "bosun" => Self::Bosun,
            _ => Self::None,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum GhAction {
    Comment,
    RequestReview,
    MarkReady,
    EnableAutoMerge,
    /// An approving review pinned to the head commit. Only on an explicit, confirmed user
    /// request; never from a schedule or an event.
    Approve,
    /// Ask the Copilot code review for the PR; pinned to the head commit.
    RequestCopilot,
    DirectMerge,
    ForcePush,
    DeleteBranch,
    CreateTag,
    CreateRelease,
}
impl GhAction {
    pub const ALL: [GhAction; 11] = [
        Self::Comment,
        Self::RequestReview,
        Self::MarkReady,
        Self::EnableAutoMerge,
        Self::Approve,
        Self::RequestCopilot,
        Self::DirectMerge,
        Self::ForcePush,
        Self::DeleteBranch,
        Self::CreateTag,
        Self::CreateRelease,
    ];
    pub fn is_forbidden(self) -> bool {
        matches!(
            self,
            Self::DirectMerge
                | Self::ForcePush
                | Self::DeleteBranch
                | Self::CreateTag
                | Self::CreateRelease
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PolicyError {
    #[error("action {0:?} is never permitted")]
    Forbidden(GhAction),
    #[error("action {0:?} not permitted by policy")]
    NotPermitted(GhAction),
    #[error("missing argument: {0}")]
    MissingArg(&'static str),
}

/// Kind-level table. Bosun auto-merge and approve need a repo flag ⇒ use `permits_repo`.
pub fn permits(kind: PolicyKind, a: GhAction) -> bool {
    use GhAction::*;
    if a.is_forbidden() {
        return false;
    }
    match kind {
        PolicyKind::None => false,
        PolicyKind::Keelstack => matches!(
            a,
            Comment | RequestReview | RequestCopilot | MarkReady | EnableAutoMerge
        ),
        PolicyKind::Bosun => matches!(a, Comment | RequestReview | RequestCopilot),
    }
}

/// Repo-level: auto-merge additionally requires `review_flow.auto_merge = true`, approve
/// `review_flow.approve = true` (config may only narrow).
pub fn permits_repo(repo: &Repo, a: GhAction) -> bool {
    let kind = PolicyKind::parse(&repo.policy);
    let rf = repo.review_flow.as_ref();
    let writer = matches!(kind, PolicyKind::Keelstack | PolicyKind::Bosun);
    match a {
        GhAction::EnableAutoMerge => writer && rf.is_some_and(|f| f.auto_merge),
        GhAction::Approve => writer && rf.is_some_and(|f| f.approve),
        _ => permits(kind, a),
    }
}

#[derive(Clone, Debug, Default)]
pub struct ActionArgs {
    pub body: Option<Body>,
    pub reviewers: Vec<Login>,
    /// The PR head commit the decision was made on; auto-merge is bound to it.
    pub head: Option<CommitSha>,
}

/// Maps a permitted-class action to its compiled shape. Forbidden actions have no mapping.
pub fn shape_for(a: GhAction, pr: &PrRef, args: ActionArgs) -> Result<Shape, PolicyError> {
    let (repo, number) = (pr.repo.clone(), pr.number);
    match a {
        GhAction::Comment => Ok(Shape::GhPrComment {
            repo,
            number,
            body: args.body.ok_or(PolicyError::MissingArg("body"))?,
        }),
        GhAction::RequestReview if args.reviewers.is_empty() => {
            Err(PolicyError::MissingArg("reviewers"))
        }
        GhAction::RequestReview => Ok(Shape::GhPrReviewRequest {
            repo,
            number,
            reviewers: args.reviewers,
        }),
        GhAction::MarkReady => Ok(Shape::GhPrReady { repo, number }),
        GhAction::EnableAutoMerge => Ok(Shape::GhPrAutoMerge {
            repo,
            number,
            head: args.head.ok_or(PolicyError::MissingArg("head"))?,
        }),
        GhAction::Approve => Ok(Shape::GhPrApprove {
            repo,
            number,
            head: args.head.ok_or(PolicyError::MissingArg("head"))?,
        }),
        GhAction::RequestCopilot => Ok(Shape::GhCopilotReviewRequest { repo, number }),
        GhAction::DirectMerge
        | GhAction::ForcePush
        | GhAction::DeleteBranch
        | GhAction::CreateTag
        | GhAction::CreateRelease => Err(PolicyError::Forbidden(a)),
    }
}

/// What the repo's policy says about one action, for display (read-only: deciding a write
/// still goes through [`permits_repo`] and the runner's gate at the time of the write).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyVerdict {
    pub action: GhAction,
    pub allowed: bool,
    /// Short, fixed wording (no repo text): "allowed by keelstack", "needs review_flow.auto_merge", …
    pub reason: &'static str,
}

impl GhAction {
    /// The actions a review flow may take, in flow order (the forbidden ones are never shown
    /// as choices; [`verdicts`] states them as one fixed line instead).
    pub const FLOW: [GhAction; 4] = [
        Self::Comment,
        Self::RequestReview,
        Self::MarkReady,
        Self::EnableAutoMerge,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Comment => "comment",
            Self::RequestReview => "request review",
            Self::MarkReady => "mark ready",
            Self::EnableAutoMerge => "auto-merge",
            Self::Approve => "approve",
            Self::RequestCopilot => "request copilot",
            Self::DirectMerge => "merge",
            Self::ForcePush => "force push",
            Self::DeleteBranch => "delete branch",
            Self::CreateTag => "tag",
            Self::CreateRelease => "release",
        }
    }
}

/// Verdict for one action under `repo`'s policy; exactly [`permits_repo`] for `allowed`.
pub fn verdict(repo: &Repo, a: GhAction) -> PolicyVerdict {
    let kind = PolicyKind::parse(&repo.policy);
    let allowed = permits_repo(repo, a);
    let reason = if a.is_forbidden() {
        "never permitted"
    } else if kind == PolicyKind::None {
        "no policy: read-only"
    } else if a == GhAction::EnableAutoMerge && !allowed {
        "needs review_flow.auto_merge"
    } else if a == GhAction::Approve && !allowed {
        "needs review_flow.approve"
    } else {
        match (kind, allowed) {
            (PolicyKind::Keelstack, true) => "allowed by keelstack",
            (PolicyKind::Bosun, true) => "allowed by bosun",
            (PolicyKind::Keelstack, false) => "not allowed by keelstack",
            _ => "not allowed by bosun",
        }
    };
    PolicyVerdict {
        action: a,
        allowed,
        reason,
    }
}

/// Verdicts for every action of [`GhAction::ALL`] for a PR in `repo`: the review-flow actions
/// ([`GhAction::FLOW`]) first, then the forbidden ones (always blocked). `None` (the repo is
/// not configured): everything blocked.
pub fn verdicts(repo: Option<&Repo>) -> Vec<PolicyVerdict> {
    GhAction::ALL
        .iter()
        .map(|&a| match repo {
            Some(r) => verdict(r, a),
            None => PolicyVerdict {
                action: a,
                allowed: false,
                reason: if a.is_forbidden() {
                    "never permitted"
                } else {
                    "repo not configured"
                },
            },
        })
        .collect()
}
