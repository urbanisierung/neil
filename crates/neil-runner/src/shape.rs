//! Closed set of command shapes. No string exec: argv is only ever produced by
//! `Shape::render`, whose values are validated newtypes.
use crate::runner::RunnerError;
use neil_core::{PrRef, RepoSlug};
use regex::Regex;
use std::{
    fmt,
    path::{Path, PathBuf},
    sync::LazyLock,
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid {kind}: {why}")]
pub struct ArgError {
    pub kind: &'static str,
    pub why: String,
}
fn arg_err(kind: &'static str, why: impl Into<String>) -> ArgError {
    ArgError {
        kind,
        why: why.into(),
    }
}

static BRANCH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9._/-]{1,200}$").expect("static regex"));
static LOGIN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9-]{1,39}$").expect("static regex"));

macro_rules! str_newtype {
    ($n:ident) => {
        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct $n(String);
        impl $n {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl fmt::Display for $n {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
        impl std::str::FromStr for $n {
            type Err = ArgError;
            fn from_str(s: &str) -> Result<Self, ArgError> {
                Self::new(s)
            }
        }
    };
}
str_newtype!(BranchName);
str_newtype!(Login);
str_newtype!(Body);
str_newtype!(CommitSha);
str_newtype!(Etag);
str_newtype!(Label);
str_newtype!(RelPath);
str_newtype!(WorkflowRef);

static WORKFLOW: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9 ._:/+-]{1,100}$").expect("static regex"));

impl WorkflowRef {
    /// A workflow as `gh run list --workflow` takes it (name, file name or id): letters,
    /// digits, space and `._:/+-`, 1–100 chars, never a flag.
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !WORKFLOW.is_match(s) || s.starts_with('-') || s.trim() != s {
            return Err(arg_err(
                "workflow",
                "must match [A-Za-z0-9 ._:/+-]{1,100}, no leading '-', no outer space",
            ));
        }
        Ok(Self(s.into()))
    }
}

static LABEL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[A-Za-z0-9 ._:/+-]{1,50}$").expect("static regex"));

impl Label {
    /// A PR label to filter on: letters, digits, space and `._:/+-`, 1–50 chars, never a flag.
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !LABEL.is_match(s) || s.starts_with(['-', ' ']) || s.ends_with(' ') {
            return Err(arg_err(
                "label",
                "must match [A-Za-z0-9 ._:/+-]{1,50}, no leading '-'",
            ));
        }
        Ok(Self(s.into()))
    }
}

static ETAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"^(W/)?"[A-Za-z0-9._:+/=-]{1,128}"$"#).expect("static regex"));

impl Etag {
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !ETAG.is_match(s) {
            return Err(arg_err("etag", "not a quoted entity tag"));
        }
        Ok(Self(s.into()))
    }
}
str_newtype!(ClaudeBranch);
str_newtype!(CloudSessionRef);

impl ClaudeBranch {
    /// A `claude/…` branch, safe to put in a query string unencoded: `[A-Za-z0-9._/-]`, no
    /// `..`, something after the prefix.
    pub fn new(s: &str) -> Result<Self, ArgError> {
        let b = BranchName::new(s)?;
        if s.strip_prefix("claude/").is_none_or(str::is_empty) {
            return Err(arg_err("branch", "must be claude/<name>"));
        }
        Ok(Self(b.0))
    }
}

impl CloudSessionRef {
    /// A claude.ai cloud session id (`session_…` / `cse_…`), checked by
    /// [`neil_core::claude_ai::valid_session_id`]: never a flag, never a search operator.
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !neil_core::claude_ai::valid_session_id(s) {
            return Err(arg_err("cloud session id", "must be session_… or cse_…"));
        }
        Ok(Self(s.into()))
    }
}

