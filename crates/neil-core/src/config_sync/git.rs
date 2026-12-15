//! The system `git` / `gh`, run without a terminal: no prompt can block (credentials come
//! from the user's own git setup; Neil never reads a token) and every call has a deadline.

use std::{
    io::{self, Read},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// A network call (fetch, push, `gh`) gives up after this long.
pub const DEADLINE: Duration = Duration::from_secs(60);

/// What a finished command said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Out {
    pub ok: bool,
    pub out: String,
    pub err: String,
}

impl Out {
    /// The first line of stderr (else stdout), for a status line.
    pub fn why(&self) -> String {
        let t = if self.err.trim().is_empty() {
            &self.out
        } else {
            &self.err
        };
        t.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("failed")
            .chars()
            .take(160)
            .collect()
    }
}

/// Runs `prog args` in `dir`: stdin closed, no terminal prompt, killed after `DEADLINE`.
pub fn run_prog(prog: &str, dir: &Path, args: &[&str]) -> io::Result<Out> {
    let mut c = Command::new(prog);
    c.args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GH_PROMPT_DISABLED", "1");
    if std::env::var_os("GIT_SSH_COMMAND").is_none() {
        c.env("GIT_SSH_COMMAND", "ssh -o BatchMode=yes");
    }
    let mut ch = c.spawn()?;
    let mut so = ch.stdout.take();
    let mut se = ch.stderr.take();
    let t_out = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = so.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let t_err = std::thread::spawn(move || {
        let mut s = String::new();
        if let Some(o) = se.as_mut() {
            let _ = o.read_to_string(&mut s);
        }
        s
    });
    let end = Instant::now() + DEADLINE;
    let status = loop {
        if let Some(s) = ch.try_wait()? {
            break Some(s);
        }
        if Instant::now() >= end {
            let _ = ch.kill();
            let _ = ch.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = t_out.join().unwrap_or_default();
    let err = t_err.join().unwrap_or_default();
    Ok(match status {
        Some(s) => Out {
            ok: s.success(),
            out,
            err,
        },
        None => Out {
            ok: false,
            out,
            err: format!("{prog} did not finish within {} s", DEADLINE.as_secs()),
        },
    })
}

/// `git args` in `dir`. A missing `git` is an `Out` with the reason, not an error.
pub fn git(dir: &Path, args: &[&str]) -> Out {
    run_prog("git", dir, args).unwrap_or_else(|e| Out {
        ok: false,
        out: String::new(),
        err: format!("git could not run: {e}"),
    })
}
