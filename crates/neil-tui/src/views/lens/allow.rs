//! Allow-rules lens (plan 3.6): the suggestions (an exact read-only command you answered yes
//! to often), then the rules of your config. Read by a job; a write (`A` accept, `X` revoke)
//! only opens a confirm that names the rule; `y` there sends the one write job (off the
//! loop thread, H3), any other key cancels. A rule applies to sessions started afterwards.
//! Wording mirrors the GUI lens.

use super::artifacts::{self as a, Fk, Frame, Io, Job};
use crate::rt::{Fx, MouseIn};
use crate::ui::vlist::ListState;
use crate::ui::{Node, Role};
use crate::{App, Msg as Root};
use neil_core::config::{AllowRule, allow};
use ratatui::crossterm::event::{KeyCode, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

pub const ID: &str = "lens.allow";

/// A suggested rule with its evidence (mirrors the orchestrator's, which this crate does not link).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub rule: AllowRule,
    pub asks: usize,
    pub sessions: usize,
    pub days: usize,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Reload,
    Loaded {
        suggestions: Vec<Suggestion>,
        active: Vec<AllowRule>,
    },
    Select(usize),
    Scroll(i32),
    Filter(Fk),
    /// `A` on a suggestion, `X` on a rule: opens the confirm.
    Ask(bool),
    Confirm,
    Cancel,
    Done {
        rule: AllowRule,
        accept: bool,
        result: Result<(), String>,
    },
}

#[derive(Debug)]
pub struct State {
    pub io: Io,
    pub suggestions: Arc<Vec<Suggestion>>,
    pub active: Arc<Vec<AllowRule>>,
    pub loaded: bool,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub filter: String,
    pub editing: bool,
    pub confirm: Option<(AllowRule, bool)>,
    pub writing: bool,
    pub status: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            io: Io::default(),
            suggestions: Default::default(),
            active: Default::default(),
            loaded: false,
            sel: 0,
            list: ListState::new(),
            filter: String::new(),
            editing: false,
            confirm: None,
            writing: false,
            status: String::new(),
        }
    }
}

/// A selectable row: a suggestion or an active rule.
enum Row<'a> {
    Sug(&'a Suggestion),
    Rule(&'a AllowRule),
}

impl Row<'_> {
    fn rule(&self) -> &AllowRule {
        match self {
            Row::Sug(s) => &s.rule,
            Row::Rule(r) => r,
        }
    }
}

fn folder_name(cwd: &str) -> String {
    let t = cwd.trim_end_matches(['/', '\\']);
    match t.rsplit(['/', '\\']).next() {
        Some(l) if !l.is_empty() => l.to_string(),
        _ => cwd.to_string(),
    }
}

fn evidence(s: &Suggestion) -> String {
    let n = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
    format!(
        "asked {} in {} over {}",
        n(s.asks, "time", "times"),
        n(s.sessions, "session", "sessions"),
        n(s.days, "day", "days")
    )
}

impl State {
    fn rows(&self) -> Vec<Row<'_>> {
        let keep = |r: &AllowRule| {
            a::matches(
                &self.filter,
                &format!("{} {}", allow::claude_rule(r), r.cwd),
            )
        };
        let sug = self
            .suggestions
            .iter()
            .filter(|s| keep(&s.rule))
            .map(Row::Sug);
        let act = self.active.iter().filter(|r| keep(r)).map(Row::Rule);
        sug.chain(act).collect()
    }
    fn len(&self) -> usize {
        self.rows().len()
    }
}

