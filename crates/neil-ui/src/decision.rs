//! Pull the pending question out of a terminal screen so it can be shown as a card.
//! Display only: the answer still travels reducer → guard → orchestrator.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionOption {
    pub label: String,
    /// The option the terminal cursor (`❯`) is on; `Enter` confirms it.
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub question: String,
    pub options: Vec<DecisionOption>,
}

const MAX_LINE: usize = 160;

/// Strip box borders and surrounding blanks from a screen line.
fn clean(l: &str) -> &str {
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
    (!n.is_empty() && n.len() <= 2 && n.chars().all(|d| d.is_ascii_digit()) && !text.is_empty())
        .then(|| DecisionOption {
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
            });
        }
        if option(lines[i]).is_none() {
            continue;
        }
        let start = (0..=i)
            .rev()
            .take_while(|j| option(lines[*j]).is_some())
            .last()?;
        let options: Vec<_> = lines[start..=i].iter().filter_map(|l| option(l)).collect();
        // A lone "1. foo" is prose or a list item, not a menu.
        if options.len() < 2 && !options.iter().any(|o| o.current) {
            continue;
        }
        let question = lines[..start]
            .iter()
            .rev()
            .map(|l| clean(l))
            .find(|l| !l.is_empty())
            .map(clip)
            .unwrap_or_default();
        return Some(Decision { question, options });
    }
    lines
        .iter()
        .rev()
        .map(|l| clean(l))
        .find(|l| l.contains("Do you want to"))
        .map(|l| Decision {
            question: clip(l),
            options: vec![],
        })
}