/// Closed set of GitHub REST paths `GhApiGet` may read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApiPath {
    RepoEvents(RepoSlug),
    FailedRuns(RepoSlug),
    /// The signed-in user (`gh api user`): the login the account scan reads events for.
    User,
    /// The signed-in user's own event feed.
    UserEvents(Login),
    /// Every `claude/*` ref of a repository (name + sha), one call.
    ClaudeRefs(RepoSlug),
    /// Pushes / branch creations of one actor in a repository (the last month).
    RepoActivity(RepoSlug, Login),
    /// Repositories of an organization, most recently pushed first.
    OrgRepos(Login),
    /// Repositories the signed-in user owns, most recently pushed first.
    UserRepos,
    /// Public repositories of another user, most recently pushed first.
    OwnerRepos(Login),
    /// One repository (`permissions.push` tells whether the login may write to it).
    Repo(RepoSlug),
    /// The newest 50 commits of one `claude/*` branch.
    BranchCommits(RepoSlug, ClaudeBranch),
    /// The commits of one `claude/*` branch that its base (the default branch) does not have.
    /// The last field is the page (1-based; GitHub lists the oldest commits first).
    Compare(RepoSlug, BranchName, ClaudeBranch, u32),
    /// One pull request (`repos/{o}/{r}/pulls/{n}`): the cheap ETag gate for the review loop.
    Pull(RepoSlug, u64),
    /// `status.json` on the optional status ref `claude/neil-status/<id>` of a cloud session.
    StatusFile(RepoSlug, CloudSessionRef),
}
impl ApiPath {
    pub fn repo(&self) -> Option<&RepoSlug> {
        match self {
            ApiPath::RepoEvents(r)
            | ApiPath::FailedRuns(r)
            | ApiPath::ClaudeRefs(r)
            | ApiPath::Repo(r)
            | ApiPath::RepoActivity(r, _)
            | ApiPath::BranchCommits(r, _)
            | ApiPath::Compare(r, ..)
            | ApiPath::Pull(r, _)
            | ApiPath::StatusFile(r, _) => Some(r),
            ApiPath::User
            | ApiPath::UserEvents(_)
            | ApiPath::OrgRepos(_)
            | ApiPath::UserRepos
            | ApiPath::OwnerRepos(_) => None,
        }
    }
    pub fn render(&self) -> String {
        match self {
            ApiPath::RepoEvents(r) => format!("repos/{r}/events?per_page=100"),
            ApiPath::FailedRuns(r) => {
                format!("repos/{r}/actions/runs?status=failure&per_page=20")
            }
            ApiPath::User => "user".into(),
            ApiPath::Repo(r) => format!("repos/{r}"),
            ApiPath::Pull(r, n) => format!("repos/{r}/pulls/{n}"),
            ApiPath::UserEvents(l) => format!("users/{l}/events?per_page=100"),
            ApiPath::ClaudeRefs(r) => format!("repos/{r}/git/matching-refs/heads/claude"),
            ApiPath::RepoActivity(r, l) => {
                format!("repos/{r}/activity?actor={l}&time_period=month&per_page=100")
            }
            ApiPath::OrgRepos(o) => {
                format!("orgs/{o}/repos?sort=pushed&direction=desc&per_page=100")
            }
            ApiPath::UserRepos => {
                "user/repos?sort=pushed&direction=desc&per_page=100&affiliation=owner".into()
            }
            ApiPath::OwnerRepos(o) => {
                format!("users/{o}/repos?sort=pushed&direction=desc&per_page=100")
            }
            ApiPath::BranchCommits(r, b) => format!("repos/{r}/commits?sha={b}&per_page=50"),
            ApiPath::Compare(r, base, b, page) => {
                let pg = if *page > 1 {
                    format!("&page={page}")
                } else {
                    String::new()
                };
                format!("repos/{r}/compare/{base}...{b}?per_page=50{pg}")
            }
            ApiPath::StatusFile(r, s) => format!(
                "repos/{r}/contents/{}?ref={}",
                neil_core::cloud_hook::STATUS_FILE,
                status_branch_of(s)
            ),
        }
    }
}

impl BranchName {
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !BRANCH.is_match(s) {
            return Err(arg_err("branch", "must match [A-Za-z0-9._/-]{1,200}"));
        }
        if s.starts_with('-') || s.contains("..") {
            return Err(arg_err("branch", "leading '-' or '..'"));
        }
        Ok(Self(s.into()))
    }
}
impl Login {
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if !LOGIN.is_match(s) || s.starts_with('-') {
            return Err(arg_err(
                "login",
                "must match [A-Za-z0-9-]{1,39}, no leading '-'",
            ));
        }
        Ok(Self(s.into()))
    }
}
impl Body {
    pub const MAX: usize = 64 * 1024;
    pub fn new(s: &str) -> Result<Self, ArgError> {
        if s.len() > Self::MAX || s.contains('\0') || s.trim().is_empty() {
            return Err(arg_err("body", "empty, > 64KiB or contains NUL"));
        }
        Ok(Self(s.into()))
    }
}

impl RelPath {
    /// A repository-relative path as `git diff --numstat -z` prints it: 1..=4096 bytes, no NUL,
    /// CR or LF, never leading `-`, `/` or `\\`, no `..` or empty component, not a drive (`X:`).
    pub fn new(s: &str) -> Result<Self, ArgError> {
        let b = s.as_bytes();
        let bad = s.is_empty()
            || s.len() > 4096
            || s.contains(['\0', '\n', '\r'])
            || s.starts_with(['-', '/', '\\'])
            || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
            || s.split('/').any(|c| c.is_empty() || c == "..");
        if bad {
            return Err(arg_err("path", "not a plain repository-relative path"));
        }
        Ok(Self(s.into()))
    }
}

impl CommitSha {
    /// A full commit id as GitHub reports it: 40 (SHA-1) or 64 (SHA-256) lowercase hex.
    pub fn new(s: &str) -> Result<Self, ArgError> {
        let hex = s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
        if !(hex && (s.len() == 40 || s.len() == 64)) {
            return Err(arg_err(
                "commit sha",
                "must be 40 or 64 lowercase hex digits",
            ));
        }
        Ok(Self(s.into()))
    }
}

