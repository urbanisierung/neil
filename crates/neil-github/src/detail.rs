//! Blocking-thread fetch of the session detail lists (WP6). Read-only: one conditional
//! `gh api -i` GET of `compare/<base>...<branch>` (commits + files, ETag: a 304 costs no
//! rate limit); a second page only when the branch is more than 50 commits ahead. No token
//! is read here: `gh` authenticates. Call from the blocking thread, never the UI thread.
use neil_core::RepoSlug;
use neil_core::cloud_discovery::http_header;
use neil_core::detail::{Outcome, parse_compare_detail, parse_porcelain};
use neil_runner::{ApiPath, BranchName, ClaudeBranch, Etag, Exec, Runner, SafeDir, Shape};

fn status_of(raw: &str) -> Option<u16> {
    raw.lines()
        .next()?
        .strip_prefix("HTTP/")?
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

fn body_of(raw: &str) -> &str {
    raw.split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .map_or("", |(_, b)| b)
}

/// Human cause for a failed reply; a 403 names rate limit or access, not a bare code.
pub fn cause_of(status: u16) -> String {
    match status {
        403 => "GitHub answered 403: rate limit reached or no access to this repository".into(),
        404 => "GitHub answered 404: branch or repository not found".into(),
        401 => "GitHub answered 401: gh is not signed in".into(),
        c => format!("GitHub answered HTTP {c}"),
    }
}

/// Commits and files of a cloud session's branch against `base`.
pub async fn fetch_cloud<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
    base: &BranchName,
    branch: &ClaudeBranch,
    etag: Option<&str>,
) -> Outcome {
    let get = |page: u32, etag: Option<Etag>| {
        runner.run(Shape::GhApiGet {
            path: ApiPath::Compare(repo.clone(), base.clone(), branch.clone(), page),
            etag,
        })
    };
    let fail = |cause: String| Outcome::Failed { cause };
    let o = match get(1, etag.and_then(|e| Etag::new(e).ok())).await {
        Ok(o) => o,
        Err(e) => return fail(e.to_string()),
    };
    let new_etag = http_header(&o.stdout, "etag");
    match status_of(&o.stdout) {
        Some(304) => return Outcome::NotModified,
        Some(200..=299) => {}
        Some(c) => return fail(cause_of(c)),
        None => return fail(format!("no HTTP reply: {}", o.stderr.trim())),
    }
    let page1 = body_of(&o.stdout).to_string();
    let total = neil_core::cloud_discovery::parse_compare_total(&page1).unwrap_or(0);
    let last = if total > 50 {
        match get(total.div_ceil(50) as u32, None).await {
            Ok(l) if matches!(status_of(&l.stdout), Some(200..=299)) => {
                Some(body_of(&l.stdout).to_string())
            }
            _ => None, // newest commits unavailable: the first page still shows
        }
    } else {
        None
    };
    match parse_compare_detail(&page1, last.as_deref()) {
        Some(lists) => Outcome::Fresh {
            lists,
            etag: new_etag,
        },
        None => fail("GitHub reply was not valid JSON".into()),
    }
}

/// The default branch of `repo` (one read-only `gh api` GET), the base of [`fetch_cloud`].
pub async fn default_branch<E: Exec>(
    runner: &Runner<E>,
    repo: &RepoSlug,
) -> Result<BranchName, String> {
    let o = runner
        .run(Shape::GhApiGet {
            path: ApiPath::Repo(repo.clone()),
            etag: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    match status_of(&o.stdout) {
        Some(200..=299) => neil_core::cloud_discovery::parse_default_branch(body_of(&o.stdout))
            .and_then(|b| BranchName::new(&b).ok())
            .ok_or_else(|| "GitHub reply has no default branch".into()),
        Some(c) => Err(cause_of(c)),
        None => Err(format!("no HTTP reply: {}", o.stderr.trim())),
    }
}

/// Changed files of a local session's working tree (no commits list).
pub async fn fetch_local<E: Exec>(runner: &Runner<E>, dir: SafeDir) -> Outcome {
    match runner.run(Shape::GitStatus { dir }).await {
        Ok(o) if o.code == 0 => Outcome::Fresh {
            lists: parse_porcelain(&o.stdout),
            etag: None,
        },
        Ok(o) => Outcome::Failed {
            cause: format!("git status failed: {}", o.stderr.trim()),
        },
        Err(e) => Outcome::Failed {
            cause: e.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_runner::redact::Redactor;
    use neil_runner::{MockExec, RunnerPolicy};

    fn runner() -> Runner<MockExec> {
        Runner::new(
            MockExec::new(),
            RunnerPolicy::default(),
            Redactor::default(),
        )
    }
    fn args() -> (RepoSlug, BranchName, ClaudeBranch) {
        (
            "acme/api".parse().unwrap(),
            BranchName::new("main").unwrap(),
            ClaudeBranch::new("claude/x").unwrap(),
        )
    }

    #[tokio::test]
    async fn fresh_then_forbidden_then_304() {
        let r = runner();
        let (s, b, c) = args();
        r.exec().ok(
            "gh_api_get",
            "HTTP/2.0 200 OK\r\nEtag: \"abc\"\r\n\r\n{\"total_commits\":1,\"commits\":[{\"sha\":\"1234567890\",\"commit\":{\"message\":\"m\",\"committer\":{\"date\":\"2026-01-01T00:00:00Z\"}}}],\"files\":[]}",
        );
        r.exec()
            .ok("gh_api_get", "HTTP/2.0 304 Not Modified\r\n\r\n");
        r.exec()
            .ok("gh_api_get", "HTTP/2.0 403 Forbidden\r\n\r\n{}");
        match fetch_cloud(&r, &s, &b, &c, None).await {
            Outcome::Fresh { lists, etag } => {
                assert_eq!(etag.as_deref(), Some("\"abc\""));
                assert_eq!(lists.commits.len(), 1);
            }
            o => panic!("{o:?}"),
        }
        assert_eq!(
            fetch_cloud(&r, &s, &b, &c, Some("\"abc\"")).await,
            Outcome::NotModified
        );
        let Outcome::Failed { cause } = fetch_cloud(&r, &s, &b, &c, None).await else {
            panic!()
        };
        assert!(cause.contains("403") && cause.contains("rate limit"));
    }
}
