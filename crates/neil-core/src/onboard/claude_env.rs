//! How the active profile runs `claude`, so a probe (`--version`, `auth status`, `mcp list`,
//! Claude's JSON files) sees what a session of that profile sees.

use crate::config::{Config, expand_home, process_env, profile};
use std::path::{Path, PathBuf};

/// The `claude` of one profile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClaudeRun {
    /// `profiles.<p>.claude_bin`, else `global.claude_bin`, as configured (`~/` unexpanded).
    pub bin: String,
    /// The whole environment a session of the profile gets: the inherited allowlist plus
    /// the profile's `CLAUDE_CONFIG_DIR` / `HOME` (Neil's own `CLAUDE_*`, keys, … dropped).
    pub env: Vec<(String, String)>,
    /// The home `claude` sees (the profile's `home`, else the user's).
    pub home: PathBuf,
    /// Claude's config folder: the profile's `claude_config_dir`, else `<home>/.claude`.
    pub config_dir: PathBuf,
    /// Claude's main file: `<config_dir>/.claude.json` with a config folder set, else
    /// `<home>/.claude.json`.
    pub claude_json: PathBuf,
    /// The profile's `work_dirs`, expanded (local-scope MCP servers are kept per folder).
    pub work_dirs: Vec<PathBuf>,
}

/// [`ClaudeRun`] of profile `name` (an unknown name gets no overrides). `home` is the user's
/// home; `inherited` is Neil's own environment.
pub fn claude_run(
    cfg: &Config,
    name: &str,
    home: &Path,
    inherited: impl IntoIterator<Item = (String, String)>,
) -> ClaudeRun {
    let p = profile(cfg, name)
        .map(|p| p.into_owned())
        .unwrap_or_default();
    let launch = p.launch_env(Some(home));
    let get = |k: &str| launch.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
    let claude_home = get("HOME").map_or_else(|| home.to_path_buf(), PathBuf::from);
    let (config_dir, claude_json) = match get("CLAUDE_CONFIG_DIR") {
        Some(d) => (PathBuf::from(&d), PathBuf::from(d).join(".claude.json")),
        None => (
            claude_home.join(".claude"),
            claude_home.join(".claude.json"),
        ),
    };
    ClaudeRun {
        bin: p.claude_bin(cfg).to_string(),
        env: process_env(inherited, &launch, &[]),
        home: claude_home,
        config_dir,
        claude_json,
        work_dirs: p
            .work_dirs
            .iter()
            .map(|d| expand_home(d, Some(home)))
            .collect(),
    }
}