/// A canonical, existing, UTF-8 directory under one of the allowed roots.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SafeDir(PathBuf);
impl SafeDir {
    pub fn new(dir: &Path, allowed_roots: &[PathBuf]) -> Result<Self, ArgError> {
        let d = dir
            .canonicalize()
            .map_err(|e| arg_err("dir", e.to_string()))?;
        if !d.is_dir() || d.to_str().is_none() {
            return Err(arg_err("dir", "not a UTF-8 directory"));
        }
        let ok = allowed_roots
            .iter()
            .filter_map(|r| r.canonicalize().ok())
            .any(|r| d.starts_with(&r));
        if !ok {
            return Err(arg_err("dir", "outside allowed roots"));
        }
        Ok(Self(d))
    }
    pub fn as_str(&self) -> &str {
        self.0.to_str().unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shape {
    GhPrView {
        repo: RepoSlug,
        number: u64,
    },
    GhPrChecks {
        repo: RepoSlug,
        number: u64,
    },
    GhPrList {
        repo: RepoSlug,
        head: BranchName,
    },
    /// PRs (any state) whose text mentions a cloud session id: a cloud session's PR links
    /// back to `claude.ai/code/<id>`.
    GhPrSearch {
        repo: RepoSlug,
        session: CloudSessionRef,
    },
    GhPrComment {
        repo: RepoSlug,
        number: u64,
        body: Body,
    },
    GhPrReviewRequest {
        repo: RepoSlug,
        number: u64,
        reviewers: Vec<Login>,
    },
    GhPrReady {
        repo: RepoSlug,
        number: u64,
    },
    /// Auto-merge, bound to the head commit Neil evaluated: GitHub refuses it if the
    /// PR head moved since (`--match-head-commit`).
    GhPrAutoMerge {
        repo: RepoSlug,
        number: u64,
        head: CommitSha,
    },
    GhPrLastComment {
        repo: RepoSlug,
        number: u64,
    },
    /// Conditional `gh api -i` GET (ETag): HTTP head and body on stdout; exit 1 on 304.
    GhApiGet {
        path: ApiPath,
        etag: Option<Etag>,
    },
    GitRevParse {
        dir: SafeDir,
    },
    GitStatus {
        dir: SafeDir,
    },
    /// Delete one status ref through the API (`gh api -X DELETE`): the only ref Neil's own
    /// hook creates; the path is fixed to the `claude/neil-status/` prefix + a valid id.
    GhApiDeleteStatus {
        repo: RepoSlug,
        session: CloudSessionRef,
    },
    /// Open PRs the signed-in user authored or must review (`@me` is a literal for `gh`).
    /// Read-only.
    GhSearchPrs {
        role: PrSearchRole,
    },
    /// Checks of a PR with their links (name, bucket, link): which run failed. Read-only.
    GhPrChecksLinks {
        repo: RepoSlug,
        number: u64,
    },
    /// The log of the failed steps of one workflow run (`gh run view --log-failed`).
    /// Read-only; the run id comes from a check link.
    GhRunLogFailed {
        repo: RepoSlug,
        run: u64,
    },
    /// The review threads of a PR (resolved or not, path, line, first comments), one fixed
    /// GraphQL query. Read-only: the query text is a constant with typed values inlined.
    GhPrThreads {
        repo: RepoSlug,
        number: u64,
    },
    /// Review rounds of a PR (requested reviewers, reviews with commit and comment count, the
    /// viewer, author, state and head), one fixed GraphQL query. Read-only.
    GhPrReviewRounds {
        repo: RepoSlug,
        number: u64,
    },
    /// Asks the Copilot code review for a PR (`POST .../copilot-code-review`, no body). Never
    /// automatic without the loop's gate: the write layer pins it to one head commit.
    GhCopilotReviewRequest {
        repo: RepoSlug,
        number: u64,
    },
    /// Open PRs of a repository carrying one label (the PR watch list). Read-only.
    GhPrListLabeled {
        repo: RepoSlug,
        label: Label,
    },
    /// Every open PR of a repository with labels and base (PR subscriptions). Read-only.
    GhPrListOpen {
        repo: RepoSlug,
    },
    /// Only the required checks of a PR (`gh pr checks --required`). Read-only.
    GhPrChecksRequired {
        repo: RepoSlug,
        number: u64,
    },
    /// The latest review of each reviewer, the author and the head (approve verify). Read-only.
    GhPrReviews {
        repo: RepoSlug,
        number: u64,
    },
    /// The signed-in `gh` user (`gh api user`, JSON body only). Read-only.
    GhApiUser,
    /// What the pull-request pane of the stage shows: the description, files, discussion,
    /// commits and the latest reviews (`gh pr view --json`, fixed fields). Read-only.
    GhPrDetail {
        repo: RepoSlug,
        number: u64,
    },
    /// The diff of a PR (`gh pr diff`), plain text. Read-only.
    GhPrDiff {
        repo: RepoSlug,
        number: u64,
    },
    /// An approving review, pinned to the head commit Neil checked (`commit_id`). The only
    /// review shape: no body, no other event. Never automatic: only on a confirmed request.
    GhPrApprove {
        repo: RepoSlug,
        number: u64,
        head: CommitSha,
    },
    /// Read-only: `git merge-base HEAD <base>`. `--no-optional-locks` keeps git from taking
    /// the index lock. Exits 1 when there is no common ancestor (an Exit error, by design).
    GitMergeBase {
        dir: SafeDir,
        base: BranchName,
    },
    /// Read-only: `git diff --numstat -z <base>`, working tree vs `base` (uncommitted edits
    /// count). `--no-ext-diff`/`--no-textconv` never run configured helper programs,
    /// `--no-color`/`--no-renames` keep the output plain. `git diff` against a commit
    /// refreshes and rewrites the index when stat info is stale, and `--no-optional-locks`
    /// does not stop that (verified, git 2.43): `-c diff.autoRefreshIndex=false` does.
    GitDiffStat {
        dir: SafeDir,
        base: CommitSha,
    },
    /// Read-only: the patch of one file, working tree vs `base`. Same hardening as
    /// [`Shape::GitDiffStat`] (including `diff.autoRefreshIndex=false`); `--literal-pathspecs` takes the path verbatim (no globs or
    /// magic), and `--` ends options before it.
    GitDiffFile {
        dir: SafeDir,
        base: CommitSha,
        path: RelPath,
    },
    /// Open issues of a repository, optionally only those assigned to the signed-in user
    /// (`gh issue list`, fixed fields). Read-only.
    GhIssueList {
        repo: RepoSlug,
        assigned_to_me: bool,
    },
    /// One issue (`gh issue view --json`, fixed fields). Read-only.
    GhIssueView {
        repo: RepoSlug,
        number: u64,
    },
    /// The workflows of a repository (`gh workflow list --json`, fixed fields). Read-only.
    GhWorkflowList {
        repo: RepoSlug,
    },
    /// The latest runs of a repository, optionally of one workflow and one branch
    /// (`gh run list --json`, fixed fields, 5 runs). Read-only: there is no re-run, cancel
    /// or dispatch shape. The values go as `--flag=value`, so a workflow or branch named
    /// like a denied word (`release`) is still one argument.
    GhRunList {
        repo: RepoSlug,
        workflow: Option<WorkflowRef>,
        branch: Option<BranchName>,
    },
}

/// Fields requested by `GhRunList`. Fixed; never config-driven.
pub const RUN_LIST_FIELDS: &str =
    "databaseId,name,status,conclusion,headBranch,headSha,event,createdAt,url";

/// Fields requested by `GhWorkflowList`. Fixed; never config-driven.
pub const WORKFLOW_LIST_FIELDS: &str = "id,name,path,state";

/// Which side of `gh search prs` a [`Shape::GhSearchPrs`] reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrSearchRole {
    Author,
    ReviewRequested,
}

/// Fields requested by `GhSearchPrs`. Fixed; never config-driven.
pub const SEARCH_PRS_FIELDS: &str = "number,repository,title,url,author,state,isDraft,updatedAt";

/// Fields requested by `GhIssueList`. Fixed; never config-driven.
pub const ISSUE_LIST_FIELDS: &str = "number,title,url,state,assignees,labels,updatedAt";

/// Fields requested by `GhIssueView`. Fixed; never config-driven.
pub const ISSUE_VIEW_FIELDS: &str = "number,title,url,state,stateReason,assignees,labels,updatedAt,comments,body,closedByPullRequestsReferences";

/// Fields requested by `GhPrView`. Fixed; never config-driven.
pub const PR_VIEW_FIELDS: &str = "number,url,state,isDraft,reviewDecision,reviewRequests,autoMergeRequest,mergeable,mergeStateStatus,author,assignees,headRefOid,comments,title,additions,deletions,headRefName";

/// Fields requested by `GhPrDetail`. Fixed; never config-driven.
pub const PR_DETAIL_FIELDS: &str = "headRefOid,body,files,comments,commits,latestReviews";

/// Fields requested by `GhPrListLabeled`. Fixed; never config-driven.
/// Fields requested by `GhPrListOpen`: the watch fields plus base branch and labels.
pub const PR_SUB_LIST_FIELDS: &str = "number,title,url,author,assignees,isDraft,headRefOid,updatedAt,mergeable,mergeStateStatus,reviewDecision,state,baseRefName,labels";

pub const WATCH_LIST_FIELDS: &str = "number,title,url,author,assignees,isDraft,headRefOid,updatedAt,mergeable,mergeStateStatus,reviewDecision,state";

/// Rendered command. Only constructible via `Shape::render`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rendered {
    shape: &'static str,
    program: &'static str,
    argv: Vec<String>,
    stdin: Option<Vec<u8>>,
}
impl Rendered {
    pub fn shape(&self) -> &'static str {
        self.shape
    }
    pub fn program(&self) -> &'static str {
        self.program
    }
    pub fn argv(&self) -> &[String] {
        &self.argv
    }
    pub fn stdin(&self) -> Option<&[u8]> {
        self.stdin.as_deref()
    }
}

