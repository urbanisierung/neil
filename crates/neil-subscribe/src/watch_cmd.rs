//! Command watcher: run an argv every `every` and emit `watch.fired` when a condition on
//! its result turns true (a rising edge). No shell, a scrubbed environment, bounded output
//! and a timeout, so a watch can neither leak Neil's logins nor wedge the poller.
use crate::{Emitted, excerpt};
use neil_core::config::profile::{SCRUBBED_PREFIXES, inherited_env_ok};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ffi::OsString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt};

/// Shortest allowed interval. Below it `validate` fails (never silently clamped).
pub const MIN_EVERY: Duration = Duration::from_secs(15);
/// Longest a single run may take (also never longer than `every`).
pub const MAX_RUN: Duration = Duration::from_secs(60);
/// Output kept per run (stdout then stderr); the rest is read and dropped.
pub const MAX_OUTPUT: usize = 64 * 1024;
const MAX_ARGS: usize = 64;
const MAX_ARG_BYTES: usize = 4096;
const MAX_NEEDLE_BYTES: usize = 1024;

/// When a run counts as "true".
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    ExitZero,
    /// Any run that did not exit 0: a non-zero code, a signal, a timeout or a spawn error.
    ExitNonZero,
    /// stdout or stderr contains this text (bytes, case-sensitive).
    OutputContains(String),
    /// The output differs from the previous run's (the first run is only the baseline).
    OutputChanged,
}

/// A watch spec (`every` is `every_secs` on the wire).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandWatch {
    pub argv: Vec<String>,
    #[serde(rename = "every_secs", with = "secs")]
    pub every: Duration,
    #[serde(default)]
    pub cwd: Option<PathBuf>,
    pub when: Condition,
}

mod secs {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(d.as_secs())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        u64::deserialize(d).map(Duration::from_secs)
    }
}

impl CommandWatch {
    /// Checks argv (non-empty, no NUL, at most 64 args of 4096 bytes), the interval
    /// floor and the `OutputContains` needle (1..=1024 bytes).
    pub fn validate(&self) -> Result<(), String> {
        match self.argv.first() {
            None => return Err("argv is empty".into()),
            Some(a) if a.is_empty() => return Err("argv[0] is empty".into()),
            _ => {}
        }
        if self.argv.len() > MAX_ARGS {
            return Err(format!("more than {MAX_ARGS} arguments"));
        }
        for (i, a) in self.argv.iter().enumerate() {
            if a.contains('\0') {
                return Err(format!("argv[{i}] contains NUL"));
            }
            if a.len() > MAX_ARG_BYTES {
                return Err(format!("argv[{i}] is longer than {MAX_ARG_BYTES} bytes"));
            }
        }
        if self.every < MIN_EVERY {
            return Err(format!("every must be at least {}s", MIN_EVERY.as_secs()));
        }
        if let Condition::OutputContains(n) = &self.when
            && (n.is_empty() || n.len() > MAX_NEEDLE_BYTES)
        {
            return Err(format!(
                "output_contains must be 1..={MAX_NEEDLE_BYTES} bytes"
            ));
        }
        Ok(())
    }
}

/// One run: exit code (`None`: signal, timeout or spawn error) and capped output.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RunResult {
    pub exit: Option<i32>,
    /// stdout then stderr, at most [`MAX_OUTPUT`] bytes.
    pub output: Vec<u8>,
    pub truncated: bool,
    pub timed_out: bool,
}

/// The child's environment: only the inherited allowlist, never `CLAUDE_*`/`ANTHROPIC_*`.
fn child_env(vars: impl IntoIterator<Item = (OsString, OsString)>) -> Vec<(OsString, OsString)> {
    vars.into_iter()
        .filter(|(k, _)| {
            k.to_str().is_some_and(|k| {
                inherited_env_ok(k) && !SCRUBBED_PREFIXES.iter().any(|p| k.starts_with(p))
            })
        })
        .collect()
}

/// A piece of a running watch's output, as it is read (kept bytes only, so the pieces of a
/// run add up to [`RunResult::output`] per stream).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    pub stderr: bool,
    pub bytes: Vec<u8>,
}

/// Where live output goes (unbounded: the reader never waits for a slow consumer).
pub type Live = tokio::sync::mpsc::UnboundedSender<Chunk>;

