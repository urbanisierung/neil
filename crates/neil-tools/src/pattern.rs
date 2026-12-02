//! Allow/deny argument patterns, matched against the argv after the binary.
//!
//! A pattern is whitespace-separated tokens. A *flag* is a token that starts with `-`
//! and is longer than one character (`-n`, `--web`, `--`); a lone `-` is an operand.
//!
//! **Allow** patterns match positionally:
//! - a literal token matches exactly that argument;
//! - `*` matches exactly one argument that is not a flag, and a trailing `*` matches
//!   any number (zero or more) of remaining non-flag arguments;
//! - `**` (only as the last token) matches any remaining arguments, flags included —
//!   the explicit opt-in for "any flags";
//! - an argument that follows a literal `--` argument is an operand, so `*` matches it
//!   even if it starts with `-` (`--` itself is a flag: only a literal `--` or `**`
//!   matches it).
//!
//! **Deny** patterns: a pattern without flag tokens matches positionally with `*`
//! matching any argument (flags included) and a trailing `*` / `**` matching any rest.
//! A pattern with flag tokens matches when its leading literal words (those before the
//! first `*`, `**` or flag) equal the first arguments, **and** every flag it names
//! appears anywhere in the argv: as `--flag`, `--flag=value`, an abbreviation
//! (`--we` for `--web`), or, for a one-letter flag `-w`, inside a short-option cluster
//! (`-cw`). A literal right after a flag is that flag's value (`-n kube-system` also
//! matches `-nkube-system`, `-n=kube-system`, `--namespace=…` is a different flag).
//! Flags after `--` are still counted (wider deny is safe). Deny cannot know a tool's
//! aliases (`-w` for `--web`): prefer narrow allow patterns.
//!
//! Deny wins over allow; no allow pattern ⇒ everything denied (fail closed).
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

/// A flag (option) token: starts with `-` and is not a lone `-`.
pub fn is_flag(s: &str) -> bool {
    s.len() > 1 && s.starts_with('-')
}

fn wild(t: &str) -> bool {
    t == "*" || t == "**"
}

impl ArgPattern {
    pub fn parse(s: &str) -> Result<Self, String> {
        let tokens: Vec<String> = s.split_whitespace().map(String::from).collect();
        if tokens.is_empty() {
            return Err("empty pattern".into());
        }
        for (i, t) in tokens.iter().enumerate() {
            if let Some(c) = t.chars().find(|c| SHELL_META.contains(c)) {
                return Err(format!("pattern {s:?}: character {c:?} not allowed"));
            }
            if !wild(t) && t.contains('*') {
                return Err(format!(
                    "pattern {s:?}: `*` must be a whole token (`pr view *`)"
                ));
            }
            if t == "**" && i + 1 != tokens.len() {
                return Err(format!(
                    "pattern {s:?}: `**` is only allowed as the last token"
                ));
            }
        }
        Ok(Self { tokens })
    }

    pub fn tokens(&self) -> &[String] {
        &self.tokens
    }

    /// True when the last token is `*` or `**` (open-ended).
    pub fn open(&self) -> bool {
        self.tokens.last().is_some_and(|t| wild(t))
    }

    /// True when the last token is `**` (any rest, flags included).
    pub fn open_any(&self) -> bool {
        self.tokens.last().is_some_and(|t| t == "**")
    }

    /// Literal tokens before the first wildcard.
    pub fn literal_prefix(&self) -> &[String] {
        let n = self
            .tokens
            .iter()
            .position(|t| wild(t))
            .unwrap_or(self.tokens.len());
        &self.tokens[..n]
    }

    /// Leading literal words before the first wildcard or flag (a deny pattern's
    /// positional part).
    pub fn positional_prefix(&self) -> &[String] {
        let n = self
            .tokens
            .iter()
            .position(|t| wild(t) || is_flag(t))
            .unwrap_or(self.tokens.len());
        &self.tokens[..n]
    }

