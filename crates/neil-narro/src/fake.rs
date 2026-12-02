//! Scripted adapter for tests and `neil demo`: no process, no network. Writes a PNG into the
//! job's work dir like the real CLI would.
use crate::{CheckKind, Finding, Job, NarroClient, NarroError, Outcome, ShotName};
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard},
};

/// Bundled sample screenshot (640×400).
pub const DEMO_PNG: &[u8] = include_bytes!("../assets/demo-shot.png");

/// What the next run does.
#[derive(Clone, Debug)]
pub enum FakeStep {
    /// Succeed with these findings (and a screenshot).
    Ok(Vec<Finding>),
    /// Fail with this error.
    Err(NarroError),
    /// Report a screenshot path that is not where it should be (adversarial adapter).
    EscapingShot(std::path::PathBuf),
}

#[derive(Default)]
pub struct FakeNarro {
    script: Mutex<VecDeque<FakeStep>>,
    /// Every job seen: (kind, url).
    pub seen: Mutex<Vec<(CheckKind, String)>>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl FakeNarro {
    pub fn new(steps: impl IntoIterator<Item = FakeStep>) -> Self {
        Self {
            script: Mutex::new(steps.into_iter().collect()),
            seen: Mutex::default(),
        }
    }
    pub fn push(&self, s: FakeStep) {
        lock(&self.script).push_back(s);
    }
    pub fn seen(&self) -> Vec<(CheckKind, String)> {
        lock(&self.seen).clone()
    }
}

#[async_trait::async_trait]
impl NarroClient for FakeNarro {
    fn name(&self) -> &'static str {
        "fake"
    }

    async fn run(&self, job: &Job) -> Result<Outcome, NarroError> {
        lock(&self.seen).push((job.kind, job.url.as_str().to_string()));
        // An empty script passes with no findings.
        let step = lock(&self.script)
            .pop_front()
            .unwrap_or(FakeStep::Ok(vec![]));
        let findings = match step {
            FakeStep::Err(e) => return Err(e),
            FakeStep::EscapingShot(p) => {
                return Ok(Outcome {
                    findings: vec![],
                    shots: vec![p],
                });
            }
            FakeStep::Ok(f) => f,
        };
        let shot = job.work_dir.join(ShotName(1).file_name());
        tokio::fs::write(&shot, DEMO_PNG)
            .await
            .map_err(|e| NarroError::Failed(e.to_string()))?;
        Ok(Outcome {
            findings: if job.kind == CheckKind::UiTest {
                findings
            } else {
                vec![]
            },
            shots: vec![shot],
        })
    }
}
