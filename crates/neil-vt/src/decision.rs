//! Pull the pending question out of a terminal screen: shown as a card, recorded (redacted)
//! in `vt.decision`, and used to decide whether *any* answer may be typed.
//!
//! # The anchoring rule
//!
//! There is one parser ([`extract_at`], [`extract_vt`] on a terminal); the probe, the `vt.decision` event, the decision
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
//!      $ @` or a quote character: diffs, logs, shell lines, comments, string literals),
//!      judged after a leading line number (`12 + …`, `12 │ - …`) is taken off;
//!    * a **menu**: a run of at least two `N. label` rows with exactly one cursor row (`❯`;
//!      a `>` row is quoted text or a draft, never the cursor) and a question line directly
//!      above it: only blank rows (inside a box: `│   │`) may sit between the question and
//!      the options, a rule / box edge (`────`, `╭──╮`) may not;
//!    * a **free-text question**: a line containing `Do you want to` that ends with `?` and
//!      does not start like quoted text.
//!
//!    A yes / no line or free-text question is judged as a *logical* line: when the
//!    terminal wrapped the row above onto it ([`extract_vt`]), or the caller knows the
//!    terminal width ([`extract_at`]) and the row above fills it, the row is the wrapped
//!    tail of a longer line and not a prompt. (A box edge above, or a row of the same box,
//!    is drawn full width and is not a wrap.)
//! 2. *Last content.* Every line below the prompt is chrome ([`is_chrome`]): blank, box
//!    border, a short key-hint footer made only of known phrases (`Esc to cancel · Tab to
//!    amend`), or the status line (`41% context used`). Any other line — a shell prompt, new
//!    agent output, a second list — means the prompt is old: not pending.
//! 3. *Cursor.* When the caller knows the terminal cursor ([`extract_at`]), its row is not
//!    above the prompt (the question row for a menu) and at most one row below the last
//!    non-blank row of the screen. Waived for one case only: the engine reports the cursor
//!    as *hidden* ([`VtEngine::cursor_visible`](crate::VtEngine::cursor_visible); Ink-style
//!    TUIs park a hidden cursor below their frame), the hidden cursor is not above the
//!    question, **and** the menu is anchored in every other respect. A visible cursor
//!    elsewhere, or any yes / no / free-text prompt, keeps the rule.
//!
//! A menu option may continue on following rows (a long label), at most three per option:
//! * on rows the engine flagged as wrapped from a row whose text fills exactly the terminal
//!   width (both needed; with no engine flags — [`extract_at`], engines that report none —
//!   a label never continues: fail closed). Here the engine's wrap flags *add* a claim;
//!   everywhere else (yes / no and free-text tails) they only take claims away;
//! * between two options only, on rows indented exactly to where the label starts, when the
//!   options and those rows all sit in one closed box (`╭…╮` … `╰…╯`): TUIs that wrap their
//!   own text with hard breaks;
//! * between two options, unboxed, on rows indented exactly to where the label starts, when
//!   the run ends at a *whole* known footer line ([`is_anchor_footer`]) and the row's first
//!   word would not have fit on the row above (Claude Code's dialogs: a `────` rule, no box,
//!   labels broken by the TUI). Aligned rows that fail that fit test are the option's
//!   [`description`](DecisionOption::description), kept out of the label. In such a run one
//!   rule directly between two option rows is also allowed (AskUserQuestion).
//!
//! A continuation row is never chrome (hint footer, status line). Anything else between
//! options breaks the menu.
//!
//! **Anchored** is stricter: pending, options numbered exactly `1..=k` (2 ≤ k ≤ 9), and
//! below them only blank lines, box borders, the context status line and *whole* known
//! footer lines ([`is_anchor_footer`]: an exact allow-list such as
//! `Esc to cancel · Tab to amend`, not a combination of known parts), at most three
//! non-blank rows in all.
//!
//! Only the lowest prompt-shaped thing is ever judged: if it is not pending, nothing is,
//! whatever sits above it. Everything doubtful fails closed. A prompt that is not pending
//! is still returned (a card may show what is on screen), but nothing can be typed into it.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionOption {
    /// The menu number in front of the label (`1`–`99`).
    pub number: u8,
    pub label: String,
    /// The option the menu cursor (`❯`, and only that glyph) is on; `Enter` confirms it.
    pub current: bool,
    /// Rows the TUI prints under the label as its description (AskUserQuestion), joined;
    /// never part of [`label`](Self::label). `None` when the option has none.
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub question: String,
    pub options: Vec<DecisionOption>,
    /// The options are unmistakably the active menu: [`pending`](Self::pending), numbered
    /// exactly `1..=k` (2 ≤ k ≤ 9), exactly one `❯` cursor row, and nothing but blank lines /
    /// box borders / whole known footer lines / the status line below them. Only such a menu
    /// may be answered by number.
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
    /// The prompt's own rows, borders stripped: question through last option, or the one
    /// yes / no / free-text line. Nothing below it (hints, status line) is part of it.
    pub rows: Vec<String>,
    /// [`rows`](Self::rows) plus the dialog rows above them (see [`dialog_start`]): what the
    /// prompt asks about (a command box) is often only there.
    pub dialog: Vec<String>,
}

