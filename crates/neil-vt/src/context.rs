//! Claude Code's `/context` report, read off the screen when it is visible. Passive: Neil
//! never types `/context` itself; it only reads what the session printed.

use regex::Regex;
use std::sync::OnceLock;

/// One legend row: `System tools: 13.4k tokens (6.7%)`.
#[derive(Clone, Debug, PartialEq)]
pub struct ContextRow {
    pub label: String,
    pub tokens: u64,
    pub pct: f32,
}

/// The newest `/context` report on a screen.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct ContextUsage {
    pub model: Option<String>,
    pub used: u64,
    pub max: u64,
    pub pct: u8,
    /// Legend rows in screen order.
    pub rows: Vec<ContextRow>,
    /// `MCP tools · /mcp` entries (name and server), when listed.
    pub mcp_tools: Vec<String>,
    /// `Memory files · /memory` entries, when listed.
    pub memory_files: Vec<String>,
}

struct Pats {
    head: Regex,
    row: Regex,
    section: Regex,
    item: Regex,
}

fn pats() -> &'static Pats {
    static P: OnceLock<Pats> = OnceLock::new();
    P.get_or_init(|| Pats {
        head: Regex::new(
            r"(?:(\S+)\s+·\s+)?([\d.,]+[kKmM]?)\s*/\s*([\d.,]+[kKmM]?)\s+tokens\s+\((\d{1,3})%\)",
        )
        .expect("static regex"),
        row: Regex::new(r"([A-Z][A-Za-z ]*?):\s+([\d.,]+[kKmM]?)(?:\s+tokens)?\s+\(<?([\d.]+)%\)")
            .expect("static regex"),
        section: Regex::new(r"^\s*(MCP tools|Memory files|[A-Z][A-Za-z ]+?) · /")
            .expect("static regex"),
        item: Regex::new(r"^\s*[└├]\s*(.+?):\s+[\d.,]+[kKmM]?\s+tokens").expect("static regex"),
    })
}

/// `13.4k` → 13 400, `1M` → 1 000 000, `611` → 611.
fn tokens(s: &str) -> Option<u64> {
    let s = s.replace(',', "");
    let (num, mul) = match s.chars().last()? {
        'k' | 'K' => (&s[..s.len() - 1], 1_000.0),
        'm' | 'M' => (&s[..s.len() - 1], 1_000_000.0),
        _ => (s.as_str(), 1.0),
    };
    let v: f64 = num.parse().ok()?;
    Some((v * mul).round() as u64)
}

/// Newer reports print the model on its own line(s) above the totals, right of the grid:
/// `Sonnet 5.5`, then `claude-sonnet-5-5`. The nearest one-word name wins (the id), else the
/// nearest text. Only the two rows above are looked at.
fn model_above(above: &[&str]) -> Option<String> {
    let texts: Vec<&str> = above
        .iter()
        .rev()
        .take(2)
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || matches!(c, '⛁' | '⛀' | '⛶' | '⛝')))
        .filter(|t| {
            !t.is_empty()
                && t.chars().count() <= 64
                && !t.contains([':', '%', '⎿', '❯', '>'])
                && !t.eq_ignore_ascii_case("context usage")
        })
        .collect();
    texts
        .iter()
        .find(|t| !t.contains(char::is_whitespace))
        .or(texts.first())
        .map(|t| t.to_string())
}

/// The newest `/context` report in `text` (`None` when none is visible).
pub fn parse_context_usage(text: &str) -> Option<ContextUsage> {
    let p = pats();
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.iter().rposition(|l| p.head.is_match(l))?;
    let h = p.head.captures(lines[start])?;
    let mut c = ContextUsage {
        model: h
            .get(1)
            .map(|m| m.as_str().to_string())
            .or_else(|| model_above(&lines[..start])),
        used: tokens(&h[2])?,
        max: tokens(&h[3])?,
        pct: h[4].parse::<u32>().ok()?.min(100) as u8,
        ..Default::default()
    };
    let mut section: Option<&mut Vec<String>> = None;
    for l in &lines[start + 1..] {
        if let Some(s) = p.section.captures(l) {
            section = match &s[1] {
                "MCP tools" => Some(&mut c.mcp_tools),
                "Memory files" => Some(&mut c.memory_files),
                _ => None,
            };
            continue;
        }
        if let Some(i) = p.item.captures(l) {
            if let Some(v) = section.as_deref_mut() {
                v.push(i[1].trim().to_string());
            }
            continue;
        }
        if let Some(r) = p.row.captures(l)
            && let (Some(t), Ok(pct)) = (tokens(&r[2]), r[3].parse::<f32>())
        {
            c.rows.push(ContextRow {
                label: r[1].trim().to_string(),
                tokens: t,
                pct,
            });
        }
    }
    Some(c)
}