pub fn confirm_text(rule: &AllowRule, accept: bool) -> String {
    let name = neil_ui::view::clip(&allow::claude_rule(rule), 60);
    let cwd = rule.cwd.clone();
    if accept {
        format!(
            "Allow {name} without asking in {cwd}? Neil adds it to your config; it applies to sessions started afterwards. y confirms, any other key cancels."
        )
    } else {
        format!(
            "Revoke {name} in {cwd}? Neil takes it out of your config; sessions started afterwards ask again. y confirms, any other key cancels."
        )
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let s = &mut app.lenses.allow;
    match m {
        Msg::Opened | Msg::Reload => {
            s.status = if s.io.send(Job::AllowFetch) {
                "Reading…".into()
            } else {
                "Unavailable: this session cannot read or change allow rules".into()
            };
            crate::views::lanes::grants::want(app);
        }
        Msg::Loaded {
            suggestions,
            active,
        } => {
            (s.suggestions, s.active, s.loaded, s.status) =
                (Arc::new(suggestions), Arc::new(active), true, String::new());
            s.sel = s.sel.min(s.len().saturating_sub(1));
        }
        Msg::Select(i) => {
            s.sel = i.min(s.len().saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Filter(f) => {
            a::apply(f, &mut s.filter, &mut s.editing);
            s.sel = 0;
        }
        Msg::Ask(accept) => {
            let pick = s
                .rows()
                .into_iter()
                .nth(s.sel)
                .and_then(|r| match (r, accept) {
                    (Row::Sug(x), true) => Some(x.rule.clone()),
                    (Row::Rule(x), false) => Some(x.clone()),
                    _ => None,
                });
            if let (Some(r), false) = (pick, s.writing) {
                s.confirm = Some((r, accept));
            }
        }
        Msg::Cancel => s.confirm = None,
        Msg::Confirm => {
            if let Some((rule, accept)) = s.confirm.take() {
                s.status = if s.io.send(Job::AllowSet { rule, accept }) {
                    s.writing = true;
                    "Writing…".into()
                } else {
                    "Unavailable: this session cannot change allow rules".into()
                };
            }
        }
        Msg::Done {
            rule,
            accept,
            result,
        } => {
            s.writing = false;
            s.status = match result {
                Ok(()) => {
                    let mut sug = (*s.suggestions).clone();
                    sug.retain(|x| x.rule != rule);
                    s.suggestions = Arc::new(sug);
                    let mut act = (*s.active).clone();
                    act.retain(|x| *x != rule);
                    if accept {
                        act.push(rule);
                    }
                    s.active = Arc::new(act);
                    s.sel = s.sel.min(s.len().saturating_sub(1));
                    if accept {
                        "allowed: sessions started from now on run it without asking".into()
                    } else {
                        "revoked: sessions started from now on ask again".into()
                    }
                }
                Err(e) => format!("Nothing changed: {}", neil_ui::view::clip(&e, 120)),
            };
        }
    }
}

fn w(m: Msg) -> Root {
    Root::Lens(super::Msg::AllowRules(m))
}

pub fn mouse(ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, ID, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.lenses.allow;
    let n_sug = s.suggestions.len();
    let sub = format!(
        "Suggested {n_sug} · Allowed without asking {}{}{}",
        s.active.len(),
        if s.filter.is_empty() && !s.editing {
            String::new()
        } else {
            format!(
                " · filter: {}{}",
                s.filter,
                if s.editing { "▏" } else { "" }
            )
        },
        if s.status.is_empty() {
            String::new()
        } else {
            format!(" · {}", s.status)
        }
    );
    let rows = s.rows();
    let (dt, mut lines) = match rows.get(s.sel) {
        Some(r) => {
            let rule = r.rule();
            let mut l = vec![
                a::field("Command", &allow::claude_rule(rule)),
                a::field("Folder", &rule.cwd),
            ];
            match r {
                Row::Sug(x) => {
                    l.push(a::field("Evidence", &evidence(x)));
                    l.push("A allows it without asking (asks you first).".into());
                }
                Row::Rule(_) => l.push("X revokes it (asks you first).".into()),
            }
            (
                if matches!(r, Row::Sug(_)) {
                    "Suggested rule"
                } else {
                    "Allowed rule"
                }
                .to_string(),
                l,
            )
        }
        None => ("Allow rules".to_string(), vec![]),
    };
    drop(rows);
    let mut hints = "j/k move · A allow · X revoke · r reload · / filter · Esc back".to_string();
    if let Some((rule, accept)) = &s.confirm {
        lines = vec![confirm_text(rule, *accept)];
        hints = "y confirm · any other key cancels".into();
    }
    // Session grants (docs/GRANTS.md): every live grant, read with the lanes' list.
    let grants = crate::views::lanes::grants::lines(app);
    if s.confirm.is_none() && !grants.is_empty() {
        lines.push(String::new());
        lines.push(format!(
            "Session grants ({}) · Ctrl+K grants: revoke all · G in the lanes",
            grants.len()
        ));
        lines.extend(grants);
    }
    let note = if !s.loaded {
        ("Allow rules", s.status.as_str())
    } else if n_sug + s.active.len() == 0 {
        (
            "No allow rules.",
            "Exact read-only commands you answer yes to often are suggested here.",
        )
    } else {
        ("No match", "Nothing matches the filter; Esc clears it.")
    };
    let (sg, ac, fl) = (s.suggestions.clone(), s.active.clone(), s.filter.clone());
    let (editing, has, confirming) = (s.editing, !s.filter.is_empty(), s.confirm.is_some());
    let body = a::list(
        ID,
        s.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, r, b, cx, sel| {
            let keep =
                |x: &AllowRule| a::matches(&fl, &format!("{} {}", allow::claude_rule(x), x.cwd));
            let row = sg
                .iter()
                .filter(|x| keep(&x.rule))
                .map(Row::Sug)
                .chain(ac.iter().filter(|x| keep(x)).map(Row::Rule))
                .nth(i);
            match row {
                Some(Row::Sug(x)) => a::paint(
                    r,
                    b,
                    cx,
                    sel,
                    ("?", Role::Warning),
                    &allow::claude_rule(&x.rule),
                    &format!("{} · {}", folder_name(&x.rule.cwd), evidence(x)),
                ),
                Some(Row::Rule(x)) => a::paint(
                    r,
                    b,
                    cx,
                    sel,
                    ("✓", Role::Success),
                    &allow::claude_rule(x),
                    &folder_name(&x.cwd),
                ),
                None => {}
            }
        }),
        |i| w(Msg::Select(i)),
        Rc::new(move |k| {
            if confirming {
                return Some(w(if k.code == KeyCode::Char('y') {
                    Msg::Confirm
                } else {
                    Msg::Cancel
                }));
            }
            if let Some(f) = a::fk(editing, has, k) {
                return Some(w(Msg::Filter(f)));
            }
            if editing
                || k.modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
            {
                return None;
            }
            match k.code {
                KeyCode::Char('A') => Some(w(Msg::Ask(true))),
                KeyCode::Char('X') => Some(w(Msg::Ask(false))),
                KeyCode::Char('r') => Some(w(Msg::Reload)),
                _ => None,
            }
        }),
        note,
    );
    a::frame(
        app,
        Frame {
            title: "Allow rules".into(),
            sub,
            body,
            detail_title: dt,
            detail: lines,
            hints,
        },
    )
}
