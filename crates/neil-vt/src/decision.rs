//! Pull the pending question out of a terminal screen: shown as a card, recorded (redacted)
//! in `vt.decision`, and used to decide whether *any* answer may be typed.
//!
//! # The anchoring rule
//!
//! There is one parser ([`extract_at`]); the probe, the `vt.decision` event, the decision
//! card and the orchestrator's answer check all go through it. It finds the **lowest**
//! prompt-shaped thing on screen and says two things about it:
//!
//! * [`Decision::pending`] — it is the prompt the terminal is waiting on right now. Only a
//!   pending prompt is reported by [`probe`](crate::probe::probe), so only a pending prompt
//!   can be answered at all (`y` / `n` / `Enter` / a number).
//! * [`Decision::anchored`] — it is additionally a menu whose numbers may be typed.
//!
//! A prompt is **pending** when all of this holds:
//!
//! 1. *Shape.* One of
//!    * a **yes / no line**: the line ends with `(y/n)` / `[y/N]` / `[Y/n]` (only spaces,
//!      `:` or `?` may follow; typed input after the marker means "already answered"), has a
//!      question in front of the marker, and does not start like quoted text (`+ - > < # * /
//!      $ @` or a quote character: diffs, logs, shell lines, comments, string literals);
//!    * a **menu**: a run of `N. label` rows with exactly one cursor row (`❯` or `>`) and a
//!      question line above it;
//!    * a **free-text question**: a line containing `Do you want to` that ends with `?` and
//!      does not start like quoted text.
//! 2. *Last content.* Every line below the prompt is chrome ([`is_chrome`]): blank, box
//!    border, a short key-hint footer made only of known phrases (`Esc to cancel · Tab to
//!    amend`), or the status line (`41% context used`). Any other line — a shell prompt, new
//!    agent output, a second list — means the prompt is old: not pending.
//! 3. *Cursor.* When the caller knows the terminal cursor ([`extract_at`]), its row is not
//!    above the prompt (the question row for a menu) and at most one row below the last
//!    non-blank row of the screen.
//!
//! **Anchored** is stricter, as before: pending, options numbered exactly `1..=k`
//! (2 ≤ k ≤ 9), the cursor row drawn with `❯`, and nothing but blank lines / box borders
//! below (no footer at all).
//!
//! Only the lowest prompt-shaped thing is ever judged: if it is not pending, nothing is,
//! whatever sits above it. Everything doubtful fails closed. A prompt that is not pending
//! is still returned (a card may show what is on screen), but nothing can be typed into it.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionOption {
    /// The menu number in front of the label (`1`–`99`).
    pub number: u8,
    pub label: String,
    /// The option the terminal cursor (`❯`) is on; `Enter` confirms it.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub question: String,
    pub options: Vec<DecisionOption>,
    /// The options are unmistakably the active menu: [`pending`](Self::pending), numbered
    /// exactly `1..=k` (2 ≤ k ≤ 9), exactly one `❯` cursor row, and nothing but blank lines /
    /// box borders below them. Only such a menu may be answered by number.
    pub anchored: bool,
    /// The prompt is what the terminal is waiting on right now (module docs: shape, last
    /// content on screen, cursor). Only a pending prompt may be answered in any way.
    pub pending: bool,
}

impl Decision {
    /// Whether option `n` may be answered by typing its number: the menu must be
    /// [`anchored`](Self::anchored) and list `n`. Anything doubtful is `false`.
    pub fn has_option(&self, n: u8) -> bool {
        self.anchored && self.pending && self.options.iter().any(|o| o.number == n)
    }
}

/// What kind of prompt [`locate`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    YesNo,
    Menu,
    Free,
}

pub(crate) struct Found {
    pub decision: Decision,
    pub form: Form,
    /// The prompt's own line (the cursor row of a menu), trimmed.
    pub line: String,
}

const MAX_LINE: usize = 160;

/// Strip box borders and surrounding blanks from a screen line.
pub(crate) fn clean(l: &str) -> &str {
    l.trim_matches(|c: char| {
        c.is_whitespace() || ('\u{2500}'..='\u{257f}').contains(&c) || c == '|'
    })
}

/// A probe line as shown to people: no box border, no menu cursor.
/// Empty for a bare menu option (`❯ 1. Yes` says nothing about what was asked).
pub fn tidy(l: &str) -> String {
    if option(l).is_some() {
        return String::new();
    }
    clip(clean(l))
}

/// `❯ 1. Yes` → (true, "1. Yes"); `2. No` → (false, "2. No").
fn option(l: &str) -> Option<DecisionOption> {
    let c = clean(l);
    let (current, rest) = match c.strip_prefix(['❯', '>']) {
        Some(r) => (true, r.trim_start()),
        None => (false, c),
    };
    let (n, text) = rest.split_once(". ")?;
    if n.is_empty() || n.len() > 2 || !n.chars().all(|d| d.is_ascii_digit()) || text.is_empty() {
        return None;
    }
    Some(DecisionOption {
        number: n.parse().ok()?,
        label: clip(rest),
        current,
    })
}

fn clip(s: &str) -> String {
    if s.chars().count() <= MAX_LINE {
        return s.to_string();
    }
    let mut t: String = s.chars().take(MAX_LINE - 1).collect();
    t.push('…');
    t
}

const FREE: &str = "Do you want to";

fn is_yes_no(l: &str) -> bool {
    let low = l.to_lowercase();
    low.contains("(y/n)") || low.contains("[y/n]")
}

/// Starts like quoted text: a diff, a log, a shell line, a comment, a string literal.
fn quoted(c: &str) -> bool {
    c.starts_with([
        '+', '-', '>', '<', '#', '*', '/', '$', '@', '"', '\'', '`', '“', '‘',
    ])
}