impl Shape {
    pub const NAMES: &'static [&'static str] = &[
        "gh_pr_view",
        "gh_pr_checks",
        "gh_pr_list",
        "gh_pr_search",
        "gh_pr_comment",
        "gh_pr_review_request",
        "gh_pr_ready",
        "gh_pr_auto_merge",
        "gh_pr_last_comment",
        "gh_api_get",
        "git_rev_parse",
        "git_status",
        "gh_api_delete_status",
        "gh_search_prs",
        "gh_pr_checks_links",
        "gh_run_log_failed",
        "gh_pr_threads",
        "gh_pr_review_rounds",
        "gh_pr_list_labeled",
        "gh_pr_list_open",
        "gh_pr_checks_required",
        "gh_pr_reviews",
        "gh_api_user",
        "gh_pr_approve",
        "gh_copilot_review_request",
        "gh_pr_detail",
        "gh_pr_diff",
        "git_merge_base",
        "git_diff_stat",
        "git_diff_file",
        "gh_issue_list",
        "gh_issue_view",
        "gh_workflow_list",
        "gh_run_list",
    ];
    pub const WRITE_NAMES: &'static [&'static str] = &[
        "gh_pr_comment",
        "gh_pr_review_request",
        "gh_pr_ready",
        "gh_pr_auto_merge",
        "gh_pr_approve",
        "gh_copilot_review_request",
    ];

    pub fn name(&self) -> &'static str {
        match self {
            Shape::GhPrView { .. } => "gh_pr_view",
            Shape::GhPrChecks { .. } => "gh_pr_checks",
            Shape::GhPrList { .. } => "gh_pr_list",
            Shape::GhPrSearch { .. } => "gh_pr_search",
            Shape::GhPrComment { .. } => "gh_pr_comment",
            Shape::GhPrReviewRequest { .. } => "gh_pr_review_request",
            Shape::GhPrReady { .. } => "gh_pr_ready",
            Shape::GhPrAutoMerge { .. } => "gh_pr_auto_merge",
            Shape::GhPrLastComment { .. } => "gh_pr_last_comment",
            Shape::GhApiGet { .. } => "gh_api_get",
            Shape::GitRevParse { .. } => "git_rev_parse",
            Shape::GitStatus { .. } => "git_status",
            Shape::GhApiDeleteStatus { .. } => "gh_api_delete_status",
            Shape::GhSearchPrs { .. } => "gh_search_prs",
            Shape::GhPrChecksLinks { .. } => "gh_pr_checks_links",
            Shape::GhRunLogFailed { .. } => "gh_run_log_failed",
            Shape::GhPrThreads { .. } => "gh_pr_threads",
            Shape::GhPrReviewRounds { .. } => "gh_pr_review_rounds",
            Shape::GhCopilotReviewRequest { .. } => "gh_copilot_review_request",
            Shape::GhPrListLabeled { .. } => "gh_pr_list_labeled",
            Shape::GhPrListOpen { .. } => "gh_pr_list_open",
            Shape::GhPrChecksRequired { .. } => "gh_pr_checks_required",
            Shape::GhPrReviews { .. } => "gh_pr_reviews",
            Shape::GhApiUser => "gh_api_user",
            Shape::GhPrApprove { .. } => "gh_pr_approve",
            Shape::GhPrDetail { .. } => "gh_pr_detail",
            Shape::GhPrDiff { .. } => "gh_pr_diff",
            Shape::GitMergeBase { .. } => "git_merge_base",
            Shape::GitDiffStat { .. } => "git_diff_stat",
            Shape::GitDiffFile { .. } => "git_diff_file",
            Shape::GhIssueList { .. } => "gh_issue_list",
            Shape::GhIssueView { .. } => "gh_issue_view",
            Shape::GhWorkflowList { .. } => "gh_workflow_list",
            Shape::GhRunList { .. } => "gh_run_list",
        }
    }

    pub fn is_write(&self) -> bool {
        Self::WRITE_NAMES.contains(&self.name())
    }

    /// Exit codes treated as success. `gh pr checks` exits 1 (failing) / 8 (pending).
    pub fn ok_codes(&self) -> &'static [i32] {
        match self {
            Shape::GhPrChecks { .. }
            | Shape::GhPrChecksLinks { .. }
            | Shape::GhPrChecksRequired { .. } => &[0, 1, 8],
            Shape::GhApiGet { .. } => &[0, 1],
            _ => &[0],
        }
    }

    /// The PR a shape targets, if any.
    pub fn pr(&self) -> Option<PrRef> {
        match self {
            Shape::GhPrView { repo, number }
            | Shape::GhPrChecks { repo, number }
            | Shape::GhPrChecksLinks { repo, number }
            | Shape::GhPrThreads { repo, number }
            | Shape::GhPrReviewRounds { repo, number }
            | Shape::GhCopilotReviewRequest { repo, number }
            | Shape::GhPrChecksRequired { repo, number }
            | Shape::GhPrReviews { repo, number }
            | Shape::GhPrDetail { repo, number }
            | Shape::GhPrDiff { repo, number }
            | Shape::GhPrApprove { repo, number, .. }
            | Shape::GhPrComment { repo, number, .. }
            | Shape::GhPrReviewRequest { repo, number, .. }
            | Shape::GhPrReady { repo, number }
            | Shape::GhPrAutoMerge { repo, number, .. }
            | Shape::GhPrLastComment { repo, number } => Some(PrRef {
                repo: repo.clone(),
                number: *number,
            }),
            _ => None,
        }
    }

    /// Structural checks the type system cannot express.
    pub fn validate(&self) -> Result<(), ArgError> {
        let repo = match self {
            Shape::GhApiGet { path, .. } => path.repo(),
            Shape::GhApiDeleteStatus { repo, .. }
            | Shape::GhRunLogFailed { repo, .. }
            | Shape::GhPrListLabeled { repo, .. }
            | Shape::GhPrListOpen { repo }
            | Shape::GhIssueList { repo, .. }
            | Shape::GhIssueView { repo, .. } => Some(repo),
            Shape::GhWorkflowList { repo } | Shape::GhRunList { repo, .. } => Some(repo),
            _ => None,
        };
        if let Some(pr) = self.pr()
            && pr
                .repo
                .as_str()
                .split('/')
                .any(|p| p.starts_with(['-', '.']))
        {
            return Err(arg_err("repo", "owner/name must not start with '-' or '.'"));
        }
        if let Some(r) = repo
            && r.as_str().split('/').any(|p| p.starts_with(['-', '.']))
        {
            return Err(arg_err("repo", "owner/name must not start with '-' or '.'"));
        }
        if let Shape::GhIssueView { number: 0, .. } = self {
            return Err(arg_err("number", "issue number must be > 0"));
        }
        if let Shape::GhRunLogFailed { run: 0, .. } = self {
            return Err(arg_err("run", "run id must be > 0"));
        }
        if let Some(pr) = self.pr()
            && pr.number == 0
        {
            return Err(arg_err("number", "PR number must be > 0"));
        }
        if let Shape::GhPrReviewRequest { reviewers, .. } = self
            && reviewers.is_empty()
        {
            return Err(arg_err("reviewers", "empty"));
        }
        Ok(())
    }

    pub fn render(&self) -> Rendered {
        let gh_pr = |sub: &str, repo: &RepoSlug, n: u64, rest: &[&str]| -> Vec<String> {
            let mut v: Vec<String> = vec![
                "pr".into(),
                sub.into(),
                n.to_string(),
                "-R".into(),
                repo.to_string(),
            ];
            v.extend(rest.iter().map(|s| s.to_string()));
            v
        };
        let git = |dir: &SafeDir, rest: &[&str]| -> Vec<String> {
            let mut v: Vec<String> = vec![
                "-c".into(),
                "core.fsmonitor=false".into(),
                "-c".into(),
                "core.hooksPath=/dev/null".into(),
                "-C".into(),
                dir.as_str().into(),
            ];
            v.extend(rest.iter().map(|s| s.to_string()));
            v
        };
        let (program, argv, stdin) = match self {
            Shape::GhPrView { repo, number } => (
                "gh",
                gh_pr("view", repo, *number, &["--json", PR_VIEW_FIELDS]),
                None,
            ),
            Shape::GhPrChecks { repo, number } => (
                "gh",
                gh_pr("checks", repo, *number, &["--json", "name,state,bucket"]),
                None,
            ),
            Shape::GhPrSearch { repo, session } => (
                "gh",
                vec![
                    "pr".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--state".into(),
                    "all".into(),
                    "--search".into(),
                    session.to_string(),
                    "--limit".into(),
                    "5".into(),
                    "--json".into(),
                    "number,url,state".into(),
                ],
                None,
            ),
            Shape::GhPrList { repo, head } => (
                "gh",
                vec![
                    "pr".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--head".into(),
                    head.to_string(),
                    "--json".into(),
                    "number,url,state".into(),
                ],
                None,
            ),
            Shape::GhPrComment { repo, number, body } => (
                "gh",
                gh_pr("comment", repo, *number, &["--body-file", "-"]),
                Some(body.as_str().as_bytes().to_vec()),
            ),
            Shape::GhPrReviewRequest {
                repo,
                number,
                reviewers,
            } => {
                let list = reviewers
                    .iter()
                    .map(Login::as_str)
                    .collect::<Vec<_>>()
                    .join(",");
                (
                    "gh",
                    gh_pr("edit", repo, *number, &["--add-reviewer", &list]),
                    None,
                )
            }
            Shape::GhPrReady { repo, number } => ("gh", gh_pr("ready", repo, *number, &[]), None),
            Shape::GhPrAutoMerge { repo, number, head } => (
                "gh",
                gh_pr(
                    "merge",
                    repo,
                    *number,
                    &["--auto", "--squash", "--match-head-commit", head.as_str()],
                ),
                None,
            ),
            Shape::GhPrLastComment { repo, number } => (
                "gh",
                gh_pr("view", repo, *number, &["--json", "comments"]),
                None,
            ),
            Shape::GhPrChecksLinks { repo, number } => (
                "gh",
                gh_pr("checks", repo, *number, &["--json", "name,bucket,link"]),
                None,
            ),
            Shape::GhRunLogFailed { repo, run } => (
                "gh",
                vec![
                    "run".into(),
                    "view".into(),
                    run.to_string(),
                    "-R".into(),
                    repo.to_string(),
                    "--log-failed".into(),
                ],
                None,
            ),
            Shape::GhPrThreads { repo, number } => {
                let (owner, name) = repo.as_str().split_once('/').unwrap_or_default();
                (
                    "gh",
                    vec![
                        "api".into(),
                        "graphql".into(),
                        "--raw-field".into(),
                        format!(
                            "query=query{{repository(owner:\"{owner}\",name:\"{name}\"){{pullRequest(number:{number}){{reviewThreads(first:50){{nodes{{isResolved isOutdated path line comments(first:3){{nodes{{author{{login}} body}}}}}}}}}}}}}}"
                        ),
                    ],
                    None,
                )
            }
            Shape::GhPrReviewRounds { repo, number } => {
                let (owner, name) = repo.as_str().split_once('/').unwrap_or_default();
                (
                    "gh",
                    vec![
                        "api".into(),
                        "graphql".into(),
                        "--raw-field".into(),
                        format!(
                            "query=query{{viewer{{login}} repository(owner:\"{owner}\",name:\"{name}\"){{pullRequest(number:{number}){{state author{{login}} headRefOid reviewRequests(first:20){{nodes{{requestedReviewer{{__typename ... on Bot{{login}} ... on User{{login}}}}}}}} reviews(last:50){{nodes{{databaseId author{{__typename login}} state submittedAt commit{{oid}} comments{{totalCount}}}}}}}}}}}}"
                        ),
                    ],
                    None,
                )
            }
            Shape::GhCopilotReviewRequest { repo, number } => (
                "gh",
                vec![
                    "api".into(),
                    "-X".into(),
                    "POST".into(),
                    format!("repos/{repo}/pulls/{number}/copilot-code-review"),
                ],
                None,
            ),
            Shape::GhPrListLabeled { repo, label } => (
                "gh",
                vec![
                    "pr".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--label".into(),
                    label.to_string(),
                    "--state".into(),
                    "open".into(),
                    "--limit".into(),
                    "100".into(),
                    "--json".into(),
                    WATCH_LIST_FIELDS.into(),
                ],
                None,
            ),
            Shape::GhPrListOpen { repo } => (
                "gh",
                vec![
                    "pr".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--state".into(),
                    "open".into(),
                    "--limit".into(),
                    "100".into(),
                    "--json".into(),
                    PR_SUB_LIST_FIELDS.into(),
                ],
                None,
            ),
            Shape::GhPrChecksRequired { repo, number } => (
                "gh",
                gh_pr(
                    "checks",
                    repo,
                    *number,
                    &["--required", "--json", "name,bucket"],
                ),
                None,
            ),
            Shape::GhPrReviews { repo, number } => (
                "gh",
                gh_pr(
                    "view",
                    repo,
                    *number,
                    &["--json", "latestReviews,author,headRefOid"],
                ),
                None,
            ),
            Shape::GhPrDetail { repo, number } => (
                "gh",
                gh_pr("view", repo, *number, &["--json", PR_DETAIL_FIELDS]),
                None,
            ),
            Shape::GhPrDiff { repo, number } => {
                ("gh", gh_pr("diff", repo, *number, &["--color=never"]), None)
            }
            Shape::GhIssueList {
                repo,
                assigned_to_me,
            } => {
                let mut a: Vec<String> = vec![
                    "issue".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--state".into(),
                    "open".into(),
                    "--limit".into(),
                    "50".into(),
                    "--json".into(),
                    ISSUE_LIST_FIELDS.into(),
                ];
                if *assigned_to_me {
                    a.push("--assignee".into());
                    a.push("@me".into());
                }
                ("gh", a, None)
            }
            Shape::GhIssueView { repo, number } => (
                "gh",
                vec![
                    "issue".into(),
                    "view".into(),
                    number.to_string(),
                    "-R".into(),
                    repo.to_string(),
                    "--json".into(),
                    ISSUE_VIEW_FIELDS.into(),
                ],
                None,
            ),
            Shape::GhApiUser => ("gh", vec!["api".into(), "user".into()], None),
            Shape::GhPrApprove { repo, number, head } => (
                "gh",
                vec![
                    "api".into(),
                    "-X".into(),
                    "POST".into(),
                    format!("repos/{repo}/pulls/{number}/reviews"),
                    "--raw-field".into(),
                    "event=APPROVE".into(),
                    "--raw-field".into(),
                    format!("commit_id={head}"),
                ],
                None,
            ),
            Shape::GhSearchPrs { role } => (
                "gh",
                vec![
                    "search".into(),
                    "prs".into(),
                    match role {
                        PrSearchRole::Author => "--author=@me".into(),
                        PrSearchRole::ReviewRequested => "--review-requested=@me".into(),
                    },
                    "--state=open".into(),
                    "--json".into(),
                    SEARCH_PRS_FIELDS.into(),
                    "--limit".into(),
                    "100".into(),
                ],
                None,
            ),
            Shape::GhApiGet { path, etag } => {
                let mut v: Vec<String> = vec!["api".into(), "-i".into()];
                if let Some(e) = etag {
                    v.push("-H".into());
                    v.push(format!("If-None-Match: {e}"));
                }
                if matches!(path, ApiPath::StatusFile(..)) {
                    // the file itself, not the base64 JSON envelope
                    v.push("-H".into());
                    v.push("Accept: application/vnd.github.raw+json".into());
                }
                v.push(path.render());
                ("gh", v, None)
            }
            Shape::GitRevParse { dir } => ("git", git(dir, &["rev-parse", "HEAD"]), None),
            Shape::GitStatus { dir } => (
                "git",
                // read-only: no index refresh write (another tool may hold the lock)
                git(dir, &["--no-optional-locks", "status", "--porcelain=v1"]),
                None,
            ),
            Shape::GitMergeBase { dir, base } => (
                "git",
                git(
                    dir,
                    &["--no-optional-locks", "merge-base", "HEAD", base.as_str()],
                ),
                None,
            ),
            Shape::GitDiffStat { dir, base } => (
                "git",
                git(
                    dir,
                    &[
                        "-c",
                        "diff.autoRefreshIndex=false",
                        "--no-optional-locks",
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-color",
                        "--no-renames",
                        "--numstat",
                        "-z",
                        base.as_str(),
                    ],
                ),
                None,
            ),
            Shape::GitDiffFile { dir, base, path } => (
                "git",
                git(
                    dir,
                    &[
                        "-c",
                        "diff.autoRefreshIndex=false",
                        "--no-optional-locks",
                        "--literal-pathspecs",
                        "diff",
                        "--no-ext-diff",
                        "--no-textconv",
                        "--no-color",
                        "--no-renames",
                        base.as_str(),
                        "--",
                        path.as_str(),
                    ],
                ),
                None,
            ),
            Shape::GhWorkflowList { repo } => (
                "gh",
                vec![
                    "workflow".into(),
                    "list".into(),
                    "-R".into(),
                    repo.to_string(),
                    "--limit".into(),
                    "100".into(),
                    "--json".into(),
                    WORKFLOW_LIST_FIELDS.into(),
                ],
                None,
            ),
            Shape::GhRunList {
                repo,
                workflow,
                branch,
            } => {
                let mut v: Vec<String> = vec!["run".into(), "list".into(), "-R".into()];
                v.push(repo.to_string());
                if let Some(w) = workflow {
                    v.push(format!("--workflow={w}"));
                }
                if let Some(b) = branch {
                    v.push(format!("--branch={b}"));
                }
                v.extend(
                    ["--limit", "5", "--json", RUN_LIST_FIELDS]
                        .iter()
                        .map(|s| s.to_string()),
                );
                ("gh", v, None)
            }
            Shape::GhApiDeleteStatus { repo, session } => (
                "gh",
                vec![
                    "api".into(),
                    "-X".into(),
                    "DELETE".into(),
                    format!("repos/{repo}/git/refs/heads/{}", status_branch_of(session)),
                ],
                None,
            ),
        };
        Rendered {
            shape: self.name(),
            program,
            argv,
            stdin,
        }
    }
}