    /// Allow semantics (see the module docs).
    pub fn matches(&self, args: &[String]) -> bool {
        let (body, rest) = match self.tokens.last().map(String::as_str) {
            Some("**") => (&self.tokens[..self.tokens.len() - 1], Some(true)),
            Some("*") => (&self.tokens[..self.tokens.len() - 1], Some(false)),
            _ => (&self.tokens[..], None),
        };
        if args.len() < body.len() || (rest.is_none() && args.len() != body.len()) {
            return false;
        }
        let dd = args.iter().position(|a| a == "--");
        let operand = |i: usize| !is_flag(&args[i]) || dd.is_some_and(|d| i > d);
        let body_ok = body
            .iter()
            .enumerate()
            .all(|(i, p)| if p == "*" { operand(i) } else { *p == args[i] });
        body_ok
            && match rest {
                Some(false) => (body.len()..args.len()).all(operand),
                _ => true,
            }
    }

    /// Deny semantics (see the module docs). Always at least as wide as the
    /// positional reading of the pattern.
    pub fn matches_deny(&self, args: &[String]) -> bool {
        let Some(first_flag) = self.tokens.iter().position(|t| is_flag(t)) else {
            return self.matches_positional_any(args);
        };
        let pre = self.positional_prefix();
        if args.len() < pre.len() || pre.iter().zip(args).any(|(p, a)| p != a) {
            return false;
        }
        let toks = &self.tokens[first_flag..];
        let mut specs: Vec<(&str, Option<&str>)> = vec![];
        for (i, t) in toks.iter().enumerate() {
            if is_flag(t) {
                specs.push((t, None));
            } else if !wild(t)
                && i > 0
                && is_flag(&toks[i - 1])
                && let Some(last) = specs.last_mut()
            {
                last.1 = Some(t);
            }
            // Other words after the first flag are ignored (a wider deny is safe).
        }
        specs.iter().all(|(f, v)| flag_present(args, f, *v))
    }

    /// Old positional reading: `*` = any one argument, trailing `*`/`**` = any rest.
    fn matches_positional_any(&self, args: &[String]) -> bool {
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

/// Whether flag `f` (with value `v`, if given) appears anywhere in `args`.
fn flag_present(args: &[String], f: &str, v: Option<&str>) -> bool {
    let next_is = |i: usize| v.is_none_or(|v| args.get(i + 1).is_some_and(|a| a == v));
    let inline_is = |val: &str| v.is_none_or(|v| val == v);
    args.iter().enumerate().any(|(i, a)| {
        if a == "--" || !is_flag(a) {
            return false;
        }
        if let Some(long) = f.strip_prefix("--") {
            let Some(arg) = a.strip_prefix("--") else {
                return false;
            };
            let (name, val) = match arg.split_once('=') {
                Some((n, val)) => (n, Some(val)),
                None => (arg, None),
            };
            // `--web`, and abbreviations (`--we`) that getopt-style parsers accept.
            if name.is_empty() || !long.starts_with(name) {
                return false;
            }
            return match val {
                Some(val) => inline_is(val),
                None => next_is(i),
            };
        }
        let short = &f[1..];
        if a == f {
            return next_is(i);
        }
        if let Some(val) = a.strip_prefix(f).and_then(|r| r.strip_prefix('=')) {
            return inline_is(val);
        }
        // One-letter flag: also inside a cluster (`-cw`, `-nprod`).
        let mut sc = short.chars();
        if let (Some(c), None) = (sc.next(), sc.next())
            && !a.starts_with("--")
            && let Some(pos) = a[1..].find(c)
        {
            let tail = &a[1 + pos + c.len_utf8()..];
            return match v {
                None => true,
                Some(v) => {
                    tail == v || tail.strip_prefix('=') == Some(v) || {
                        tail.is_empty() && next_is(i)
                    }
                }
            };
        }
        false
    })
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
    if let Some(d) = deny.iter().find(|d| d.matches_deny(args)) {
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
