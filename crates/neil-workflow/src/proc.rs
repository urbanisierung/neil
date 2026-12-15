//! argv-only process execution for `run` steps. No shell is ever added; the child is
//! killed when the future is dropped (timeout / cancel).
use crate::host::{ProcOut, ProcSpec};
use std::process::Stdio;
use tokio::io::AsyncReadExt;

pub const CAP: usize = 64 * 1024;

/// The only variables a child gets from neil's environment unless a step lists more in
/// `inherit_env`: what programs need to start on Linux, macOS and Windows.
pub const BASELINE: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "LC_ALL",
    "TERM",
    "TMPDIR",
    "TZ",
    "USERPROFILE",
    "USERNAME",
    "APPDATA",
    "LOCALAPPDATA",
    "PROGRAMDATA",
    "SYSTEMROOT",
    "SYSTEMDRIVE",
    "WINDIR",
    "COMSPEC",
    "PATHEXT",
    "TEMP",
    "TMP",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

/// Keep the last `CAP` bytes (on a char boundary).
pub fn tail(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    if s.len() <= CAP {
        return s.into_owned();
    }
    let mut i = s.len() - CAP;
    while !s.is_char_boundary(i) {
        i += 1;
    }
    format!("…{}", &s[i..])
}

async fn read_all<R: tokio::io::AsyncRead + Unpin>(r: Option<R>) -> Vec<u8> {
    let mut buf = vec![];
    if let Some(mut r) = r {
        let mut chunk = [0u8; 8192];
        while let Ok(n) = r.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
            if buf.len() > 4 * CAP {
                buf.drain(..buf.len() - CAP);
            }
        }
    }
    buf
}

pub async fn run(p: ProcSpec) -> Result<ProcOut, String> {
    let (prog, args) = p.argv.split_first().ok_or("empty argv")?;
    let mut c = tokio::process::Command::new(prog);
    c.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .env_clear();
    for k in BASELINE
        .iter()
        .copied()
        .chain(p.inherit.iter().map(String::as_str))
    {
        if let Some(v) = std::env::var_os(k) {
            c.env(k, v);
        }
    }
    if let Some(d) = &p.cwd {
        c.current_dir(d);
    }
    for (k, v) in &p.env {
        c.env(k, v.expose());
    }
    // Block git's `ext::`/`fd::` remote helpers set last so a step's env cannot lift it.
    c.env("GIT_ALLOW_PROTOCOL", "https:ssh:git:file")
        .env("GIT_PROTOCOL_FROM_USER", "0");
    let mut child = c.spawn().map_err(|e| format!("start {prog:?}: {e}"))?;
    let (o, e) = (child.stdout.take(), child.stderr.take());
    let (out, err, st) = tokio::join!(read_all(o), read_all(e), child.wait());
    let st = st.map_err(|e| format!("wait {prog:?}: {e}"))?;
    Ok(ProcOut {
        code: st.code(),
        stdout: tail(&out),
        stderr: tail(&err),
    })
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    #[tokio::test]
    async fn child_gets_git_protocol_limits_even_if_step_env_sets_them() {
        let o = run(ProcSpec {
            argv: vec![
                "sh".into(),
                "-c".into(),
                "echo $GIT_ALLOW_PROTOCOL/$GIT_PROTOCOL_FROM_USER".into(),
            ],
            cwd: None,
            env: vec![(
                "GIT_ALLOW_PROTOCOL".into(),
                crate::host::EnvVal::Plain("ext".into()),
            )],
            inherit: vec![],
        })
        .await
        .unwrap();
        assert_eq!(o.stdout.trim(), "https:ssh:git:file/0");
    }
}
