use crate::decision::{Form, locate_vt};
use crate::engine::VtEngine;
use regex::Regex;
use sha2::{Digest, Sha256};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DecisionKind {
    YesNo,
    Numbered(u8),
    FreeText,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionPrompt {
    pub kind: DecisionKind,
    pub line: String,
    /// Hash of the prompt's own rows only (question through last option, or the yes / no
    /// line). Chrome below the prompt (hints, the `N% context` status line) is not part of
    /// it, so it identifies "this prompt" across status-line redraws. The whole-screen
    /// [`Probe::fingerprint`] is what guards are bound to.
    pub fp: [u8; 32],
    /// Hash of the whole dialog: the prompt's rows and the rows above them up to the dialog's
    /// edge (its box top or rule, else the screen top), e.g. the command a permission menu
    /// asks about. An answer decided on one dialog is bound to it with this.
    pub dialog: [u8; 32],
}

#[derive(Clone, Debug)]
pub struct Probe {
    pub decision: Option<DecisionPrompt>,
    pub context_pct: Option<u8>,
    /// Percent from a `/context` report on screen (`52k/200k tokens (26%)`); canonical.
    pub context_report_pct: Option<u8>,
    pub fingerprint: [u8; 32],
}

/// Screen patterns that are not prompts. What counts as a pending prompt is deliberately not
/// a pattern: [`crate::decision`] alone decides it (one parser for probe, card and event).
pub struct ProbePatterns {
    pub context: Regex,
}

impl Default for ProbePatterns {
    fn default() -> Self {
        Self {
            context: Regex::new(
                r"(?i)(?:(\d{1,3})% context(?: (used|left|remaining))?|context left until auto-compact: (\d{1,3})%|context low \((\d{1,3})% remaining\)|(\d{1,3})% until auto-compact|(auto-compact next))",
            )
            .expect("static regex"),
        }
    }
}

/// Probe the live screen. `decision` is only set for a prompt that is *pending* by the
/// anchoring rule of [`crate::decision`]: prompt-shaped, the last meaningful content on
/// screen (only blank lines, box borders, known key-hint footers and the context status
/// line may follow), not the wrapped tail of a longer line (judged with the engine's wrap flags and width)
/// and with the terminal cursor at or just below it. An old prompt that
/// scrolled up above later output, or a `(y/n)` inside a diff or a log, is not a decision.
pub fn probe(vt: &dyn VtEngine, pats: &ProbePatterns) -> Probe {
    let text = vt.screen_text();
    let mut fp = [0u8; 32];
    fp.copy_from_slice(&Sha256::digest(text.as_bytes()));
    // The bottom-most figure: the live status line, not an old one in the transcript above.
    let context_pct = pats.context.captures_iter(&text).last().and_then(|c| {
        let n = |i| c.get(i).and_then(|m| m.as_str().parse::<u32>().ok());
        if c.get(6).is_some() {
            // "auto-compact next": the window is full
            return Some(100);
        }
        // Used share. Claude Code prints either "N% context used" or a *left* figure.
        let used = match (n(1), c.get(2).map(|m| m.as_str().to_lowercase())) {
            (Some(v), Some(w)) if w == "used" => v,
            (Some(v), Some(_)) => 100u32.saturating_sub(v.min(100)),
            (Some(v), None) => v,
            _ => 100u32.saturating_sub(n(3).or(n(4)).or(n(5))?.min(100)),
        };
        Some(used.min(100) as u8)
    });
    let context_report_pct = crate::context::parse_context_usage(&text).map(|c| c.pct.min(100));
    let decision = locate_vt(vt, &text)
        .filter(|f| f.decision.pending)
        .map(|f| DecisionPrompt {
            kind: match f.form {
                Form::YesNo => DecisionKind::YesNo,
                Form::Free => DecisionKind::FreeText,
                Form::Menu => {
                    let max = f.decision.options.iter().map(|o| o.number).max();
                    DecisionKind::Numbered(max.unwrap_or(1))
                }
            },
            line: f.line,
            fp: Sha256::digest(f.rows.join("\n").as_bytes()).into(),
            dialog: Sha256::digest(f.dialog.join("\n").as_bytes()).into(),
        });
    Probe {
        decision,
        context_pct,
        context_report_pct,
        fingerprint: fp,
    }
}