const MAX_LINE: usize = 160;
/// An option label (joined over its rows) or description: long enough for a path the TUI
/// broke over several rows, still bounded.
const MAX_LABEL: usize = 1024;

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
    // `>` is taken off (a quoted list still reads as a list) but is never the cursor.
    let (current, rest) = match c.strip_prefix(['❯', '>']) {
        Some(r) => (c.starts_with('❯'), r.trim_start()),
        None => (false, c),
    };
    let (n, text) = rest.split_once(". ")?;
    if n.is_empty() || n.len() > 2 || !n.chars().all(|d| d.is_ascii_digit()) || text.is_empty() {
        return None;
    }
    Some(DecisionOption {
        number: n.parse().ok()?,
        label: clip_to(rest, MAX_LABEL),
        current,
        description: None,
    })
}

fn clip(s: &str) -> String {
    clip_to(s, MAX_LINE)
}

fn clip_to(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max - 1).collect();
    t.push('…');
    t
}

const FREE: &str = "Do you want to";

fn is_yes_no(l: &str) -> bool {
    let low = l.to_lowercase();
    low.contains("(y/n)") || low.contains("[y/n]")
}

/// Starts like quoted text: a diff, a log, a shell line, a comment, a string literal.
/// A leading line number (numbered diff, `cat -n`, a gutter) is looked through.
fn quoted(c: &str) -> bool {
    let c = clean(c.trim_start_matches(|d: char| d.is_ascii_digit()));
    c.starts_with([
        '+', '-', '>', '<', '#', '*', '/', '$', '@', '"', '\'', '`', '“', '‘',
    ])
}

fn is_box(c: char) -> bool {
    ('\u{2500}'..='\u{257f}').contains(&c) || c == '|'
}

/// Cells a row takes, never under-counted: wide characters count two, and a row holding
/// one counts one more (a wide character that does not fit leaves the last cell empty).
fn width(l: &str) -> usize {
    let wide = |c: &char| {
        matches!(
            u32::from(*c),
            0x1100..=0x115F
                | 0x2E80..=0xA4CF
                | 0xAC00..=0xD7A3
                | 0xF900..=0xFAFF
                | 0xFE30..=0xFE6F
                | 0xFF00..=0xFF60
                | 0xFFE0..=0xFFE6
                | 0x1F000..=0x1FAFF
                | 0x20000..=0x3FFFD
        )
    };
    let n = l.chars().filter(wide).count();
    l.chars().count() + n + usize::from(n > 0)
}

/// `row` is the wrapped tail of the line above: that row fills all `cols` cells. A box edge
/// above, or the neighbouring row of the same box, is drawn full width and is not a wrap.
fn wrapped(above: &str, row: &str, cols: u16) -> bool {
    let (above, row) = (above.trim_end(), row.trim());
    let boxed = |l: &str| l.starts_with(is_box) && l.ends_with(is_box);
    width(above) >= usize::from(cols)
        && !clean(above).is_empty()
        && !(boxed(above.trim_start()) && boxed(row))
}

