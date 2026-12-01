//! Pull the pending question out of a terminal screen: shown as a card, recorded (redacted)
//! in `vt.decision`, and used to check that a numbered answer names an option on screen.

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
    /// The options are unmistakably the active menu: numbered exactly `1..=k` (2 ≤ k ≤ 9),
    /// exactly one `❯` cursor row, and nothing but blank lines / box borders below them.
    /// Only such a menu may be answered by number.
    pub anchored: bool,
}

impl Decision {
    /// Whether option `n` may be answered by typing its number: the menu must be
    /// [`anchored`](Self::anchored) and list `n`. Anything doubtful is `false`.
    pub fn has_option(&self, n: u8) -> bool {
        self.anchored && self.options.iter().any(|o| o.number == n)
    }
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

fn is_yes_no(l: &str) -> bool {
    let low = l.to_lowercase();
    low.contains("(y/n)") || low.contains("[y/n]")
}

/// The lowest prompt on screen: a numbered menu (question = text above it) or a y/n line.
pub fn extract(screen: &str) -> Option<Decision> {
    let lines: Vec<&str> = screen.lines().collect();
    for i in (0..lines.len()).rev() {
        if is_yes_no(lines[i]) {
            return Some(Decision {
                question: clip(clean(lines[i])),
                options: vec![],
                anchored: false,
            });
        }
        if option(lines[i]).is_none() {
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
        let anchored =
            counted && cursors == 1 && options.iter().filter(|o| o.current).count() == 1 && last;
        let question = lines[..start]
            .iter()
            .rev()
            .map(|l| clean(l))
            .find(|l| !l.is_empty())
            .map(clip)
            .unwrap_or_default();
        return Some(Decision {
            question,
            options,
            anchored,
        });
    }
    lines
        .iter()
        .rev()
        .map(|l| clean(l))
        .find(|l| l.contains("Do you want to"))
        .map(|l| Decision {
            question: clip(l),
            options: vec![],
            anchored: false,
        })
}
