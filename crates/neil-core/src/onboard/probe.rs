//! The single seam through which detection touches the machine. Every method is read-only;
//! there is deliberately no write method, so detection cannot change anything.

use std::{
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Read-only view of the machine. Tests inject a fake.
pub trait Probe: Send + Sync {
    /// Value of an environment variable, if set and non-empty.
    fn env(&self, k: &str) -> Option<String>;
    fn is_file(&self, p: &Path) -> bool;
    fn is_dir(&self, p: &Path) -> bool;
    /// Entry names (not paths) of a directory, at most `max`.
    fn read_dir_names(&self, p: &Path, max: usize) -> Vec<String>;
    /// First executable named `name` on `PATH`.
    fn which(&self, name: &str) -> Option<PathBuf>;
    /// Run `bin args`, returning `(exit code, stdout capped at 4 KiB)`. Implementations must
    /// give up after `timeout` (killing the child) and return `None`.
    fn run(&self, bin: &Path, args: &[&str], timeout: Duration) -> Option<(i32, String)>;
    /// [`Probe::run`] with exactly the variables `env` (Neil's own when `None`) in folder
    /// `cwd`: a probe of `claude` runs as the active profile's sessions do. A fake may
    /// ignore both.
    fn run_with(
        &self,
        bin: &Path,
        args: &[&str],
        env: Option<&[(String, String)]>,
        cwd: Option<&Path>,
        timeout: Duration,
    ) -> Option<(i32, String)> {
        let _ = (env, cwd);
        self.run(bin, args, timeout)
    }
    /// Last modification time of a path, when known.
    fn modified(&self, _p: &Path) -> Option<std::time::SystemTime> {
        None
    }
    /// Whether stdin and stderr are both terminals.
    fn is_tty(&self) -> bool {
        false
    }
}

/// Maximum stdout bytes kept from a probed command.
pub const OUTPUT_CAP: usize = 4096;

/// The real machine, std only.
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemProbe;

impl Probe for SystemProbe {
    fn env(&self, k: &str) -> Option<String> {
        std::env::var(k).ok().filter(|v| !v.is_empty())
    }
    fn is_file(&self, p: &Path) -> bool {
        p.is_file()
    }
    fn is_dir(&self, p: &Path) -> bool {
        p.is_dir()
    }
    fn read_dir_names(&self, p: &Path, max: usize) -> Vec<String> {
        match std::fs::read_dir(p) {
            Ok(rd) => rd
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .take(max)
                .collect(),
            Err(_) => Vec::new(),
        }
    }
    fn which(&self, name: &str) -> Option<PathBuf> {
        let path = std::env::var_os("PATH")?;
        let exts: Vec<String> = if cfg!(windows) {
            let pe = std::env::var("PATHEXT").unwrap_or_else(|_| ".EXE;.CMD;.BAT".into());
            std::iter::once(String::new())
                .chain(pe.split(';').map(str::to_string))
                .collect()
        } else {
            vec![String::new()]
        };
        for dir in std::env::split_paths(&path) {
            for ext in &exts {
                let cand = dir.join(format!("{name}{ext}"));
                if cand.is_file() && is_executable(&cand) {
                    return Some(cand);
                }
            }
        }
        None
    }
    fn run(&self, bin: &Path, args: &[&str], timeout: Duration) -> Option<(i32, String)> {
        self.run_with(bin, args, None, None, timeout)
    }
    fn run_with(
        &self,
        bin: &Path,
        args: &[&str],
        env: Option<&[(String, String)]>,
        cwd: Option<&Path>,
        timeout: Duration,
    ) -> Option<(i32, String)> {
        let mut cmd = Command::new(bin);
        cmd.args(args);
        if let Some(env) = env {
            cmd.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
        }
        if let Some(d) = cwd.filter(|d| d.is_dir()) {
            cmd.current_dir(d);
        }
        let mut child = cmd
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut out = child.stdout.take()?;
        let start = Instant::now();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        // Keep the first OUTPUT_CAP bytes, then drain the rest so the child never sees a
        // closed pipe. The thread is detached: it ends when every writer closes the pipe.
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut out).take(OUTPUT_CAP as u64).read_to_end(&mut buf);
            let _ = tx.send(buf);
            let _ = std::io::copy(&mut out, &mut std::io::sink());
        });
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break Some(s),
                Ok(None) if start.elapsed() >= timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(_) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
            }
        };
        let status = status?;
        let left = timeout.saturating_sub(start.elapsed());
        let buf = rx.recv_timeout(left).ok()?;
        Some((
            status.code().unwrap_or(-1),
            String::from_utf8_lossy(&buf).into_owned(),
        ))
    }
    fn modified(&self, p: &Path) -> Option<std::time::SystemTime> {
        std::fs::metadata(p).ok()?.modified().ok()
    }
    fn is_tty(&self) -> bool {
        use std::io::IsTerminal;
        std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
    }
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}
#[cfg(not(unix))]
fn is_executable(_: &Path) -> bool {
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn run_captures_and_times_out() {
        let p = SystemProbe;
        let (c, out) = p
            .run(
                Path::new("/bin/sh"),
                &["-c", "echo hi"],
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!((c, out.trim()), (0, "hi"));
        let (c, _) = p
            .run(
                Path::new("/bin/sh"),
                &["-c", "exit 3"],
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(c, 3);
        let t = Instant::now();
        assert!(
            p.run(
                Path::new("/bin/sh"),
                &["-c", "sleep 5"],
                Duration::from_millis(50)
            )
            .is_none()
        );
        assert!(t.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn run_not_blocked_by_grandchild_holding_pipe() {
        let t = Instant::now();
        let r = SystemProbe.run(
            Path::new("/bin/sh"),
            &["-c", "echo hi; (sleep 5) & exit 0"],
            Duration::from_millis(500),
        );
        assert!(t.elapsed() < Duration::from_secs(3));
        if let Some((c, out)) = r {
            assert_eq!((c, out.trim()), (0, "hi"));
        }
    }

    #[cfg(unix)]
    #[test]
    fn run_keeps_first_4k_and_drains_rest() {
        let (c, out) = SystemProbe
            .run(
                Path::new("/bin/sh"),
                &["-c", "head -c 20000 /dev/zero | tr '\\0' a"],
                Duration::from_secs(5),
            )
            .unwrap();
        assert_eq!(c, 0);
        assert_eq!(out.len(), OUTPUT_CAP);
    }
}
