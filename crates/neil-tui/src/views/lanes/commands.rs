//! The command palette (`!`, docs/WATCHES.md): start a saved command or one typed now as a
//! service row of the selected project. Commands started before in the project come first
//! (newest first), so a rerun is two keys: `!`, `Enter`. Then the project's saved commands,
//! the global ones and the repository's (`.neil/commands.toml`, read only). Typing filters;
//! a typed command that matches nothing runs as written (`[once:] cmd [@ folder]`).
//! The saved commands are read on a job (a file read): never on the loop.

use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::Store;
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::commands::{Command, Mode as CmdMode, Source};
use neil_core::kind::ActivityKind;
use neil_core::project::{ActivityId, ProjectId};
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;

pub const ID: &str = "lanes.commands";

/// Commands started before that the palette lists.
pub const RECENT: usize = 5;
/// Longest query.
const MAX_QUERY: usize = 400;

/// The saved commands, as the store read them (a problem with the repo file, if any).
pub type Loaded = Result<(Vec<Command>, Option<String>), String>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    /// The project's name and repositories.
    Load(String, Vec<String>),
}

#[derive(Clone, Debug, Default)]
pub struct State {
    pub project: ProjectId,
    pub query: String,
    /// `None`: loading.
    pub saved: Option<Vec<Command>>,
    /// A problem with the repo file, or why nothing could be read.
    pub warn: Option<String>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub pending: Vec<Job>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open,
    Loaded(Loaded),
    Sel(usize),
    Type(Option<char>),
    Paste(String),
    Enter,
    Back,
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Commands(m))
}

/// One line of the palette.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    /// A service row of the project, started before (restarts it).
    Recent(ActivityId, String),
    Saved(Command),
    /// The query, run as written.
    Typed(String),
}

impl Entry {
    fn label(&self) -> (String, String) {
        match self {
            Entry::Recent(_, t) => (format!("↺ {t}"), "ran here before".into()),
            Entry::Saved(c) => {
                let mode = if c.mode == CmdMode::Once {
                    "once · "
                } else {
                    ""
                };
                (
                    c.name.clone(),
                    format!("{mode}$ {} · {}", c.line(), c.source.word()),
                )
            }
            Entry::Typed(t) => (format!("Run: {t}"), "as typed; no shell".into()),
        }
    }

    fn hay(&self) -> String {
        let (a, b) = self.label();
        format!("{a} {b}")
    }
}

/// Service rows of `project`, newest first.
fn recent(app: &App, project: ProjectId) -> Vec<Entry> {
    let mut v: Vec<_> = (app.home.snap.acts.iter())
        .filter(|a| a.kind == ActivityKind::Service && a.project_id == Some(project))
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse((a.updated_at, a.id)));
    v.into_iter()
        .take(RECENT)
        .map(|a| Entry::Recent(a.id, a.title.clone()))
        .collect()
}

/// The palette's lines for the current query, in order.
pub fn entries(app: &App, s: &State) -> Vec<Entry> {
    let rec = recent(app, s.project);
    let mut all = rec.clone();
    for c in s.saved.iter().flatten() {
        let seen = rec
            .iter()
            .any(|e| matches!(e, Entry::Recent(_, t) if t.eq_ignore_ascii_case(&c.name)));
        if !seen {
            all.push(Entry::Saved(c.clone()));
        }
    }
    let q = s.query.trim();
    if q.is_empty() {
        return all;
    }
    let mut scored: Vec<(i64, usize, Entry)> = (all.into_iter().enumerate())
        .filter_map(|(i, e)| {
            neil_core::onboard::pick::fuzzy_score(q, &e.hay()).map(|sc| (sc, i, e))
        })
        .collect();
    scored.sort_by_key(|(sc, i, _)| (std::cmp::Reverse(*sc), *i));
    let mut out: Vec<Entry> = scored.into_iter().map(|(_, _, e)| e).collect();
    out.push(Entry::Typed(q.to_string()));
    out
}

