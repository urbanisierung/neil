//! Add activity (`a`): a picker over the selected project.
//!
//! First the sessions Neil discovered that are in no project and inside the configured
//! repository scope (`Snapshot::candidates`, filtered off the loop): `Space` marks several,
//! `Enter` adds them. Then "start new": a local or cloud session (a prompt field), a
//! terminal, a watched PR (`owner/name#12`) or a command watch (argv, every 60 s).

use super::{Msg as Lanes, Op};
use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ProjectId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeSet;
use std::rc::Rc;

pub const ID: &str = "lanes.pick";

/// Interval of a command watch started here.
pub const WATCH_SECS: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Local,
    Cloud,
    Terminal,
    WatchPr,
    WatchCmd,
}

impl Start {
    pub const ALL: [Start; 5] = [
        Start::Local,
        Start::Cloud,
        Start::Terminal,
        Start::WatchPr,
        Start::WatchCmd,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Start::Local => "New local Claude session",
            Start::Cloud => "New cloud Claude session",
            Start::Terminal => "New terminal",
            Start::WatchPr => "Watch a pull request",
            Start::WatchCmd => "Watch a command",
        }
    }
    fn field(self) -> &'static str {
        match self {
            Start::Local | Start::Cloud => "Prompt",
            Start::WatchPr => "Pull request (owner/name#12)",
            _ => "Command",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Session(ActivityId),
    Start(Start),
}

#[derive(Debug)]
pub struct State {
    pub project: ProjectId,
    pub sel: usize,
    pub marked: BTreeSet<ActivityId>,
    /// The field of a start item that needs text.
    pub input: Option<(Start, String)>,
    pub list: Rc<ListState>,
}

impl State {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            sel: 0,
            marked: BTreeSet::new(),
            input: None,
            list: Rc::default(),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    Sel(usize),
    /// `Space`: mark or unmark the selected session.
    Mark,
    Enter,
    /// `Esc`: leave the field, else close.
    Back,
    Type(Option<char>),
    Paste(String),
}

pub fn items(app: &App) -> Vec<Item> {
    let s = &app.home.snap;
    (s.candidates.iter())
        .filter(|a| s.acts.iter().any(|x| x.id == **a && x.project_id.is_none()))
        .map(|a| Item::Session(*a))
        .chain(Start::ALL.into_iter().map(Item::Start))
        .collect()
}

fn w(m: Msg) -> Root {
    Root::Lanes(Lanes::Picker(m))
}

/// The repository a new terminal or session of `p` runs in: its first exact repository.
fn repo_of(app: &App, p: ProjectId) -> Option<String> {
    let p = app.home.snap.projects.iter().find(|x| x.id == p)?;
    p.repos.iter().find(|r| !r.ends_with("/*")).cloned()
}

