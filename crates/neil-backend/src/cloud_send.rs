//! One message to an existing claude.ai cloud session, headless:
//! `claude -p "<message>" --cloud <session id>`. claude refuses `--cloud <id>` without `-p`
//! (interactive attach is not offered), so this replaces the old "attach (follow live)" PTY.
//! The CLI uses its own login; Neil reads no token. The reply is claude's stdout, cleaned of
//! terminal escapes and bounded.
//!
//! Blocking (std process + reader threads): call it from `spawn_blocking`.

use crate::cloud_cli::prompt_arg;
use std::{
    io::Read,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// Longest message sent (the same bound as a guarded block).
pub const MAX_SEND: usize = 16 * 1024;
/// Most reply bytes kept.
pub const MAX_REPLY: usize = 64 * 1024;

#[derive(Clone, Debug)]
pub struct CloudSendSpec {
    /// The profile's `claude` binary.
    pub program: String,
    /// The profile's variables (`CLAUDE_CONFIG_DIR` of that login).
    pub profile_env: Vec<(String, String)>,
    /// Working directory of the child (the session's checkout or the profile's folder).
    pub cwd: Option<PathBuf>,
    pub timeout: Duration,
}

#[derive(Clone, Debug, thiserror::Error, PartialEq, Eq)]
pub enum CloudSendError {
    #[error("{0}")]
    Invalid(String),
    #[error("claude could not be started: {0}")]
    Spawn(String),
    #[error("claude did not answer within {0} s")]
    Timeout(u64),
    /// Non-zero exit; the text is what claude printed (cleaned, bounded).
    #[error("claude failed: {0}")]
    Failed(String),
}

/// The argv after the program: `-p <message> --cloud <id>`.
pub fn send_args(csid: &str, message: &str) -> Result<Vec<String>, CloudSendError> {
    if !neil_core::claude_ai::valid_session_id(csid) {
        return Err(CloudSendError::Invalid(
            "the claude.ai session id is malformed".into(),
        ));
    }
    if message.len() > MAX_SEND {
        return Err(CloudSendError::Invalid(format!(
            "the message is {} bytes; at most {MAX_SEND} can be sent",
            message.len()
        )));
    }
    let msg = prompt_arg(message).map_err(|e| CloudSendError::Invalid(e.to_string()))?;
    Ok(vec!["-p".into(), msg, "--cloud".into(), csid.to_string()])
}

/// Terminal escapes and other controls out (keeps `\n` and `\t`), trimmed.
pub fn clean_reply(raw: &[u8]) -> String {
    let s = String::from_utf8_lossy(raw);
    let mut out = String::with_capacity(s.len());
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\x1b' => {
                // CSI `ESC [ … final` or OSC `ESC ] … BEL|ST`; anything else: drop ESC + 1.
                match it.next() {
                    Some('[') => {
                        for d in it.by_ref() {
                            if ('\x40'..='\x7e').contains(&d) {
                                break;
                            }
                        }
                    }
                    Some(']') => {
                        while let Some(d) = it.next() {
                            if d == '\x07' {
                                break;
                            }
                            if d == '\x1b' && it.peek() == Some(&'\\') {
                                it.next();
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
            '\r' => {}
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out.trim().to_string()
}

fn read_bounded(mut r: impl Read) -> Vec<u8> {
    let mut v = Vec::new();
    let _ = r.by_ref().take(MAX_REPLY as u64).read_to_end(&mut v);
    // Drain the rest so the child never blocks on a full pipe.
    let _ = std::io::copy(&mut r, &mut std::io::sink());
    v
}

/// Run `claude -p <message> --cloud <csid>` and return its reply. Blocking.
pub fn send(spec: &CloudSendSpec, csid: &str, message: &str) -> Result<String, CloudSendError> {
    let args = send_args(csid, message)?;
    let mut cmd = Command::new(&spec.program);
    cmd.args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in &spec.profile_env {
        cmd.env(k, v);
    }
    if let Some(d) = &spec.cwd {
        cmd.current_dir(d);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| CloudSendError::Spawn(e.to_string()))?;
    let out = child
        .stdout
        .take()
        .map(|o| std::thread::spawn(move || read_bounded(o)));
    let err = child
        .stderr
        .take()
        .map(|o| std::thread::spawn(move || read_bounded(o)));
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() >= spec.timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CloudSendError::Timeout(spec.timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(CloudSendError::Spawn(e.to_string())),
        }
    };
    let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
        h.and_then(|h| h.join().ok()).unwrap_or_default()
    };
    let (stdout, stderr) = (clean_reply(&join(out)), clean_reply(&join(err)));
    if status.success() {
        Ok(stdout)
    } else {
        let why = if stderr.is_empty() { stdout } else { stderr };
        Err(CloudSendError::Failed(if why.is_empty() {
            format!("exit {}", status.code().unwrap_or(-1))
        } else {
            why
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "session_013rdtRnq67xjEu1FvVWqBhy";

    #[test]
    fn args_put_message_after_p_and_id_after_cloud() {
        let a = send_args(ID, "hi there").unwrap();
        assert_eq!(a, ["-p", "hi there", "--cloud", ID]);
    }

    #[test]
    fn args_refuse_bad_id_empty_and_controls() {
        assert!(send_args("nope; rm", "x").is_err());
        assert!(send_args(ID, "  ").is_err());
        assert!(send_args(ID, "a\x1b[2Jb").is_err());
        assert!(send_args(ID, &"x".repeat(MAX_SEND + 1)).is_err());
    }

    #[test]
    fn leading_dash_is_never_a_flag() {
        assert_eq!(send_args(ID, "-rf").unwrap()[1], " -rf");
    }

    #[test]
    fn reply_is_cleaned() {
        assert_eq!(
            clean_reply(b"\x1b[1mDone\x1b[0m\r\n\x1b]0;t\x07ok\x07 \n"),
            "Done\nok"
        );
    }

    #[cfg(unix)]
    #[test]
    fn send_runs_program_and_returns_stdout() {
        let spec = CloudSendSpec {
            program: "echo".into(),
            profile_env: vec![],
            cwd: None,
            timeout: Duration::from_secs(10),
        };
        assert_eq!(
            send(&spec, ID, "hi").unwrap(),
            format!("-p hi --cloud {ID}")
        );
        let spec = CloudSendSpec {
            program: "false".into(),
            ..spec
        };
        assert!(matches!(
            send(&spec, ID, "hi"),
            Err(CloudSendError::Failed(_))
        ));
    }
}
