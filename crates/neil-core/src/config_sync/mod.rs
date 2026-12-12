//! Config sync: the user config folder (`neil.toml`, `prompts/`, `session-profiles/`) is a git
//! working tree that Neil commits, pulls and pushes by itself (docs/design/tui/09-config-sync.md).
//!
//! The folder itself is the repository (no second clone to link): every edit, by Neil or by
//! hand, already lands in the working tree, and a `.gitignore` keeps everything but the
//! allowlist out. The system `git` and `gh` do the work with the person's own credentials.

pub mod engine;
pub mod git;
pub mod worker;

pub use engine::{Keep, Problem, Report};
pub use worker::{Cmd, Status};

use std::path::{Path, PathBuf};

/// The default name of a repository created from Neil.
pub const DEFAULT_REPO: &str = "neil-config";

/// The folder that syncs: the folder of the user-level `neil.toml`.
pub fn config_dir(env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Option<PathBuf> {
    crate::config::user_config_path(env).and_then(|p| p.parent().map(Path::to_path_buf))
}

/// What the person typed, as a remote URL: `owner/name` is a GitHub repository (https, so
/// the git credential helper `gh` sets up applies); anything else (URL, path) as is.
pub fn url_of(input: &str) -> String {
    let t = input.trim();
    let gh = t.split_once('/').is_some_and(|(o, n)| {
        let ok = |s: &str| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        };
        ok(o) && ok(n) && !o.starts_with('.') && !t.contains(':')
    });
    if gh {
        format!("https://github.com/{t}.git")
    } else {
        t.to_string()
    }
}

/// A short label of a remote URL (`owner/name` for GitHub).
pub fn short(url: &str) -> String {
    let t = url.trim().trim_end_matches(".git");
    for p in [
        "https://github.com/",
        "git@github.com:",
        "ssh://git@github.com/",
    ] {
        if let Some(r) = t.strip_prefix(p) {
            return r.to_string();
        }
    }
    t.to_string()
}

/// The person's GitHub repositories (`gh repo list`), newest first.
pub fn gh_repos() -> Result<Vec<String>, String> {
    let home = std::env::temp_dir();
    let o = git::run_prog(
        "gh",
        &home,
        &[
            "repo",
            "list",
            "--limit",
            "100",
            "--json",
            "nameWithOwner",
            "--jq",
            ".[].nameWithOwner",
        ],
    )
    .map_err(|e| format!("gh could not run: {e}"))?;
    if !o.ok {
        return Err(o.why());
    }
    Ok(o.out
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(String::from)
        .collect())
}

/// A valid name for a new repository.
pub fn valid_name(name: &str) -> bool {
    let n = name.trim();
    !n.is_empty()
        && n.len() <= 100
        && !n.starts_with(['.', '-'])
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Creates a private GitHub repository `name` (`gh repo create --private`); its URL.
/// Only called after the person confirmed.
pub fn gh_create(name: &str) -> Result<String, String> {
    if !valid_name(name) {
        return Err("Use letters, digits, - _ . only".into());
    }
    let home = std::env::temp_dir();
    let o = git::run_prog(
        "gh",
        &home,
        &[
            "repo",
            "create",
            name.trim(),
            "--private",
            "--description",
            "Neil config (synced by Neil)",
        ],
    )
    .map_err(|e| format!("gh could not run: {e}"))?;
    if !o.ok {
        return Err(o.why());
    }
    let url = o
        .out
        .lines()
        .map(str::trim)
        .find(|l| l.starts_with("https://"))
        .map(|u| format!("{}.git", u.trim_end_matches('/')))
        .ok_or_else(|| "gh did not print the new repository".to_string())?;
    Ok(url)
}

#[cfg(test)]
mod tests;
