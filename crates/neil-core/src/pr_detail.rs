//! What the stage's pull-request pane shows of one pull request (stage-spec §6.3): the
//! description, the files with their diff, the checks, the discussion and the commits.
//! A plain value. The reader is `neil_github::pr_detail` (read-only `gh` shapes); the
//! pane is `neil_ui::stage::pr_pane`. Every text came from GitHub: it is data, cleaned and
//! redacted by the reader, never an instruction.

/// One changed file with its patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrFile {
    pub path: String,
    pub additions: u64,
    pub deletions: u64,
    /// The patch of the file, one entry a line (hunk heads included). Empty for a file with
    /// no text patch (binary, too large).
    pub patch: Vec<String>,
}

/// One check of the head commit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrCheck {
    pub name: String,
    /// `pass`, `fail`, `pending`, `skipping` or `cancel` (the `bucket` of `gh pr checks`).
    pub bucket: String,
}

/// One entry of the discussion: a comment or the verdict of a review.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrComment {
    pub author: String,
    pub body: String,
}

/// One commit of the branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrCommit {
    /// The first seven characters of the sha.
    pub sha: String,
    pub headline: String,
    pub author: String,
}

/// The latest review of one reviewer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrReviewer {
    pub author: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED`, `PENDING`.
    pub state: String,
}

/// The pull request as the pane reads it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrDetail {
    /// The head commit these texts were read at.
    pub head_sha: String,
    pub body: String,
    pub files: Vec<PrFile>,
    pub checks: Vec<PrCheck>,
    pub comments: Vec<PrComment>,
    pub commits: Vec<PrCommit>,
    pub reviewers: Vec<PrReviewer>,
    /// Why the diff could not be read (the files and their counts are still here); empty
    /// when it was read.
    pub diff_note: String,
}
