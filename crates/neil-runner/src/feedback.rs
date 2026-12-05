//! In-app feedback to the Neil project: builds a prefilled GitHub "new issue" link.
//!
//! Nothing is sent by Neil. The user reviews the issue on GitHub and submits it there. This
//! module is pure (no I/O, no process): the shell gathers [`EnvFacts`] and opens the link.
//!
//! Privacy contract (tested in `tests/feedback.rs`): the issue holds only
//! 1. the user's own title and text, scrubbed ([`scrub`]), and
//! 2. [`EnvFacts`] rendered by [`EnvFacts::lines`]: Neil version, build features, OS family
//!    and architecture, claude CLI version, GUI on/off. No other field exists to leak.
use crate::redact::Redactor;
use regex::Regex;
use std::sync::LazyLock;

/// The public repository feedback goes to.
pub const REPO: &str = "urbanisierung/neil";
/// Longest link Neil builds (browsers and GitHub accept more; some shells do not).
pub const MAX_URL: usize = 7000;
/// Longest title kept.
pub const MAX_TITLE: usize = 120;
/// Added to the text when it had to be cut to fit [`MAX_URL`].
pub const TRUNCATED_NOTE: &str = "\n\n[cut by Neil to fit the link]";

/// What the feedback is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Bug,
    Feature,
    Improvement,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Bug, Kind::Feature, Kind::Improvement];

    pub fn label(self) -> &'static str {
        match self {
            Kind::Bug => "Bug",
            Kind::Feature => "Feature request",
            Kind::Improvement => "Improvement",
        }
    }

    /// File name of the issue form in `.github/ISSUE_TEMPLATE/`.
    pub fn template(self) -> &'static str {
        match self {
            Kind::Bug => "bug.yml",
            Kind::Feature => "feature.yml",
            Kind::Improvement => "improvement.yml",
        }
    }

    /// The repository label, by name only (Neil never creates labels).
    pub fn issue_label(self) -> &'static str {
        match self {
            Kind::Bug => "bug",
            Kind::Feature => "enhancement",
            Kind::Improvement => "idea",
        }
    }

    /// Parses the CLI word (`bug`, `feature`, `idea`, and a few spellings).
    pub fn parse(s: &str) -> Option<Kind> {
        match s.trim().to_ascii_lowercase().as_str() {
            "bug" => Some(Kind::Bug),
            "feature" | "feat" | "request" => Some(Kind::Feature),
            "idea" | "improvement" | "improve" => Some(Kind::Improvement),
            _ => None,
        }
    }

    pub fn next(self) -> Kind {
        match self {
            Kind::Bug => Kind::Feature,
            Kind::Feature => Kind::Improvement,
            Kind::Improvement => Kind::Bug,
        }
    }

    pub fn prev(self) -> Kind {
        match self {
            Kind::Bug => Kind::Improvement,
            Kind::Feature => Kind::Bug,
            Kind::Improvement => Kind::Feature,
        }
    }
}

/// The only facts about this machine that may leave it. Fixed fields, no free text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvFacts {
    pub neil_version: String,
    /// Cargo features this binary was built with (`web`, `gui`, ...).
    pub features: Vec<String>,
    /// `linux`, `macos`, `windows` (the OS family).
    pub os: String,
    /// `x86_64`, `aarch64`, ...
    pub arch: String,
    /// Output of `claude --version`, reduced to the version number; `None` when not found.
    pub claude_version: Option<String>,
    pub gui: bool,
}

