//! What the pull-request pane of the stage reads of one pull request (stage-spec §6.3,
//! §17 row 17): the description, the files with their diff, the checks, the discussion and
//! the commits, as one [`PrDetail`].
//!
//! Read-only: `gh pr view --json` (fixed fields), `gh pr checks` and `gh pr diff`, each a
//! compiled shape of the runner; `gh` holds the login, Neil reads no token. Everything that
//! came from GitHub is untrusted data: cleaned of control characters and terminal escapes,
//! clipped, and passed through the runner's redactor. Nothing is written to GitHub. The
//! reader is blocking-free: the caller runs it on the runtime, never on the UI thread.
use crate::pr_task::{clean, clip, gh_err};
use neil_core::{
    PrRef,
    pr_detail::{PrCheck, PrComment, PrCommit, PrDetail, PrFile, PrReviewer},
};
use neil_runner::{Exec, Runner, Shape};
use serde_json::Value;

/// The description: characters kept.
pub const BODY_MAX: usize = 8_000;
/// Entries of the discussion kept (the newest), and the characters of one.
pub const COMMENTS_MAX: usize = 40;
pub const COMMENT_MAX: usize = 800;
/// Commits kept (the newest) and files kept.
pub const COMMITS_MAX: usize = 100;
pub const FILES_MAX: usize = 400;
/// Lines of the patch of one file kept, and the characters of a line.
pub const PATCH_LINES_MAX: usize = 3_000;
pub const PATCH_COL_MAX: usize = 300;

fn text(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

fn one_line(s: &str, max: usize) -> String {
    clip(&clean(s).replace(['\n', '\t'], " "), max)
}

/// The JSON of `gh pr view` with the fields of `PR_DETAIL_FIELDS`, as a [`PrDetail`] with
/// no checks and no patches. Unparsable: `Err` with a short reason.
pub fn parse_view(json: &str) -> Result<PrDetail, String> {
    let v: Value = serde_json::from_str(json)
        .map_err(|_| "GitHub answered with something unexpected".to_string())?;
    let list = |k: &str| v[k].as_array().cloned().unwrap_or_default();
    let files = list("files")
        .iter()
        .take(FILES_MAX)
        .map(|f| PrFile {
            path: one_line(text(&f["path"]), 200),
            additions: f["additions"].as_u64().unwrap_or(0),
            deletions: f["deletions"].as_u64().unwrap_or(0),
            patch: vec![],
        })
        .collect();
    let comments = list("comments");
    let skip = comments.len().saturating_sub(COMMENTS_MAX);
    let comments = comments
        .iter()
        .skip(skip)
        .map(|c| PrComment {
            author: one_line(text(&c["author"]["login"]), 40),
            body: clip(clean(text(&c["body"])).trim(), COMMENT_MAX),
        })
        .collect();
    let commits = list("commits");
    let skip = commits.len().saturating_sub(COMMITS_MAX);
    let commits = commits
        .iter()
        .skip(skip)
        .map(|c| PrCommit {
            sha: text(&c["oid"]).chars().take(7).collect(),
            headline: one_line(text(&c["messageHeadline"]), 200),
            author: one_line(text(&c["authors"][0]["login"]), 40),
        })
        .collect();
    let reviewers = list("latestReviews")
        .iter()
        .map(|r| PrReviewer {
            author: one_line(text(&r["author"]["login"]), 40),
            state: one_line(text(&r["state"]), 24),
        })
        .collect();
    Ok(PrDetail {
        head_sha: text(&v["headRefOid"]).chars().take(64).collect(),
        body: clip(clean(text(&v["body"])).trim(), BODY_MAX),
        files,
        checks: vec![],
        comments,
        commits,
        reviewers,
        diff_note: String::new(),
    })
}

/// The JSON of `gh pr checks --json name,state,bucket`. Unparsable: no checks.
pub fn parse_checks(json: &str) -> Vec<PrCheck> {
    let Ok(Value::Array(a)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    a.iter()
        .map(|c| PrCheck {
            name: one_line(text(&c["name"]), 80),
            bucket: one_line(text(&c["bucket"]), 16),
        })
        .collect()
}

/// The text of `gh pr diff` split by file: the path (the `b/` side) and the lines of its
/// patch, from the `diff --git` line on. Lines are cleaned and cut; a file keeps at most
/// [`PATCH_LINES_MAX`] lines.
pub fn parse_diff(diff: &str) -> Vec<(String, Vec<String>)> {
    let mut out: Vec<(String, Vec<String>)> = vec![];
    for raw in clean(diff).lines() {
        if let Some(rest) = raw.strip_prefix("diff --git ") {
            let path = rest
                .rsplit_once(" b/")
                .map_or(rest, |(_, b)| b)
                .trim()
                .to_string();
            out.push((one_line(&path, 200), vec![]));
        }
        if let Some((_, lines)) = out.last_mut()
            && lines.len() < PATCH_LINES_MAX
        {
            lines.push(clip(&raw.replace('\t', "    "), PATCH_COL_MAX));
        }
    }
    out
}

/// Reads `pr`: the view, the checks and the diff. A failed view is the error (the short
/// reason, §17 row 17); failed checks leave none; a failed diff leaves the files with no
/// patch and says why in `diff_note`.
pub async fn load<E: Exec>(runner: &Runner<E>, pr: &PrRef) -> Result<PrDetail, String> {
    let (repo, number) = (pr.repo.clone(), pr.number);
    let o = runner
        .run(Shape::GhPrDetail {
            repo: repo.clone(),
            number,
        })
        .await
        .map_err(|e| gh_err(e).to_string())?;
    let mut d = parse_view(&o.stdout)?;
    if let Ok(o) = runner
        .run(Shape::GhPrChecks {
            repo: repo.clone(),
            number,
        })
        .await
    {
        d.checks = parse_checks(&o.stdout);
    }
    match runner.run(Shape::GhPrDiff { repo, number }).await {
        Ok(o) => {
            let by_file = parse_diff(&o.stdout);
            for f in &mut d.files {
                if let Some((_, lines)) = by_file.iter().find(|(p, _)| *p == f.path) {
                    f.patch.clone_from(lines);
                }
            }
        }
        Err(e) => d.diff_note = gh_err(e).to_string(),
    }
    Ok(d)
}