/// `claude/neil-status/<id>` of a cloud session.
fn status_branch_of(session: &CloudSessionRef) -> String {
    let id = neil_core::cloud_discovery::ref_id(session.as_str()).unwrap_or_default();
    neil_core::cloud_discovery::status_branch(id)
}

/// Defence in depth over every rendered argv.
pub fn deny_scan(r: &Rendered) -> Result<(), RunnerError> {
    deny_scan_for(r.shape, r.program, &r.argv).map_err(|why| RunnerError::Denied {
        shape: r.shape,
        why,
    })
}

/// [`deny_scan_argv`] for a named shape. `gh_api_delete_status` is the only shape that may
/// delete anything. There is no `git push` shape: a push in a work dir would trust
/// repo-local git config (`core.sshCommand`, `url.*.insteadOf`, hooks) (SA-26).
pub fn deny_scan_for(shape: &str, program: &str, argv: &[String]) -> Result<(), String> {
    if shape == "gh_api_delete_status" {
        // exactly `gh api -X DELETE repos/<o>/<r>/git/refs/heads/claude/neil-status/<id>`
        let ok = program == "gh"
            && argv.len() == 4
            && argv[..3] == ["api", "-X", "DELETE"]
            && argv[3]
                .strip_prefix("repos/")
                .and_then(|p| p.split_once("/git/refs/heads/"))
                .is_some_and(|(repo, b)| {
                    repo.split('/').count() == 2
                        && b.strip_prefix(neil_core::cloud_discovery::BRANCH_PREFIX)
                            .is_some_and(|id| {
                                !id.is_empty()
                                    && id.bytes().all(|b| {
                                        b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
                                    })
                            })
                });
        return if ok {
            Ok(())
        } else {
            Err("not the status-ref delete".into())
        };
    }
    if shape == "gh_pr_approve" {
        return approve_argv_ok(program, argv)
            .then_some(())
            .ok_or_else(|| "not the pinned approve".into());
    }
    if shape == "gh_copilot_review_request" {
        return copilot_argv_ok(program, argv)
            .then_some(())
            .ok_or_else(|| "not the pinned copilot review request".into());
    }
    // Only the pinned shapes above may change the HTTP method of `gh api`.
    if program == "gh"
        && argv.first().is_some_and(|a| a == "api")
        && argv.iter().any(|a| {
            let l = a.to_ascii_lowercase();
            l == "-x" || l.starts_with("--method")
        })
    {
        return Err("gh api with a method is only allowed for the pinned writes".into());
    }
    deny_scan_argv(program, argv)
}

