use crate::{
    exec::{Exec, Output},
    guard::GuardError,
    redact::Redactor,
    shape::{Shape, deny_scan},
};
use std::{collections::BTreeSet, time::Duration};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RunnerError {
    #[error("denied {shape}: {why}")]
    Denied { shape: &'static str, why: String },
    #[error("timeout")]
    Timeout,
    #[error("exit {code}: {stderr}")]
    Exit { code: i32, stderr: String },
    #[error("io: {0}")]
    Io(String),
    #[error(transparent)]
    Guard(#[from] GuardError),
}

/// Enabled shape names (⊆ `Shape::NAMES`). Default: read-only shapes only.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerPolicy {
    enabled: BTreeSet<&'static str>,
}

impl Default for RunnerPolicy {
    fn default() -> Self {
        Self::read_only()
    }
}

impl RunnerPolicy {
    pub fn read_only() -> Self {
        Self {
            enabled: Shape::NAMES
                .iter()
                .copied()
                .filter(|n| !Shape::WRITE_NAMES.contains(n))
                .collect(),
        }
    }
    /// Read-only shapes plus the named write shapes. Unknown name ⇒ error.
    pub fn with_writes(names: &[&str]) -> Result<Self, RunnerError> {
        let mut p = Self::read_only();
        for n in names {
            let known =
                Shape::NAMES
                    .iter()
                    .find(|k| *k == n)
                    .ok_or_else(|| RunnerError::Denied {
                        shape: "policy",
                        why: format!("unknown shape {n:?}"),
                    })?;
            p.enabled.insert(known);
        }
        Ok(p)
    }
    pub fn allows(&self, name: &str) -> bool {
        self.enabled.contains(name)
    }
}

pub struct Runner<E: Exec> {
    exec: E,
    policy: RunnerPolicy,
    redactor: Redactor,
    timeout: Duration,
}

impl<E: Exec> Runner<E> {
    pub fn new(exec: E, policy: RunnerPolicy, redactor: Redactor) -> Self {
        Self {
            exec,
            policy,
            redactor,
            timeout: Duration::from_secs(60),
        }
    }
    pub fn with_timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }
    pub fn exec(&self) -> &E {
        &self.exec
    }
    pub fn redactor(&self) -> &Redactor {
        &self.redactor
    }

    /// Policy + shape validation + deny scan, without executing.
    pub fn check(&self, s: &Shape) -> Result<(), RunnerError> {
        let name = s.name();
        if !self.policy.allows(name) {
            return Err(RunnerError::Denied {
                shape: name,
                why: "not enabled by policy".into(),
            });
        }
        s.validate().map_err(|e| RunnerError::Denied {
            shape: name,
            why: e.to_string(),
        })?;
        deny_scan(&s.render())
    }

    /// policy → deny_scan → exec → redact output.
    pub async fn run(&self, s: Shape) -> Result<Output, RunnerError> {
        let mut o = self.run_unredacted(s).await?;
        // `gh api -i`: keep a JSON body valid (see `Redactor::redact_http`).
        o.stdout = self.redactor.redact_http(&o.stdout);
        o.stderr = self.redactor.redact(&o.stderr);
        Ok(o)
    }

    /// Same checks as `run`; stdout left raw for in-crate parsing only.
    /// Errors (stderr, io messages) are always redacted.
    pub(crate) async fn run_unredacted(&self, s: Shape) -> Result<Output, RunnerError> {
        self.check(&s)?;
        let r = s.render();
        let o = self.exec.run(&r, self.timeout).await.map_err(|e| match e {
            RunnerError::Io(m) => RunnerError::Io(self.redactor.redact(&m)),
            e => e,
        })?;
        if !s.ok_codes().contains(&o.code) {
            return Err(RunnerError::Exit {
                code: o.code,
                stderr: self.redactor.redact(&o.stderr),
            });
        }
        Ok(o)
    }
}
