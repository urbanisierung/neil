//! What Claude Code's screen says about the session besides a pending decision: a blocking
//! first-run screen that is not a numbered menu, its input box, and whether a turn is running.
//! Pure functions of the screen text ([`crate::VtEngine::screen_text`]); [`screen_state`]
//! reads them all off a terminal. Additive to [`crate::probe`]: nothing here changes what the
//! probe reports.

use crate::decision::{clean, extract};
use crate::engine::VtEngine;
use regex::Regex;
use std::sync::OnceLock;

/// A first-run screen that waits for a key but is not a numbered decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedKind {
    /// "Choose the text style that looks best with your terminal" (`❯ ✔ Auto (match
    /// terminal)`, `Dark mode`, …): arrows + `Enter`.
    ThemePicker,
    /// The workspace trust dialog (`❯ No, exit` / `Yes, I trust this folder`): arrows +
    /// `Enter`.
    TrustFolder,
    /// `Press Enter to continue` as the last line (security notes and similar).
    PressEnter,
    /// The login method picker / paste-code screen.
    Login,
}

/// A blocking screen: what it is, and one line saying so for people.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blocked {
    pub kind: BlockedKind,
    pub summary: String,
}

/// Everything this module reads off one screen.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct ScreenState {
    /// [`blocked`]
    pub blocked: Option<Blocked>,
    /// [`input_ready`]
    pub input_ready: bool,
    /// [`working`]
    pub working: bool,
    /// [`turn_idle`]
    pub turn_idle: bool,
    /// [`turn_done`]
    pub turn_done: Option<String>,
}

/// [`ScreenState`] of a terminal's live screen.
pub fn screen_state(vt: &dyn VtEngine) -> ScreenState {
    let text = vt.screen_text();
    let decision = crate::decision::extract_vt(vt).is_some_and(|d| d.pending);
    let boxed = input_box(&text).is_some();
    let blocked = blocked(&text);
    let input_ready = boxed && !decision && blocked.is_none();
    let working = working(&text);
    ScreenState {
        turn_idle: input_ready && !working,
        turn_done: if input_ready { turn_done(&text) } else { None },
        blocked,
        input_ready,
        working,
    }
}

const THEMES: &[&str] = &[
    "auto (match terminal)",
    "dark mode",
    "light mode",
    "dark mode (colorblind-friendly)",
    "light mode (colorblind-friendly)",
    "dark mode (ansi colors only)",
    "light mode (ansi colors only)",
];

/// A menu row: `❯` (the cursor) or nothing in front, then an optional `✔` (the current
/// value), then the label, lower-cased. `None` for an empty row.
fn choice(l: &str) -> Option<(bool, String)> {
    let c = clean(l);
    let (cur, rest) = match c.strip_prefix('❯') {
        Some(r) => (true, r.trim_start()),
        None => (false, c),
    };
    let rest = rest.strip_prefix('✔').map_or(rest, str::trim_start);
    (!rest.is_empty()).then(|| (cur, rest.to_lowercase()))
}

/// The blocking first-run screen shown, if any. Never set while Claude Code's input box is
/// on screen ([`input_ready`]'s box): a transcript that quotes these words is not one.
pub fn blocked(screen: &str) -> Option<Blocked> {
    if input_box(screen).is_some() {
        return None;
    }
    let lines: Vec<&str> = screen.lines().collect();
    let rows: Vec<(bool, String)> = lines.iter().filter_map(|l| choice(l)).collect();
    let has = |label: &str| rows.iter().any(|(_, l)| l == label);
    let cursor_on = |labels: &[&str]| {
        rows.iter()
            .any(|(cur, l)| *cur && labels.contains(&l.as_str()))
    };
    let line_with = |needle: &str| {
        lines
            .iter()
            .map(|l| clean(l))
            .find(|l| l.to_lowercase().contains(needle))
            .map(str::to_string)
    };
    // Theme picker: the cursor on a theme, and at least two more themes listed.
    if cursor_on(THEMES) && THEMES.iter().filter(|t| has(t)).count() >= 3 {
        return Some(Blocked {
            kind: BlockedKind::ThemePicker,
            summary: line_with("choose the text style")
                .unwrap_or_else(|| "Choose a theme".to_string()),
        });
    }
    // Trust dialog: both answers listed, the cursor on one of them.
    const TRUST: &[&str] = &["yes, i trust this folder", "no, exit"];
    if TRUST.iter().all(|t| has(t)) && cursor_on(TRUST) {
        let path = lines
            .iter()
            .position(|l| clean(l).eq_ignore_ascii_case("accessing workspace:"))
            .and_then(|i| {
                lines[i + 1..]
                    .iter()
                    .map(|l| clean(l))
                    .find(|l| !l.is_empty())
            });
        return Some(Blocked {
            kind: BlockedKind::TrustFolder,
            summary: match path {
                Some(p) => format!("Trust this folder? {p}"),
                None => "Trust this folder?".to_string(),
            },
        });
    }
    let last = lines
        .iter()
        .rev()
        .map(|l| clean(l))
        .find(|l| !l.is_empty())?;
    if last.eq_ignore_ascii_case("press enter to continue")
        || last.eq_ignore_ascii_case("press enter to continue…")
    {
        // the heading of what is shown (`Security notes:`), when there is one
        let head = lines
            .iter()
            .map(|l| clean(l))
            .find(|l| l.ends_with(':') && l.chars().count() <= 60 && !l.contains("://"));
        return Some(Blocked {
            kind: BlockedKind::PressEnter,
            summary: match head {
                Some(h) => format!("{} Press Enter to continue", h),
                None => "Press Enter to continue".to_string(),
            },
        });
    }
    let login = line_with("select login method").or_else(|| line_with("paste code here"));
    if let Some(l) = login {
        return Some(Blocked {
            kind: BlockedKind::Login,
            summary: l,
        });
    }
    None
}

