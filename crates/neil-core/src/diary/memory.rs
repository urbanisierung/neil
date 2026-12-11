//! Read-only listing of Claude Code's memory files and a repo's `CLAUDE.md`. Never writes.
use crate::ledger::paths::project_dir;
use std::io::Read;
use std::path::{Path, PathBuf};

/// A memory file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemFile {
    pub name: String,
    pub path: PathBuf,
}

/// `<project dir>/memory` of a session's working directory.
pub fn memory_dir(config_dir: &Path, cwd: &str) -> PathBuf {
    project_dir(config_dir, cwd).join("memory")
}

/// Regular `*.md` files directly in `dir`, sorted by name; a missing dir gives none.
pub fn list_memory(dir: &Path) -> Vec<MemFile> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut out: Vec<MemFile> = rd
        .flatten()
        .filter(|e| e.path().is_file())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.ends_with(".md").then(|| MemFile {
                name,
                path: e.path(),
            })
        })
        .collect();
    crate::sort::by(&mut *out, |a, b| a.name.cmp(&b.name));
    out
}

/// `repo_dir/CLAUDE.md` when it is a file.
pub fn claude_md(repo_dir: &Path) -> Option<PathBuf> {
    let p = repo_dir.join("CLAUDE.md");
    p.is_file().then_some(p)
}

const TRUNCATED: &str = "\n… (truncated)";

/// Reads at most `max_bytes` (lossy UTF-8, cut on a char boundary) and marks a cut.
pub fn read_capped(path: &Path, max_bytes: usize) -> std::io::Result<String> {
    let mut buf = vec![];
    // A few bytes of slack so a cut inside a multi-byte char never lands within the kept text.
    let limit = (max_bytes as u64).saturating_add(8);
    std::fs::File::open(path)?
        .take(limit)
        .read_to_end(&mut buf)?;
    let mut s = String::from_utf8_lossy(&buf).into_owned();
    if buf.len() <= max_bytes {
        return Ok(s);
    }
    let mut cut = max_bytes.min(s.len());
    while !s.is_char_boundary(cut) {
        cut -= 1;
    }
    s.truncate(cut);
    s.push_str(TRUNCATED);
    Ok(s)
}

/// The Claude config dir of a profile: its `CLAUDE_CONFIG_DIR`, else `<its HOME>/.claude`.
pub fn profile_config_dir(
    cfg: &crate::config::Config,
    profile: &str,
    real_home: Option<&Path>,
) -> Option<PathBuf> {
    let p = crate::config::profile(cfg, profile)?;
    let env = p.launch_env(real_home);
    let get = |k: &str| {
        env.iter()
            .find(|(n, _)| n == k)
            .map(|(_, v)| PathBuf::from(v))
    };
    if let Some(d) = get("CLAUDE_CONFIG_DIR").filter(|d| !d.as_os_str().is_empty()) {
        return Some(d);
    }
    let h = get("HOME").or_else(|| real_home.map(Into::into))?;
    Some(crate::ledger::paths::config_dir(None, &h))
}