/// Runs the watch once (no shell, stdin null), with a timeout of `min(every, 60 s)`.
pub async fn run_once(w: &CommandWatch) -> RunResult {
    run_with(w, w.every.min(MAX_RUN), None).await
}

/// [`run_once`] that also sends each piece of stdout/stderr to `live` as it arrives.
pub async fn run_live(w: &CommandWatch, live: Live) -> RunResult {
    run_with(w, w.every.min(MAX_RUN), Some(live)).await
}

/// Reads `r` to the end, keeping at most [`MAX_OUTPUT`] bytes; true when some were dropped.
async fn drain<R: AsyncRead + Unpin>(
    r: Option<R>,
    buf: &mut Vec<u8>,
    live: Option<&Live>,
    stderr: bool,
) -> bool {
    let Some(mut r) = r else { return false };
    let mut chunk = [0u8; 8192];
    let mut cut = false;
    loop {
        match r.read(&mut chunk).await {
            Ok(0) | Err(_) => return cut,
            Ok(n) => {
                let k = n.min(MAX_OUTPUT - buf.len());
                buf.extend_from_slice(&chunk[..k]);
                cut |= k < n;
                if let (Some(l), true) = (live, k > 0) {
                    let _ = l.send(Chunk {
                        stderr,
                        bytes: chunk[..k].to_vec(),
                    });
                }
            }
        }
    }
}