/// A rule drawn across the screen: `─` only, at least 20 cells.
fn rule(l: &str) -> bool {
    let t = l.trim();
    t.chars().count() >= 20 && t.chars().all(|c| c == '─')
}

/// Non-blank lines Claude Code may draw below its input box (mode line, hints, status).
const MAX_BELOW_BOX: usize = 4;
/// Rows a draft in the input box may take.
const MAX_BOX_ROWS: usize = 12;

/// The input box: (top rule, bottom rule) line indexes. The bottom-most pair of `─` rules
/// with a `❯` prompt row right under the top one, at most [`MAX_BOX_ROWS`] rows apart, and at
/// most [`MAX_BELOW_BOX`] non-blank lines below it.
fn input_box(screen: &str) -> Option<(usize, usize)> {
    let lines: Vec<&str> = screen.lines().collect();
    let bottom = lines.iter().rposition(|l| rule(l))?;
    if lines[bottom + 1..]
        .iter()
        .filter(|l| !l.trim().is_empty())
        .count()
        > MAX_BELOW_BOX
    {
        return None;
    }
    let top = (bottom.saturating_sub(MAX_BOX_ROWS + 1)..bottom)
        .rev()
        .find(|t| rule(lines[*t]))?;
    let prompt = lines.get(top + 1)?.trim_start();
    (prompt.starts_with('❯') && top + 1 < bottom).then_some((top, bottom))
}

/// Claude Code's input box is on screen (a `❯` prompt between two `─` rules, near the
/// bottom) and no dialog is: no pending decision ([`crate::decision`]) and no [`blocked`]
/// screen. True while a turn runs too (typing then queues); see [`turn_idle`].
pub fn input_ready(screen: &str) -> bool {
    input_box(screen).is_some()
        && !extract(screen).is_some_and(|d| d.pending)
        && blocked(screen).is_none()
}

/// A turn is running: `esc to interrupt` in the footer (the lines below the input box, or
/// the last few non-blank lines when there is no box).
pub fn working(screen: &str) -> bool {
    let lines: Vec<&str> = screen.lines().collect();
    let footer: Vec<&str> = match input_box(screen) {
        Some((top, _)) => lines[top..].to_vec(),
        None => lines
            .iter()
            .rev()
            .filter(|l| !l.trim().is_empty())
            .take(MAX_BELOW_BOX)
            .copied()
            .collect(),
    };
    footer
        .iter()
        .any(|l| l.to_lowercase().contains("esc to interrupt"))
}

/// The input box is ready ([`input_ready`]) and no turn is running ([`working`]).
pub fn turn_idle(screen: &str) -> bool {
    input_ready(screen) && !working(screen)
}

fn done_marker() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"^✻ \S.* for \d").expect("static regex"))
}

/// The completed-turn line (`✻ Cooked for 1s · done 11:59 AM`; the verb varies) when it is
/// the last content above the input box: the last turn finished and nothing came after.
pub fn turn_done(screen: &str) -> Option<String> {
    let (top, _) = input_box(screen)?;
    let lines: Vec<&str> = screen.lines().collect();
    let last = lines[..top].iter().rev().find(|l| !l.trim().is_empty())?;
    let t = last.trim();
    done_marker().is_match(t).then(|| t.to_string())
}
