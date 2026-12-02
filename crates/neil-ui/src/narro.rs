//! Browser checks (Narro) in the inspector: result cards built from a session's
//! `narro.requested` / `narro.result` events. Feature-free; the GUI only maps the cards.
use crate::{
    model::fmt_age,
    view::{InspBlock, Tone, clip},
};
use neil_core::Event;
use neil_runner::Redactor;
use std::collections::HashMap;

/// Most cards shown per session (newest first).
pub const MAX_CARDS: usize = 3;
/// Findings listed on a card.
pub const CARD_FINDINGS: usize = 3;
/// A requested check without a result this long is reported as interrupted (the window was
/// closed mid-run, or Neil restarted).
pub const STALE_SECS: i64 = 3 * 900 + 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NarroFinding {
    pub rule: String,
    pub evidence: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NarroCard {
    pub run: String,
    /// `UI test` / `Screenshot`.
    pub kind: String,
    pub url: String,
    /// `passed` / `failed` / `error` / `running` / `interrupted`.
    pub verdict: String,
    pub tone: Tone,
    /// `1 error · 2 warnings`, or the error of the check itself.
    pub summary: String,
    pub findings: Vec<NarroFinding>,
    /// Findings beyond [`CARD_FINDINGS`].
    pub more: usize,
    /// `file://` URL of the first screenshot, only for a well-formed path of this run.
    pub thumb: Option<String>,
    pub ago: String,
}

/// The screenshot path a result names is shown only if it looks exactly like what the
/// orchestrator writes: absolute, `<root>/<run>/shot-<n>.png`, no `..`, printable. The
/// orchestrator already checked the file itself; this keeps a stray DB value from pointing
/// the renderer anywhere else.
pub fn thumb_url(path: &str, run: &str) -> Option<String> {
    let p = std::path::Path::new(path);
    if !p.is_absolute()
        || path
            .chars()
            .any(|c| c.is_control() || matches!(c, '?' | '#' | '%'))
        || p.components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return None;
    }
    let name = p.file_name()?.to_str()?;
    let n = name.strip_prefix("shot-")?.strip_suffix(".png")?;
    if n.is_empty() || n.len() > 3 || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if p.parent()?.file_name()?.to_str()? != run {
        return None;
    }
    Some(format!("file://{}", path.replace(' ', "%20")))
}

