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
    crate::sort::by_key(&mut names, |n| (!n.starts_with(prefix), n.to_lowercase()));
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
    crate::sort::by_key(&mut scored, |(sc, i, _)| (std::cmp::Reverse(*sc), *i));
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

/// Open pull requests of one repository listed at once (`gh pr list`).
pub const GH_PR_LIMIT: usize = 30;

/// The open pull requests of `repo` (`owner/name`), newest first: `(number, title)`. Titles
/// are cut to 80 characters so the list fits the probe's output cap. Empty when `gh` fails.
pub fn gh_open_prs(p: &dyn Probe, gh: &Path, repo: &RepoSlug, limit: usize) -> Vec<(u64, String)> {
    let (n, r) = (limit.to_string(), repo.to_string());
    let args = [
        "pr",
        "list",
        "--repo",
        &r,
        "--state",
        "open",
        "--limit",
        &n,
        "--json",
        "number,title",
        "--jq",
        r#".[] | "\(.number)\t\(.title[0:80])""#,
    ];
    match p.run(gh, &args, GH_TIMEOUT) {
        Some((0, out)) => pr_lines(&out),
        _ => vec![],
    }
}

/// The labels of `repo`, sorted case-insensitively and deduplicated. Empty when `gh` fails.
pub fn gh_labels(p: &dyn Probe, gh: &Path, repo: &RepoSlug) -> Vec<String> {
    let r = repo.to_string();
    let args = [
        "label", "list", "--repo", &r, "--limit", "200", "--json", "name", "--jq", ".[].name",
    ];
    let Some((0, out)) = p.run(gh, &args, GH_TIMEOUT) else {
        return vec![];
    };
    let mut v: Vec<String> = (out.lines())
        .map(|l| {
            let t: String = l.chars().filter(|c| !c.is_control()).collect();
            t.trim().to_string()
        })
        .filter(|l| !l.is_empty())
        .collect();
    v.sort_by_key(|l| l.to_lowercase());
    v.dedup();
    v
}

/// The status of PR `number` of `repo` (`gh pr view`, read-only). `None`: gh failed or
/// answered something else. One call, [`GH_TIMEOUT`] at most.
pub fn gh_pr_status(
    p: &dyn Probe,
    gh: &Path,
    repo: &RepoSlug,
    number: u64,
) -> Option<crate::pr_status::PrStatus> {
    use crate::pr_status::{GH_FIELDS, GH_JQ, parse};
    let (n, r) = (number.to_string(), repo.to_string());
    let args = [
        "pr", "view", &n, "--repo", &r, "--json", GH_FIELDS, "--jq", GH_JQ,
    ];
    match p.run(gh, &args, GH_TIMEOUT) {
        Some((0, out)) => parse(&out),
        _ => None,
    }
}

