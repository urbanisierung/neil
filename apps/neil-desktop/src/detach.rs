//! `neil` (the GUI) leaves the terminal it was started from: it re-runs itself as a
//! background process with no terminal and exits, so closing the terminal does not end the
//! app and its logs go to `<data dir>/neil.log`. `--foreground` / `NEIL_FOREGROUND=1` keep
//! the old behaviour; subcommands and the headless fallback always stay in the foreground.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Hidden flag the background copy is started with.
pub const CHILD_FLAG: &str = "--detached-child";
/// Rotate the log above this size (one old copy, `neil.log.1`).
const LOG_MAX: u64 = 10 * 1024 * 1024;

/// `NEIL_FOREGROUND` set to anything but empty / `0` / `false` keeps the app attached.
pub fn env_foreground(v: Option<&str>) -> bool {
    v.map(str::trim)
        .is_some_and(|v| !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false"))
}

/// Whether a plain `neil` should move to the background.
pub fn should_detach(
    gui_build: bool,
    display: bool,
    subcommand: bool,
    foreground_flag: bool,
    env_fg: Option<&str>,
) -> bool {
    gui_build && display && !subcommand && !foreground_flag && !env_foreground(env_fg)
}

/// `<data dir>/neil.log`, rotated when large. `None` when it cannot be opened.
fn open_log(dir: &Path) -> Option<(PathBuf, std::fs::File)> {
    neil_storage::private_data_dir(dir).ok()?;
    let p = dir.join("neil.log");
    if std::fs::metadata(&p).is_ok_and(|m| m.len() > LOG_MAX) {
        let _ = std::fs::rename(&p, dir.join("neil.log.1"));
    }
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
    }
    Some((p, f))
}

/// Start the background copy. `Ok(Some(log))` once it runs (the caller exits 0);
/// `Err` when it could not be started (the caller stays in the foreground).
pub fn spawn_background(data_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let exe = std::env::current_exe()?;
    let mut cmd = Command::new(exe);
    cmd.args(std::env::args_os().skip(1))
        .arg(CHILD_FLAG)
        .stdin(Stdio::null());
    let log = match open_log(data_dir) {
        Some((p, f)) => {
            cmd.stdout(Stdio::from(f.try_clone()?))
                .stderr(Stdio::from(f));
            Some(p)
        }
        None => {
            cmd.stdout(Stdio::null()).stderr(Stdio::null());
            None
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    cmd.spawn()?;
    Ok(log)
}

/// In the background copy: leave the terminal's session (unix), so its hangup and Ctrl-C
/// never reach the app.
pub fn become_session_leader() {
    #[cfg(unix)]
    if let Err(e) = rustix::process::setsid() {
        tracing::debug!("setsid: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_values() {
        assert!(!env_foreground(None));
        assert!(!env_foreground(Some("")));
        assert!(!env_foreground(Some("0")));
        assert!(!env_foreground(Some("false")));
        assert!(env_foreground(Some("1")));
        assert!(env_foreground(Some("yes")));
    }

    #[test]
    fn detach_only_for_the_plain_gui_launch() {
        assert!(should_detach(true, true, false, false, None));
        // headless fallback, no GUI build, subcommands, opt-outs
        assert!(!should_detach(true, false, false, false, None));
        assert!(!should_detach(false, true, false, false, None));
        assert!(!should_detach(true, true, true, false, None));
        assert!(!should_detach(true, true, false, true, None));
        assert!(!should_detach(true, true, false, false, Some("1")));
    }

    #[test]
    fn log_is_created_and_rotated() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("data");
        let (p, _) = open_log(&dir).unwrap();
        assert_eq!(p, dir.join("neil.log"));
        std::fs::write(&p, vec![b'x'; (LOG_MAX + 1) as usize]).unwrap();
        let (p2, _) = open_log(&dir).unwrap();
        assert_eq!(std::fs::metadata(&p2).unwrap().len(), 0);
        assert!(dir.join("neil.log.1").exists());
    }
}