/// A row with nothing on it: blank, or the empty inside of a box (`│      │`).
fn hollow(l: &str) -> bool {
    l.chars()
        .all(|c| c.is_whitespace() || matches!(c, '│' | '┃' | '║' | '|'))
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
    "ctrl+x r to report unwanted prompt",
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
        && n.parse::<u16>()
            .is_ok_and(|v| v <= 100 && v.to_string() == n)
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

/// Whole footer lines (cleaned, lower-cased, spaces collapsed) that may follow an
/// *anchored* menu: the hint lines real agent TUIs draw under a permission menu. Exact
/// lines, not parts: arbitrary output never matches by accident of a pattern.
const FOOTERS: &[&str] = &[
    "esc to cancel",
    "esc to cancel · tab to amend",
    "esc to cancel · tab to amend · ctrl+e to explain",
    "esc to cancel · tab to add additional instructions",
    // claude 2.1.339 Bash permission prompt.
    "tab to amend · ctrl+x r to report unwanted prompt · esc to cancel",
    "enter to confirm · esc to cancel",
    "enter to select · esc to cancel",
    "enter to select · ↑/↓ to navigate · esc to cancel",
    "↑/↓ to navigate · enter to select · esc to cancel",
    "? for shortcuts",
];

/// A line that may follow an anchored menu: blank, a box border, one of [`FOOTERS`] as a
/// whole line, or the context status line (`87% context left`).
pub fn is_anchor_footer(l: &str) -> bool {
    anchor_chrome(l)
}

fn anchor_chrome(l: &str) -> bool {
    let c = clean(l);
    if c.is_empty() {
        return true;
    }
    let low = c.to_lowercase();
    let norm = low.split_whitespace().collect::<Vec<_>>().join(" ");
    FOOTERS.contains(&norm.as_str()) || is_status(&norm)
}

/// One of [`FOOTERS`] as a whole line (not a blank or the status line).
fn is_footer_line(l: &str) -> bool {
    let norm = clean(l)
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    FOOTERS.contains(&norm.as_str())
}

/// The lowest prompt on screen, judged without a cursor position. See [`extract_at`].
pub fn extract(screen: &str) -> Option<Decision> {
    extract_at(screen, None, None)
}

/// The lowest prompt on screen: a numbered menu (question = text above it), a y/n line or a
/// `Do you want to …` question. `cursor` is the terminal cursor as `(row, col)` and `cols`
/// the terminal width, when known; line `i` of `screen` is row `i`. Both can only take a
/// claim away. Whether the prompt may be answered is in [`Decision::pending`] /
/// [`Decision::anchored`]; the module docs spell out the rule.
pub fn extract_at(screen: &str, cursor: Option<(u16, u16)>, cols: Option<u16>) -> Option<Decision> {
    locate(screen, cursor, cols, &[], false).map(|f| f.decision)
}

/// [`extract_at`] on a terminal's live screen, with everything the engine knows: cursor,
/// width and which rows it wrapped. This is what [`probe`](crate::probe::probe) judges.
pub fn extract_vt(vt: &dyn crate::engine::VtEngine) -> Option<Decision> {
    locate_vt(vt, &vt.screen_text()).map(|f| f.decision)
}

pub(crate) fn locate_vt(vt: &dyn crate::engine::VtEngine, text: &str) -> Option<Found> {
    let size = vt.size();
    let wraps: Vec<bool> = (0..size.rows).map(|r| vt.row_wrapped(r)).collect();
    locate(
        text,
        Some(vt.cursor()),
        Some(size.cols),
        &wraps,
        !vt.cursor_visible(),
    )
}

/// `wraps[i]`: the terminal wrapped row `i` onto row `i + 1` (missing: not known).
/// `hidden`: the terminal reports its cursor as hidden (only relaxes rule 3 for an
/// anchored menu, see the module docs).
pub(crate) fn locate(
    screen: &str,
    cursor: Option<(u16, u16)>,
    cols: Option<u16>,
    wraps: &[bool],
    hidden: bool,
) -> Option<Found> {
    let lines: Vec<&str> = screen.lines().collect();
    let last_row = lines.iter().rposition(|l| !l.trim().is_empty())?;
    // Rule 2 for a prompt ending on line `bottom`.
    let tail = |bottom: usize| lines[bottom + 1..].iter().all(|l| is_chrome(l));
    // Rule 3 for a prompt starting on line `top`.
    let at =
        |top: usize| cursor.is_none_or(|(row, _)| (top..=last_row + 1).contains(&usize::from(row)));
    // The terminal (wrap flag) or the width (`cols`) says row `i` continues row `i - 1`.
    let wrap_into = |i: usize| {
        i > 0
            && (wraps.get(i - 1).is_some_and(|w| *w)
                || cols.is_some_and(|c| wrapped(lines[i - 1], lines[i], c)))
    };
    // Where a wrap would *add* a claim (an option label continuing on the next row) both must
    // hold: the engine flagged row `i - 1` as wrapped onto `i`, and that row's text fills
    // exactly `cols` cells. Without engine flags (`extract_at`, engines that have none) a
    // label never continues on width evidence alone: fail closed.
    // The row holding the cursor is never a label tail: input typed now would land there
    // (a shell prompt printed straight after a full row, or over an old wrapped tail).
    let wrap_seen = |i: usize| {
        i > 0
            && cursor.is_none_or(|(r, _)| usize::from(r) != i)
            && wraps.get(i - 1).is_some_and(|w| *w)
            && cols.is_some_and(|c| cells(lines[i - 1]) == usize::from(c))
    };
    let single = |i: usize, form: Form, shaped: bool| Found {
        decision: Decision {
            question: clip(clean(lines[i])),
            options: vec![],
            anchored: false,
            pending: shaped && !wrap_into(i) && tail(i) && at(i),
        },
        form,
        line: lines[i].trim().to_string(),
        rows: vec![clean(lines[i]).to_string()],
        dialog: cleaned(&lines[dialog_start(&lines, i)..=i]),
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
        // The last option may continue on rows the terminal wrapped it onto (flagged wraps
        // only: an aligned row after the last option could be anything).
        let mut end = i;
        while end + 1 < lines.len()
            && end - i < MAX_CONT
            && wrap_seen(end + 1)
            && tailish(lines[end + 1])
        {
            end += 1;
        }
        // A run that ends at a whole known footer may hold rows the TUI laid out itself
        // (hard line breaks, a rule between options): see [`run_start`].
        let footed = {
            let below = &lines[end + 1..];
            below.iter().all(|l| anchor_chrome(l))
                && below.iter().any(|l| is_footer_line(l))
                && below.iter().filter(|l| !clean(l).is_empty()).count() <= MAX_FOOTER
        };
        let run = run_start(&lines, i, &wrap_seen, cols.filter(|_| footed))?;
        let start = run.start;
        let mut options: Vec<DecisionOption> = vec![];
        for (r, l) in lines.iter().enumerate().take(end + 1).skip(start) {
            match option(l) {
                Some(o) => options.push(o),
                None if run.rules.contains(&r) => {}
                None if run.descriptions.contains(&r) => {
                    if let Some(o) = options.last_mut() {
                        let d = o.description.take().unwrap_or_default();
                        o.description =
                            Some(clip_to(format!("{d} {}", clean(l)).trim(), MAX_LABEL));
                    }
                }
                None => {
                    if let Some(o) = options.last_mut() {
                        o.label = clip_to(
                            &format!("{} {}", o.label.trim_end_matches('…'), clean(l)),
                            MAX_LABEL,
                        );
                    }
                }
            }
        }
        // A list glued on top of the menu is not part of it: the menu starts at its last "1.".
        let first = options.iter().rposition(|o| o.number == 1).unwrap_or(0);
        let start = if first == 0 {
            start
        } else {
            (start..=end)
                .filter(|j| option(lines[*j]).is_some())
                .nth(first)
                .unwrap_or(start)
        };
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
        let below = &lines[end + 1..];
        // Anchor footer: only blank rows, box borders and whole known footer lines.
        let last = below.iter().all(|l| anchor_chrome(l))
            && below.iter().filter(|l| !clean(l).is_empty()).count() <= MAX_FOOTER;
        let one = options.iter().filter(|o| o.current).count() == 1;
        // The question sits directly above the options: blank rows may lie between, a rule
        // or box edge may not (an input box holding a numbered draft has no question).
        let asked = lines[..start]
            .iter()
            .rposition(|l| !hollow(l))
            .filter(|j| !clean(lines[*j]).is_empty());
        let shaped = one && options.len() >= 2 && asked.is_some();
        // Rule 3 is waived only when the terminal hides its cursor and the menu is anchored
        // in every other respect (a hidden cursor tells nothing about where input goes).
        // The hidden cursor must still not sit above the question (Ink parks it below the
        // frame; a cursor homed above it belongs to something else, e.g. a pager).
        let below_question = |top: usize| cursor.is_none_or(|(row, _)| usize::from(row) >= top);
        let cursor_ok = asked.is_some_and(&at)
            || (hidden && counted && last && asked.is_some_and(below_question));
        let pending = shaped && tail(end) && cursor_ok;
        let line = lines[start..=end]
            .iter()
            .find(|l| option(l).is_some_and(|o| o.current))
            .unwrap_or(&lines[start]);
        return Some(Found {
            decision: Decision {
                question: asked.map(|j| clip(clean(lines[j]))).unwrap_or_default(),
                options,
                anchored: pending && counted && last,
                pending,
            },
            form: Form::Menu,
            line: line.trim().to_string(),
            rows: cleaned(&lines[asked.unwrap_or(start)..=end]),
            dialog: cleaned(&lines[dialog_start(&lines, asked.unwrap_or(start))..=end]),
        });
    }
    None
}

fn cleaned(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|l| clean(l).to_string()).collect()
}

