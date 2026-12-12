//! The counter behind suggested allow rules (improve PLAN 12.2).
//!
//! Only asks the **person** answered yes count: [`yes_to_bash_ask`] runs inside
//! [`crate::Orchestrator::answer`] on the screen the answer was checked against, and the
//! ask is recorded as `allow_ask` in that `user.answered` event (redacted like every event).
//! A suggestion needs the same exact command in the same directory on at least
//! [`MIN_SESSIONS`] sessions and [`MIN_DAYS`] days, must pass the rule check
//! (`neil_core::config::allow::refuse`: deny-list wins) and is not a rule already. Nothing
//! is applied: the person accepts a suggestion into their own config.
use neil_core::config::allow::refuse;
use neil_core::config::{AllowRule, AllowRulesCfg};
use neil_core::event::Event;
use neil_runner::Answer;
use neil_vt::decision::Decision;

use std::collections::{BTreeMap, BTreeSet};

/// Distinct sessions a command must have been answered yes in.
pub const MIN_SESSIONS: usize = 3;
/// Distinct (UTC) days a command must have been answered yes on.
pub const MIN_DAYS: usize = 2;
/// Most `user.answered` events read for one suggestion list.
pub const MAX_EVENTS: usize = 5_000;

/// One suggested rule with its evidence. `rule` is what accepting writes to the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AllowSuggestion {
    pub rule: AllowRule,
    /// The claude permission rule it becomes (`Bash(<command>)`).
    pub claude_rule: String,
    pub sessions: usize,
    pub days: usize,
    /// Yes answers counted in total.
    pub asks: usize,
}

fn is_sep(l: &str) -> bool {
    !l.is_empty() && l.chars().all(|c| ('\u{2500}'..='\u{257f}').contains(&c))
}

/// The text of a screen row without box borders; `true` when it was inside a box and kept
/// at least two blanks of padding before the right border (it was not cut at the edge).
fn inner(l: &str) -> (&str, bool) {
    let t = l.trim();
    match t.strip_prefix('│').and_then(|r| r.strip_suffix('│')) {
        Some(r) => (r.trim(), r.ends_with("  ")),
        None => (t, false),
    }
}

/// Pure. The exact command of a claude Bash permission dialog on `screen` (the last one),
/// or `None` when the screen is not one or the command cannot be read with certainty (it
/// spans several rows, or may be cut at the edge).
pub fn bash_ask(screen: &str) -> Option<String> {
    let lines: Vec<&str> = screen.lines().collect();
    let head = lines.iter().rposition(|l| inner(l).0 == "Bash command")?;
    let rest = &lines[head + 1..];
    let q = rest
        .iter()
        .position(|l| inner(l).0 == "Do you want to proceed?")?;
    let body = &rest[..q];
    let seps: Vec<usize> = (0..body.len())
        .filter(|&i| is_sep(body[i].trim()))
        .collect();
    let cmd = match seps.as_slice() {
        // claude ≥ 2.1.335: description, then the command between two dashed rules.
        [a, b] => {
            let rows: Vec<&str> = body[a + 1..*b]
                .iter()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            match rows.as_slice() {
                [one] => one.to_string(),
                _ => return None,
            }
        }
        // Older boxed dialog: the command is the first row, the description below it.
        [] => {
            let (row, padded) = body.iter().map(|l| inner(l)).find(|(t, _)| !t.is_empty())?;
            if !padded {
                return None;
            }
            row.to_string()
        }
        _ => return None,
    };
    Some(cmd)
}

/// Pure. Whether answer `a` to the prompt `d` is "yes" to a plain yes / no permission
/// menu: option 1 labelled `1. Yes`, picked by its digit or by Enter while highlighted.
pub fn is_plain_yes(a: Answer, d: &Decision) -> bool {
    let Some(first) = d.options.first() else {
        return false;
    };
    let picked_first = match a {
        Answer::Option(n) => n.get() == 1,
        Answer::Enter => first.current,
        Answer::Yes | Answer::No => false,
    };
    picked_first && first.number == 1 && first.label == "1. Yes"
}

/// Pure. `(cwd, command)` of a recorded `user.answered` event with an `allow_ask`.
fn ask_of(e: &Event) -> Option<(&str, &str)> {
    if e.kind != "user.answered" {
        return None;
    }
    let a = e.data.get("allow_ask")?;
    Some((a.get("cwd")?.as_str()?, a.get("command")?.as_str()?))
}

/// Pure. The suggestions in `events` under `cfg` (none when `cfg.suggest` is off), most
/// evidence first.
pub fn suggest(events: &[Event], cfg: &AllowRulesCfg) -> Vec<AllowSuggestion> {
    if !cfg.suggest {
        return vec![];
    }
    #[derive(Default)]
    struct Tally<'a> {
        sessions: BTreeSet<&'a str>,
        days: BTreeSet<i64>,
        asks: usize,
    }
    let mut by: BTreeMap<(&str, &str), Tally> = BTreeMap::new();
    for e in events {
        let Some(k) = ask_of(e) else { continue };
        let t = by.entry(k).or_default();
        t.sessions.insert(e.session_id.as_str());
        t.days.insert(e.ts.unix_timestamp().div_euclid(86_400));
        t.asks += 1;
    }
    let mut out: Vec<AllowSuggestion> = by
        .into_iter()
        .filter(|(_, t)| t.sessions.len() >= MIN_SESSIONS && t.days.len() >= MIN_DAYS)
        .map(|((cwd, command), t)| {
            let rule = AllowRule {
                cwd: cwd.into(),
                command: command.into(),
            };
            AllowSuggestion {
                claude_rule: neil_core::config::allow::claude_rule(&rule),
                rule,
                sessions: t.sessions.len(),
                days: t.days.len(),
                asks: t.asks,
            }
        })
        .filter(|s| {
            neil_core::config::allow::refuse_rule(&s.rule).is_none() && !cfg.rule.contains(&s.rule)
        })
        .collect();
    out.sort_by(|a, b| b.asks.cmp(&a.asks).then_with(|| a.rule.cmp(&b.rule)));
    out
}

/// Whether `command` is worth recording at all (a rule could be made of it).
pub(crate) fn recordable(command: &str) -> bool {
    refuse(command).is_none()
}