impl EnvFacts {
    /// Facts of this build. `features` are the caller's `cfg!(feature = ...)` names;
    /// `claude_output` is the raw text of `claude --version` (only a version number survives).
    pub fn new(features: &[&str], gui: bool, claude_output: Option<&str>) -> Self {
        Self {
            neil_version: env!("CARGO_PKG_VERSION").to_string(),
            features: features.iter().map(|f| (*f).to_string()).collect(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            claude_version: claude_output.and_then(parse_version),
            gui,
        }
    }

    /// The exact lines that go into the issue.
    pub fn lines(&self) -> Vec<String> {
        let feats = if self.features.is_empty() {
            "none".to_string()
        } else {
            self.features.join(", ")
        };
        vec![
            format!("Neil: {}", self.neil_version),
            format!("Build features: {feats}"),
            format!("OS: {} ({})", self.os, self.arch),
            format!(
                "claude CLI: {}",
                self.claude_version.as_deref().unwrap_or("not found")
            ),
            format!("GUI: {}", if self.gui { "on" } else { "off" }),
        ]
    }

    pub fn text(&self) -> String {
        self.lines().join("\n")
    }
}

static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(\d{1,4}\.\d{1,4}\.\d{1,4}(?:-[0-9A-Za-z.]{1,20})?)").unwrap());

/// The first `x.y.z` in a `--version` output; nothing else of the output is kept.
pub fn parse_version(s: &str) -> Option<String> {
    VERSION.captures(s).map(|c| c[1].to_string())
}

/// What a scrub changed, for the preview ("2 emails hidden").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scrubbed {
    pub text: String,
    /// `(what, how many)`, only counts above zero.
    pub found: Vec<(&'static str, usize)>,
}

impl Scrubbed {
    /// "2 secrets, 1 email" or empty.
    pub fn summary(&self) -> String {
        self.found
            .iter()
            .map(|(k, n)| format!("{n} {k}"))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

struct Pat {
    what: &'static str,
    re: Regex,
    to: &'static str,
}

static PATS: LazyLock<Vec<Pat>> = LazyLock::new(|| {
    let p = |what, re: &str, to| Pat {
        what,
        re: Regex::new(re).expect("static regex"),
        to,
    };
    vec![
        // user:password@ inside a URL (before the email rule would eat it).
        p(
            "url credentials",
            r"(?i)\b([a-z][a-z0-9+.-]{1,15}://)[^\s/@:]+(?::[^\s/@]*)?@",
            "${1}[hidden]@",
        ),
        p(
            "emails",
            r"\b[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+\b",
            "[email hidden]",
        ),
        p(
            "home paths",
            r"(?:/home|/Users|/root)(?:/[^\s'\x22`)>\]]*)?|(?i:[a-z]:\\Users\\[^\s'\x22`)>\]]*)",
            "[path hidden]",
        ),
    ]
});

/// Scrubs text the user wrote: tokens and secret assignments (the [`Redactor`]), credentials
/// in URLs, email addresses and home directories (including the real `$HOME`, passed as
/// `home`). Everything else stays: it is the user's own words and the preview shows it.
pub fn scrub(text: &str, home: Option<&str>) -> Scrubbed {
    let mut found: Vec<(&'static str, usize)> = Vec::new();
    let r = Redactor::default();
    let red = r.redact(text);
    let n = red
        .matches("[REDACTED]")
        .count()
        .saturating_sub(text.matches("[REDACTED]").count());
    if n > 0 {
        found.push(("secrets", n));
    }
    let mut out = red;
    for p in PATS.iter() {
        let n = p.re.find_iter(&out).count();
        if n > 0 {
            out = p.re.replace_all(&out, p.to).into_owned();
            found.push((p.what, n));
        }
    }
    if let Some(h) = home.map(str::trim).filter(|h| h.len() > 1) {
        let re = Regex::new(&format!(r"{}(?:/[^\s'\x22`)>\]]*)?", regex::escape(h)))
            .expect("escaped regex");
        let n = re.find_iter(&out).count();
        if n > 0 {
            out = re.replace_all(&out, "[path hidden]").into_owned();
            found.push(("home paths", n));
        }
    }
    Scrubbed { text: out, found }
}

/// What the user typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub include_env: bool,
}

/// The finished issue: [`Built::preview`] is exactly what [`Built::url`] carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    pub kind: Kind,
    pub title: String,
    pub description: String,
    /// `None` when the user left the environment out.
    pub environment: Option<String>,
    pub url: String,
    pub scrubbed: Scrubbed,
    pub truncated: bool,
}

impl Built {
    /// Plain-text preview of every field in the link, in order.
    pub fn preview(&self) -> String {
        let mut s = format!(
            "Title: {}\nLabel: {}\n\n{}",
            self.title,
            self.kind.issue_label(),
            self.description
        );
        if let Some(e) = &self.environment {
            s.push_str("\n\nEnvironment:\n");
            s.push_str(e);
        }
        s
    }
}

/// Percent-encodes everything but RFC 3986 unreserved characters.
pub fn encode(s: &str) -> String {
    let mut o = String::with_capacity(s.len() * 3 / 2);
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
    }
    o
}

fn url_for(kind: Kind, title: &str, description: &str, environment: Option<&str>) -> String {
    let mut u = format!(
        "https://github.com/{REPO}/issues/new?template={}&labels={}&title={}&description={}",
        encode(kind.template()),
        encode(kind.issue_label()),
        encode(title),
        encode(description)
    );
    if let Some(e) = environment {
        u.push_str("&environment=");
        u.push_str(&encode(e));
    }
    u
}

/// Builds the issue. The text is scrubbed, cut to fit [`MAX_URL`] (with a note) and encoded.
pub fn build(d: &Draft, env: &EnvFacts, home: Option<&str>) -> Built {
    let title_s = scrub(d.title.trim(), home);
    let text_s = scrub(d.text.trim(), home);
    let title: String = title_s
        .text
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(MAX_TITLE)
        .collect();
    let environment = d.include_env.then(|| env.text());
    let env_ref = environment.as_deref();
    let mut description = text_s.text.clone();
    let mut truncated = false;
    if url_for(d.kind, &title, &description, env_ref).len() > MAX_URL {
        truncated = true;
        let chars: Vec<char> = text_s.text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cand: String = chars[..mid].iter().collect::<String>() + TRUNCATED_NOTE;
            if url_for(d.kind, &title, &cand, env_ref).len() <= MAX_URL {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        description = chars[..lo].iter().collect::<String>() + TRUNCATED_NOTE;
    }
    let url = url_for(d.kind, &title, &description, env_ref);
    let mut found = title_s.found;
    for (k, n) in text_s.found {
        match found.iter_mut().find(|(w, _)| *w == k) {
            Some((_, c)) => *c += n,
            None => found.push((k, n)),
        }
    }
    Built {
        kind: d.kind,
        title,
        description,
        environment,
        url,
        scrubbed: Scrubbed {
            text: String::new(),
            found,
        },
        truncated,
    }
}
