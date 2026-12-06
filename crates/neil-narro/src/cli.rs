//! Real adapter: runs the local `narro` CLI (npm `@getnarro/cli`) without a shell, one closed
//! [`NarroShape`] at a time, inside the job's work dir, with a cleared environment.
use crate::{
    CheckKind, ExploreId, Job, NarroClient, NarroError, NarroShape, Outcome, ShotName, deny_scan,
    findings::{MAX_FINDINGS_BYTES, parse_findings},
};
use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{io::AsyncReadExt, process::Command};

/// Largest stdout / stderr kept from one command (bytes); the rest is drained and dropped.
const MAX_STDOUT: usize = 1024 * 1024;
const MAX_STDERR: usize = 64 * 1024;
/// How long pipes may stay open after the command exited (a background child holds them).
const PIPE_GRACE: Duration = Duration::from_secs(2);
/// Timeout of a clean-up `explore stop`.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

type Buf = std::sync::Arc<std::sync::Mutex<Vec<u8>>>;

/// Reads a pipe to its end on its own task, keeping the first `max` bytes.
fn drain<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    r: Option<R>,
    max: usize,
) -> (Buf, Option<tokio::task::JoinHandle<()>>) {
    let buf: Buf = Default::default();
    let task = r.map(|mut r| {
        let b = buf.clone();
        tokio::spawn(async move {
            let mut chunk = [0u8; 8192];
            while let Ok(n) = r.read(&mut chunk).await {
                if n == 0 {
                    break;
                }
                let mut v = b.lock().unwrap_or_else(|e| e.into_inner());
                let room = max.saturating_sub(v.len()).min(n);
                v.extend_from_slice(&chunk[..room]);
            }
        })
    });
    (buf, task)
}