/// First row of the dialog around a prompt whose first row is `top`: the top edge of the box
/// holding it (boxes nested above it, e.g. a command box, are inside), else the nearest solid
/// rule above it (Claude Code's unboxed dialogs), else the top of the screen (fail closed:
/// more is bound, never less).
fn dialog_start(lines: &[&str], top: usize) -> usize {
    let mut depth = 0usize;
    for k in (0..top).rev() {
        let t = lines[k].trim();
        if t.starts_with(['╰', '└']) {
            depth += 1;
        } else if t.starts_with(['╭', '┌']) {
            if depth == 0 {
                return k;
            }
            depth -= 1;
        } else if depth == 0 && t.chars().count() >= 3 && t.chars().all(|c| matches!(c, '─' | '━'))
        {
            return k;
        }
    }
    0
}

/// Rows one option label may wrap onto.
const MAX_CONT: usize = 3;
/// Non-blank footer lines an anchored menu may carry below it.
const MAX_FOOTER: usize = 3;

/// A row that could be the continuation of an option label: text, but not an option, not
/// a cursor row and not itself prompt-shaped.
fn tailish(l: &str) -> bool {
    !clean(l).is_empty()
        && !is_chrome(l)
        && !anchor_chrome(l)
        && option(l).is_none()
        && !l.contains('❯')
        && !is_yes_no(l)
        && !l.contains(FREE)
}