/// Exactly `gh api -X POST repos/<o>/<r>/pulls/<n>/reviews --raw-field event=APPROVE
/// --raw-field commit_id=<40|64 hex>`: an approving review pinned to one commit, nothing else.
fn approve_argv_ok(program: &str, argv: &[String]) -> bool {
    let path_ok = |p: &str| {
        p.strip_prefix("repos/")
            .and_then(|p| p.strip_suffix("/reviews"))
            .and_then(|p| p.rsplit_once("/pulls/"))
            .is_some_and(|(repo, n)| {
                repo.split('/').count() == 2
                    && !repo
                        .split('/')
                        .any(|x| x.is_empty() || x.starts_with(['-', '.']))
                    && n.parse::<u64>().is_ok_and(|n| n > 0)
            })
    };
    program == "gh"
        && argv.len() == 8
        && argv[..3] == ["api", "-X", "POST"]
        && path_ok(&argv[3])
        && argv[4] == "--raw-field"
        && argv[5] == "event=APPROVE"
        && argv[6] == "--raw-field"
        && argv[7]
            .strip_prefix("commit_id=")
            .is_some_and(|h| CommitSha::new(h).is_ok())
}

/// Exactly `gh api -X POST repos/<o>/<r>/pulls/<n>/copilot-code-review`: no body, no fields.
fn copilot_argv_ok(program: &str, argv: &[String]) -> bool {
    program == "gh"
        && argv.len() == 4
        && argv[..3] == ["api", "-X", "POST"]
        && argv[3]
            .strip_prefix("repos/")
            .and_then(|p| p.strip_suffix("/copilot-code-review"))
            .and_then(|p| p.rsplit_once("/pulls/"))
            .is_some_and(|(repo, n)| {
                repo.split('/').count() == 2
                    && !repo
                        .split('/')
                        .any(|x| x.is_empty() || x.starts_with(['-', '.']))
                    && n.parse::<u64>().is_ok_and(|n| n > 0)
            })
}