/// A command typed in the palette: `[once:] cmd [@ folder]` (split like a shell would, never
/// run by one). Its name is the command line, cut to a valid name.
pub fn typed(t: &str) -> Result<Command, String> {
    let spec = neil_orchestrator::service::Spec::from_text(t, None)?;
    let line = neil_core::commands::line(&spec.argv);
    let mut name: String = (line.chars())
        .map(|c| {
            if c.is_alphanumeric() || " _.:-".contains(c) {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    name = name
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .chars()
        .take(neil_core::commands::MAX_NAME)
        .collect::<String>()
        .trim_end()
        .to_string();
    if !neil_core::commands::valid_name(&name) {
        return Err("Type a command first".into());
    }
    Ok(Command {
        name,
        argv: spec.argv,
        project: None,
        cwd: spec.dir,
        mode: match spec.mode {
            neil_orchestrator::service::Mode::Once => CmdMode::Once,
            neil_orchestrator::service::Mode::Keep => CmdMode::Watch,
        },
        parser: None,
        ok: vec![],
        fail: vec![],
        source: Source::User,
    })
}

impl State {
    fn new(project: ProjectId, name: String, repos: Vec<String>) -> Self {
        Self {
            project,
            pending: vec![Job::Load(name, repos)],
            ..Default::default()
        }
    }
}

/// Opens the palette on the selected project and reads its saved commands.
pub fn open(app: &mut App) {
    let Some(p) = super::real_project(app) else {
        app.lanes.status = "Select a project first: commands run in a project".into();
        return;
    };
    let Some(x) = app.home.snap.projects.iter().find(|x| x.id == p) else {
        return;
    };
    let repos: Vec<String> = (x.repos.iter())
        .filter(|r| !r.ends_with("/*"))
        .cloned()
        .collect();
    app.lanes.commands = Some(State::new(p, x.name.clone(), repos));
    run_pending(app);
}

fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.commands.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        st.pending.clear();
        st.saved = Some(vec![]);
        return;
    };
    let Some(j) = app.jobs.as_ref() else {
        return;
    };
    for job in std::mem::take(&mut st.pending) {
        let s = s.clone();
        j.run(move |send| run(job, s.as_ref(), &|m| send(wrap(m))));
    }
}

/// Runs one job against the store. BLOCKS: a job thread only.
pub fn run(job: Job, s: &dyn Store, send: &dyn Fn(Msg)) {
    match job {
        Job::Load(name, repos) => send(Msg::Loaded(s.commands(&name, &repos))),
    }
}

fn repo_of(app: &App, p: ProjectId) -> Option<String> {
    let p = app.home.snap.projects.iter().find(|x| x.id == p)?;
    p.repos.iter().find(|r| !r.ends_with("/*")).cloned()
}

pub fn update(app: &mut App, m: Msg, fx: &mut crate::rt::Fx) {
    let Some(st) = app.lanes.commands.as_mut() else {
        if matches!(m, Msg::Open) {
            open(app);
        }
        return;
    };
    match m {
        Msg::Open => {}
        Msg::Loaded(r) => match r {
            Ok((v, warn)) => {
                st.saved = Some(v);
                st.warn = warn;
            }
            Err(e) => {
                st.saved = Some(vec![]);
                st.warn = Some(e);
            }
        },
        Msg::Sel(i) => {
            st.sel = i;
            st.list.follow();
        }
        Msg::Type(c) => {
            match c {
                Some(c) if st.query.chars().count() < MAX_QUERY => st.query.push(c),
                Some(_) => {}
                None => {
                    st.query.pop();
                }
            }
            st.sel = 0;
        }
        Msg::Paste(t) => {
            let room = MAX_QUERY.saturating_sub(st.query.chars().count());
            (st.query).extend(t.chars().filter(|c| !c.is_control()).take(room));
            st.sel = 0;
        }
        Msg::Back => app.lanes.commands = None,
        Msg::Enter => {
            let st = app.lanes.commands.as_ref().expect("open");
            let (p, sel) = (st.project, st.sel);
            let all = entries(app, st);
            let Some(e) = all.get(sel.min(all.len().saturating_sub(1))).cloned() else {
                app.lanes.status =
                    "No command yet: type one, or add [[command]] (docs/WATCHES.md)".into();
                return;
            };
            let op = match e {
                Entry::Recent(id, _) => {
                    super::Op::Service(id, neil_orchestrator::service::Act::Restart)
                }
                Entry::Saved(c) => super::Op::Command(p, Box::new(c), repo_of(app, p)),
                Entry::Typed(t) => match typed(&t) {
                    Ok(c) => super::Op::Command(p, Box::new(c), repo_of(app, p)),
                    Err(e) => {
                        if let Some(st) = app.lanes.commands.as_mut() {
                            st.warn = Some(e);
                        }
                        return;
                    }
                },
            };
            app.lanes.commands = None;
            super::update(app, Lanes::Run(op), fx);
            return;
        }
    }
    run_pending(app);
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.commands.as_ref()?;
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let len = entries(app, s).len();
    let m = match k.code {
        KeyCode::Esc => Msg::Back,
        KeyCode::Enter => Msg::Enter,
        KeyCode::Up => Msg::Sel(s.sel.saturating_sub(1)),
        KeyCode::Down => Msg::Sel((s.sel + 1).min(len.saturating_sub(1))),
        KeyCode::Backspace => Msg::Type(None),
        KeyCode::Char(c) => Msg::Type(Some(c)),
        _ => return None,
    };
    Some(wrap(m))
}

/// Whether typed or pasted text goes to the palette.
pub fn takes_text(app: &App) -> bool {
    app.lanes.commands.is_some()
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.commands.as_ref()?;
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let mut body: Vec<Node<Root>> = vec![
        text(format!("! {}▏", s.query))
            .class("text-accent truncate shrink-0")
            .into(),
    ];
    let all = entries(app, s);
    if s.saved.is_none() && all.is_empty() {
        body.push(
            text("Reading saved commands…")
                .class("text-muted grow")
                .into(),
        );
    } else if all.is_empty() {
        body.push(
            text("No command yet — type one (kubectl get pods -w), or add [[command]] to your config")
                .class("text-muted wrap grow")
                .into(),
        );
    } else {
        let rows: Rc<Vec<(String, String)>> = Rc::new(all.iter().map(Entry::label).collect());
        let r2 = rows.clone();
        let list = VList::new(
            ID,
            rows.len(),
            s.sel.min(rows.len().saturating_sub(1)),
            s.list.clone(),
            Rc::new(move |i, a, b, cx, sel| {
                let (t, d) = &r2[i];
                paint(a, b, cx, sel, ("›", Role::Accent), t, d);
            }),
            Rc::new(|i| wrap(Msg::Sel(i))),
        );
        body.push(Node::leaf("grow", list).id(ID));
    }
    if let Some(e) = &s.warn {
        body.push(
            text(e.clone())
                .class("text-warning truncate shrink-0")
                .into(),
        );
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[hints::COMMANDS],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(6).clamp(8, 18);
    Some(modal(
        "Run a command",
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_commands_get_a_name() {
        let c = typed("kubectl get pods -n demo -w").unwrap();
        assert_eq!(c.name, "kubectl get pods -n demo -w");
        assert_eq!(c.mode, CmdMode::Watch);
        let c = typed("once: docker compose ps @ ~/src/widgets").unwrap();
        assert_eq!(c.mode, CmdMode::Once);
        assert_eq!(c.cwd.as_deref(), Some("~/src/widgets"));
        let c = typed("sh -c 'tail -f /var/log/widgets.log | grep ERROR'").unwrap();
        assert_eq!(c.argv.len(), 3);
        assert!(neil_core::commands::valid_name(&c.name), "{}", c.name);
        assert!(typed("   ").is_err());
        assert!(typed("'open").is_err());
    }
}