/// Column (in chars) where the label of option row `l` starts, after `N. `.
fn label_col(l: &str) -> Option<usize> {
    let c = clean(l);
    let rest = c.strip_prefix(['❯', '>']).map_or(c, str::trim_start);
    let (_, text) = rest.split_once(". ")?;
    let off = text.as_ptr() as usize - l.as_ptr() as usize;
    Some(l.get(..off)?.chars().count())
}

/// Cells a row takes, exactly (wide characters two, nothing added): used to say a row is
/// *full*, so it must not over-count.
pub(crate) fn cells(l: &str) -> usize {
    let wide = |c: &char| {
        matches!(
            u32::from(*c),
            0x1100..=0x115F
                | 0x2E80..=0xA4CF
                | 0xAC00..=0xD7A3
                | 0xF900..=0xFAFF
                | 0xFE30..=0xFE6F
                | 0xFF00..=0xFF60
                | 0xFFE0..=0xFFE6
                | 0x1F000..=0x1FAFF
                | 0x20000..=0x3FFFD
        )
    };
    l.chars().count() + l.chars().filter(wide).count()
}

fn boxed_row(l: &str) -> bool {
    let side = |c: char| matches!(c, '│' | '┃' | '║' | '|');
    let t = l.trim();
    t.chars().count() > 1 && t.starts_with(side) && t.ends_with(side)
}

/// Row `r` is a row of one closed box: the boxed rows around it run up to a top border
/// (`╭` / `┌`) and down to a bottom border (`╰` / `└`).
fn in_box(lines: &[&str], r: usize) -> bool {
    if !boxed_row(lines[r]) {
        return false;
    }
    let up = lines[..r].iter().rev().find(|l| !boxed_row(l));
    let down = lines[r + 1..].iter().find(|l| !boxed_row(l));
    up.is_some_and(|l| l.trim().starts_with(['╭', '┌']))
        && down.is_some_and(|l| l.trim().starts_with(['╰', '└']))
}

/// Row `l` is laid out as the continuation of a label starting at column `col`: indented
/// (spaces / box border only) exactly to that column. This is how TUIs that wrap their own
/// text (hard line breaks, no terminal wrap flag) continue a long option; accepted only
/// inside one closed box (see [`run_start`]).
fn aligned(l: &str, col: usize) -> bool {
    let lead = l
        .chars()
        .take_while(|c| c.is_whitespace() || is_box(*c))
        .count();
    lead == col && l.chars().count() > col
}