/// A yes / no line that still waits: a question, then the marker, then nothing.
fn yes_no_waits(l: &str) -> bool {
    let low = clean(l).to_lowercase();
    let t = low.trim_end_matches(|c: char| c.is_whitespace() || c == ':' || c == '?');
    let asked = t.strip_suffix("(y/n)").or_else(|| t.strip_suffix("[y/n]"));
    asked.is_some_and(|q| !q.trim().is_empty()) && !quoted(&low)
}

fn free_waits(l: &str) -> bool {
    let c = clean(l);
    c.ends_with('?') && !quoted(c)
}

/// Key hints a prompt may carry below it: matched whole, lower-cased, per `·`-separated part.
const HINTS: &[&str] = &[
    "esc to cancel",
    "esc to exit",
    "esc to go back",
    "enter to confirm",
    "enter to select",
    "tab to amend",
    "tab to add additional instructions",
    "↑/↓ to navigate",
    "↑↓ to navigate",
    "ctrl+e to explain",
    "? for shortcuts",
];

const MAX_CHROME: usize = 80;

/// `41% context used`, `87% context left`: the agent's status line.
fn is_status(low: &str) -> bool {
    let Some((n, rest)) = low.split_once("% context") else {
        return false;
    };
    (1..=3).contains(&n.len())
        && n.chars().all(|d| d.is_ascii_digit())
        && matches!(rest, "" | " used" | " left" | " remaining")
}

/// A line that may follow a pending prompt: blank, box border, a key-hint footer made only
/// of known phrases, or the context status line. Everything else is content.
pub fn is_chrome(l: &str) -> bool {
    let c = clean(l);
    if c.is_empty() {
        return true;
    }
    if c.chars().count() > MAX_CHROME {
        return false;
    }
    let low = c.to_lowercase();
    let inner = low
        .strip_prefix('(')
        .and_then(|x| x.strip_suffix(')'))
        .unwrap_or(&low);
    is_status(&low)
        || inner
            .split(['·', '•'])
            .all(|part| HINTS.contains(&part.trim()))
}

/// The lowest prompt on screen, judged without a cursor position. See [`extract_at`].
pub fn extract(screen: &str) -> Option<Decision> {
    extract_at(screen, None)
}

/// The lowest prompt on screen: a numbered menu (question = text above it), a y/n line or a
/// `Do you want to …` question. `cursor` is the terminal cursor as `(row, col)` when known;
/// line `i` of `screen` is row `i`. Whether the prompt may be answered is in
/// [`Decision::pending`] / [`Decision::anchored`]; the module docs spell out the rule.
pub fn extract_at(screen: &str, cursor: Option<(u16, u16)>) -> Option<Decision> {
    locate(screen, cursor).map(|f| f.decision)
}

pub(crate) fn locate(screen: &str, cursor: Option<(u16, u16)>) -> Option<Found> {
    let lines: Vec<&str> = screen.lines().collect();
    let last_row = lines.iter().rposition(|l| !l.trim().is_empty())?;
    // Rules 2 and 3 for a prompt on lines `top..=bottom`.
    let waits = |top: usize, bottom: usize| {
        lines[bottom + 1..].iter().all(|l| is_chrome(l))
            && cursor.is_none_or(|(row, _)| (top..=last_row + 1).contains(&usize::from(row)))
    };
    let single = |i: usize, form: Form, shaped: bool| Found {
        decision: Decision {
            question: clip(clean(lines[i])),
            options: vec![],
            anchored: false,
            pending: shaped && waits(i, i),
        },
        form,
        line: lines[i].trim().to_string(),
    };
    for i in (0..lines.len()).rev() {
        if is_yes_no(lines[i]) {
            return Some(single(i, Form::YesNo, yes_no_waits(lines[i])));
        }
        if option(lines[i]).is_none() {
            if lines[i].contains(FREE) {
                return Some(single(i, Form::Free, free_waits(lines[i])));
            }
            continue;
        }
        let start = (0..=i)
            .rev()
            .take_while(|j| option(lines[*j]).is_some())
            .last()?;
        let mut options: Vec<_> = lines[start..=i].iter().filter_map(|l| option(l)).collect();
        // A list glued on top of the menu is not part of it: the menu starts at its last "1.".
        let first = options.iter().rposition(|o| o.number == 1).unwrap_or(0);
        let start = start + first;
        options.drain(..first);
        // A lone "1. foo" is prose or a list item, not a menu.
        if options.len() < 2 && !options.iter().any(|o| o.current) {
            continue;
        }
        let counted = (2..=9).contains(&options.len())
            && options
                .iter()
                .enumerate()
                .all(|(k, o)| usize::from(o.number) == k + 1);
        let cursors = lines[start..=i]
            .iter()
            .filter(|l| clean(l).starts_with('❯'))
            .count();
        let last = lines[i + 1..].iter().all(|l| clean(l).is_empty());
        let one = options.iter().filter(|o| o.current).count() == 1;
        let asked = lines[..start].iter().rposition(|l| !clean(l).is_empty());
        let pending = one && asked.is_some_and(|top| waits(top, i));
        let line = lines[start..=i]
            .iter()
            .find(|l| option(l).is_some_and(|o| o.current))
            .unwrap_or(&lines[start]);
        return Some(Found {
            decision: Decision {
                question: asked.map(|j| clip(clean(lines[j]))).unwrap_or_default(),
                options,
                anchored: pending && counted && cursors == 1 && last,
                pending,
            },
            form: Form::Menu,
            line: line.trim().to_string(),
        });
    }
    None
}
