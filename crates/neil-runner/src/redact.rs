use crate::secret::Secret;
use regex::Regex;
use serde_json::Value;
use std::sync::{LazyLock, RwLock};
use zeroize::Zeroizing;

const MASK: &str = "[REDACTED]";

static PATTERNS: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let p = |re: &str, rep: &'static str| (Regex::new(re).expect("static regex"), rep);
    vec![
        // A block cut by a clip has no END line: mask to the end of the input then.
        p(
            r"-----BEGIN [A-Z0-9 ]+-----[\s\S]*?(?:-----END [A-Z0-9 ]+-----|\z)",
            MASK,
        ),
        p(r"github_pat_[A-Za-z0-9_]{10,}", MASK),
        p(r"\bgh[pousr]_[A-Za-z0-9]{10,}", MASK),
        p(r"\b(?:xox[baprse]|xapp)-[A-Za-z0-9-]{6,}", MASK),
        p(r"\bnpm_[A-Za-z0-9]{36}\b", MASK),
        p(r"\bglpat-[A-Za-z0-9_-]{20,}", MASK),
        p(r"\bAIza[0-9A-Za-z_-]{35}", MASK),
        p(r"\b[sr]k_live_[A-Za-z0-9]{10,}", MASK),
        // JWT: three base64url parts, the first two start like `{"`.
        p(
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}",
            MASK,
        ),
        p(r"\bsk-ant-[A-Za-z0-9_-]{6,}", MASK),
        p(r"\bsk-[A-Za-z0-9_-]{12,}", MASK),
        p(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b", MASK),
        p(r"https?://hooks\.slack\.com/services/[A-Za-z0-9/_-]+", MASK),
        // Neil's web surface launch token (`/auth/<64 hex>`).
        p(r"(/auth/)[0-9a-fA-F]{64}\b", "${1}[REDACTED]"),
        p(r"(?i)\b(bearer)\s+[A-Za-z0-9._~+/=-]+", "${1} [REDACTED]"),
        // Only after `authorization`: "basic" alone is an ordinary word.
        p(
            r#"(?i)(authorization["']?\s*[=:]\s*["']?basic\s+)[A-Za-z0-9+/_=-]+"#,
            "${1}[REDACTED]",
        ),
        // `scheme://user:pass@host`; a bare `user@host` (ssh://git@...) is not a secret.
        p(
            r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]+:[^\s/@]+@",
            "${1}[REDACTED]@",
        ),
        p(
            r#"(?i)([A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key)[A-Za-z0-9_-]*"?\s*[=:]\s*["']?)[^\s"'&,;}\]]+"#,
            "${1}[REDACTED]",
        ),
        // A quoted value with spaces: the rule above masked its first word, so take the rest
        // up to the closing quote (keeps the quotes, JSON stays well-formed).
        p(
            r#"(?i)([A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key)[A-Za-z0-9_-]*"?\s*[=:]\s*["'])\[REDACTED\][^"'\n]+(["'])"#,
            "${1}[REDACTED]${2}",
        ),
        // A secret-like flag with its value after a space: `--token abc`, `--api-key "a b"`.
        // A value that starts with `-` is the next flag, so `--token-stdin --json` is left alone.
        p(
            r#"(?i)((?:^|\s)--?[A-Za-z0-9_-]*(?:token|secret|password|passwd|api[_-]?key)[A-Za-z0-9_-]*[ \t]+)(?:"[^"]*"|'[^']*'|[^\s"'-][^\s"']*)"#,
            "${1}[REDACTED]",
        ),
    ]
});

/// Extra patterns for free text of the user's (a prompt snippet): e-mail addresses and
/// credentials inside a URL (`scheme://user:pass@host`).
static PRIVATE: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    let p = |re: &str, rep: &'static str| (Regex::new(re).expect("static regex"), rep);
    vec![
        p(
            r"(?i)\b([a-z][a-z0-9+.-]*://)[^\s/@:]+(?::[^\s/@]*)?@",
            "${1}[REDACTED]@",
        ),
        p(r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b", "[email]"),
    ]
});