/// An option run found by [`run_start`].
struct Run {
    /// First row (always an option row).
    start: usize,
    /// Rows under a label that are its description, not its continuation.
    descriptions: Vec<usize>,
    /// Rules (`────`) between two options.
    rules: Vec<usize>,
}

/// Cells a TUI keeps free at the right edge when it breaks its own lines (padding / border).
const HARD_BREAK_SLACK: usize = 4;

/// Row `next` is the hard-broken continuation of row `prev` in a terminal `cols` wide: its
/// first word would not have fit at the end of `prev`, so the TUI had to break there.
fn broke(prev: &str, next: &str, cols: u16) -> bool {
    let word = clean(next).split_whitespace().next().unwrap_or("");
    cells(prev.trim_end()) + 1 + cells(word) > usize::from(cols).saturating_sub(HARD_BREAK_SLACK)
}

/// A rule drawn across the menu (`────`, `╌╌╌╌`): box-drawing characters only.
fn is_rule(l: &str) -> bool {
    let t = l.trim();
    t.chars().count() >= 3 && t.chars().all(|c| matches!(c, '─' | '━' | '╌' | '┄'))
}

/// First row of the option run whose lowest option row is `i`: option rows, each followed by
/// at most [`MAX_CONT`] continuation rows: rows the engine flagged as wrapped from a full
/// row, or rows aligned to the label when the option rows and the continuation all sit in
/// one closed box. Unboxed, any other row breaks the run. It always starts with an option row.
///
/// `footed` (the terminal width) is set only when the run ends at a whole known footer line
/// ([`FOOTERS`]): the dialogs of TUIs that lay their text out themselves. Then, between two
/// options, also accepted are rows aligned to the label: first the label's hard-broken
/// continuation (each row's first word would not have fit on the row above, see [`broke`]),
/// then at most [`MAX_CONT`] description rows (kept apart from the label); and one rule
/// directly below an option row.
fn run_start(
    lines: &[&str],
    i: usize,
    wrap_seen: &dyn Fn(usize) -> bool,
    footed: Option<u16>,
) -> Option<Run> {
    let mut run = Run {
        start: i,
        descriptions: vec![],
        rules: vec![],
    };
    let lim = if footed.is_some() {
        2 * MAX_CONT
    } else {
        MAX_CONT
    };
    let mut j = i;
    while j > 0 {
        let k = j - 1;
        if option(lines[k]).is_some() {
            run.start = k;
            j = k;
            continue;
        }
        if footed.is_some()
            && is_rule(lines[k])
            && k > 0
            && option(lines[k - 1]).is_some()
            && option(lines[k + 1]).is_some()
        {
            run.rules.push(k);
            j = k;
            continue;
        }
        // continuation rows `m..=k` between option row `m - 1` and option row `start`
        let mut m = k;
        while m > 0 && k - m + 1 < lim && tailish(lines[m]) && option(lines[m - 1]).is_none() {
            m -= 1;
        }
        let owner = m.checked_sub(1).filter(|o| option(lines[*o]).is_some());
        let strict = |o: usize| {
            k - m < MAX_CONT
                && (m..=k).all(|r| {
                    wrap_seen(r)
                        || (boxed_row(lines[o])
                            && boxed_row(lines[k + 1])
                            && in_box(lines, r)
                            && label_col(lines[o]).is_some_and(|c| aligned(lines[r], c)))
                })
        };
        // Unboxed rows the TUI laid out: continuation rows, then description rows.
        let laid_out = |o: usize| -> Option<Vec<usize>> {
            let cols = footed?;
            let col = label_col(lines[o])?;
            if !(m..=k).all(|r| aligned(lines[r], col)) {
                return None;
            }
            let cont = (m..=k)
                .take_while(|r| broke(lines[r - 1], lines[*r], cols))
                .count();
            (cont <= MAX_CONT && k + 1 - m - cont <= MAX_CONT).then(|| (m + cont..=k).collect())
        };
        let Some(o) = owner.filter(|_| (m..=k).all(|r| tailish(lines[r]))) else {
            break;
        };
        if strict(o) {
            run.start = o;
            j = o;
        } else if let Some(d) = laid_out(o) {
            run.descriptions.extend(d);
            run.start = o;
            j = o;
        } else {
            break;
        }
    }
    Some(run)
}