/// The op a filled field stands for, or why not.
pub fn op_of(project: ProjectId, s: Start, t: &str, repo: Option<String>) -> Result<Op, String> {
    let t = t.trim();
    match s {
        Start::Local | Start::Cloud if t.is_empty() => Err("Type a prompt first".into()),
        Start::Local | Start::Cloud => Ok(Op::Start {
            project,
            prompt: t.into(),
            cloud: s == Start::Cloud,
        }),
        Start::Terminal => Ok(Op::Add(project, Step::OpenTerminal { repo })),
        Start::WatchPr => {
            let bad = || "Write it as owner/name#12".to_string();
            let (r, n) = t.split_once('#').ok_or_else(bad)?;
            let number: u64 = n.trim().parse().map_err(|_| bad())?;
            let r = r.trim().to_ascii_lowercase();
            if !neil_core::project::valid_repo_pattern(&r) || r.ends_with("/*") {
                return Err(bad());
            }
            Ok(Op::Add(project, Step::WatchPr { repo: r, number }))
        }
        Start::WatchCmd => {
            let argv: Vec<String> = t.split_whitespace().map(String::from).collect();
            if argv.is_empty() {
                return Err("Type a command first".into());
            }
            Ok(Op::Add(
                project,
                Step::WatchCommand {
                    argv,
                    every_secs: WATCH_SECS,
                },
            ))
        }
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let all = items(app);
    let Some(p) = app.lanes.picker.as_mut() else {
        return;
    };
    let cur = all.get(p.sel.min(all.len().saturating_sub(1))).copied();
    match m {
        Msg::Sel(i) => {
            p.sel = i.min(all.len().saturating_sub(1));
            p.list.follow();
        }
        Msg::Mark => {
            if let Some(Item::Session(a)) = cur
                && !p.marked.remove(&a)
            {
                p.marked.insert(a);
            }
        }
        Msg::Back => {
            if p.input.take().is_none() {
                app.lanes.picker = None;
            }
        }
        Msg::Type(c) => {
            if let Some((_, t)) = p.input.as_mut() {
                match c {
                    Some(c) if t.len() < 4096 => t.push(c),
                    Some(_) => {}
                    None => {
                        t.pop();
                    }
                }
            }
        }
        Msg::Paste(s) => {
            if let Some((_, t)) = p.input.as_mut() {
                t.extend(s.chars().filter(|c| !c.is_control()).take(4096));
            }
        }
        Msg::Enter => {
            let project = p.project;
            let op = if let Some((s, t)) = p.input.clone() {
                op_of(project, s, &t, repo_of(app, project))
            } else if !p.marked.is_empty() {
                Ok(Op::Assign(p.marked.iter().copied().collect(), project))
            } else {
                match cur {
                    Some(Item::Session(a)) => Ok(Op::Assign(vec![a], project)),
                    Some(Item::Start(Start::Terminal)) => {
                        op_of(project, Start::Terminal, "", repo_of(app, project))
                    }
                    Some(Item::Start(Start::Local)) => {
                        super::local::update(app, super::local::Msg::Open(project), fx);
                        return;
                    }
                    Some(Item::Start(s)) => {
                        p.input = Some((s, String::new()));
                        return;
                    }
                    None => return,
                }
            };
            match op {
                Ok(op) => {
                    app.lanes.picker = None;
                    super::update(app, Lanes::Run(op), fx);
                }
                Err(e) => app.lanes.status = e,
            }
        }
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let p = app.lanes.picker.as_ref()?;
    let ctrl = k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    if p.input.is_some() {
        if ctrl {
            return None;
        }
        return match k.code {
            KeyCode::Enter => Some(w(Msg::Enter)),
            KeyCode::Esc => Some(w(Msg::Back)),
            KeyCode::Backspace => Some(w(Msg::Type(None))),
            KeyCode::Char(c) => Some(w(Msg::Type(Some(c)))),
            _ => None,
        };
    }
    if ctrl {
        return None;
    }
    let n = items(app).len();
    if let Some(i) = crate::ui::vlist::nav(k, p.sel, n, p.list.rows()) {
        return Some(w(Msg::Sel(i)));
    }
    match k.code {
        KeyCode::Char(' ') => Some(w(Msg::Mark)),
        KeyCode::Enter => Some(w(Msg::Enter)),
        KeyCode::Esc | KeyCode::Char('q') => Some(w(Msg::Back)),
        _ => None,
    }
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    let p = app.lanes.picker.as_ref()?;
    let t = ev.target.as_ref()?;
    match (&ev.act, t.item) {
        (MouseAct::Click { count }, Some(i)) if *count >= 2 && i == p.sel => Some(w(Msg::Enter)),
        (MouseAct::Click { .. }, Some(i)) => Some(w(Msg::Sel(i))),
        (MouseAct::Wheel(n), _) => {
            p.list.scroll(i32::from(*n) * 3);
            None
        }
        _ => None,
    }
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let p = app.lanes.picker.as_ref()?;
    let snap = app.home.snap.clone();
    let name = (snap.projects.iter())
        .find(|x| x.id == p.project)
        .map_or("project", |x| x.name.as_str())
        .to_string();
    let all = Rc::new(items(app));
    let n = all.iter().filter(|i| matches!(i, Item::Session(_))).count();
    let muted = |s: String| -> Node<Root> { text(s).class("text-muted truncate shrink-0").into() };
    let head = match n {
        0 => "No unassigned sessions in your repository scope".to_string(),
        n => format!("Sessions not in a project ({n}) · Space marks · Enter adds"),
    };
    let marked = Rc::new(p.marked.clone());
    let (a2, s2) = (all.clone(), snap.clone());
    let list = Node::leaf(
        "grow",
        VList::new(
            ID,
            all.len(),
            p.sel,
            p.list.clone(),
            Rc::new(move |i, a, b, cx, sel| match a2[i] {
                Item::Session(id) => {
                    let Some(x) = s2.acts.iter().find(|x| x.id == id) else {
                        return;
                    };
                    let m = if marked.contains(&id) {
                        ("✓", Role::Success)
                    } else {
                        super::rows::mark(x.kind)
                    };
                    let d = format!(
                        "{} {}",
                        x.kind.label(),
                        x.repo.as_deref().unwrap_or_default()
                    );
                    paint(a, b, cx, sel, m, &x.title, d.trim());
                }
                Item::Start(s) => paint(a, b, cx, sel, ("+", Role::Accent), s.label(), ""),
            }),
            Rc::new(|i| w(Msg::Sel(i))),
        ),
    )
    .id(ID);
    let mut body = vec![muted(head), list];
    match &p.input {
        Some((s, t)) => {
            body.push(
                text(format!("{}: {t}▏", s.field()))
                    .class("truncate shrink-0")
                    .into(),
            );
            body.push(muted("Enter starts · Esc back".into()));
        }
        None => body.push(muted(
            "↑↓ move · Space mark · Enter add/start · Esc close".into(),
        )),
    }
    if !app.lanes.status.is_empty() && p.input.is_some() {
        body.push(muted(app.lanes.status.clone()));
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    Some(modal(
        &format!("Add to {name}"),
        col(&format!("w-{wd} h-{h}"), body),
        w(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_parse_or_say_why() {
        assert_eq!(
            op_of(1, Start::WatchPr, "Acme/Api#12", None),
            Ok(Op::Add(
                1,
                Step::WatchPr {
                    repo: "acme/api".into(),
                    number: 12
                }
            ))
        );
        assert!(op_of(1, Start::WatchPr, "acme/api", None).is_err());
        assert!(op_of(1, Start::WatchPr, "acme/*#3", None).is_err());
        assert!(op_of(1, Start::Cloud, "  ", None).is_err());
        assert!(matches!(
            op_of(1, Start::Cloud, "fix it", None),
            Ok(Op::Start { cloud: true, .. })
        ));
        assert!(matches!(
            op_of(1, Start::WatchCmd, "cargo test", None),
            Ok(Op::Add(1, Step::WatchCommand { every_secs: 60, .. }))
        ));
    }
}
