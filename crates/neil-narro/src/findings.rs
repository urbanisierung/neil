//! `findings.json` from `narro explore stop` (a JSON array of findings, errors first) and the
//! pass / fail verdict Neil derives from it. Untrusted input: bounded, unknown fields ignored.
use serde::{Deserialize, Serialize};

/// At most this many findings are read from one run.
pub const MAX_FINDINGS: usize = 500;
/// At most this many are kept in the session event.
pub const KEEP_FINDINGS: usize = 20;
/// Evidence is cut to this many characters for storage (after redaction, by the caller).
pub const MAX_EVIDENCE: usize = 200;
/// Evidence kept when parsing: long enough that a secret is still whole when the caller
/// redacts it before cutting to [`MAX_EVIDENCE`].
pub const MAX_RAW_EVIDENCE: usize = 4000;
/// Largest `findings.json` read (bytes).
pub const MAX_FINDINGS_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Info,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    #[serde(default)]
    pub step: u32,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub evidence: String,
}

/// Control characters become spaces; cut to `n` characters with an ellipsis.
pub fn cut(s: &str, n: usize) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    match clean.char_indices().nth(n) {
        Some((i, _)) => format!("{}…", &clean[..i]),
        None => clean,
    }
}

impl Finding {
    /// Same finding with every text field cleaned of control characters and bounded.
    pub fn bounded(&self) -> Self {
        Self {
            rule: cut(&self.rule, 64),
            severity: self.severity,
            step: self.step,
            url: cut(&self.url, MAX_RAW_EVIDENCE),
            evidence: cut(&self.evidence, MAX_RAW_EVIDENCE),
        }
    }
}

/// Parses `findings.json`. Anything that is not an array of findings is an error.
pub fn parse_findings(json: &str) -> Result<Vec<Finding>, crate::NarroError> {
    let v: Vec<serde_json::Value> = serde_json::from_str(json)
        .map_err(|e| crate::NarroError::Output(format!("findings.json: {e}")))?;
    v.into_iter()
        .take(MAX_FINDINGS)
        .map(|x| {
            serde_json::from_value::<Finding>(x)
                .map(|f| f.bounded())
                .map_err(|e| crate::NarroError::Output(format!("findings.json: {e}")))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// No error-severity finding.
    Passed,
    /// At least one error-severity finding.
    Failed,
    /// The check itself did not complete (no verdict on the app).
    Error,
}

impl Verdict {
    pub fn of(findings: &[Finding]) -> Self {
        if findings.iter().any(|f| f.severity == Severity::Error) {
            Self::Failed
        } else {
            Self::Passed
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Error => "error",
        }
    }
}

/// Counts per severity plus the first [`KEEP_FINDINGS`], errors first.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub errors: u32,
    pub warnings: u32,
    pub infos: u32,
    pub top: Vec<Finding>,
}

impl Summary {
    pub fn of(findings: &[Finding]) -> Self {
        let n = |s| findings.iter().filter(|f| f.severity == s).count() as u32;
        let mut top: Vec<Finding> = findings.to_vec();
        top.sort_by_key(|f| match f.severity {
            Severity::Error => 0,
            Severity::Warning => 1,
            Severity::Info => 2,
        });
        top.truncate(KEEP_FINDINGS);
        Self {
            errors: n(Severity::Error),
            warnings: n(Severity::Warning),
            infos: n(Severity::Info),
            top,
        }
    }
}
