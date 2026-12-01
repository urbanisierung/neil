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
}

#[derive(Clone, Debug)]
pub struct Probe {
    pub decision: Option<DecisionPrompt>,
    pub context_pct: Option<u8>,
    pub fingerprint: [u8; 32],
}

pub struct ProbePatterns {
    pub decision: Vec<Regex>,
    pub context: Regex,
}

impl Default for ProbePatterns {
    fn default() -> Self {
        let re = |s: &str| Regex::new(s).expect("static regex");
        Self {
            decision: vec![
                re(r"\(y/n\)|\[y/N\]|\[Y/n\]"),
                re(r"[❯>]\s*1\.\s"),
                re(r"Do you want to"),
            ],
            context: re(r"(\d{1,3})% context"),
        }
    }
}

pub fn probe(vt: &dyn VtEngine, pats: &ProbePatterns) -> Probe {
    let text = vt.screen_text();
    let mut fp = [0u8; 32];
    fp.copy_from_slice(&Sha256::digest(text.as_bytes()));
    let context_pct = pats
        .context
        .captures(&text)
        .and_then(|c| c.get(1)?.as_str().parse::<u32>().ok())
        .map(|v| v.min(100) as u8);
    let lines: Vec<&str> = text.lines().collect();
    let numbered = |l: &str| {
        // A menu drawn inside a box (`│ ❯ 1. Yes │`) is still a menu.
        let t = crate::decision::clean(l)
            .trim_start_matches(|c: char| c == '❯' || c == '>' || c.is_whitespace());
        t.split_once('.')
            .and_then(|(n, _)| n.parse::<u8>().ok())
            .filter(|_| t.contains(". "))
    };
    let mut decision = None;
    // Scan bottom-up: the active prompt is the lowest match.
    for (i, l) in lines.iter().enumerate().rev() {
        if !pats.decision.iter().any(|r| r.is_match(l)) {
            continue;
        }
        let low = l.to_lowercase();
        let kind = if low.contains("y/n") {
            DecisionKind::YesNo
        } else if numbered(l).is_some() || lines.get(i + 1).is_some_and(|n| numbered(n).is_some()) {
            let max = lines[i..]
                .iter()
                .filter_map(|x| numbered(x))
                .max()
                .unwrap_or(1);
            DecisionKind::Numbered(max)
        } else {
            DecisionKind::FreeText
        };
        decision = Some(DecisionPrompt {
            kind,
            line: l.trim().to_string(),
        });
        break;
    }
    Probe {
        decision,
        context_pct,
        fingerprint: fp,
    }
}
