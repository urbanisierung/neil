//! Put a session's folder on the session's branch before its agent starts here (opening a
//! cloud session on this machine, resuming a local one). Safe by construction:
//!
//! * The folder is already on the branch: nothing happens.
//! * Another worktree of the repository has the branch: that worktree is used (git keeps a
//!   branch in one worktree; a colleague's or an earlier session's folder is never taken).
//! * The checkout has no uncommitted change to tracked files: `git switch <branch>` (never
//!   forced: git refuses to overwrite an untracked file, and then a worktree is used), then a
//!   fast-forward to `origin/<branch>` when that is possible (never a merge commit).
//! * Otherwise: a worktree on the branch under Neil's data dir (made once, then reused).
//!
//! No stash, reset, clean, push or force. Unknown branch, no git, not a repository: the
//! folder is used as it is. Blocking with timeouts: call it from `spawn_blocking`.
use crate::cloud_follow::{GIT_FETCH_TIMEOUT, branch_ok, git_run};
use std::path::{Path, PathBuf};

const T: std::time::Duration = std::time::Duration::from_secs(20);

/// Where the work happens: `dir` itself or a worktree (`wt`, used only when needed).
pub(crate) fn on_branch(dir: &Path, wt: &Path, branch: &str) -> Result<PathBuf, String> {
    if !branch_ok(branch) {
        return Ok(dir.to_path_buf());
    }
    let Ok(top) = git_run(dir, &["rev-parse", "--show-toplevel"], T) else {
        return Ok(dir.to_path_buf()); // not a repository: nothing to switch
    };
    let top = PathBuf::from(top.trim());
    let head = git_run(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"], T).unwrap_or_default();
    if head.trim() == branch {
        return Ok(dir.to_path_buf());
    }
    // A worktree that has the branch already (its own folder, maybe someone else's session).
    let list = git_run(dir, &["worktree", "list", "--porcelain"], T).unwrap_or_default();
    if let Some(p) = worktree_with(&list, branch).filter(|p| p.is_dir()) {
        return Ok(p);
    }
    // Best effort: the branch may only be on the remote yet.
    let _ = git_run(dir, &["fetch", "origin", branch], GIT_FETCH_TIMEOUT);
    let has = |r: &str| git_run(dir, &["show-ref", "--verify", "--quiet", r], T).is_ok();
    let local = has(&format!("refs/heads/{branch}"));
    let remote = has(&format!("refs/remotes/origin/{branch}"));
    if !local && !remote {
        return Ok(dir.to_path_buf()); // nothing to put the folder on
    }
    let clean = git_run(dir, &["status", "--porcelain", "--untracked-files=no"], T)
        .is_ok_and(|s| s.trim().is_empty());
    // Only the repository's own top folder is switched (a sub folder shares its HEAD).
    if clean && top.is_dir() {
        let switched = if local {
            git_run(dir, &["switch", "--no-guess", branch], T)
        } else {
            let up = format!("origin/{branch}");
            git_run(dir, &["switch", "--track", "-c", branch, &up], T)
        };
        if switched.is_ok() {
            if local && remote {
                let up = format!("origin/{branch}");
                let _ = git_run(dir, &["merge", "--ff-only", "--quiet", &up], T);
            }
            return Ok(dir.to_path_buf());
        }
    }
    if wt.is_dir() {
        return Ok(wt.to_path_buf());
    }
    if let Some(p) = wt.parent() {
        neil_storage::private_data_dir(p).map_err(|e| e.to_string())?;
    }
    let w = wt.to_string_lossy().into_owned();
    if local {
        git_run(dir, &["worktree", "add", &w, branch], GIT_FETCH_TIMEOUT)?;
    } else {
        let up = format!("origin/{branch}");
        git_run(
            dir,
            &["worktree", "add", "--track", "-b", branch, &w, &up],
            GIT_FETCH_TIMEOUT,
        )?;
    }
    Ok(wt.to_path_buf())
}

/// Where [`on_branch`] would put the work, decided read-only (no fetch, switch or worktree
/// add), with the reason in words for the handoff card (S4, cloud to local).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LocalRoute {
    /// The checkout itself: it is on the branch already, or clean and can switch.
    Here { dir: PathBuf, why: String },
    /// A separate worktree (an existing one holds the branch, or the checkout has changes).
    Worktree { why: String },
}

impl LocalRoute {
    pub fn why(&self) -> &str {
        match self {
            LocalRoute::Here { why, .. } | LocalRoute::Worktree { why } => why,
        }
    }
}

