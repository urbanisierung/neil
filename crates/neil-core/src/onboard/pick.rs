//! Helpers for picking folders and repositories without typing them in full: folder
//! completion, fuzzy ranking, and repository search over local checkouts and `gh`.
//!
//! Read-only like the rest of detection: everything touches the machine through [`Probe`].
//! The functions are synchronous; callers run them on a blocking thread.

use super::{
    detect::{self, LocalRepo},
    probe::{OUTPUT_CAP, Probe},
};
use crate::ids::RepoSlug;
use std::{
    path::{Path, PathBuf},
    str::FromStr,
    sync::Mutex,
    time::{Duration, Instant},
};

/// Completions shown under a folder box.
pub const MAX_COMPLETIONS: usize = 6;
/// Entries read from one folder while completing.
const COMPLETE_READ: usize = 2000;
/// `gh repo list` size.
pub const GH_LIST_LIMIT: usize = 100;
/// Results of one `gh search repos`.
pub const GH_SEARCH_LIMIT: usize = 10;
/// Budget for one `gh` call.
pub const GH_TIMEOUT: Duration = Duration::from_secs(8);

/// Folders whose name starts with what was typed after the last `/`. `~` stands for `home`
/// and is kept in the result; text without a `/` completes in the home folder. Hidden
/// folders only when the typed part starts with `.`. Each result ends with `/`.
pub fn complete_dir(p: &dyn Probe, typed: &str, home: &Path, max: usize) -> Vec<String> {
    let t = typed.trim_start();
    if t.is_empty() {
        return vec![];
    }
    let (shown_parent, prefix) = match t.rfind('/') {
        Some(i) => (&t[..=i], &t[i + 1..]),
        None if t == "~" => ("~/", ""),
        None => ("~/", t),
    };
    let parent = expand(shown_parent, home);
    if !p.is_dir(&parent) {
        return vec![];
    }
    let want = prefix.to_lowercase();
    let mut names: Vec<String> = p
        .read_dir_names(&parent, COMPLETE_READ)
        .into_iter()
        .filter(|n| prefix.starts_with('.') || !n.starts_with('.'))
        .filter(|n| n.to_lowercase().starts_with(&want))
        .filter(|n| p.is_dir(&parent.join(n)))
        .collect();
    // Exact-case matches first, then alphabetical without case.
    names.sort_by_key(|n| (!n.starts_with(prefix), n.to_lowercase()));
    names
        .into_iter()
        .take(max)
        .map(|n| format!("{shown_parent}{n}/"))
        .collect()
}

/// `~` and `~/x` under `home`; anything else as given.
pub fn expand(s: &str, home: &Path) -> PathBuf {
    if s == "~" {
        return home.to_path_buf();
    }
    match s.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(s),
    }
}

/// `~/x` for a path under `home`.
pub fn tilde(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// Fuzzy match score of `needle` in `hay` (higher is better), `None` when the letters of
/// `needle` do not all appear in order. Case is ignored. An empty needle matches with 0.
pub fn fuzzy_score(needle: &str, hay: &str) -> Option<i64> {
    let n: Vec<char> = needle
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if n.is_empty() {
        return Some(0);
    }
    let h: Vec<char> = hay.to_lowercase().chars().collect();
    let mut score = 0i64;
    let mut hi = 0usize;
    let mut prev: Option<usize> = None;
    for c in &n {
        let at = (hi..h.len()).find(|&i| h[i] == *c)?;
        let boundary = at == 0 || matches!(h[at - 1], '/' | '-' | '_' | '.' | ' ');
        score += 1;
        if boundary {
            score += 8;
        }
        match prev {
            Some(p) if p + 1 == at => score += 5,
            Some(p) => score -= i64::try_from(at - p - 1).unwrap_or(i64::MAX).min(5),
            None => score -= i64::try_from(at).unwrap_or(i64::MAX).min(10),
        }
        prev = Some(at);
        hi = at + 1;
    }
    let needle_s: String = n.iter().collect();
    let hay_s: String = h.iter().collect();
    if hay_s.contains(&needle_s) {
        score += 20;
        // The repository name (after the owner) is what people type most.
        if hay_s
            .rsplit('/')
            .next()
            .is_some_and(|name| name.starts_with(&needle_s))
        {
            score += 15;
        }
    }
    Some(score)
}

/// `items` matching `needle`, best first; ties keep their order.
pub fn fuzzy_filter<S: AsRef<str>>(needle: &str, items: impl IntoIterator<Item = S>) -> Vec<S> {
    let mut scored: Vec<(i64, usize, S)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| fuzzy_score(needle, s.as_ref()).map(|sc| (sc, i, s)))
        .collect();
    scored.sort_by_key(|(sc, i, _)| (std::cmp::Reverse(*sc), *i));
    scored.into_iter().map(|(_, _, s)| s).collect()
}

/// Repository slugs, one per line. A line cut off by the output cap is dropped.
fn slugs(out: &str) -> Vec<RepoSlug> {
    let cut = out.len() >= OUTPUT_CAP && !out.ends_with('\n');
    let mut lines: Vec<&str> = out.lines().collect();
    if cut {
        lines.pop();
    }
    let mut v: Vec<RepoSlug> = Vec::new();
    for l in lines {
        if let Ok(s) = RepoSlug::from_str(l.trim())
            && !v.contains(&s)
        {
            v.push(s);
        }
    }
    v
}

