//! Allow/deny argument patterns. A pattern is whitespace-separated tokens matched
//! against the argv after the binary: a literal token matches itself, `*` matches
//! exactly one argument, and a trailing `*` matches any remaining arguments (zero or
//! more). Deny wins over allow; no allow pattern ⇒ everything denied (fail closed).
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArgPattern {
    tokens: Vec<String>,
}

/// Characters that would change meaning if a pattern is rendered into a Claude
/// `Bash(...)` permission rule. Rejected in every pattern so one rule set serves both.
const SHELL_META: &[char] = &[
    ';', '&', '|', '$', '`', '<', '>', '(', ')', '\\', '"', '\'', '\n', '\r', '\0', ':', '{', '}',
    '!',
];

impl ArgPattern {
    pub fn parse(s: &str) -> Result<Self, String> {
        let tokens: Vec<String> = s.split_whitespace().map(String::from).collect();
        if tokens.is_empty() {
            return Err("empty pattern".into());
        }
        for t in &tokens {
            if let Some(c) = t.chars().find(|c| SHELL_META.contains(c)) {
                return Err(format!("pattern {s:?}: character {c:?} not allowed"));
            }
            if t != "*" && t.contains('*') {
                return Err(format!(
                    "pattern {s:?}: `*` must be a whole token (`pr view *`)"
                ));
            }
        }
        Ok(Self { tokens })
    }

    pub fn tokens(&self) -> &[String] {
        &self.tokens
    }

    /// True when the last token is `*` (open-ended).
    pub fn open(&self) -> bool {
        self.tokens.last().is_some_and(|t| t == "*")
    }

    /// Literal tokens before the first `*`.
    pub fn literal_prefix(&self) -> &[String] {
        let n = self
            .tokens
            .iter()
            .position(|t| t == "*")
            .unwrap_or(self.tokens.len());
        &self.tokens[..n]
    }

    pub fn matches(&self, args: &[String]) -> bool {
        let (body, open) = if self.open() {
            (&self.tokens[..self.tokens.len() - 1], true)
        } else {
            (&self.tokens[..], false)
        };
        if args.len() < body.len() || (!open && args.len() != body.len()) {
            return false;
        }
        body.iter().zip(args).all(|(p, a)| p == "*" || p == a)
    }
}

impl fmt::Display for ArgPattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.tokens.join(" "))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Allowed,
    Denied(String),
}

/// Deny wins; then the first matching allow; otherwise denied.
pub fn check(allow: &[ArgPattern], deny: &[ArgPattern], args: &[String]) -> Verdict {
    if let Some(a) = args.iter().find(|a| a.contains('\0')) {
        return Verdict::Denied(format!("argument {a:?} contains NUL"));
    }
    if let Some(d) = deny.iter().find(|d| d.matches(args)) {
        return Verdict::Denied(format!("matches deny pattern `{d}`"));
    }
    if allow.iter().any(|p| p.matches(args)) {
        Verdict::Allowed
    } else if allow.is_empty() {
        Verdict::Denied("no allow patterns configured".into())
    } else {
        Verdict::Denied("matches no allow pattern".into())
    }
}
