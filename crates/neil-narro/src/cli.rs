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

/// Largest stdout read from one command (bytes); the rest is discarded.
const MAX_STDOUT: usize = 1024 * 1024;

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
    async fn exec(&self, shape: &NarroShape, cwd: &Path) -> Result<String, NarroError> {
        let mut child = self
            .command(shape, cwd)?
            .spawn()
            .map_err(|e| NarroError::Spawn(format!("{}: {e}", self.bin.display())))?;
        let mut out = child.stdout.take();
        let mut err = child.stderr.take();
        let work = async {
            let mut o = Vec::new();
            let mut e = Vec::new();
            if let Some(s) = out.as_mut() {
                let _ = s.take(MAX_STDOUT as u64).read_to_end(&mut o).await;
            }
            if let Some(s) = err.as_mut() {
                let _ = s.take(64 * 1024).read_to_end(&mut e).await;
            }
            let status = child.wait().await;
            (status, o, e)
        };
        let (status, o, e) = tokio::time::timeout(self.timeout, work)
            .await
            .map_err(|_| NarroError::Timeout(self.timeout.as_secs()))?;
        let status = status.map_err(|e| NarroError::Failed(e.to_string()))?;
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
            .await?;
        let id = match start_id(&stdout) {
            Ok(id) => id,
            Err(e) => {
                // Do not leave the background browser running.
                let _ = self.exec(&NarroShape::ExploreStopLast, &job.work_dir).await;
                return Err(e);
            }
        };
        // Always stop what was started; the findings are written by `stop`.
        self.exec(&NarroShape::ExploreStop { id: id.clone() }, &job.work_dir)
            .await?;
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
    let meta = tokio::fs::symlink_metadata(&p)
        .await
        .map_err(|_| NarroError::Output("findings.json missing".into()))?;
    if !meta.file_type().is_file() || meta.len() > MAX_FINDINGS_BYTES {
        return Err(NarroError::Output(
            "findings.json is not a small regular file".into(),
        ));
    }
    let text = tokio::fs::read_to_string(&p)
        .await
        .map_err(|e| NarroError::Output(format!("findings.json: {e}")))?;
    parse_findings(&text)
}

#[async_trait::async_trait]
impl NarroClient for CliNarro {
    fn name(&self) -> &'static str {
        "cli"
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
}
