//! One sync round on the config folder, which is itself the git working tree.
//!
//! Rules: only allowlisted files are staged (`neil.toml`, `prompts/*.md`, `session-profiles/*.md`,
//! `.gitignore`); merges are fast-forward or a merge commit; Neil never force-pushes,
//! rebases or resets. A conflict keeps both sides (the remote copy as `<file>.remote`),
//! aborts the merge and pauses sync until the person chooses ([`resolve`]).

use super::git::{Out, git};
use std::{
    collections::BTreeSet,
    hash::{Hash, Hasher},
    path::{Path, PathBuf},
};

/// The `.gitignore` Neil writes: everything is ignored but the allowlist.
pub const GITIGNORE: &str = "# Written by Neil (config sync): only these files are shared.\n\
# Secrets, tokens, caches and the database never live here.\n\
/*\n!/.gitignore\n!/neil.toml\n!/prompts/\n/prompts/*\n!/prompts/*.md\n!/session-profiles/\n/session-profiles/*\n!/session-profiles/*.md\n";

/// The commit message of every automatic commit (generic: no host or user names).
pub const MESSAGE: &str = "Update Neil config";

/// Top-level files that sync.
const FILES: [&str; 2] = [".gitignore", "neil.toml"];
/// Folders whose `*.md` files (one level) sync.
const DIRS: [&str; 2] = ["prompts", "session-profiles"];
/// The paused-by-conflict marker, inside `.git` (never synced).
const CONFLICT: &str = "neil-sync-conflict";

/// Whether `rel` (a `/`-separated path relative to the config folder) may sync.
pub fn allowed(rel: &str) -> bool {
    if FILES.contains(&rel) {
        return true;
    }
    match rel.split_once('/') {
        Some((d, f)) => {
            DIRS.contains(&d)
                && !f.contains('/')
                && f.ends_with(".md")
                && f.len() > 3
                && !f.starts_with('.')
        }
        None => false,
    }
}

/// The allowlisted files that exist now, sorted.
pub fn files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = FILES
        .iter()
        .filter(|f| dir.join(f).is_file())
        .map(|f| f.to_string())
        .collect();
    for d in DIRS {
        let Ok(rd) = std::fs::read_dir(dir.join(d)) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let rel = format!("{d}/{name}");
            if allowed(&rel) && e.path().is_file() {
                v.push(rel);
            }
        }
    }
    v.sort();
    v
}

/// A cheap fingerprint of the allowlisted files (names, sizes, mtimes).
pub fn fingerprint(dir: &Path) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in files(dir) {
        f.hash(&mut h);
        if let Ok(m) = std::fs::metadata(dir.join(&f)) {
            m.len().hash(&mut h);
            if let Ok(t) = m.modified() {
                t.hash(&mut h);
            }
        }
    }
    h.finish()
}

/// Why a round did not finish clean.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// The remote could not be reached; local commits wait.
    Offline(String),
    /// Both sides changed these files: sync is paused until [`resolve`].
    Conflict(Vec<String>),
    Error(String),
}

/// The outcome of a round.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Local commits the remote does not have / remote commits not merged here.
    pub ahead: u32,
    pub behind: u32,
    /// A local change was committed this round.
    pub committed: bool,
    pub problem: Option<Problem>,
}

impl Report {
    fn fail(p: Problem) -> Self {
        Self {
            problem: Some(p),
            ..Self::default()
        }
    }
}

/// Which side wins a paused conflict.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// This machine's version; the remote one stays as `<file>.remote`.
    Mine,
    /// The remote version; this machine's stays as `<file>.local`.
    Theirs,
}

fn ok_or(o: Out) -> Result<Out, String> {
    if o.ok { Ok(o) } else { Err(o.why()) }
}

fn get(dir: &Path, key: &str) -> Option<String> {
    let o = git(dir, &["config", "--get", key]);
    let v = o.out.trim().to_string();
    (o.ok && !v.is_empty()).then_some(v)
}

/// The folder is a git working tree of its own (not a folder inside another repo).
pub fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// Sync is turned on for this folder (`git config neil.sync`).
pub fn enabled(dir: &Path) -> bool {
    is_repo(dir) && get(dir, "neil.sync").as_deref() == Some("true")
}

/// The remote URL (`origin`).
pub fn remote(dir: &Path) -> Option<String> {
    is_repo(dir)
        .then(|| get(dir, "remote.origin.url"))
        .flatten()
}

/// Unix seconds of the last clean round on this machine.
pub fn last_ok(dir: &Path) -> Option<i64> {
    is_repo(dir)
        .then(|| get(dir, "neil.lastsync"))
        .flatten()
        .and_then(|v| v.parse().ok())
}

fn marker(dir: &Path) -> PathBuf {
    dir.join(".git").join(CONFLICT)
}

/// The files of a paused conflict, if sync is paused.
pub fn conflict(dir: &Path) -> Option<Vec<String>> {
    let t = std::fs::read_to_string(marker(dir)).ok()?;
    Some(
        t.lines()
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
    )
}