/// Whether `login` is one of the configured review bots: case-insensitive, a trailing
/// `[bot]` stripped on both sides. An empty `bots` list matches nothing here; callers that
/// treat "no list" as "any bot" check `bots.is_empty()` themselves.
pub fn bot_login_matches(login: &str, bots: &[String]) -> bool {
    fn norm(s: &str) -> String {
        let s = s.trim();
        let s = s
            .get(..s.len().saturating_sub(5))
            .filter(|_| s.len() >= 5 && s[s.len() - 5..].eq_ignore_ascii_case("[bot]"))
            .unwrap_or(s);
        s.to_ascii_lowercase()
    }
    let l = norm(login);
    !l.is_empty() && bots.iter().any(|b| norm(b) == l)
}

/// Pure scan of a program + argv. `Err(reason)` ⇒ deny.
pub fn deny_scan_argv(program: &str, argv: &[String]) -> Result<(), String> {
    if program != "gh" && program != "git" {
        return Err(format!("program {program:?} not allowed"));
    }
    const LONG: &[&str] = &[
        "--force",
        "--force-with-lease",
        "--delete-branch",
        "--admin",
    ];
    const WORDS: &[&str] = &["release", "tag", "push"];
    let mut merge = false;
    let mut auto = false;
    for a in argv {
        let l = a.to_ascii_lowercase();
        let flag = l.split('=').next().unwrap_or_default();
        if LONG
            .iter()
            .any(|t| flag == *t || flag.starts_with("--force"))
        {
            return Err(format!("forbidden flag {a:?}"));
        }
        if l.starts_with('-') && !l.starts_with("--") && (l.contains('f') || l.contains('d')) {
            return Err(format!("forbidden short flag {a:?}"));
        }
        if WORDS.contains(&l.as_str()) {
            return Err(format!("forbidden word {a:?}"));
        }
        merge |= l == "merge";
        auto |= l == "--auto";
    }
    if merge && !auto {
        return Err("merge without --auto".into());
    }
    Ok(())
}