fn pr_lines(out: &str) -> Vec<(u64, String)> {
    let cut = out.len() >= OUTPUT_CAP && !out.ends_with('\n');
    let mut lines: Vec<&str> = out.lines().collect();
    if cut {
        lines.pop();
    }
    (lines.into_iter())
        .filter_map(|l| {
            let (n, t) = l.split_once('\t')?;
            let t: String = t.chars().filter(|c| !c.is_control()).collect();
            Some((n.trim().parse().ok()?, t.trim().to_string()))
        })
        .collect()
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

// ---- a known repository's checkout (cloud sessions start in it) ---------------------------

/// Extra folders under HOME searched for a repository's checkout, besides
/// [`detect::WORK_DIR_NAMES`] (case matters on Linux; `ghq` and Go keep `host/owner/repo`).
const EXTRA_CHECKOUT_DIRS: [&str; 10] = [
    "workspace",
    "Workspace",
    "Projects",
    "Code",
    "Dev",
    "github",
    "GitHub",
    "Documents/GitHub",
    "ghq",
    "go/src",
];
/// Folders below each searched folder (3 reaches `ghq` / Go's `github.com/owner/repo`).
const CHECKOUT_DEPTH: usize = 3;
/// Folders read in all, and the time the search may take.
const CHECKOUT_MAX_DIRS: usize = 4000;
const CHECKOUT_BUDGET: Duration = Duration::from_secs(5);

/// Where [`find_checkout`] looks, in order: `configured` (a profile's `work_dirs`, `~`
/// expanded), then the common checkout folders under `home` that exist, then `home` itself
/// (its direct children only). De-duplicated.
pub fn checkout_search_dirs(p: &dyn Probe, configured: &[String], home: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = configured.iter().map(|d| expand(d, home)).collect();
    for n in detect::WORK_DIR_NAMES
        .iter()
        .chain(EXTRA_CHECKOUT_DIRS.iter())
    {
        let d = home.join(n);
        if p.is_dir(&d) && !out.contains(&d) {
            out.push(d);
        }
    }
    if !out.iter().any(|d| d == home) {
        out.push(home.to_path_buf());
    }
    out
}

/// Whether a remote URL names `slug` on GitHub (ssh, https, an ssh host alias such as
/// `github.com-work`; owner and name compared without case, as GitHub does).
pub fn remote_names(url: &str, slug: &RepoSlug) -> bool {
    let s = url.trim();
    // `git@github.com-work:owner/repo` (an ssh-config alias) → read as github.com.
    let norm = match s.split_once(':') {
        Some((h, rest))
            if !s.contains("://")
                && h.rsplit('@').next().is_some_and(|h| {
                    h.eq_ignore_ascii_case("github.com")
                        || h.to_ascii_lowercase().starts_with("github.com-")
                }) =>
        {
            format!("git@github.com:{}", rest.trim_start_matches('/'))
        }
        _ => s.to_string(),
    };
    detect::github_slug(&norm).is_some_and(|f| f.as_str().eq_ignore_ascii_case(slug.as_str()))
}

/// The checkout of `slug` under `dirs` (see [`checkout_search_dirs`]): a git repository, up
/// to [`CHECKOUT_DEPTH`] folders down (`home`: 1), any of whose remotes names `slug`.
/// Folders named like the repository are tried first. `None` when not found in time.
pub fn find_checkout(
    p: &dyn Probe,
    slug: &RepoSlug,
    dirs: &[PathBuf],
    home: Option<&Path>,
) -> Option<PathBuf> {
    let deadline = Instant::now() + CHECKOUT_BUDGET;
    let git = p.which("git")?;
    let name = slug.as_str().rsplit('/').next().unwrap_or_default();
    let mut repos: Vec<PathBuf> = Vec::new();
    let mut reads = 0usize;
    for root in dirs {
        let depth = if Some(root.as_path()) == home {
            1
        } else {
            CHECKOUT_DEPTH
        };
        if detect::is_repo(p, root) {
            repos.push(root.clone());
            continue;
        }
        let mut level = vec![root.clone()];
        for _ in 0..depth {
            let mut next = Vec::new();
            for d in level {
                if Instant::now() >= deadline || reads >= CHECKOUT_MAX_DIRS {
                    break;
                }
                reads += 1;
                for n in p.read_dir_names(&d, CHECKOUT_MAX_DIRS) {
                    if n.starts_with('.') || n == "node_modules" || n == "target" {
                        continue;
                    }
                    let c = d.join(&n);
                    if detect::is_repo(p, &c) {
                        if !repos.contains(&c) {
                            repos.push(c);
                        }
                    } else if p.is_dir(&c) {
                        next.push(c);
                    }
                }
            }
            level = next;
        }
    }
    // Likely matches first: the folder is named like the repository.
    crate::sort::by_key(&mut repos, |r| {
        !r.file_name()
            .is_some_and(|f| f.to_string_lossy().eq_ignore_ascii_case(name))
    });
    for r in repos {
        let left = deadline.checked_duration_since(Instant::now())?;
        let ds = r.to_string_lossy();
        let args = ["-C", &ds, "config", "--get-regexp", r"^remote\..*\.url$"];
        if let Some((0, out)) = p.run(&git, &args, left.min(Duration::from_millis(500)))
            && out
                .lines()
                .filter_map(|l| l.split_once(' ').map(|(_, u)| u))
                .any(|u| remote_names(u, slug))
        {
            return Some(r);
        }
    }
    None
}

#[cfg(test)]
mod checkout_tests {
    use super::*;
    use crate::onboard::SystemProbe;

    fn slug(s: &str) -> RepoSlug {
        s.parse().unwrap()
    }

    #[test]
    fn remote_forms() {
        let s = slug("Owner/Repo");
        for u in [
            "git@github.com:owner/repo.git",
            "git@github.com:Owner/Repo",
            "https://github.com/owner/repo.git",
            "https://user@github.com/OWNER/repo/",
            "ssh://git@github.com/owner/repo.git",
            "git@github.com-work:owner/repo.git",
        ] {
            assert!(remote_names(u, &s), "{u}");
        }
        for u in [
            "git@gitlab.com:owner/repo.git",
            "https://github.com/owner/repo2.git",
            "git@example.com:owner/repo.git",
        ] {
            assert!(!remote_names(u, &s), "{u}");
        }
    }

    fn git_repo(dir: &Path, remotes: &[(&str, &str)]) {
        std::fs::create_dir_all(dir).unwrap();
        let ok = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        for (n, u) in remotes {
            std::process::Command::new("git")
                .args(["remote", "add", n, u])
                .current_dir(dir)
                .status()
                .unwrap();
        }
    }

    #[test]
    fn finds_deep_case_insensitive_and_non_origin_checkouts() {
        if SystemProbe.which("git").is_none() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        // ghq layout, three levels down, ssh remote in another case.
        git_repo(
            &h.join("ghq/github.com/acme/api"),
            &[("origin", "git@github.com:ACME/API.git")],
        );
        // A fork: the picked repository is `upstream`, the folder named differently.
        git_repo(
            &h.join("Projects/my-web"),
            &[
                ("origin", "https://github.com/me/web.git"),
                ("upstream", "https://github.com/acme/web.git"),
            ],
        );
        // A clone directly under HOME.
        git_repo(
            &h.join("tool"),
            &[("origin", "https://github.com/acme/tool")],
        );
        let dirs = checkout_search_dirs(&SystemProbe, &[], h);
        let f = |s| find_checkout(&SystemProbe, &slug(s), &dirs, Some(h));
        assert_eq!(f("acme/api"), Some(h.join("ghq/github.com/acme/api")));
        assert_eq!(f("acme/web"), Some(h.join("Projects/my-web")));
        assert_eq!(f("acme/tool"), Some(h.join("tool")));
        assert_eq!(f("acme/missing"), None);
    }

    #[test]
    fn configured_dirs_come_first_then_defaults() {
        let home = tempfile::tempdir().unwrap();
        let h = home.path();
        std::fs::create_dir(h.join("code")).unwrap();
        let d = checkout_search_dirs(&SystemProbe, &["~/work-here".into()], h);
        assert_eq!(
            d,
            vec![h.join("work-here"), h.join("code"), h.to_path_buf()]
        );
    }
}