/// `-c user.name/-c user.email` when the person has no git identity (commits need one).
fn ident(dir: &Path) -> Vec<&'static str> {
    let mut v = vec!["-c", "commit.gpgsign=false"];
    if get(dir, "user.name").is_none() {
        v.extend(["-c", "user.name=Neil"]);
    }
    if get(dir, "user.email").is_none() {
        v.extend(["-c", "user.email=neil@localhost"]);
    }
    v
}

fn git_id(dir: &Path, args: &[&str]) -> Out {
    let mut a = ident(dir);
    a.extend_from_slice(args);
    git(dir, &a)
}

/// Turns sync on: makes the folder a repository (if it is not one), writes the
/// `.gitignore` (if missing), points `origin` at `url`, then runs a round.
pub fn enable(dir: &Path, url: &str, now: i64) -> Report {
    let url = url.trim();
    if url.is_empty() || url.starts_with('-') {
        return Report::fail(Problem::Error("Enter a repository".into()));
    }
    if let Err(e) = std::fs::create_dir_all(dir) {
        return Report::fail(Problem::Error(format!("Config folder: {e}")));
    }
    let step = || -> Result<(), String> {
        if !is_repo(dir) {
            ok_or(git(dir, &["init", "-q", "-b", "main"]))?;
        }
        let gi = dir.join(".gitignore");
        if !gi.exists() {
            std::fs::write(&gi, GITIGNORE).map_err(|e| e.to_string())?;
        }
        if remote(dir).is_some() {
            ok_or(git(dir, &["remote", "set-url", "origin", url]))?;
        } else {
            ok_or(git(dir, &["remote", "add", "origin", url]))?;
        }
        ok_or(git(dir, &["config", "neil.sync", "true"]))?;
        Ok(())
    };
    if let Err(e) = step() {
        return Report::fail(Problem::Error(e));
    }
    sync(dir, now)
}

/// Turns sync off. The repository, its history and the remote stay as they are.
pub fn disable(dir: &Path) -> Result<(), String> {
    if !is_repo(dir) {
        return Ok(());
    }
    ok_or(git(dir, &["config", "neil.sync", "false"])).map(|_| ())
}

/// Commits the allowlisted changes; `true` when there was something to commit.
fn commit(dir: &Path) -> Result<bool, String> {
    let mut paths: BTreeSet<String> = files(dir).into_iter().collect();
    let tracked = git(dir, &["ls-files", "-z"]);
    paths.extend(
        tracked
            .out
            .split('\0')
            .filter(|p| allowed(p))
            .map(String::from),
    );
    if paths.is_empty() {
        return Ok(false);
    }
    let mut a = vec!["add", "-A", "--"];
    a.extend(paths.iter().map(String::as_str));
    ok_or(git(dir, &a))?;
    if git(dir, &["diff", "--cached", "--quiet"]).ok {
        return Ok(false);
    }
    ok_or(git_id(dir, &["commit", "-q", "--no-verify", "-m", MESSAGE]))?;
    Ok(true)
}

fn has_head(dir: &Path) -> bool {
    git(dir, &["rev-parse", "-q", "--verify", "HEAD"]).ok
}

fn branch(dir: &Path) -> String {
    let o = git(dir, &["symbolic-ref", "--short", "-q", "HEAD"]);
    let b = o.out.trim();
    if o.ok && !b.is_empty() {
        b.to_string()
    } else {
        "main".into()
    }
}

/// The remote branch to follow: the same name, else `main`, else `master` (after a fetch).
fn remote_branch(dir: &Path, local: &str) -> Option<String> {
    [local, "main", "master"].into_iter().find_map(|b| {
        git(
            dir,
            &[
                "rev-parse",
                "-q",
                "--verify",
                &format!("refs/remotes/origin/{b}"),
            ],
        )
        .ok
        .then(|| b.to_string())
    })
}