/// What a pipe delivered, waiting at most [`PIPE_GRACE`] for its end.
async fn collect((buf, task): (Buf, Option<tokio::task::JoinHandle<()>>)) -> Vec<u8> {
    if let Some(t) = task {
        let abort = t.abort_handle();
        if tokio::time::timeout(PIPE_GRACE, t).await.is_err() {
            abort.abort();
        }
    }
    std::mem::take(&mut *buf.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Environment passed through to Narro: where to find a browser, nothing else. No tokens:
/// Narro has no account, and logins (`--auth`, `--secret`) are not used by Neil.
const PASS_ENV: [&str; 3] = ["NARRO_CHROMIUM", "PLAYWRIGHT_BROWSERS_PATH", "CHROME_PATH"];

pub struct CliNarro {
    bin: PathBuf,
    timeout: Duration,
}

impl CliNarro {
    /// `bin`: the `narro` executable (config `integrations.narro.bin`).
    pub fn new(bin: impl Into<PathBuf>, timeout: Duration) -> Self {
        Self {
            bin: bin.into(),
            timeout,
        }
    }

    fn command(&self, shape: &NarroShape, cwd: &Path) -> Result<Command, NarroError> {
        let argv = shape.render();
        deny_scan(&argv)?;
        let mut c = Command::new(&self.bin);
        c.args(&argv)
            .current_dir(cwd)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        for k in ["PATH", "HOME"].into_iter().chain(PASS_ENV) {
            if let Some(v) = std::env::var_os(k) {
                c.env(k, v);
            }
        }
        Ok(c)
    }

    /// Runs one shape to completion; non-zero exit → `Failed` with the first stderr line.
    /// Both pipes are drained at the same time (anything past the limits goes nowhere), so a
    /// chatty child never blocks; after the exit, pipes still held open by a background
    /// process (the explore daemon) are given [`PIPE_GRACE`] and then dropped.
    async fn exec(&self, shape: &NarroShape, cwd: &Path) -> Result<String, NarroError> {
        let mut child = self
            .command(shape, cwd)?
            .spawn()
            .map_err(|e| NarroError::Spawn(format!("{}: {e}", self.bin.display())))?;
        let out = drain(child.stdout.take(), MAX_STDOUT);
        let err = drain(child.stderr.take(), MAX_STDERR);
        let status = tokio::time::timeout(self.timeout, child.wait())
            .await
            .map_err(|_| NarroError::Timeout(self.timeout.as_secs()))?
            .map_err(|e| NarroError::Failed(e.to_string()))?;
        let (o, e) = (collect(out).await, collect(err).await);
        if !status.success() {
            let first = String::from_utf8_lossy(&e)
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("non-zero exit")
                .chars()
                .filter(|c| !c.is_control())
                .take(160)
                .collect::<String>();
            return Err(NarroError::Failed(format!("{}: {first}", shape.name())));
        }
        Ok(String::from_utf8_lossy(&o).into_owned())
    }

    /// Stops any explore session left in this work dir (Narro keeps them under
    /// `./.narro/explore/`), with a short timeout of its own. Best effort.
    async fn stop_left_over(&self, cwd: &Path) {
        let short = CliNarro {
            bin: self.bin.clone(),
            timeout: self.timeout.min(STOP_TIMEOUT),
        };
        let _ = short.exec(&NarroShape::ExploreStopLast, cwd).await;
    }

    async fn capture(&self, job: &Job) -> Result<PathBuf, NarroError> {
        let out = ShotName(1);
        self.exec(
            &NarroShape::Capture {
                url: job.url.clone(),
                out,
                viewport: job.viewport,
                full_page: job.full_page,
                delay_ms: 2_000,
            },
            &job.work_dir,
        )
        .await?;
        Ok(job.work_dir.join(out.file_name()))
    }

    async fn explore(&self, job: &Job) -> Result<Vec<crate::Finding>, NarroError> {
        let stdout = self
            .exec(
                &NarroShape::ExploreStart {
                    url: job.url.clone(),
                    viewport: job.viewport,
                },
                &job.work_dir,
            )
            .await;
        // A failed or timed-out start may still have launched the background browser.
        let id = match stdout.and_then(|o| start_id(&o)) {
            Ok(id) => id,
            Err(e) => {
                self.stop_left_over(&job.work_dir).await;
                return Err(e);
            }
        };
        // Always stop what was started; the findings are written by `stop`.
        if let Err(e) = self
            .exec(&NarroShape::ExploreStop { id: id.clone() }, &job.work_dir)
            .await
        {
            self.stop_left_over(&job.work_dir).await;
            return Err(e);
        }
        read_findings(&job.work_dir, &id).await
    }
}

/// `explore start --json` prints `{"id": "...", "dir": "...", ...step}` (verified in the
/// published CLI source, 0.16.3). Only `id` is used; `dir` is ignored (Neil computes it).
pub(crate) fn start_id(stdout: &str) -> Result<ExploreId, NarroError> {
    let line = stdout
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('{'))
        .ok_or_else(|| NarroError::Output("explore start printed no JSON".into()))?;
    let v: serde_json::Value = serde_json::from_str(line)
        .map_err(|e| NarroError::Output(format!("explore start JSON: {e}")))?;
    let id = v
        .get("id")
        .and_then(|x| x.as_str())
        .ok_or_else(|| NarroError::Output("explore start JSON has no id".into()))?;
    ExploreId::new(id)
}

/// `<work_dir>/.narro/explore/<id>/findings.json`, bounded, never through a link.
pub(crate) async fn read_findings(
    work_dir: &Path,
    id: &ExploreId,
) -> Result<Vec<crate::Finding>, NarroError> {
    let p = work_dir
        .join(".narro")
        .join("explore")
        .join(id.as_str())
        .join("findings.json");
    let bad = |w: &str| NarroError::Output(format!("findings.json {w}"));
    // No link anywhere on the way: the resolved path must be exactly the expected one.
    let root = work_dir.canonicalize().map_err(|_| bad("missing"))?;
    let real = p.canonicalize().map_err(|_| bad("missing"))?;
    let want = root
        .join(".narro")
        .join("explore")
        .join(id.as_str())
        .join("findings.json");
    if real != want {
        return Err(bad("is outside the run directory"));
    }
    // lstat before open: a FIFO or device is refused without opening it (open would block).
    let before = std::fs::symlink_metadata(&want).map_err(|_| bad("missing"))?;
    if !before.file_type().is_file() || before.len() > MAX_FINDINGS_BYTES {
        return Err(bad("is not a small regular file"));
    }
    let f = tokio::fs::File::open(&want)
        .await
        .map_err(|_| bad("unreadable"))?;
    let meta = f.metadata().await.map_err(|_| bad("unreadable"))?;
    // The opened handle must be the file just checked (no swap in between).
    if !meta.is_file() || meta.len() > MAX_FINDINGS_BYTES || !crate::same_file(&before, &meta) {
        return Err(bad("is not a small regular file"));
    }
    let mut buf = Vec::new();
    f.take(MAX_FINDINGS_BYTES + 1)
        .read_to_end(&mut buf)
        .await
        .map_err(|_| bad("unreadable"))?;
    if buf.len() as u64 > MAX_FINDINGS_BYTES {
        return Err(bad("is too large"));
    }
    parse_findings(&String::from_utf8_lossy(&buf))
}

#[async_trait::async_trait]
impl NarroClient for CliNarro {
    fn name(&self) -> &'static str {
        "cli"
    }

    async fn cleanup(&self, job: &Job) {
        if job.kind == CheckKind::UiTest {
            self.stop_left_over(&job.work_dir).await;
        }
    }

    async fn run(&self, job: &Job) -> Result<Outcome, NarroError> {
        let findings = match job.kind {
            CheckKind::UiTest => self.explore(job).await?,
            CheckKind::Screenshot => vec![],
        };
        let shot = self.capture(job).await?;
        Ok(Outcome {
            findings,
            shots: vec![shot],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_id_reads_the_json_line() {
        let out = "warming up\n{\"id\":\"k3x9_a\",\"dir\":\"/elsewhere\",\"step\":0}\n";
        assert_eq!(start_id(out).unwrap().as_str(), "k3x9_a");
        assert!(start_id("no json").is_err());
        assert!(start_id("{\"id\":\"--headed\"}").is_err());
        assert!(start_id("{\"id\":\"../x\"}").is_err());
    }

    #[tokio::test]
    async fn findings_are_read_from_our_dir_only() {
        let d = tempfile::tempdir().unwrap();
        let id = ExploreId::new("abc").unwrap();
        assert!(read_findings(d.path(), &id).await.is_err());
        let dir = d.path().join(".narro/explore/abc");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("findings.json"),
            r#"[{"rule":"console-error","severity":"error","step":0,"url":"https://a.test/","evidence":"boom"}]"#,
        )
        .unwrap();
        let f = read_findings(d.path(), &id).await.unwrap();
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].rule, "console-error");
    }

    #[tokio::test]
    async fn missing_binary_is_a_spawn_error() {
        #[cfg(unix)]
        let _serial = FORKS.lock().await;
        let d = tempfile::tempdir().unwrap();
        let c = CliNarro::new("/nonexistent/narro", Duration::from_secs(5));
        let job = Job {
            kind: CheckKind::Screenshot,
            url: crate::TargetUrl::new("https://a.test/", &["a.test".into()]).unwrap(),
            viewport: crate::Viewport::default(),
            full_page: false,
            work_dir: d.path().to_path_buf(),
        };
        assert!(matches!(c.run(&job).await, Err(NarroError::Spawn(_))));
    }

    /// Tests that write an executable stub or fork run one at a time. Linux refuses to exec a
    /// file while any process holds it open for writing, and a child forked by a concurrent
    /// test in the window between our `write` and its `exec` inherits that descriptor: the
    /// spawn then fails with ETXTBSY ("Text file busy") and the stub never runs.
    #[cfg(unix)]
    static FORKS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[cfg(unix)]
    fn stub(dir: &Path, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join("narro-stub.sh");
        std::fs::write(
            &p,
            format!(
                "#!/bin/sh\necho \"$@\" >> \"{}/calls.log\"\n{body}\n",
                dir.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[cfg(unix)]
    fn job(dir: &Path, kind: CheckKind) -> Job {
        Job {
            kind,
            url: crate::TargetUrl::new("http://localhost:5173/", &["localhost".into()]).unwrap(),
            viewport: crate::Viewport::default(),
            full_page: false,
            work_dir: dir.to_path_buf(),
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn chatty_child_does_not_block() {
        let _serial = FORKS.lock().await;
        let bin_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        let b = stub(
            bin_dir.path(),
            "head -c 200000 /dev/zero >&2; head -c 2000000 /dev/zero; exit 0",
        );
        let c = CliNarro::new(b, Duration::from_secs(20));
        let t = std::time::Instant::now();
        assert!(
            c.run(&job(work.path(), CheckKind::Screenshot))
                .await
                .is_ok()
        );
        assert!(t.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn background_child_holding_stdout_is_not_waited_for() {
        let _serial = FORKS.lock().await;
        let bin_dir = tempfile::tempdir().unwrap();
        let work = tempfile::tempdir().unwrap();
        // `start` leaves a process behind that keeps stdout open (like the explore daemon).
        let b = stub(
            bin_dir.path(),
            r#"case "$2" in start) (sleep 30 &) ; echo '{"id":"s1","dir":"x"}' ;; stop) mkdir -p .narro/explore/s1 && echo '[]' > .narro/explore/s1/findings.json ;; esac; exit 0"#,
        );
        let c = CliNarro::new(b, Duration::from_secs(20));
        let t = std::time::Instant::now();
        let o = c.run(&job(work.path(), CheckKind::UiTest)).await.unwrap();
        assert!(o.findings.is_empty());
        assert!(t.elapsed() < Duration::from_secs(15));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn failed_or_timed_out_start_is_followed_by_a_stop() {
        let _serial = FORKS.lock().await;
        for body in [
            r#"case "$2" in start) sleep 10 ;; esac; exit 0"#,
            r#"case "$2" in start) echo nope; exit 1 ;; esac; exit 0"#,
            r#"case "$2" in start) echo 'not json' ;; esac; exit 0"#,
        ] {
            let bin_dir = tempfile::tempdir().unwrap();
            let work = tempfile::tempdir().unwrap();
            let c = CliNarro::new(stub(bin_dir.path(), body), Duration::from_secs(2));
            assert!(c.run(&job(work.path(), CheckKind::UiTest)).await.is_err());
            let log = std::fs::read_to_string(bin_dir.path().join("calls.log")).unwrap();
            assert!(log.lines().any(|l| l == "explore stop"), "{body}: {log}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn findings_fifo_is_refused_without_blocking() {
        let _serial = FORKS.lock().await;
        let d = tempfile::tempdir().unwrap();
        let id = ExploreId::new("abc").unwrap();
        let dir = d.path().join(".narro/explore/abc");
        std::fs::create_dir_all(&dir).unwrap();
        let st = std::process::Command::new("mkfifo")
            .arg(dir.join("findings.json"))
            .status()
            .unwrap();
        assert!(st.success());
        let r = tokio::time::timeout(Duration::from_secs(5), read_findings(d.path(), &id)).await;
        assert!(r.expect("read_findings blocked on a FIFO").is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn findings_through_a_linked_dir_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(outside.path().join("explore/abc")).unwrap();
        std::fs::write(outside.path().join("explore/abc/findings.json"), "[]").unwrap();
        std::os::unix::fs::symlink(outside.path(), d.path().join(".narro")).unwrap();
        let id = ExploreId::new("abc").unwrap();
        assert!(read_findings(d.path(), &id).await.is_err());
    }
}
