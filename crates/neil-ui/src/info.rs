//! Session info panel (`Shift+S`): environment, context use, connectors and the linked
//! pull request of the selected session, like Claude Code's session sidebar. Pure: built
//! from what Neil really has. A field Neil cannot know is `None` and paints as [`DASH`]
//! with the reason beside it — never guessed.

use crate::model::{PrInfo, SessionDetail, fmt_age};
use crate::view::Tone;
use neil_board::SessionView;
use neil_core::Location;
use neil_vt::context::ContextUsage;

/// What an unknown field paints as.
pub const DASH: &str = "—";

/// One `label: value` line; `value: None` paints as [`DASH`] with `why` as the hint.
#[derive(Clone, Debug, PartialEq)]
pub struct InfoField {
    pub label: &'static str,
    pub value: Option<String>,
    pub why: &'static str,
}

impl InfoField {
    fn new(label: &'static str, value: Option<String>, why: &'static str) -> Self {
        Self { label, value, why }
    }
    pub fn shown(&self) -> &str {
        self.value.as_deref().unwrap_or(DASH)
    }
}

/// One legend row of the context bar.
#[derive(Clone, Debug, PartialEq)]
pub struct CtxRow {
    pub label: String,
    /// `13.4k`
    pub tokens: String,
    /// `6.7%`
    pub pct: String,
    /// Share of the bar (0–100); free space is not drawn (it is the bar's background).
    pub width: f32,
    /// CSS key of the swatch colour (`sys`, `tools`, `mcp`, `msg`, `mem`, `skills`, `buf`, `free`, `other`).
    pub key: &'static str,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct InfoContext {
    /// Percent of the window in use.
    pub pct_used: Option<u8>,
    /// `true` when `pct_used` comes from the status line (no `/context` report yet): shown as `~N%`.
    pub is_estimate: bool,
    /// `70k / 200k tokens`
    pub totals: Option<String>,
    pub model: Option<String>,
    pub rows: Vec<CtxRow>,
    /// Where the numbers come from (`/context, 2m ago`), or how to get them.
    pub source: String,
    pub mcp_tools: Vec<String>,
    pub memory_files: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct InfoPr {
    pub repo: String,
    pub number: u64,
    pub title: Option<String>,
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
    /// `7 failing`, `checks pass`, `checks running`, `no checks`; `None` = not polled yet.
    pub ci: Option<String>,
    pub ci_tone: Tone,
    /// Other pull requests linked to the session.
    pub more: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionInfo {
    pub title: String,
    pub environment: Vec<InfoField>,
    pub context: InfoContext,
    pub connectors: InfoField,
    pub pr: Option<InfoPr>,
}

/// The last `/context` report seen for a session and when (unix secs).
pub type SeenContext = (ContextUsage, i64);

/// `13 400` → `13.4k`, `200 000` → `200k`, `1 000 000` → `1M`, `611` → `611`.
pub fn short_tokens(n: u64) -> String {
    let f = |v: f64, unit: &str| {
        let s = format!("{v:.1}");
        format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
    };
    match n {
        0..1_000 => n.to_string(),
        1_000..1_000_000 => f(n as f64 / 1_000.0, "k"),
        _ => f(n as f64 / 1_000_000.0, "M"),
    }
}

fn row_key(label: &str) -> &'static str {
    match label.to_ascii_lowercase().as_str() {
        "system prompt" => "sys",
        "system tools" => "tools",
        "mcp tools" => "mcp",
        "messages" => "msg",
        "memory files" => "mem",
        "skills" | "custom agents" => "skills",
        "autocompact buffer" => "buf",
        "free space" => "free",
        _ => "other",
    }
}

fn context(
    status: Option<neil_rules::ContextUsage>,
    seen: Option<&SeenContext>,
    now: i64,
) -> InfoContext {
    let Some((c, at)) = seen else {
        return InfoContext {
            pct_used: status.map(|u| u.percent),
            is_estimate: status.is_some_and(|u| u.is_estimate),
            source: match status {
                Some(_) => {
                    "estimate from the status line · run /context in the session for the breakdown"
                }
                None => "not reported yet · run /context in the session",
            }
            .into(),
            ..Default::default()
        };
    };
    InfoContext {
        pct_used: Some(c.pct),
        is_estimate: false,
        totals: Some(format!(
            "{} / {} tokens",
            short_tokens(c.used),
            short_tokens(c.max)
        )),
        model: c.model.clone(),
        rows: c
            .rows
            .iter()
            .map(|r| {
                let key = row_key(&r.label);
                CtxRow {
                    label: r.label.clone(),
                    tokens: short_tokens(r.tokens),
                    pct: format!("{:.1}%", r.pct),
                    width: if key == "free" {
                        0.0
                    } else {
                        r.pct.clamp(0.0, 100.0)
                    },
                    key,
                }
            })
            .collect(),
        source: format!(
            "/context, {} ago",
            fmt_age(now.saturating_sub(*at).max(0) as u64)
        ),
        mcp_tools: c.mcp_tools.clone(),
        memory_files: c.memory_files.clone(),
    }
}

fn ci(p: &PrInfo) -> (Option<String>, Tone) {
    match (p.checks.as_deref(), p.checks_failing) {
        (Some("failure"), Some(n)) if n > 0 => (Some(format!("{n} failing")), Tone::Attention),
        (Some("failure"), _) => (Some("checks failing".into()), Tone::Attention),
        (Some("pending"), _) => (Some("checks running".into()), Tone::Warn),
        (Some("success"), _) => (Some("checks pass".into()), Tone::Good),
        (Some("none"), _) => (Some("no checks".into()), Tone::Neutral),
        _ => (None, Tone::Neutral),
    }
}

fn pr(prs: &[PrInfo]) -> Option<InfoPr> {
    // The newest tracked pull request is the session's change.
    let p = prs.iter().max_by_key(|p| p.updated_at)?;
    let (ci, ci_tone) = ci(p);
    Some(InfoPr {
        repo: p.repo.clone(),
        number: p.number,
        title: p.title.clone().filter(|t| !t.is_empty()),
        additions: p.additions,
        deletions: p.deletions,
        ci,
        ci_tone,
        more: prs.len() - 1,
    })
}

/// The panel for one session. `seen` is the newest `/context` report read off its screen.
pub fn session_info(s: &SessionView, d: &SessionDetail, seen: Option<&SeenContext>) -> SessionInfo {
    let newest = d.prs.iter().max_by_key(|p| p.updated_at);
    let branch = newest.and_then(|p| p.head_ref.clone());
    let mut environment = vec![
        InfoField::new(
            "Environment",
            d.environment.clone().filter(|e| !e.is_empty()),
            "not recorded",
        ),
        InfoField::new("Repository", s.facts.repo.clone(), "no repository"),
        InfoField::new("Branch", branch, "known once a pull request is linked"),
    ];
    environment.push(InfoField::new(
        "Where",
        Some(
            match s.location {
                Location::Cloud => "cloud",
                Location::Local => "this machine",
            }
            .into(),
        ),
        "",
    ));
    environment.push(InfoField::new("Agent", Some(s.agent.to_string()), ""));
    SessionInfo {
        title: s.title.clone(),
        environment,
        // Neil reads context usage off Claude Code's screen only; never guessed otherwise.
        context: if s.agent.screen_signals() {
            context(s.facts.context, seen, d.now)
        } else {
            InfoContext {
                source: format!("not supported for {}", s.agent),
                ..Default::default()
            }
        },
        connectors: InfoField::new(
            "Connectors",
            None,
            "claude.ai does not report a session's connectors to Neil",
        ),
        pr: pr(&d.prs),
    }
}
