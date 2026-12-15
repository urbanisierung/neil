//! `neil reset`: move the data dir (and optionally the user config file) aside as
//! `<path>.bak-<UTC stamp>`. Never deletes anything.

use crate::backup::{AppLock, Busy};
use std::io;
use std::path::{Path, PathBuf};

/// What a reset would rename: `(from, to)` pairs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    pub moves: Vec<(PathBuf, PathBuf)>,
}

#[derive(Debug, thiserror::Error)]
pub enum ResetError {
    #[error("Neil is running — quit it first")]
    Busy,
    #[error("{0}")]
    Io(#[from] io::Error),
}

impl From<Busy> for ResetError {
    fn from(_: Busy) -> Self {
        ResetError::Busy
    }
}

/// `yyyymmddThhmmssZ` for a unix timestamp (UTC).
pub fn stamp(unix_ts: i64) -> String {
    crate::backup::stamp(unix_ts)
}

fn target(p: &Path, now_utc: &str) -> PathBuf {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned());
    let base = format!("{}.bak-{now_utc}", name.unwrap_or_default());
    let mut t = p.with_file_name(&base);
    let mut n = 2;
    while t.symlink_metadata().is_ok() {
        t = p.with_file_name(format!("{base}-{n}"));
        n += 1;
    }
    t
}

/// The renames for the data dir and (when given) the config file; paths that do not exist are
/// left out. Two plans made at the same stamp for the same path are the caller's to avoid.
pub fn plan(data_dir: &Path, config: Option<&Path>, now_utc: &str) -> Plan {
    let moves = std::iter::once(data_dir)
        .chain(config)
        .filter(|p| p.symlink_metadata().is_ok())
        .map(|p| (p.to_path_buf(), target(p, now_utc)))
        .collect();
    Plan { moves }
}

/// Rename every pair; stops at the first error.
pub fn execute(plan: &Plan) -> io::Result<()> {
    for (from, to) in &plan.moves {
        std::fs::rename(from, to)?;
    }
    Ok(())
}

/// Plan and execute under the app lock. A missing data dir has nothing to move (and is not
/// created). The lock is held until after the rename.
pub fn run(data_dir: &Path, config: Option<&Path>, now_utc: &str) -> Result<Plan, ResetError> {
    let lock = if data_dir.exists() {
        Some(AppLock::acquire(data_dir)?)
    } else {
        None
    };
    let p = plan(data_dir, config, now_utc);
    execute(&p)?;
    drop(lock);
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const NOW: &str = "20260102T030405Z";

    fn setup() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("neil");
        fs::create_dir(&d).unwrap();
        fs::write(d.join("neil.db"), b"data").unwrap();
        let c = t.path().join("config.toml");
        fs::write(&c, b"x=1").unwrap();
        (t, d, c)
    }

    #[test]
    fn plan_names_and_collision_suffix() {
        let (t, d, _) = setup();
        let p = plan(&d, None, NOW);
        assert_eq!(
            p.moves,
            vec![(d.clone(), t.path().join("neil.bak-20260102T030405Z"))]
        );
        fs::create_dir(t.path().join("neil.bak-20260102T030405Z")).unwrap();
        assert!(
            plan(&d, None, NOW).moves[0]
                .1
                .ends_with("neil.bak-20260102T030405Z-2")
        );
        fs::create_dir(t.path().join("neil.bak-20260102T030405Z-2")).unwrap();
        assert!(
            plan(&d, None, NOW).moves[0]
                .1
                .ends_with("neil.bak-20260102T030405Z-3")
        );
    }

    #[test]
    fn moves_data_and_config_preserving_content() {
        let (t, d, c) = setup();
        let p = run(&d, Some(&c), NOW).unwrap();
        assert_eq!(p.moves.len(), 2);
        assert!(!c.exists());
        let bak = t.path().join("neil.bak-20260102T030405Z");
        assert_eq!(fs::read(bak.join("neil.db")).unwrap(), b"data");
        assert_eq!(
            fs::read(t.path().join("config.toml.bak-20260102T030405Z")).unwrap(),
            b"x=1"
        );
    }

    #[test]
    fn config_untouched_without_it() {
        let (_t, d, c) = setup();
        let p = run(&d, None, NOW).unwrap();
        assert_eq!(p.moves.len(), 1);
        assert!(c.exists());
    }

    #[test]
    fn lock_held_refuses_and_moves_nothing() {
        let (_t, d, c) = setup();
        let _l = AppLock::acquire(&d).unwrap();
        assert!(matches!(run(&d, Some(&c), NOW), Err(ResetError::Busy)));
        assert!(d.join("neil.db").exists() && c.exists());
    }

    #[test]
    fn missing_dir_is_nothing_to_move() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("gone");
        let p = run(&d, None, NOW).unwrap();
        assert!(p.moves.is_empty());
        assert!(!d.exists());
        let c = t.path().join("missing.toml");
        assert!(run(&d, Some(&c), NOW).unwrap().moves.is_empty());
    }
}
