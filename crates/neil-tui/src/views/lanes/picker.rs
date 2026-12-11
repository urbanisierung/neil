//! Add activity (`a`): a picker over the selected project.
//!
//! Top level: the groups of sessions Neil discovered that are in no project and inside the
//! configured repository scope (`Snapshot::candidates`, filtered off the loop), each
//! "Discovered cloud sessions (8) ›", then "start new": a local session (its own flow), a
//! cloud session (a prompt field), a terminal, a watched PR (repository, then one of its open
//! pull requests: the local flow's watch purpose) or a command watch (argv, every 60 s; the
//! commands watched before are suggested: `↑↓` pick, `→` takes one, `Enter` on an empty
//! field uses it).
//! `Enter`/`Right` on a group drills into its sessions: type to filter, `Space` marks,
//! `Enter` adds the marked (else the current one), `Ctrl+O` opens a cloud session on
//! claude.ai (plain `o` is a filter character there), `Esc` clears the filter, then goes
//! back (`Left` goes back at once).

use super::{Msg as Lanes, Op};
use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::plan::Step;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeSet;
use std::rc::Rc;

pub const ID: &str = "lanes.pick";

/// Interval of a command watch started here.
pub const WATCH_SECS: u64 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    Local,
    Opencode,
    Cloud,
    Terminal,
    WatchPr,
    WatchCmd,
    Subs,
    Slack,
    Quick,
}

impl Start {
    pub const ALL: [Start; 9] = [
        Start::Local,
        Start::Opencode,
        Start::Cloud,
        Start::Terminal,
        Start::WatchPr,
        Start::WatchCmd,
        Start::Subs,
        Start::Slack,
        Start::Quick,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Start::Local => "New local Claude session",
            Start::Opencode => "New opencode session",
            Start::Cloud => "New cloud Claude session",
            Start::Terminal => "New terminal",
            Start::WatchPr => "Watch a pull request",
            Start::WatchCmd => "Watch a command",
            Start::Subs => "Subscribe to pull requests",
            Start::Slack => "Start a Slack thread",
            Start::Quick => "Quick session from a profile",
        }
    }
    /// The key that starts it at the top level of the picker (`a` then this).
    pub fn letter(self) -> char {
        match self {
            Start::Local => 'l',
            Start::Opencode => 'o',
            Start::Cloud => 'c',
            Start::Terminal => 't',
            Start::WatchPr => 'p',
            Start::WatchCmd => 'w',
            Start::Subs => 's',
            Start::Slack => 'k',
            Start::Quick => 'q',
        }
    }
    pub fn of_letter(c: char) -> Option<Start> {
        Self::ALL.into_iter().find(|s| s.letter() == c)
    }
    fn field(self) -> &'static str {
        match self {
            Start::Local | Start::Cloud | Start::Opencode => "Prompt",
            Start::WatchPr => "Pull request (owner/name#12)",
            Start::WatchCmd => "Command (e.g. cargo test)",
            _ => "Command",
        }
    }
}

/// A group of discovered sessions at the top level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Cloud,
    Local,
}

