//! Read-only detection of the user's machine (spec §6, decision D9).
//!
//! Everything goes through [`Probe`]. A probe that fails or times out yields "unknown", never
//! an error. The API is synchronous; callers run it on a blocking thread.

use super::probe::Probe;
use crate::{
    config::{Config, DEFAULT_PROFILE, PROFILE_ENV, profile::INHERITED_ENV},
    ids::RepoSlug,
};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    str::FromStr,
    time::{Duration, Instant},
};

/// Folder names (under home) that commonly hold checkouts.
pub const WORK_DIR_NAMES: [&str; 8] = [
    "src",
    "code",
    "projects",
    "dev",
    "work",
    "repos",
    "git",
    "Developer",
];
const GIT_WORKERS: usize = 8;

/// Which optional features this build has; the detector cannot see cargo features itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct BuildFeatures {
    pub keychain: bool,
    pub os_notify: bool,
    pub gui: bool,
}

/// Time and size budgets.
#[derive(Clone, Debug)]
pub struct Limits {
    /// Per probe: 3 s. `gh auth status` goes over the network and a cold `claude` (node)
    /// start often takes over a second. Detection always runs off the UI thread.
    pub per_probe: Duration,
    /// For the whole `detect` call: 6 s.
    pub total: Duration,
    /// Folders read when looking for repositories (spec: 200).
    pub max_repo_dirs: usize,
    /// Repository slugs returned.
    pub max_repos: usize,
    pub features: BuildFeatures,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            per_probe: Duration::from_secs(3),
            total: Duration::from_secs(6),
            max_repo_dirs: 200,
            max_repos: 50,
            features: BuildFeatures::default(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Claude {
    Found {
        path: PathBuf,
        /// `None` when `--version` did not answer in time.
        version: Option<String>,
        /// True when plain `claude` on `PATH` resolves to it (so `claude_bin` need not be set).
        on_path: bool,
    },
    Missing {
        searched: Vec<PathBuf>,
        /// A near miss of a configured path (edit distance <= 2).
        did_you_mean: Option<PathBuf>,
    },
    /// Not checked yet or the check timed out.
    #[default]
    Unknown,
}

/// Whether Claude Code is signed in: `claude auth status` decides (macOS keeps the login in
/// the Keychain, with no file). When it gives no usable answer, a login file is a hint only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Login {
    Present,
    /// `claude auth status` said not signed in.
    Absent,
    /// No answer and no login file: the credential may still live in a keychain.
    #[default]
    Unknown,
}

/// How long `claude auth status` may take.
pub const AUTH_TIMEOUT: Duration = Duration::from_secs(5);

/// `claude auth status --json` (exit 0 signed in, 1 not; the JSON says the same):
/// `Some(loggedIn)`, or `None` when the output is not its JSON (an old claude without the
/// command, an error).
pub fn parse_auth_status(out: &str) -> Option<bool> {
    let start = out.find('{')?;
    let v: serde_json::Value = serde_json::from_str(out[start..].trim()).ok()?;
    v.get("loggedIn")?.as_bool()
}

/// Whether the `claude` at `bin` is signed in: `claude auth status --json` run with `env`
/// (a session's whole environment, see [`super::ClaudeRun`]; Neil's own when `None`) in
/// `cwd`; without a usable answer in `timeout`, a `.credentials.json` in `config_dir` means
/// present, else unknown.
pub fn claude_login(
    p: &dyn Probe,
    bin: &Path,
    env: Option<&[(String, String)]>,
    cwd: Option<&Path>,
    config_dir: &Path,
    timeout: Duration,
) -> Login {
    let answer = if timeout.is_zero() {
        None
    } else {
        p.run_with(bin, &["auth", "status", "--json"], env, cwd, timeout)
            .and_then(|(_, out)| parse_auth_status(&out))
    };
    match answer {
        Some(true) => Login::Present,
        Some(false) => Login::Absent,
        None if p.is_file(&config_dir.join(".credentials.json")) => Login::Present,
        None => Login::Unknown,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Gh {
    Missing,
    NotLoggedIn,
    Ready,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub enum Availability {
    Available,
    Unavailable,
    #[default]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirHit {
    pub path: PathBuf,
    /// Git repositories found within depth 2.
    pub repos: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LayerHit {
    pub path: PathBuf,
    pub exists: bool,
    /// `./neil.toml` may only narrow, never widen.
    pub restricted: bool,
}

/// A git checkout with a GitHub `origin`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LocalRepo {
    pub slug: RepoSlug,
    pub path: PathBuf,
}

/// Repository folders the "Recent repositories" group of the folder step shows.
pub const RECENT_DIRS: usize = 8;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Detected {
    pub claude: Claude,
    pub login: Login,
    /// Suffixes of `~/.claude-<name>` folders that hold a credentials file.
    pub extra_logins: Vec<String>,
    pub cloud_env_id: Option<String>,
    /// Ranked, most repositories first.
    pub work_dirs: Vec<DirHit>,
    pub repos: Vec<RepoSlug>,
    /// Where each of `repos` was found (same order; first checkout per slug).
    pub local_repos: Vec<LocalRepo>,
    /// Git checkouts under the work folders, most recently changed first (at most
    /// [`RECENT_DIRS`]): offered as work folders of their own.
    pub recent_dirs: Vec<PathBuf>,
    pub git: Option<PathBuf>,
    pub gh: Gh,
    pub keychain: Availability,
    pub notify: Availability,
    pub narro: Option<PathBuf>,
    /// The opencode program (`global.opencode_bin`: a path, or a name on `PATH`). Optional.
    pub opencode: Option<PathBuf>,
    /// A graphical session is available and this build has the GUI.
    pub display: bool,
    pub tty: bool,
    pub existing_layers: Vec<LayerHit>,
}

impl Detected {
    /// Test and screenshot fixture: everything found on a typical developer laptop.
    pub fn fixture_all_found() -> Self {
        let slugs = ["acme/api", "acme/web", "acme/infra"];
        Self {
            claude: Claude::Found {
                path: "/usr/local/bin/claude".into(),
                version: Some("2.4.1".into()),
                on_path: true,
            },
            login: Login::Present,
            extra_logins: vec![],
            cloud_env_id: None,
            work_dirs: vec![
                DirHit {
                    path: "~/src".into(),
                    repos: 14,
                },
                DirHit {
                    path: "~/Developer".into(),
                    repos: 2,
                },
            ],
            repos: slugs
                .iter()
                .filter_map(|s| RepoSlug::from_str(s).ok())
                .collect(),
            local_repos: slugs
                .iter()
                .filter_map(|s| RepoSlug::from_str(s).ok())
                .map(|slug| LocalRepo {
                    path: PathBuf::from("~/src")
                        .join(slug.as_str().split('/').nth(1).unwrap_or("")),
                    slug,
                })
                .collect(),
            recent_dirs: vec!["~/src/api".into(), "~/src/web".into()],
            git: Some("/usr/bin/git".into()),
            gh: Gh::Ready,
            keychain: Availability::Available,
            notify: Availability::Available,
            narro: None,
            opencode: None,
            display: true,
            tty: true,
            existing_layers: vec![LayerHit {
                path: "~/.config/neil/neil.toml".into(),
                exists: false,
                restricted: false,
            }],
        }
    }

    /// Test and screenshot fixture: like [`Self::fixture_all_found`] but Claude Code is not
    /// installed anywhere Neil looks.
    pub fn fixture_claude_missing() -> Self {
        Self {
            claude: Claude::Missing {
                searched: [
                    "~/.claude/local/claude",
                    "~/.local/bin/claude",
                    "/opt/homebrew/bin/claude",
                    "/usr/local/bin/claude",
                ]
                .iter()
                .map(PathBuf::from)
                .collect(),
                did_you_mean: None,
            },
            login: Login::Unknown,
            ..Self::fixture_all_found()
        }
    }
}

/// Detect everything for the active profile (`NEIL_PROFILE`, `global.default_profile`, …).
/// Never fails; never writes. `cwd` is the process working directory.
pub fn detect(p: &dyn Probe, cfg: &Config, home: &Path, cwd: &Path, limits: Limits) -> Detected {
    detect_profile(p, cfg, None, home, cwd, limits)
}

/// [`detect`] for profile `profile` (`--profile`; `None`: the active one). Claude is probed
/// as that profile's sessions run it: its `claude_bin` and `opencode_bin`, and the session
/// environment (its `CLAUDE_CONFIG_DIR` / `HOME`, not Neil's own) for the login.
pub fn detect_profile(
    p: &dyn Probe,
    cfg: &Config,
    profile: Option<&str>,
    home: &Path,
    cwd: &Path,
    limits: Limits,
) -> Detected {
    let deadline = Instant::now() + limits.total;
    let l = &limits;
    let name = crate::config::active_profile_name(cfg, profile, p.env(PROFILE_ENV).as_deref())
        .unwrap_or_else(|_| DEFAULT_PROFILE.to_string());
    let inherited = INHERITED_ENV
        .iter()
        .chain(&["LC_ALL", "LC_CTYPE"])
        .filter_map(|k| Some((k.to_string(), p.env(k)?)));
    let cr = super::claude_run(cfg, &name, home, inherited);
    let cr = &cr;
    let oc_bin = crate::config::profile(cfg, &name)
        .map(|pr| pr.opencode_bin(cfg).to_string())
        .unwrap_or_else(|| cfg.global.opencode_bin.clone());
    std::thread::scope(|s| {
        // `--version` and `auth status` run side by side: each may take a cold node start.
        let login = s.spawn(|| match locate_claude(p, &cr.bin, home) {
            Ok((bin, _)) => {
                let left = deadline.saturating_duration_since(Instant::now());
                let cwd = cr.work_dirs.first().map(PathBuf::as_path);
                let t = left.min(AUTH_TIMEOUT);
                claude_login(p, &bin, Some(&cr.env), cwd, &cr.config_dir, t)
            }
            Err(_) => claude_login(p, Path::new(""), None, None, &cr.config_dir, Duration::ZERO),
        });
        let claude = s.spawn(|| {
            let claude = claude_until(p, &cr.bin, home, l, deadline);
            (
                claude,
                extra_logins(p, home),
                p.env("CLAUDE_CODE_REMOTE_ENVIRONMENT_ID"),
            )
        });
        let dirs = s.spawn(|| {
            let (work_dirs, dirs) = work_dirs(p, home, cwd, l, deadline);
            let (recent, local) = repos(p, &dirs, l, deadline);
            (work_dirs, recent, local)
        });
        let misc = s.spawn(|| {
            let gh = match p.which("gh") {
                None => Gh::Missing,
                Some(gh) => match run(p, &gh, &["auth", "status"], l, deadline) {
                    Some((0, _)) => Gh::Ready,
                    Some(_) => Gh::NotLoggedIn,
                    None => Gh::Unknown,
                },
            };
            let oc = &oc_bin;
            let oc_path = expand_home(oc, home);
            let opencode = if oc_path.is_absolute() {
                p.is_file(&oc_path).then_some(oc_path)
            } else {
                find_program(p, oc, home).ok().map(|(path, _)| path)
            };
            (p.which("git"), gh, p.which("narro"), opencode)
        });
        let (claude, extra_logins, cloud_env_id) = claude.join().unwrap_or_default();
        let login = login.join().unwrap_or_default();
        let (work_dirs, recent_dirs, local_repos) = dirs.join().unwrap_or_default();
        let repos = local_repos.iter().map(|r| r.slug.clone()).collect();
        let (git, gh, narro, opencode) = misc.join().unwrap_or_default();
        let avail = |on: bool| {
            if on {
                Availability::Available
            } else {
                Availability::Unavailable
            }
        };
        Detected {
            claude,
            login,
            extra_logins,
            cloud_env_id,
            work_dirs,
            repos,
            local_repos,
            recent_dirs,
            git,
            gh,
            keychain: avail(l.features.keychain),
            notify: avail(l.features.os_notify),
            narro,
            opencode,
            display: l.features.gui
                && (!cfg!(target_os = "linux")
                    || p.env("DISPLAY").is_some()
                    || p.env("WAYLAND_DISPLAY").is_some()),
            tty: p.is_tty(),
            existing_layers: layers(p, home, cwd),
        }
    })
}

/// Find the Claude binary alone (for the 5 s re-check on the setup screen).
/// `configured` is `global.claude_bin`.
pub fn detect_claude(p: &dyn Probe, configured: &str, home: &Path, limits: &Limits) -> Claude {
    claude_until(p, configured, home, limits, Instant::now() + limits.total)
}

/// Run a command with the smaller of the per-probe timeout and the time left.
pub(crate) fn run(
    p: &dyn Probe,
    bin: &Path,
    args: &[&str],
    l: &Limits,
    deadline: Instant,
) -> Option<(i32, String)> {
    let left = deadline.checked_duration_since(Instant::now())?;
    if left.is_zero() {
        return None;
    }
    p.run(bin, args, left.min(l.per_probe))
}

fn claude_until(
    p: &dyn Probe,
    configured: &str,
    home: &Path,
    l: &Limits,
    deadline: Instant,
) -> Claude {
    match locate_claude(p, configured, home) {
        Ok((path, on_path)) => {
            let version = run(p, &path, &["--version"], l, deadline)
                .filter(|(code, _)| *code == 0)
                .and_then(|(_, out)| parse_version(&out));
            Claude::Found {
                path,
                version,
                on_path,
            }
        }
        Err(missing) => missing,
    }
}

/// Where `configured` (`claude_bin`: empty / `claude`, another name, or a path) is, and
/// whether plain `claude` on `PATH` is it; `Err` is the [`Claude::Missing`] to report.
pub(crate) fn locate_claude(
    p: &dyn Probe,
    configured: &str,
    home: &Path,
) -> Result<(PathBuf, bool), Claude> {
    let configured = configured.trim();
    if !configured.is_empty() && configured != "claude" {
        let expanded = expand_home(configured, home);
        if configured.contains(['/', '\\']) {
            if p.is_file(&expanded) {
                return Ok((expanded, false));
            }
            return Err(Claude::Missing {
                did_you_mean: did_you_mean(p, &expanded),
                searched: vec![expanded],
            });
        }
        return match find_program(p, configured, home) {
            Ok((path, _)) => Ok((path, false)),
            Err(_) => Err(Claude::Missing {
                searched: vec![PathBuf::from(configured)],
                did_you_mean: None,
            }),
        };
    }
    find_program(p, "claude", home).map_err(|searched| Claude::Missing {
        searched,
        did_you_mean: None,
    })
}

/// `name` on `PATH` (`Ok((path, true))`), else in the folders a session's spawn also
/// searches ([`crate::local::fallback_bin_dirs`]); `Err` lists the candidates tried.
pub(crate) fn find_program(
    p: &dyn Probe,
    name: &str,
    home: &Path,
) -> Result<(PathBuf, bool), Vec<PathBuf>> {
    if let Some(path) = p.which(name) {
        return Ok((path, true));
    }
    let dirs =
        crate::local::fallback_bin_dirs(Some(home), &|k| p.env(k), &|d| p.read_dir_names(d, 200));
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd"]
    } else {
        &[""]
    };
    let searched: Vec<PathBuf> = dirs
        .iter()
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .collect();
    match searched.iter().find(|c| p.is_file(c)) {
        Some(hit) => Ok((hit.clone(), false)),
        None => Err(searched),
    }
}

fn expand_home(s: &str, home: &Path) -> PathBuf {
    match s.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(s),
    }
}

/// First dotted-number token of `--version` output ("2.4.1 (Claude Code)" -> "2.4.1").
fn parse_version(out: &str) -> Option<String> {
    out.split_whitespace()
        .map(|t| t.trim_start_matches('v'))
        .find(|t| t.starts_with(|c: char| c.is_ascii_digit()) && t.contains('.'))
        .map(str::to_string)
}

fn did_you_mean(p: &dyn Probe, wanted: &Path) -> Option<PathBuf> {
    let dir = wanted.parent()?;
    let name = wanted.file_name()?.to_str()?;
    p.read_dir_names(dir, 500)
        .into_iter()
        .filter(|n| n != name)
        .map(|n| (edit_distance(name, &n), n))
        .filter(|(d, _)| *d <= 2)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| dir.join(n))
        .filter(|c| p.is_file(c))
}

fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i];
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            cur.push(sub.min(prev[j] + 1).min(cur[j - 1] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

fn extra_logins(p: &dyn Probe, home: &Path) -> Vec<String> {
    let mut v: Vec<String> = p
        .read_dir_names(home, 1000)
        .into_iter()
        .filter_map(|n| n.strip_prefix(".claude-").map(str::to_string))
        .filter(|suffix| !suffix.is_empty())
        .filter(|suffix| {
            // `.credentials.json` (Linux, Windows) or `.claude.json` (written by any use of
            // the folder; on macOS the login itself is in the Keychain).
            let dir = home.join(format!(".claude-{suffix}"));
            p.is_file(&dir.join(".credentials.json")) || p.is_file(&dir.join(".claude.json"))
        })
        .collect();
    v.sort();
    v
}

fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_none_or(|n| n.starts_with('.'))
}

pub(crate) fn is_repo(p: &dyn Probe, dir: &Path) -> bool {
    let g = dir.join(".git");
    p.is_dir(&g) || p.is_file(&g)
}

/// Git repositories under `root` at depth <= 2, reading at most `cap` folders.
pub(crate) fn repo_dirs(p: &dyn Probe, root: &Path, cap: usize, deadline: Instant) -> Vec<PathBuf> {
    let mut reads = 0usize;
    let mut out = Vec::new();
    reads += 1;
    for n in p.read_dir_names(root, cap) {
        if Instant::now() >= deadline {
            break;
        }
        if n.starts_with('.') {
            continue;
        }
        let child = root.join(&n);
        if is_repo(p, &child) {
            out.push(child);
        } else if reads < cap && p.is_dir(&child) {
            reads += 1;
            for n2 in p.read_dir_names(&child, cap) {
                if Instant::now() >= deadline {
                    break;
                }
                let grand = child.join(&n2);
                if !n2.starts_with('.') && is_repo(p, &grand) {
                    out.push(grand);
                }
            }
        }
    }
    out
}

/// Ranked work folders plus the repository folders found in each (computed once).
pub(crate) fn work_dirs(
    p: &dyn Probe,
    home: &Path,
    cwd: &Path,
    l: &Limits,
    deadline: Instant,
) -> (Vec<DirHit>, Vec<PathBuf>) {
    let mut cands: Vec<PathBuf> = Vec::new();
    if let Some(parent) = cwd_repo_parent(p, home, cwd) {
        cands.push(parent);
    }
    cands.extend(WORK_DIR_NAMES.iter().map(|n| home.join(n)));
    let mut hits: Vec<(DirHit, Vec<PathBuf>)> = Vec::new();
    for c in cands {
        if Instant::now() >= deadline {
            break;
        }
        if c == home || is_hidden(&c) || !p.is_dir(&c) || hits.iter().any(|h| h.0.path == c) {
            continue;
        }
        let found = repo_dirs(p, &c, l.max_repo_dirs, deadline);
        hits.push((
            DirHit {
                path: c,
                repos: found.len(),
            },
            found,
        ));
    }
    hits.sort_by_key(|h| std::cmp::Reverse(h.0.repos));
    let mut all: Vec<PathBuf> = Vec::new();
    let mut dirs = Vec::new();
    for (hit, found) in hits {
        for r in found {
            if !all.contains(&r) {
                all.push(r);
            }
        }
        dirs.push(hit);
    }
    (dirs, all)
}

/// Parent of the repository containing `cwd`. The search never reaches `home` or above it:
/// a repository at `$HOME` (or higher) yields nothing.
fn cwd_repo_parent(p: &dyn Probe, home: &Path, cwd: &Path) -> Option<PathBuf> {
    for a in cwd.ancestors() {
        if a == home || home.starts_with(a) {
            return None;
        }
        if is_repo(p, a) {
            let parent = a.parent()?;
            if parent == home || home.starts_with(parent) {
                return None;
            }
            return Some(parent.to_path_buf());
        }
    }
    None
}

/// Most recently changed repository folders (at most [`RECENT_DIRS`]) and the GitHub
/// checkouts among `all`, de-duplicated by slug, most recently changed first.
pub(crate) fn repos(
    p: &dyn Probe,
    all: &[PathBuf],
    l: &Limits,
    deadline: Instant,
) -> (Vec<PathBuf>, Vec<LocalRepo>) {
    let mut all: Vec<PathBuf> = all.to_vec();
    all.truncate(l.max_repo_dirs);
    // Most recently changed first; unknown times last.
    let mut keyed: Vec<_> = all
        .into_iter()
        .map(|d| (p.modified(&d.join(".git")), d))
        .collect();
    keyed.sort_by_key(|k| std::cmp::Reverse(k.0));
    let dirs: Vec<PathBuf> = keyed.into_iter().map(|(_, d)| d).collect();
    let recent = dirs.iter().take(RECENT_DIRS).cloned().collect();
    let Some(git) = p.which("git") else {
        return (recent, Vec::new());
    };
    let chunk = dirs.len().div_ceil(GIT_WORKERS).max(1);
    let urls: Vec<Option<LocalRepo>> = std::thread::scope(|s| {
        let handles: Vec<_> = dirs
            .chunks(chunk)
            .map(|c| {
                let git = &git;
                s.spawn(move || {
                    c.iter()
                        .map(|d| {
                            let ds = d.to_string_lossy();
                            run(
                                p,
                                git,
                                &["-C", &ds, "remote", "get-url", "origin"],
                                l,
                                deadline,
                            )
                            .filter(|(code, _)| *code == 0)
                            .and_then(|(_, out)| github_slug(&out))
                            .map(|slug| LocalRepo {
                                slug,
                                path: d.clone(),
                            })
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|h| h.join().unwrap_or_default())
            .collect()
    });
    let mut out: Vec<LocalRepo> = Vec::new();
    for r in urls.into_iter().flatten() {
        if !out.iter().any(|o| o.slug == r.slug) {
            out.push(r);
        }
        if out.len() >= l.max_repos {
            break;
        }
    }
    (recent, out)
}

/// `owner/name` of a GitHub remote URL (ssh or https); `None` for any other host.
pub(crate) fn github_slug(url: &str) -> Option<RepoSlug> {
    let s = url.trim();
    let rest = if let Some(r) = s.strip_prefix("git@github.com:") {
        r
    } else {
        let after = s.split_once("://")?.1;
        let (host, path) = after.split_once('/')?;
        let host = host.rsplit('@').next()?;
        let host = host.split_once(':').map_or(host, |(h, _)| h);
        if !host.eq_ignore_ascii_case("github.com") {
            return None;
        }
        path
    };
    let rest = rest.trim_end_matches('/');
    let rest = rest.strip_suffix(".git").unwrap_or(rest);
    RepoSlug::from_str(rest).ok()
}

fn layers(p: &dyn Probe, home: &Path, cwd: &Path) -> Vec<LayerHit> {
    let env = |k: &str| {
        p.env(k)
            .or_else(|| (k == "HOME").then(|| home.to_string_lossy().into_owned()))
            .map(std::ffi::OsString::from)
    };
    crate::config::default_paths_from(None, &env)
        .into_iter()
        .map(|path| {
            // The bare relative `neil.toml` is the working-directory layer.
            let local = path == Path::new("neil.toml");
            let path = if local { cwd.join(path) } else { path };
            LayerHit {
                exists: p.is_file(&path),
                path,
                restricted: local,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs() {
        for (u, want) in [
            ("git@github.com:a/b.git", Some("a/b")),
            ("https://github.com/a/b", Some("a/b")),
            ("https://tok@github.com/a/b.git\n", Some("a/b")),
            ("ssh://git@github.com/a/b.git", Some("a/b")),
            ("ssh://git@github.com:22/a/b.git", Some("a/b")),
            ("https://github.com:443/a/b", Some("a/b")),
            ("https://gitlab.com:443/a/b", None),
            ("https://gitlab.com/a/b.git", None),
            ("https://github.com/a", None),
            ("garbage", None),
        ] {
            assert_eq!(
                github_slug(u).map(|s| s.to_string()).as_deref(),
                want,
                "{u}"
            );
        }
    }

    #[test]
    fn versions_and_distance() {
        assert_eq!(
            parse_version("2.4.1 (Claude Code)\n").as_deref(),
            Some("2.4.1")
        );
        assert_eq!(parse_version("claude v1.0.3").as_deref(), Some("1.0.3"));
        assert_eq!(parse_version("nope"), None);
        assert_eq!(edit_distance("claude", "cluade"), 2);
        assert_eq!(edit_distance("a", "a"), 0);
    }
}