fn counts(dir: &Path, rb: &str) -> (u32, u32) {
    if !has_head(dir) {
        return (0, 0);
    }
    let o = git(
        dir,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...origin/{rb}"),
        ],
    );
    let mut it = o.out.split_whitespace().filter_map(|n| n.parse().ok());
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn unmerged(dir: &Path) -> Vec<String> {
    git(dir, &["diff", "--name-only", "--diff-filter=U", "-z"])
        .out
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

enum Merge {
    Clean,
    Conflict(Vec<String>),
}

/// Merges `origin/<rb>` (fast-forward or merge commit). On a conflict: the remote copies
/// are written next to the files, the merge is aborted, sync is paused.
fn merge(dir: &Path, rb: &str) -> Result<Merge, String> {
    let r = format!("origin/{rb}");
    if git(dir, &["merge-base", "--is-ancestor", &r, "HEAD"]).ok {
        return Ok(Merge::Clean);
    }
    let m = git_id(
        dir,
        &[
            "merge",
            "-q",
            "--no-edit",
            "--no-verify",
            "--allow-unrelated-histories",
            &r,
        ],
    );
    if m.ok {
        return Ok(Merge::Clean);
    }
    let files = unmerged(dir);
    if files.is_empty() {
        let _ = git(dir, &["merge", "--abort"]);
        return Err(m.why());
    }
    for f in &files {
        let o = git(dir, &["show", &format!("{r}:{f}")]);
        if o.ok {
            let _ = std::fs::write(dir.join(format!("{f}.remote")), o.out.as_bytes());
        }
    }
    let _ = git(dir, &["merge", "--abort"]);
    let _ = std::fs::write(marker(dir), files.join("\n") + "\n");
    Ok(Merge::Conflict(files))
}

fn push(dir: &Path, rb: &str) -> Out {
    git(
        dir,
        &[
            "push",
            "-q",
            "--no-verify",
            "origin",
            &format!("HEAD:refs/heads/{rb}"),
        ],
    )
}

/// One round: commit local changes, fetch, merge, push. Never blocks on a prompt.
pub fn sync(dir: &Path, now: i64) -> Report {
    if !is_repo(dir) {
        return Report::fail(Problem::Error("Not set up".into()));
    }
    if let Some(f) = conflict(dir) {
        return Report::fail(Problem::Conflict(f));
    }
    let committed = match commit(dir) {
        Ok(c) => c,
        Err(e) => return Report::fail(Problem::Error(e)),
    };
    let mut rep = Report {
        committed,
        ..Report::default()
    };
    let local = branch(dir);
    for attempt in 0..2 {
        let f = git(dir, &["fetch", "-q", "--no-tags", "origin"]);
        let rb = remote_branch(dir, &local);
        if !f.ok {
            let (a, b) = rb.as_deref().map_or((0, 0), |r| counts(dir, r));
            rep.ahead = a;
            rep.behind = b;
            rep.problem = Some(Problem::Offline(f.why()));
            return rep;
        }
        if let Some(r) = &rb {
            match merge(dir, r) {
                Ok(Merge::Clean) => {}
                Ok(Merge::Conflict(files)) => {
                    let (a, b) = counts(dir, r);
                    rep.ahead = a;
                    rep.behind = b;
                    rep.problem = Some(Problem::Conflict(files));
                    return rep;
                }
                Err(e) => {
                    rep.problem = Some(Problem::Error(e));
                    return rep;
                }
            }
        }
        let target = rb.clone().unwrap_or_else(|| local.clone());
        let need = has_head(dir) && (rb.is_none() || counts(dir, &target).0 > 0);
        if need {
            let p = push(dir, &target);
            if !p.ok {
                if attempt == 0 {
                    continue; // the remote moved meanwhile: fetch and merge once more
                }
                rep.problem = Some(Problem::Error(p.why()));
                return rep;
            }
            let _ = git(dir, &["fetch", "-q", "--no-tags", "origin"]);
        }
        let (a, b) = counts(dir, &target);
        rep.ahead = a;
        rep.behind = b;
        let _ = git(dir, &["config", "neil.lastsync", &now.to_string()]);
        return rep;
    }
    rep
}

/// Ends a paused conflict: merges again with `keep` winning the conflicting parts (the
/// other side's whole file stays next to it), unpauses and runs a round.
pub fn resolve(dir: &Path, keep: Keep, now: i64) -> Report {
    let Some(files) = conflict(dir) else {
        return sync(dir, now);
    };
    let _ = git(dir, &["fetch", "-q", "--no-tags", "origin"]);
    let Some(rb) = remote_branch(dir, &branch(dir)) else {
        let _ = std::fs::remove_file(marker(dir));
        return sync(dir, now);
    };
    if keep == Keep::Theirs {
        for f in &files {
            let p = dir.join(f);
            if p.is_file() {
                let _ = std::fs::copy(&p, dir.join(format!("{f}.local")));
            }
        }
    }
    let (x, side) = match keep {
        Keep::Mine => ("ours", "--ours"),
        Keep::Theirs => ("theirs", "--theirs"),
    };
    let r = format!("origin/{rb}");
    let m = git_id(
        dir,
        &[
            "merge",
            "-q",
            "--no-edit",
            "--no-verify",
            "--allow-unrelated-histories",
            "-X",
            x,
            &r,
        ],
    );
    if !m.ok {
        let left = unmerged(dir);
        if left.is_empty() {
            let _ = git(dir, &["merge", "--abort"]);
            return Report::fail(Problem::Error(m.why()));
        }
        // Modify/delete and the like: take the chosen side's file, or its deletion.
        for p in &left {
            if git(dir, &["checkout", side, "--", p]).ok {
                let _ = git(dir, &["add", "--", p]);
            } else {
                let _ = git(dir, &["rm", "-q", "-f", "--", p]);
            }
        }
        if let Err(e) = ok_or(git_id(dir, &["commit", "-q", "--no-edit", "--no-verify"])) {
            let _ = git(dir, &["merge", "--abort"]);
            return Report::fail(Problem::Error(e));
        }
    }
    let _ = std::fs::remove_file(marker(dir));
    sync(dir, now)
}