impl Group {
    pub const ALL: [Group; 2] = [Group::Cloud, Group::Local];
    fn kind(self) -> ActivityKind {
        match self {
            Group::Cloud => ActivityKind::Cloud,
            Group::Local => ActivityKind::Local,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Group::Cloud => "Discovered cloud sessions",
            Group::Local => "Discovered local sessions",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Group(Group),
    Session(ActivityId),
    Start(Start),
}

#[derive(Debug)]
pub struct State {
    pub project: ProjectId,
    pub sel: usize,
    pub marked: BTreeSet<ActivityId>,
    /// The group whose sessions are listed (`None`: the top level).
    pub level: Option<Group>,
    /// Filter-as-you-type of a group's sessions.
    pub filter: String,
    /// The field of a start item that needs text.
    pub input: Option<(Start, String)>,
    /// The selected suggestion under the field ([`suggestions`]).
    pub sug: usize,
    pub list: Rc<ListState>,
}

impl State {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            sel: 0,
            marked: BTreeSet::new(),
            level: None,
            filter: String::new(),
            input: None,
            sug: 0,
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
    /// A start row's letter at the top level.
    Letter(char),
    /// `Esc`: leave the field, else clear the filter, else go up a level, else close.
    Back,
    /// `Left`: up a level (closes at the top).
    Up,
    /// `Right`: into the group under the cursor.
    Drill,
    /// `Ctrl+O`: the selected cloud session on claude.ai.
    Open,
    Type(Option<char>),
    Paste(String),
    /// `↑`/`↓` in a field: the previous or next suggestion.
    Sug(bool),
    /// `→` in a field: the selected suggestion becomes the text.
    Fill,
}

/// Suggestions shown under a field.
const SUGGESTIONS: usize = 5;

/// What the field of `s` suggests for the typed `t`, best first (in memory: the snapshot).
/// A command watch: the commands watched before, newest first, matched fuzzily.
pub fn suggestions(app: &App, s: Start, t: &str) -> Vec<String> {
    if s != Start::WatchCmd {
        return Vec::new();
    }
    let mut acts: Vec<_> = (app.home.snap.acts.iter())
        .filter(|a| a.kind == ActivityKind::WatchCmd && !a.title.trim().is_empty())
        .collect();
    acts.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
    let mut seen: Vec<String> = vec![];
    for a in acts {
        let c = a.title.trim().to_string();
        if !seen.contains(&c) {
            seen.push(c);
        }
    }
    let mut v = neil_core::onboard::pick::fuzzy_filter(t, seen);
    v.truncate(SUGGESTIONS);
    v
}

/// Unassigned top-level sessions of a group, in candidate order.
pub fn sessions(app: &App, g: Group) -> Vec<ActivityId> {
    let s = &app.home.snap;
    (s.candidates.iter())
        .filter(|a| {
            s.acts
                .iter()
                .any(|x| x.id == **a && x.project_id.is_none() && x.kind == g.kind())
        })
        .copied()
        .collect()
}

/// What the list shows: the groups and the start items, or one group's sessions (those the
/// filter matches: every word in the title or repository, any case).
pub fn items(app: &App) -> Vec<Item> {
    let Some(p) = app.lanes.picker.as_ref() else {
        return Vec::new();
    };
    if let Some(g) = p.level {
        let f = p.filter.to_lowercase();
        let hay = |id: ActivityId| {
            let x = app.home.snap.acts.iter().find(|x| x.id == id);
            x.map(|x| format!("{} {}", x.title, x.repo.as_deref().unwrap_or_default()))
                .unwrap_or_default()
                .to_lowercase()
        };
        return (sessions(app, g).into_iter())
            .filter(|id| {
                let h = hay(*id);
                f.split_whitespace().all(|w| h.contains(w))
            })
            .map(Item::Session)
            .collect();
    }
    (Group::ALL.into_iter())
        .filter(|g| !sessions(app, *g).is_empty())
        .map(Item::Group)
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
        Start::Opencode | Start::Subs | Start::Slack | Start::Quick => {
            Err("This start has its own flow".into())
        }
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
    let sugs = (app.lanes.picker.as_ref())
        .and_then(|p| p.input.as_ref())
        .map(|(s, t)| suggestions(app, *s, t))
        .unwrap_or_default();
    let Some(p) = app.lanes.picker.as_mut() else {
        return;
    };
    let cur = all.get(p.sel.min(all.len().saturating_sub(1))).copied();
    let go = |p: &mut State, level: Option<Group>| {
        p.level = level;
        p.filter.clear();
        p.sel = 0;
        p.list.follow();
    };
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
            if p.input.take().is_some() {
            } else if !p.filter.is_empty() {
                p.filter.clear();
                p.sel = 0;
            } else if p.level.is_some() {
                go(p, None);
            } else {
                app.lanes.picker = None;
            }
        }
        Msg::Up => {
            if p.level.is_some() && p.input.is_none() {
                go(p, None);
            }
        }
        Msg::Drill => {
            if let (None, Some(Item::Group(g))) = (p.level, cur) {
                go(p, Some(g));
            }
        }
        Msg::Open => {
            if let Some(Item::Session(a)) = cur {
                super::update(app, Lanes::Open(a), fx);
            }
        }
        Msg::Sug(down) => {
            let n = sugs.len();
            p.sug = if down {
                (p.sug + 1).min(n.saturating_sub(1))
            } else {
                p.sug.saturating_sub(1)
            };
        }
        Msg::Fill => {
            if let (Some((_, t)), Some(x)) = (p.input.as_mut(), sugs.get(p.sug)) {
                *t = x.clone();
                p.sug = 0;
            }
        }
        Msg::Type(c) => {
            p.sug = 0;
            if let Some((_, t)) = p.input.as_mut() {
                match c {
                    Some(c) if t.len() < 4096 => t.push(c),
                    Some(_) => {}
                    None => {
                        t.pop();
                    }
                }
            } else if p.level.is_some() {
                match c {
                    Some(c) if p.filter.len() < 200 => p.filter.push(c),
                    Some(_) => {}
                    None => {
                        p.filter.pop();
                    }
                }
                p.sel = 0;
                p.list.follow();
            }
        }
        Msg::Paste(s) => {
            p.sug = 0;
            if let Some((_, t)) = p.input.as_mut() {
                t.extend(s.chars().filter(|c| !c.is_control()).take(4096));
            } else if p.level.is_some() {
                p.filter
                    .extend(s.chars().filter(|c| !c.is_control()).take(200));
                p.sel = 0;
            }
        }
        Msg::Letter(c) => {
            if let (None, Some(st)) = (p.level, Start::of_letter(c))
                && let Some(i) = all.iter().position(|x| *x == Item::Start(st))
            {
                p.sel = i;
                p.list.follow();
                update(app, Msg::Enter, fx);
            }
        }
        Msg::Enter => {
            let project = p.project;
            let op = if let Some((s, t)) = p.input.clone() {
                // An empty field takes the selected suggestion.
                let t = match sugs.get(p.sug) {
                    Some(x) if t.trim().is_empty() => x.clone(),
                    _ => t,
                };
                op_of(project, s, &t, repo_of(app, project))
            } else if p.level.is_some() {
                if !p.marked.is_empty() {
                    Ok(Op::Assign(p.marked.iter().copied().collect(), project))
                } else if let Some(Item::Session(a)) = cur {
                    Ok(Op::Assign(vec![a], project))
                } else {
                    return;
                }
            } else {
                match cur {
                    Some(Item::Group(g)) => {
                        go(p, Some(g));
                        return;
                    }
                    Some(Item::Session(a)) => Ok(Op::Assign(vec![a], project)),
                    Some(Item::Start(Start::Terminal)) => {
                        op_of(project, Start::Terminal, "", repo_of(app, project))
                    }
                    Some(Item::Start(Start::Local)) => {
                        super::local::update(app, super::local::Msg::Open(project), fx);
                        return;
                    }
                    Some(Item::Start(Start::Opencode)) => {
                        super::local::update(
                            app,
                            super::local::Msg::OpenAgent(project, neil_core::Agent::Opencode),
                            fx,
                        );
                        return;
                    }
                    Some(Item::Start(Start::Subs)) => {
                        app.lanes.picker = None;
                        super::update(app, Lanes::Subs(super::subs::Msg::Open(Some(project))), fx);
                        return;
                    }
                    Some(Item::Start(Start::Quick)) => {
                        app.lanes.picker = None;
                        super::update(app, Lanes::Profiles(super::profiles::Msg::Open), fx);
                        return;
                    }
                    Some(Item::Start(Start::Slack)) => {
                        app.lanes.picker = None;
                        crate::views::update(
                            app,
                            Root::Dialog(crate::views::dialogs::Msg::Open(
                                crate::views::dialogs::Kind::Slack,
                            )),
                            fx,
                        );
                        return;
                    }
                    Some(Item::Start(Start::WatchPr)) => {
                        super::local::update(app, super::local::Msg::OpenWatch(project), fx);
                        return;
                    }
                    Some(Item::Start(s)) => {
                        p.sug = 0;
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

/// Whether a text field of the picker has the keyboard: the start input, or the filter of
/// a group's sessions.
pub fn typing(p: &State) -> bool {
    p.input.is_some() || p.level.is_some()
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
            KeyCode::Up => Some(w(Msg::Sug(false))),
            KeyCode::Down => Some(w(Msg::Sug(true))),
            KeyCode::Right => Some(w(Msg::Fill)),
            _ => None,
        };
    }
    if p.level.is_some()
        && k.code == KeyCode::Char('o')
        && k.modifiers.contains(KeyModifiers::CONTROL)
    {
        return Some(w(Msg::Open));
    }
    if ctrl {
        return None;
    }
    let n = items(app).len();
    if p.level.is_some() {
        // Printable keys are the filter; arrows move.
        return match k.code {
            // Space marks while nothing is typed; after text it separates filter words.
            KeyCode::Char(' ') if p.filter.is_empty() => Some(w(Msg::Mark)),
            KeyCode::Char(c) => Some(w(Msg::Type(Some(c)))),
            KeyCode::Backspace => Some(w(Msg::Type(None))),
            KeyCode::Enter => Some(w(Msg::Enter)),
            KeyCode::Esc => Some(w(Msg::Back)),
            KeyCode::Left => Some(w(Msg::Up)),
            _ => crate::ui::vlist::nav(k, p.sel, n, p.list.rows()).map(|i| w(Msg::Sel(i))),
        };
    }
    // A start row's letter wins over the list's vim keys (`k` is the Slack thread).
    if let KeyCode::Char(c) = k.code
        && Start::of_letter(c).is_some()
    {
        return Some(w(Msg::Letter(c)));
    }
    if let Some(i) = crate::ui::vlist::nav(k, p.sel, n, p.list.rows()) {
        return Some(w(Msg::Sel(i)));
    }
    match k.code {
        KeyCode::Char(' ') => Some(w(Msg::Mark)),
        KeyCode::Enter => Some(w(Msg::Enter)),
        KeyCode::Right => Some(w(Msg::Drill)),
        // V8: `q` is never "back".
        KeyCode::Esc => Some(w(Msg::Back)),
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
    let counts = Group::ALL.map(|g| sessions(app, g).len());
    let muted = |s: String| -> Node<Root> { text(s).class("text-muted truncate shrink-0").into() };
    let head = match p.level {
        Some(g) => {
            let n = all.len();
            let total = counts[Group::ALL.iter().position(|x| *x == g).unwrap_or(0)];
            let f = if p.filter.is_empty() {
                "type to filter".to_string()
            } else {
                format!("filter: {}▏ ({n} of {total})", p.filter)
            };
            format!("{} · {f}", g.label())
        }
        None if counts.iter().all(|c| *c == 0) => {
            "No unassigned sessions in your repository scope".to_string()
        }
        None => "Discovered sessions are in the groups below".to_string(),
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
                Item::Group(g) => {
                    let n = counts[Group::ALL.iter().position(|x| *x == g).unwrap_or(0)];
                    paint(
                        a,
                        b,
                        cx,
                        sel,
                        ("▸", Role::Info),
                        &format!("{} ({n}) ›", g.label()),
                        "",
                    )
                }
                Item::Session(id) => {
                    let Some(x) = s2.acts.iter().find(|x| x.id == id) else {
                        return;
                    };
                    let m = if marked.contains(&id) {
                        ("✓", Role::Success)
                    } else {
                        super::rows::mark_of(&s2, x)
                    };
                    let d = format!(
                        "{} {}",
                        x.kind.label(),
                        x.repo.as_deref().unwrap_or_default()
                    );
                    paint(a, b, cx, sel, m, &x.title, d.trim());
                }
                Item::Start(s) => {
                    let mark = if s == Start::Opencode {
                        ("◇", Role::Accent)
                    } else {
                        ("+", Role::Accent)
                    };
                    paint(a, b, cx, sel, mark, s.label(), &s.letter().to_string());
                }
            }),
            Rc::new(|i| w(Msg::Sel(i))),
        )
        .arrows_only(),
    )
    .id(ID);
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let fit = |k: &[&[(&str, &str)]]| hints::fit(k, usize::from(wd.saturating_sub(4)));
    let mut body = vec![muted(head), list];
    match (&p.input, p.level) {
        (Some((s, t)), _) => {
            body.push(
                text(format!("{}: {t}▏", s.field()))
                    .class("truncate shrink-0")
                    .into(),
            );
            if matches!(s, Start::Cloud | Start::Quick | Start::Opencode)
                && let Some(t) = super::usage::preflight_line(app)
            {
                body.push(muted(t));
            }
            let sugs = suggestions(app, *s, t);
            for (i, x) in sugs.iter().enumerate() {
                let m = if i == p.sug { "›" } else { " " };
                body.push(muted(format!("{m} {x}")));
            }
            body.push(muted(if sugs.is_empty() {
                fit(&[hints::PICK_INPUT])
            } else {
                fit(&[hints::PICK_SUGGEST, hints::PICK_INPUT])
            }));
        }
        (None, Some(_)) => {
            let open =
                matches!(all.get(p.sel), Some(Item::Session(a)) if super::open::is_cloud(app, *a));
            let o: &[(&str, &str)] = if open { hints::PICK_OPEN } else { &[] };
            body.push(muted(fit(&[hints::PICK_GROUP, o])));
        }
        (None, None) => body.push(muted(fit(&[hints::PICK_TOP]))),
    }
    if !app.lanes.status.is_empty() && p.input.is_some() {
        body.push(muted(app.lanes.status.clone()));
    }
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    let title = match p.level {
        Some(g) => format!("Add to {name} › {}", g.label()),
        None => format!("Add to {name}"),
    };
    Some(modal(
        &title,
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