fn plural(n: u64, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

fn kind_label(k: &str) -> String {
    match k {
        "ui_test" => "UI test".into(),
        "screenshot" => "Screenshot".into(),
        _ => "Check".into(),
    }
}

/// Result cards, newest first, at most [`MAX_CARDS`].
pub fn cards(events: &[Event], now: i64) -> Vec<NarroCard> {
    let red = Redactor::default();
    let s = |e: &Event, k: &str| {
        e.data
            .get(k)
            .and_then(|v| v.as_str())
            .map(|x| red.redact(x))
            .unwrap_or_default()
    };
    let n = |e: &Event, k: &str| e.data.get(k).and_then(|v| v.as_u64()).unwrap_or(0);
    let mut results: HashMap<String, &Event> = HashMap::new();
    for e in events.iter().filter(|e| e.kind == "narro.result") {
        results.insert(s(e, "run"), e);
    }
    let mut out = vec![];
    for req in events.iter().rev().filter(|e| e.kind == "narro.requested") {
        if out.len() == MAX_CARDS {
            break;
        }
        let run = s(req, "run");
        let age = now.saturating_sub(req.ts.unix_timestamp()).max(0);
        let mut c = NarroCard {
            run: run.clone(),
            kind: kind_label(&s(req, "kind")),
            url: clip(&s(req, "url"), 80),
            verdict: "running".into(),
            tone: Tone::Neutral,
            summary: "Running in a headless browser…".into(),
            findings: vec![],
            more: 0,
            thumb: None,
            ago: fmt_age(age as u64),
        };
        match results.get(&run) {
            None if age > STALE_SECS => {
                c.verdict = "interrupted".into();
                c.tone = Tone::Warn;
                c.summary = "No result: the check was cut off".into();
            }
            None => {}
            Some(r) => {
                let (errors, warnings) = (n(r, "errors"), n(r, "warnings"));
                c.verdict = match s(r, "verdict").as_str() {
                    v @ ("passed" | "failed") => v.into(),
                    _ => "error".into(),
                };
                c.tone = match c.verdict.as_str() {
                    "passed" => Tone::Good,
                    "failed" => Tone::Attention,
                    _ => Tone::Warn,
                };
                c.summary = if c.verdict == "error" {
                    let why = s(r, "error");
                    format!(
                        "Check did not complete: {}",
                        if why.is_empty() {
                            "unknown error".into()
                        } else {
                            clip(&why, 120)
                        }
                    )
                } else if req.data.get("kind").and_then(|v| v.as_str()) == Some("screenshot") {
                    "Captured".into()
                } else if errors + warnings == 0 {
                    "No errors or warnings".into()
                } else {
                    format!(
                        "{} · {}",
                        plural(errors, "error"),
                        plural(warnings, "warning")
                    )
                };
                let list = r
                    .data
                    .get("findings")
                    .and_then(|v| v.as_array())
                    .cloned()
                    .unwrap_or_default();
                c.more = list.len().saturating_sub(CARD_FINDINGS);
                c.findings = list
                    .iter()
                    .take(CARD_FINDINGS)
                    .map(|f| {
                        let g = |k: &str| {
                            f.get(k)
                                .and_then(|v| v.as_str())
                                .map(|x| red.redact(x))
                                .unwrap_or_default()
                        };
                        NarroFinding {
                            rule: clip(&g("rule"), 32),
                            evidence: clip(&g("evidence"), 90),
                            tone: match g("severity").as_str() {
                                "error" => Tone::Attention,
                                "warning" => Tone::Warn,
                                _ => Tone::Neutral,
                            },
                        }
                    })
                    .collect();
                c.thumb = r
                    .data
                    .get("shots")
                    .and_then(|v| v.as_array())
                    .and_then(|a| a.first())
                    .and_then(|p| p.as_str())
                    .and_then(|p| thumb_url(p, &run));
            }
        }
        out.push(c);
    }
    out
}

/// Inspector blocks for the cards (heights follow `neil.css`: card head 22, url 18, summary
/// 18, finding rows 34, thumbnail 150).
pub fn blocks(cards: &[NarroCard]) -> Vec<(InspBlock, f32)> {
    cards
        .iter()
        .enumerate()
        .map(|(i, c)| {
            let lead = if i == 0 { 34.0 } else { 0.0 };
            let mut h = lead + 26.0 + 22.0 + 18.0 + 18.0 + 34.0 * c.findings.len() as f32;
            if c.more > 0 {
                h += 18.0;
            }
            if c.thumb.is_some() {
                h += 156.0;
            }
            (InspBlock::Narro(i), h * 1.04)
        })
        .collect()
}

/// Splices the Narro blocks in before the timeline (after pull requests).
pub fn insert_blocks(all: &mut Vec<(InspBlock, f32)>, narro: Vec<(InspBlock, f32)>) {
    let at = all
        .iter()
        .position(|b| matches!(b.0, InspBlock::Timeline(_) | InspBlock::TimelineNone))
        .unwrap_or(all.len());
    all.splice(at..at, narro);
}

/// Timeline wording for the two event kinds.
pub fn timeline_label(e: &Event) -> Option<(String, String, Tone)> {
    let get = |k: &str| e.data.get(k).and_then(|v| v.as_str()).unwrap_or_default();
    let kind = kind_label(get("kind"));
    match e.kind.as_str() {
        "narro.requested" => Some((format!("You started a {kind}"), String::new(), Tone::You)),
        "narro.result" => Some(match get("verdict") {
            "passed" => (format!("{kind} passed"), String::new(), Tone::Good),
            "failed" => (format!("{kind} failed"), String::new(), Tone::Attention),
            _ => (
                format!("{kind} did not complete"),
                String::new(),
                Tone::Warn,
            ),
        }),
        _ => None,
    }
}
