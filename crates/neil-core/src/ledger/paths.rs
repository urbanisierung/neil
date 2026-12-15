//! Where Claude Code keeps a session's transcripts (plan §4.2).
use std::path::{Path, PathBuf};

/// A transcript file to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranscriptFile {
    pub path: PathBuf,
    /// A sub-agent file.
    pub sidechain: bool,
}

/// `CLAUDE_CONFIG_DIR` when set and not empty, else `<home>/.claude`.
pub fn config_dir(env_config_dir: Option<&Path>, home: &Path) -> PathBuf {
    match env_config_dir {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => home.join(".claude"),
    }
}

/// The project folder name: every non-alphanumeric character of the cwd becomes `-`.
pub fn mangle(cwd: &str) -> String {
    cwd.chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

pub fn project_dir(config_dir: &Path, cwd: &str) -> PathBuf {
    config_dir.join("projects").join(mangle(cwd))
}

/// `<project dir>/<session id>.jsonl`
pub fn main_path(config_dir: &Path, cwd: &str, session_id: &str) -> PathBuf {
    project_dir(config_dir, cwd).join(format!("{session_id}.jsonl"))
}

/// `<project dir>/<session id>/subagents`
pub fn subagent_dir(config_dir: &Path, cwd: &str, session_id: &str) -> PathBuf {
    project_dir(config_dir, cwd)
        .join(session_id)
        .join("subagents")
}

/// The main file(s) of a session and, when it exists on disk, every `agent-*.jsonl` of its
/// `subagents` folder. `resume_id`: the id of the resumed transcript, read too when it
/// differs from `session_id`. Files are returned whether or not they exist (the main ones),
/// sub-agent files only when listed; order is stable.
pub fn transcript_files(
    config_dir: &Path,
    cwd: &str,
    session_id: &str,
    resume_id: Option<&str>,
) -> Vec<TranscriptFile> {
    let mut ids = vec![session_id];
    if let Some(r) = resume_id.filter(|r| !r.is_empty() && *r != session_id) {
        ids.push(r);
    }
    let mut out = vec![];
    for id in ids {
        out.push(TranscriptFile {
            path: main_path(config_dir, cwd, id),
            sidechain: false,
        });
        let mut subs: Vec<PathBuf> = std::fs::read_dir(subagent_dir(config_dir, cwd, id))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("agent-") && n.ends_with(".jsonl"))
            })
            .collect();
        subs.sort();
        out.extend(subs.into_iter().map(|path| TranscriptFile {
            path,
            sidechain: true,
        }));
    }
    out
}