async fn run_with(w: &CommandWatch, timeout: Duration, live: Option<Live>) -> RunResult {
    let Some((prog, args)) = w.argv.split_first() else {
        return RunResult {
            output: b"empty argv".to_vec(),
            ..Default::default()
        };
    };
    let mut cmd = tokio::process::Command::new(prog);
    cmd.args(args)
        .env_clear()
        .envs(child_env(std::env::vars_os()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(d) = &w.cwd {
        cmd.current_dir(d);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return RunResult {
                output: format!("spawn failed: {e}").into_bytes(),
                ..Default::default()
            };
        }
    };
    let (so, se) = (child.stdout.take(), child.stderr.take());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let (mut cut_out, mut cut_err) = (false, false);
    let done = tokio::time::timeout(timeout, async {
        let (a, b, st) = tokio::join!(
            drain(so, &mut out, live.as_ref(), false),
            drain(se, &mut err, live.as_ref(), true),
            child.wait()
        );
        (cut_out, cut_err) = (a, b);
        st
    })
    .await;
    let (exit, timed_out) = match done {
        Ok(st) => (st.ok().and_then(|s| s.code()), false),
        Err(_) => {
            let _ = child.kill().await; // kills and reaps
            (None, true)
        }
    };
    let k = err.len().min(MAX_OUTPUT - out.len());
    out.extend_from_slice(&err[..k]);
    RunResult {
        exit,
        output: out,
        truncated: cut_out || cut_err || k < err.len(),
        timed_out,
    }
}

/// Rising-edge detector. The first observation only sets the baseline (like a
/// subscription's first poll only setting its cursor); afterwards false -> true fires.
#[derive(Clone, Debug, Default)]
pub struct Edge {
    last: Option<bool>,
}

impl Edge {
    /// Records `v`; true when it is a rising edge.
    pub fn observe(&mut self, v: bool) -> bool {
        let fire = v && self.last == Some(false);
        self.last = Some(v);
        fire
    }
}

/// A validated watch and its state between runs.
#[derive(Clone, Debug)]
pub struct Watcher {
    pub id: String,
    pub spec: CommandWatch,
    edge: Edge,
    last_hash: Option<u64>,
}

impl Watcher {
    pub fn new(id: impl Into<String>, spec: CommandWatch) -> Result<Self, String> {
        spec.validate()?;
        Ok(Self {
            id: id.into(),
            spec,
            edge: Edge::default(),
            last_hash: None,
        })
    }

    /// Feeds one run; `watch.fired` when the condition just turned true. The data holds
    /// only the exit, the timeout flag and an output excerpt (never the environment).
    pub fn observe(&mut self, r: &RunResult) -> Option<Emitted> {
        let v = match &self.spec.when {
            Condition::ExitZero => r.exit == Some(0),
            Condition::ExitNonZero => r.exit != Some(0),
            Condition::OutputContains(n) => {
                let n = n.as_bytes();
                !n.is_empty() && r.output.windows(n.len()).any(|w| w == n)
            }
            Condition::OutputChanged => {
                let mut h = DefaultHasher::new();
                r.output.hash(&mut h);
                let h = h.finish();
                self.last_hash.replace(h).is_some_and(|p| p != h)
            }
        };
        self.edge.observe(v).then(|| Emitted {
            kind: "watch.fired".into(),
            data: json!({
                "sub": self.id,
                "exit": r.exit,
                "timed_out": r.timed_out,
                "excerpt": excerpt(&String::from_utf8_lossy(&r.output), 300),
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn watch(argv: &[&str], when: Condition) -> CommandWatch {
        CommandWatch {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            every: MIN_EVERY,
            cwd: None,
            when,
        }
    }

    fn res(exit: Option<i32>, out: &str) -> RunResult {
        RunResult {
            exit,
            output: out.as_bytes().to_vec(),
            ..Default::default()
        }
    }

    #[test]
    fn interval_floor_is_a_hard_error() {
        let mut w = watch(&["true"], Condition::ExitZero);
        w.every = Duration::from_secs(14);
        assert!(w.validate().is_err());
        w.every = Duration::from_secs(15);
        assert!(w.validate().is_ok());
    }

    #[test]
    fn argv_and_needle_validation() {
        let ok = |argv: Vec<String>| {
            CommandWatch {
                argv,
                ..watch(&["x"], Condition::ExitZero)
            }
            .validate()
            .is_ok()
        };
        assert!(!ok(vec![]));
        assert!(!ok(vec![String::new()]));
        assert!(!ok(vec!["a\0b".into()]));
        assert!(!ok(vec!["echo".into(), "x\0".into()]));
        assert!(!ok(vec!["a".into(); 65]));
        assert!(ok(vec!["a".into(); 64]));
        assert!(!ok(vec!["echo".into(), "x".repeat(4097)]));
        assert!(ok(vec!["echo".into(), "x".repeat(4096)]));

        let needle = |n: &str| watch(&["x"], Condition::OutputContains(n.into())).validate();
        assert!(needle("").is_err());
        assert!(needle(&"n".repeat(1025)).is_err());
        assert!(needle(&"n".repeat(1024)).is_ok());
    }

    #[test]
    fn serde_uses_every_secs() {
        let w = watch(&["true"], Condition::OutputContains("ok".into()));
        let v = serde_json::to_value(&w).unwrap();
        assert_eq!(v["every_secs"], json!(15));
        assert!(v.get("every").is_none());
        assert_eq!(serde_json::from_value::<CommandWatch>(v).unwrap(), w);
    }

    #[test]
    fn edge_fires_on_rising_edge_only() {
        let mut e = Edge::default();
        let fired: Vec<bool> = [false, true, true, false, true]
            .into_iter()
            .map(|v| e.observe(v))
            .collect();
        assert_eq!(fired, [false, true, false, false, true]);

        let mut e = Edge::default();
        assert!(
            !e.observe(true),
            "the first observation is only the baseline"
        );
        assert!(!e.observe(true));
    }

    #[test]
    fn watcher_emits_fired_without_secrets() {
        let mut w = Watcher::new("w1", watch(&["true"], Condition::ExitNonZero)).unwrap();
        assert!(w.observe(&res(Some(0), "fine")).is_none());
        let e = w.observe(&res(Some(2), "boom")).unwrap();
        assert_eq!(e.kind, "watch.fired");
        assert_eq!(
            e.data,
            json!({"sub": "w1", "exit": 2, "timed_out": false, "excerpt": "boom"})
        );
        assert!(w.observe(&res(Some(2), "boom")).is_none());
    }

    #[test]
    fn watcher_output_contains() {
        let mut w =
            Watcher::new("w", watch(&["x"], Condition::OutputContains("DOWN".into()))).unwrap();
        assert!(w.observe(&res(Some(0), "up")).is_none());
        assert!(w.observe(&res(Some(0), "site DOWN")).is_some());
    }

    #[test]
    fn output_changed_fires_on_change_after_baseline() {
        let mut w = Watcher::new("w", watch(&["x"], Condition::OutputChanged)).unwrap();
        let seq = ["a", "a", "b", "c", "c", "d"];
        let fired: Vec<bool> = seq
            .iter()
            .map(|o| w.observe(&res(Some(0), o)).is_some())
            .collect();
        // a: baseline; a: same; b: changed (fires); c: still changing; c: same; d: fires.
        assert_eq!(fired, [false, false, true, false, false, true]);
    }

    #[test]
    fn watcher_new_validates() {
        let mut w = watch(&["true"], Condition::ExitZero);
        w.every = Duration::from_secs(1);
        assert!(Watcher::new("w", w).is_err());
    }

    #[test]
    fn child_env_keeps_only_the_allowlist() {
        let vars = [
            ("PATH", "/bin"),
            ("CLAUDE_TEST", "secret"),
            ("ANTHROPIC_API_KEY", "secret"),
            ("GITHUB_TOKEN", "secret"),
            ("LC_ALL", "C"),
        ]
        .map(|(k, v)| (OsString::from(k), OsString::from(v)));
        let keys: Vec<OsString> = child_env(vars).into_iter().map(|(k, _)| k).collect();
        assert_eq!(keys, [OsString::from("PATH"), OsString::from("LC_ALL")]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn runs_argv_without_a_shell() {
        let r = run_once(&watch(&["echo", "a;b", "$HOME"], Condition::ExitZero)).await;
        assert_eq!(r.exit, Some(0));
        assert_eq!(r.output, b"a;b $HOME\n");
        assert!(!r.truncated && !r.timed_out);

        let r = run_once(&watch(
            &["sh", "-c", "echo out; echo err >&2; exit 3"],
            Condition::ExitZero,
        ))
        .await;
        assert_eq!(r.exit, Some(3));
        assert_eq!(r.output, b"out\nerr\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn spawn_error_is_reported() {
        let r = run_once(&watch(
            &["/nonexistent/neil-watch-cmd"],
            Condition::ExitZero,
        ))
        .await;
        assert_eq!(r.exit, None);
        assert!(!r.output.is_empty());
        assert!(!r.timed_out);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn output_is_capped_and_drained() {
        let r = run_once(&watch(
            &[
                "sh",
                "-c",
                "head -c 200000 /dev/zero; head -c 200000 /dev/zero >&2",
            ],
            Condition::ExitZero,
        ))
        .await;
        assert_eq!(r.exit, Some(0), "the child never blocks on a full pipe");
        assert_eq!(r.output.len(), MAX_OUTPUT);
        assert!(r.truncated);

        let r = run_once(&watch(
            &["sh", "-c", "head -c 200000 /dev/zero"],
            Condition::ExitZero,
        ))
        .await;
        assert_eq!(r.output.len(), MAX_OUTPUT);
        assert!(r.truncated);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn live_chunks_add_up_to_the_result_per_stream() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let w = watch(
            &["sh", "-c", "echo out1; echo err1 >&2; echo out2"],
            Condition::ExitZero,
        );
        let r = run_live(&w, tx).await;
        let (mut o, mut e) = (Vec::new(), Vec::new());
        while let Some(c) = rx.recv().await {
            if c.stderr { &mut e } else { &mut o }.extend(c.bytes);
        }
        assert_eq!(
            (o.as_slice(), e.as_slice()),
            (&b"out1\nout2\n"[..], &b"err1\n"[..])
        );
        assert_eq!(r.exit, Some(0));
        assert_eq!(r.output, b"out1\nout2\nerr1\n");
    }

    #[tokio::test]
    async fn timeout_kills_the_child() {
        let t = std::time::Instant::now();
        let r = run_with(
            &watch(&["sleep", "30"], Condition::ExitZero),
            Duration::from_millis(200),
            None,
        )
        .await;
        assert!(r.timed_out);
        assert_eq!(r.exit, None);
        assert!(t.elapsed() < Duration::from_secs(5));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn child_env_is_scrubbed() {
        let r = run_once(&watch(&["env"], Condition::ExitZero)).await;
        assert_eq!(r.exit, Some(0));
        for line in String::from_utf8_lossy(&r.output).lines() {
            let k = line.split('=').next().unwrap_or_default();
            assert!(
                neil_core::config::profile::inherited_env_ok(k),
                "leaked {k}"
            );
        }
    }
}