static SECRET_KEY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)token|secret|password|passwd|api[_-]?key").expect("static regex")
});

/// Shortest value [`register_secret`] keeps: shorter ones would mask ordinary words.
pub const MIN_REGISTERED_LEN: usize = 8;

/// Every secret value this process has resolved (keychain, env, stdin), longest first.
/// Shared by all [`Redactor`]s, so a log line, event or web reply that echoes a secret
/// with no known prefix is still masked.
static REGISTERED: LazyLock<RwLock<Vec<Zeroizing<String>>>> =
    LazyLock::new(|| RwLock::new(Vec::new()));

/// Adds a resolved secret value to the process-wide set every [`Redactor`] masks.
/// Values shorter than [`MIN_REGISTERED_LEN`] (after trimming) are ignored.
pub fn register_secret(v: &str) {
    let v = v.trim();
    if v.chars().count() < MIN_REGISTERED_LEN {
        return;
    }
    let mut set = REGISTERED.write().unwrap_or_else(|p| p.into_inner());
    if set.iter().any(|e| e.as_str() == v) {
        return;
    }
    set.push(Zeroizing::new(v.to_string()));
    set.sort_by_key(|s| std::cmp::Reverse(s.len()));
}

/// Registers the value of every variable whose name looks secret (`token`, `secret`,
/// `password`, `api_key`), e.g. `GH_TOKEN` or `ANTHROPIC_API_KEY` from the process env.
pub fn register_env_secrets(vars: impl IntoIterator<Item = (String, String)>) {
    for (k, v) in vars {
        if SECRET_KEY.is_match(&k) {
            register_secret(&v);
        }
    }
}

/// Redacts known secret patterns, exact secrets given to it and every registered secret.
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
        for e in REGISTERED.read().unwrap_or_else(|p| p.into_inner()).iter() {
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

    /// [`Redactor::redact`] plus e-mail addresses and URL credentials: for free text of the
    /// user's that is stored (a prompt snippet), not only logged.
    pub fn redact_private(&self, s: &str) -> String {
        let mut out = self.redact(s);
        for (re, rep) in PRIVATE.iter() {
            if re.is_match(&out) {
                out = re.replace_all(&out, *rep).into_owned();
            }
        }
        out
    }

    /// Output of `gh api -i` (status line, headers, blank line, body). A JSON body is
    /// redacted value by value, so it stays valid JSON: the text patterns can cut a quote
    /// or a brace (`"secret_scanning": {` or `token: \"x\"` in a commit message) and leave
    /// a body no parser reads. Anything else is redacted as text.
    pub fn redact_http(&self, raw: &str) -> String {
        let split = [("\r\n\r\n", 4), ("\n\n", 2)]
            .iter()
            .filter_map(|(sep, n)| raw.find(sep).map(|i| i + n))
            .min();
        if let Some(at) = split.filter(|_| raw.starts_with("HTTP/"))
            && let Ok(mut v) = serde_json::from_str::<Value>(&raw[at..])
        {
            self.redact_json(&mut v);
            return format!("{}{v}", self.redact(&raw[..at]));
        }
        self.redact(raw)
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

#[cfg(test)]
mod private_tests {
    use super::Redactor;

    #[test]
    fn masks_emails_and_url_credentials() {
        let r = Redactor::default();
        let o = r.redact_private(
            "mail a.b+c@example.com, clone https://bob:hunter2@git.host/x.git or ssh://deploy@h/x; token=abc123 ghp_abcdefghijklmnopqrstuvwxyz0123456789",
        );
        for bad in [
            "a.b+c@example.com",
            "bob",
            "hunter2",
            "deploy",
            "abc123",
            "ghp_",
        ] {
            assert!(!o.contains(bad), "{bad} in {o}");
        }
        assert!(o.contains("git.host/x.git") && o.contains("[email]"), "{o}");
    }
}
