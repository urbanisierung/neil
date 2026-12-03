use crate::secret::Secret;
use regex::Regex;
use serde_json::Value;
use std::sync::LazyLock;
use zeroize::Zeroizing;

const MASK: &str = "[REDACTED]";

static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let p = |re: &str, rep: &'static str| (Regex::new(re).expect("static regex"), rep);
    vec![
        p(
            r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?-----END [A-Z0-9 ]+-----",
            MASK,
        ),
        p(r"github_pat_[A-Za-z0-9_]{10,}", MASK),
        p(r"\bgh[pousr]_[A-Za-z0-9]{10,}", MASK),
        p(r"\bxox[baprs]-[A-Za-z0-9-]{6,}", MASK),
        p(r"\bsk-ant-[A-Za-z0-9_-]{6,}", MASK),
        p(r"\bsk-[A-Za-z0-9_-]{12,}", MASK),
        p(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", MASK),
        p(r"https?://hooks\.slack\.com/services/[A-Za-z0-9/_-]+", MASK),
        // Neil's web surface launch token (`/auth/<64 hex>`).
        p(r"(/auth/)[0-9a-fA-F]{64}\b", "${1}[REDACTED]"),
        p(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]+", "${1} [REDACTED]"),
        p(
            r#"(?i)([A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key)[A-Za-z0-9_-]*"?\s*[=:]\s*"?)[^\s"'&,;}\]]+"#,
            "${1}[REDACTED]",
        ),
    ]
});

static SECRET_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)token|secret|password|passwd|api[_-]?key").expect("static regex")
});

/// Redacts known secret patterns and exact registered secrets.
/// Not `Debug`/`Clone`: it holds copies of registered secrets.
pub struct Redactor {
    exact: Vec<Zeroizing<String>>,
}

impl Default for Redactor {
    fn default() -> Self {
        Self::new(&[])
    }
}

impl Redactor {
    pub fn new(extra: &[&Secret]) -> Self {
        let mut exact: Vec<Zeroizing<String>> = extra
            .iter()
            .map(|s| s.expose())
            .filter(|s| !s.is_empty())
            .map(|s| Zeroizing::new(s.to_string()))
            .collect();
        exact.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Self { exact }
    }

    pub fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for e in &self.exact {
            if out.contains(e.as_str()) {
                out = out.replace(e.as_str(), MASK);
            }
        }
        for (re, rep) in PATTERNS.iter() {
            if re.is_match(&out) {
                out = re.replace_all(&out, *rep).into_owned();
            }
        }
        out
    }

    pub fn redact_json(&self, v: &mut Value) {
        match v {
            Value::String(s) => *s = self.redact(s),
            Value::Array(a) => a.iter_mut().for_each(|x| self.redact_json(x)),
            Value::Object(m) => {
                let old = std::mem::take(m);
                for (k, mut val) in old {
                    if SECRET_KEY.is_match(&k) {
                        val = Value::String(MASK.into());
                    } else {
                        self.redact_json(&mut val);
                    }
                    m.insert(self.redact(&k), val);
                }
            }
            _ => {}
        }
    }
}