/// The logged-in user's GitHub repositories (`gh repo list`), most recently pushed first.
pub fn gh_repo_list(p: &dyn Probe, gh: &Path, limit: usize) -> Vec<RepoSlug> {
    let n = limit.to_string();
    let args = [
        "repo",
        "list",
        "--limit",
        &n,
        "--json",
        "nameWithOwner",
        "--jq",
        ".[].nameWithOwner",
    ];
    match p.run(gh, &args, GH_TIMEOUT) {
        Some((0, out)) => slugs(&out),
        _ => vec![],
    }
}

/// GitHub repositories matching `query` (`gh search repos`).
pub fn gh_search(p: &dyn Probe, gh: &Path, query: &str, limit: usize) -> Vec<RepoSlug> {
    let q = query.trim();
    if q.is_empty() || q.starts_with('-') {
        return vec![];
    }
    let n = limit.to_string();
    let args = [
        "search",
        "repos",
        q,
        "--limit",
        &n,
        "--json",
        "fullName",
        "--jq",
        ".[].fullName",
    ];
    match p.run(gh, &args, GH_TIMEOUT) {
        Some((0, out)) => slugs(&out),
        _ => vec![],
    }
}

/// GitHub checkouts under `dirs` (depth ≤ 2), most recently changed first.
pub fn local_repos(p: &dyn Probe, dirs: &[PathBuf], limits: &detect::Limits) -> Vec<LocalRepo> {
    let deadline = Instant::now() + limits.total;
    let mut all: Vec<PathBuf> = Vec::new();
    for d in dirs {
        if detect::is_repo(p, d) {
            all.push(d.clone());
            continue;
        }
        for r in detect::repo_dirs(p, d, limits.max_repo_dirs, deadline) {
            if !all.contains(&r) {
                all.push(r);
            }
        }
    }
    detect::repos(p, &all, limits, deadline).1
}

/// Folders the repository search looks in: `configured` (a profile's `work_dirs`, `~`
/// expanded) when there are any, else the common checkout folders under `home` that exist.
pub fn search_dirs(p: &dyn Probe, configured: &[String], home: &Path) -> Vec<PathBuf> {
    let dirs: Vec<PathBuf> = configured.iter().map(|d| expand(d, home)).collect();
    if !dirs.is_empty() {
        return dirs;
    }
    detect::WORK_DIR_NAMES
        .iter()
        .map(|n| home.join(n))
        .filter(|d| p.is_dir(d))
        .collect()
}

/// Where a found repository came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Local,
    GitHub,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::GitHub => "GitHub",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub slug: RepoSlug,
    pub source: Source,
    /// The local checkout, for a local result.
    pub path: Option<PathBuf>,
}

/// Repository search for the new-session picker: local checkouts under the work folders
/// (scanned once, then filtered) plus `gh search repos` when `gh` is logged in.
pub struct RepoFinder {
    probe: Box<dyn Probe>,
    dirs: Vec<PathBuf>,
    gh: Option<PathBuf>,
    limits: detect::Limits,
    local: Mutex<Option<Vec<LocalRepo>>>,
}

impl RepoFinder {
    pub fn new(probe: Box<dyn Probe>, dirs: Vec<PathBuf>, gh: Option<PathBuf>) -> Self {
        Self {
            probe,
            dirs,
            gh,
            limits: detect::Limits {
                total: Duration::from_secs(3),
                ..detect::Limits::default()
            },
            local: Mutex::new(None),
        }
    }

    /// Local checkouts (scanned on first use).
    pub fn local(&self) -> Vec<LocalRepo> {
        let mut g = self.local.lock().unwrap_or_else(|e| e.into_inner());
        if g.is_none() {
            *g = Some(local_repos(self.probe.as_ref(), &self.dirs, &self.limits));
        }
        g.clone().unwrap_or_default()
    }

    /// Repositories matching `query`: local ones (by slug or folder name) first, then
    /// GitHub ones not already listed. At most `max`.
    pub fn search(&self, query: &str, max: usize) -> Vec<Found> {
        let q = query.trim();
        if q.is_empty() {
            return vec![];
        }
        let local = self.local();
        let keyed: Vec<(String, &LocalRepo)> = local
            .iter()
            .map(|r| {
                let folder = r
                    .path
                    .file_name()
                    .map(|f| f.to_string_lossy().into_owned())
                    .unwrap_or_default();
                (format!("{} {folder}", r.slug), r)
            })
            .collect();
        let order = fuzzy_filter(q, keyed.iter().map(|(k, _)| k.as_str()));
        let mut out: Vec<Found> = order
            .into_iter()
            .filter_map(|k| keyed.iter().find(|(kk, _)| kk == k))
            .map(|(_, r)| Found {
                slug: r.slug.clone(),
                source: Source::Local,
                path: Some(r.path.clone()),
            })
            .collect();
        if let Some(gh) = &self.gh {
            for slug in gh_search(self.probe.as_ref(), gh, q, GH_SEARCH_LIMIT) {
                if !out.iter().any(|f| f.slug == slug) {
                    out.push(Found {
                        slug,
                        source: Source::GitHub,
                        path: None,
                    });
                }
            }
        }
        out.truncate(max);
        out
    }
}

impl std::fmt::Debug for RepoFinder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RepoFinder")
            .field("dirs", &self.dirs)
            .field("gh", &self.gh)
            .finish_non_exhaustive()
    }
}