/// The read-only preview of [`on_branch`] for `dir` and `branch`. BLOCKS: a job thread.
pub fn local_route(dir: &Path, branch: &str) -> LocalRoute {
    let here = |why: String| LocalRoute::Here {
        dir: dir.to_path_buf(),
        why,
    };
    if !branch_ok(branch) || git_run(dir, &["rev-parse", "--show-toplevel"], T).is_err() {
        return here("this folder is used as it is (no branch to put it on)".into());
    }
    let head = git_run(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"], T).unwrap_or_default();
    if head.trim() == branch {
        return here(format!("this folder is on {branch} already"));
    }
    let list = git_run(dir, &["worktree", "list", "--porcelain"], T).unwrap_or_default();
    if worktree_with(&list, branch).is_some_and(|p| p.is_dir()) {
        return LocalRoute::Worktree {
            why: format!("another worktree has {branch}: that worktree is used"),
        };
    }
    let clean = git_run(
        dir,
        &[
            "--no-optional-locks",
            "status",
            "--porcelain",
            "--untracked-files=no",
        ],
        T,
    )
    .is_ok_and(|s| s.trim().is_empty());
    if clean {
        here(format!("this folder is clean: it switches to {branch}"))
    } else {
        LocalRoute::Worktree {
            why: "this folder has changes, a separate worktree is used".into(),
        }
    }
}

/// The path of the worktree whose `branch refs/heads/<branch>` line names `branch`.
fn worktree_with(porcelain: &str, branch: &str) -> Option<PathBuf> {
    let want = format!("branch refs/heads/{branch}");
    let mut path = None;
    for l in porcelain.lines() {
        if let Some(p) = l.strip_prefix("worktree ") {
            path = Some(PathBuf::from(p));
        } else if l == want {
            return path;
        } else if l.is_empty() {
            path = None;
        }
    }
    None
}

/// The branch `dir` is on (`None`: detached, not a repository, no git). Blocking.
pub(crate) fn current_branch(dir: &Path) -> Option<String> {
    let b = git_run(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"], T).ok()?;
    let b = b.trim();
    branch_ok(b).then(|| b.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn local_route_says_why_and_changes_nothing() {
        let (t, _o, c) = repo();
        let r = local_route(&c, "feat/x");
        assert!(matches!(r, LocalRoute::Here { .. }), "{r:?}");
        assert!(r.why().contains("clean"));
        std::fs::write(c.join("a"), "my work").unwrap();
        let r = local_route(&c, "feat/x");
        assert_eq!(
            r,
            LocalRoute::Worktree {
                why: "this folder has changes, a separate worktree is used".into()
            }
        );
        // Nothing moved: still on main, no worktree made.
        assert_eq!(current_branch(&c).as_deref(), Some("main"));
        assert!(!t.path().join("wt").exists());
        assert!(local_route(&c, "main").why().contains("already"));
    }

    fn g(dir: &Path, args: &[&str]) -> String {
        let o = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    /// origin with `main` and `feat/x`, and a clone of it on `main`.
    fn repo() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let origin = t.path().join("origin");
        std::fs::create_dir(&origin).unwrap();
        g(&origin, &["init", "-q", "-b", "main"]);
        std::fs::write(origin.join("a"), "1").unwrap();
        g(&origin, &["add", "a"]);
        g(&origin, &["commit", "-qm", "one"]);
        g(&origin, &["branch", "feat/x"]);
        let clone = t.path().join("clone");
        g(
            t.path(),
            &["clone", "-q", origin.to_str().unwrap(), "clone"],
        );
        (t, origin, clone)
    }

    #[test]
    fn clean_checkout_switches_to_the_remote_branch() {
        let (t, _o, c) = repo();
        let wt = t.path().join("wt");
        assert_eq!(on_branch(&c, &wt, "feat/x").unwrap(), c);
        assert_eq!(current_branch(&c).as_deref(), Some("feat/x"));
        assert!(!wt.exists());
        // Already there: nothing happens.
        assert_eq!(on_branch(&c, &wt, "feat/x").unwrap(), c);
    }

    #[test]
    fn dirty_checkout_is_left_alone_and_a_worktree_takes_the_branch() {
        let (t, _o, c) = repo();
        std::fs::write(c.join("a"), "my work").unwrap();
        let wt = t.path().join("wt");
        assert_eq!(on_branch(&c, &wt, "feat/x").unwrap(), wt);
        assert_eq!(current_branch(&c).as_deref(), Some("main"));
        assert_eq!(std::fs::read_to_string(c.join("a")).unwrap(), "my work");
        assert_eq!(current_branch(&wt).as_deref(), Some("feat/x"));
        // The branch now lives in that worktree: it is reused, from anywhere.
        let other = t.path().join("wt2");
        assert_eq!(on_branch(&c, &other, "feat/x").unwrap(), wt);
        assert!(!other.exists());
    }

    #[test]
    fn unknown_branch_or_no_repository_changes_nothing() {
        let (t, _o, c) = repo();
        let wt = t.path().join("wt");
        assert_eq!(on_branch(&c, &wt, "nope/none").unwrap(), c);
        assert_eq!(current_branch(&c).as_deref(), Some("main"));
        assert_eq!(on_branch(&c, &wt, "-bad").unwrap(), c);
        let plain = t.path().join("plain");
        std::fs::create_dir(&plain).unwrap();
        assert_eq!(on_branch(&plain, &wt, "feat/x").unwrap(), plain);
    }

    #[test]
    fn porcelain_names_the_worktree_of_a_branch() {
        let p = "worktree /a\nHEAD 1\nbranch refs/heads/main\n\nworktree /b\nHEAD 2\nbranch refs/heads/feat/x\n";
        assert_eq!(worktree_with(p, "feat/x"), Some(PathBuf::from("/b")));
        assert_eq!(worktree_with(p, "feat"), None);
    }
}
