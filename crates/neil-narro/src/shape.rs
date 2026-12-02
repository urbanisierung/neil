//! The only Narro commands Neil may run. A closed enum, rendered to argv (no shell, no string
//! exec); every value is a validated type. Mirrors `neil_runner::shape` for `gh`.
use crate::{NarroError, TargetUrl, Viewport};

/// Id that `narro explore start --json` prints (`[A-Za-z0-9_-]`, 1..=64).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExploreId(String);

impl ExploreId {
    pub fn new(s: &str) -> Result<Self, NarroError> {
        let ok = !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('-')
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if ok {
            Ok(Self(s.to_string()))
        } else {
            Err(NarroError::Output(format!("bad explore session id {s:?}")))
        }
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// File name of a screenshot inside a run's work dir: `shot-<n>.png`, nothing else.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShotName(pub u8);

impl ShotName {
    pub fn file_name(&self) -> String {
        format!("shot-{}.png", self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NarroShape {
    /// `narro capture-website <url> --output shot-N.png --width W --height H --delay MS [--full-page]`
    Capture {
        url: TargetUrl,
        out: ShotName,
        viewport: Viewport,
        full_page: bool,
        delay_ms: u32,
    },
    /// `narro explore start <url> --json --viewport WxH --dialogs dismiss` (headless, no login).
    ExploreStart { url: TargetUrl, viewport: Viewport },
    /// `narro explore stop --session <id>`
    ExploreStop { id: ExploreId },
    /// `narro explore stop`: the session started last *in this work dir* (Narro keeps its
    /// sessions under `./.narro/explore/`); only used when `start` printed no usable id.
    ExploreStopLast,
}

/// Flags a rendering may contain; anything else starting with `-` is refused.
const FLAGS: [&str; 9] = [
    "--output",
    "--width",
    "--height",
    "--delay",
    "--full-page",
    "--json",
    "--viewport",
    "--dialogs",
    "--session",
];

/// Narro options that must never appear: a visible / attached browser, saved logins,
/// secrets, person hand-over.
const FORBIDDEN: [&str; 5] = ["--headed", "--connect", "--auth", "--secret", "ask"];

impl NarroShape {
    pub const MAX_DELAY_MS: u32 = 30_000;

    pub fn name(&self) -> &'static str {
        match self {
            Self::Capture { .. } => "narro_capture",
            Self::ExploreStart { .. } => "narro_explore_start",
            Self::ExploreStop { .. } | Self::ExploreStopLast => "narro_explore_stop",
        }
    }

    /// argv after the program name.
    pub fn render(&self) -> Vec<String> {
        let s = |x: &str| x.to_string();
        match self {
            Self::Capture {
                url,
                out,
                viewport,
                full_page,
                delay_ms,
            } => {
                let mut v = vec![
                    s("capture-website"),
                    s(url.as_str()),
                    s("--output"),
                    out.file_name(),
                    s("--width"),
                    viewport.w.to_string(),
                    s("--height"),
                    viewport.h.to_string(),
                    s("--delay"),
                    (*delay_ms).min(Self::MAX_DELAY_MS).to_string(),
                ];
                if *full_page {
                    v.push(s("--full-page"));
                }
                v
            }
            Self::ExploreStart { url, viewport } => vec![
                s("explore"),
                s("start"),
                s(url.as_str()),
                s("--json"),
                s("--viewport"),
                viewport.to_string(),
                s("--dialogs"),
                s("dismiss"),
            ],
            Self::ExploreStop { id } => {
                vec![s("explore"), s("stop"), s("--session"), s(id.as_str())]
            }
            Self::ExploreStopLast => vec![s("explore"), s("stop")],
        }
    }
}

/// Last line of defence on a rendered argv: only known flags, no forbidden token, no control
/// characters, positional values never look like options.
pub fn deny_scan(argv: &[String]) -> Result<(), NarroError> {
    for a in argv {
        if a.chars().any(char::is_control) {
            return Err(NarroError::Denied("control character in argv".into()));
        }
        if FORBIDDEN.contains(&a.as_str()) {
            return Err(NarroError::Denied(format!("forbidden argument {a}")));
        }
        if a.starts_with('-') && !FLAGS.contains(&a.as_str()) {
            return Err(NarroError::Denied(format!("unknown option {a}")));
        }
    }
    Ok(())
}
