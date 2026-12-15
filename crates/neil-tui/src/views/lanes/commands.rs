//! The command palette (`!`, docs/WATCHES.md): start a saved command or one typed now as a
//! service row of the selected project. Commands started before in the project come first
//! (newest first), so a rerun is two keys: `!`, `Enter`. Then the project's saved commands,
//! the global ones and the repository's (`.neil/commands.toml`, read only). Typing filters;
//! a typed command that matches nothing runs as written (`[once:] cmd [@ folder]`).
//! The saved commands are read on a job (a file read): never on the loop. Rows show the live
//! state of a command that has a row (glyph and reading, from the snapshot). `Ctrl+E` edits the
//! selected saved command, `Ctrl+N` adds one: a small form that writes only your own config
//! (a job; a repository's commands are read only, `Ctrl+E` on one copies it to yours).

use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::Store;
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::commands::{Command, Edit, Mode as CmdMode, Notify, Source};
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
    /// A change to your config file.
    Edit(Edit),
}

/// Fields of the edit form, in order.
const LABELS: [&str; 6] = ["Name", "Command", "Kind", "Every", "Notify", "Project"];
const KIND: usize = 2;
const NOTIFY: usize = 4;
const KINDS: [&str; 2] = ["watch", "once"];
const NOTIFYS: [&str; 3] = ["on", "off", "fail"];

/// The edit form: add, edit or copy one command of your config.
#[derive(Clone, Debug)]
pub struct Form {
    /// The command being edited (`None`: a new one). Its other settings (folder, parser,
    /// patterns) stay as they are.
    pub old: Option<Command>,
    /// What a copy or new command starts from.
    pub base: Command,
    /// A copy of a repository command.
    pub copy: bool,
    pub f: [String; 6],
    pub sel: usize,
    pub err: Option<String>,
    /// `Ctrl+D` once: asks again to delete.
    pub del: bool,
    /// Saving: the job has not answered.
    pub busy: bool,
}

impl Form {
    fn of(c: Option<&Command>, copy: bool) -> Self {
        let base = c.cloned().unwrap_or_else(|| Command {
            name: String::new(),
            argv: vec![],
            project: None,
            cwd: None,
            mode: CmdMode::Watch,
            parser: None,
            ok: vec![],
            fail: vec![],
            every: None,
            notify: Notify::On,
            source: Source::User,
        });
        let f = [
            base.name.clone(),
            base.line(),
            if base.mode == CmdMode::Once {
                "once"
            } else {
                "watch"
            }
            .into(),
            base.every
                .map(neil_core::commands::every_text)
                .unwrap_or_default(),
            match base.notify {
                Notify::On => "on",
                Notify::Off => "off",
                Notify::Fail => "fail",
            }
            .into(),
            base.project.clone().unwrap_or_default(),
        ];
        Self {
            old: c.filter(|c| !copy && c.source == Source::User).cloned(),
            base,
            copy,
            f,
            sel: 0,
            err: None,
            del: false,
            busy: false,
        }
    }

    fn cycles(&self) -> bool {
        self.sel == KIND || self.sel == NOTIFY
    }

    /// The command the fields say, or what is wrong with them.
    pub fn command(&self) -> Result<Command, String> {
        let argv = neil_orchestrator::service::words(&self.f[1])?;
        let every = match self.f[3].trim() {
            "" => None,
            e => Some(neil_core::commands::parse_every(e)?),
        };
        Ok(Command {
            name: self.f[0].trim().to_string(),
            argv,
            project: Some(self.f[5].trim().to_string()).filter(|p| !p.is_empty()),
            mode: if self.f[KIND] == "once" {
                CmdMode::Once
            } else {
                CmdMode::Watch
            },
            every,
            notify: match self.f[NOTIFY].as_str() {
                "off" => Notify::Off,
                "fail" => Notify::Fail,
                _ => Notify::On,
            },
            source: Source::User,
            ..self.base.clone()
        })
    }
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
    /// The project's name and repositories, to read the commands again after a change.
    pub load: (String, Vec<String>),
    pub form: Option<Form>,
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
    /// `Ctrl+E` (edit the selected command) or `Ctrl+N` (a new one).
    EditOpen(bool),
    FType(Option<char>),
    FPaste(String),
    /// Next (`true`) or previous field.
    FMove(bool),
    /// Next (`true`) or previous value of a field that has fixed values.
    FCycle(bool),
    FSave,
    FDelete,
    FCancel,
    Edited(Result<String, String>),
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

/// The live state of a command's row: its glyph and one-line reading.
type Live = ((&'static str, Role), String);

fn live(app: &App, project: ProjectId, e: &Entry) -> Option<Live> {
    let x = match e {
        Entry::Recent(id, _) => app.home.snap.acts.iter().find(|a| a.id == *id)?,
        Entry::Saved(c) => {
            let k = c.key(project);
            (app.home.snap.acts.iter()).find(|a| a.kind == ActivityKind::Service && a.key == k)?
        }
        Entry::Typed(_) => return None,
    };
    let b = crate::views::lanes::status::badge(app, x);
    let glyph = *b.cells.get(1)?;
    let reading = (crate::views::lanes::kinds::service::view(app, x))
        .and_then(|v| v.watch.as_ref().map(|w| w.text.clone()))
        .or_else(|| b.facts.first().map(|(_, w)| w.clone()))?;
    Some((glyph, reading))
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

/// `project:<name> rest`: the declared Claude Code project the query is limited to, and the
/// rest of the query (a name with spaces goes in quotes). A first word that is not `project:` leaves the query as it is.
pub fn split_project(q: &str) -> (Option<&str>, &str) {
    let q = q.trim_start();
    match q.strip_prefix("project:") {
        Some(t) => {
            // `project:"My Widgets" rest` for a name with spaces.
            let (name, rest) = match t.strip_prefix('"') {
                Some(q) => q.split_once('"').unwrap_or((q, "")),
                None => t.split_once(char::is_whitespace).unwrap_or((t, "")),
            };
            (Some(name).filter(|n| !n.is_empty()), rest.trim_start())
        }
        None => (None, q),
    }
}

/// Whether saved command `c` belongs to declared project `p`: it names the project or one of
/// its repositories. A command for every project (none named) is in none.
fn in_project(c: &Command, p: &neil_core::config::ProjectEntry) -> bool {
    c.project
        .as_deref()
        .is_some_and(|x| x.eq_ignore_ascii_case(&p.name) || p.has_repo(x))
}

/// The palette's lines for the current query, in order. `project:<name>` first in the query
/// limits the saved commands to those of that declared Claude Code project.
pub fn entries(app: &App, s: &State) -> Vec<Entry> {
    let (only, query) = split_project(&s.query);
    let only = only.map(|n| neil_core::claude_projects::by_name(&app.host.cfg, n));
    let rec = if only.is_some() {
        vec![]
    } else {
        recent(app, s.project)
    };
    let mut all = rec.clone();
    for c in s.saved.iter().flatten() {
        if let Some(p) = only
            && !p.is_some_and(|p| in_project(c, p))
        {
            continue;
        }
        let seen = rec
            .iter()
            .any(|e| matches!(e, Entry::Recent(_, t) if t.eq_ignore_ascii_case(&c.name)));
        if !seen {
            all.push(Entry::Saved(c.clone()));
        }
    }
    let q = query.trim();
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
        every: None,
        notify: neil_core::commands::Notify::On,
        source: Source::User,
    })
}

impl State {
    fn new(project: ProjectId, name: String, repos: Vec<String>) -> Self {
        Self {
            project,
            pending: vec![Job::Load(name.clone(), repos.clone())],
            load: (name, repos),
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
        Job::Edit(e) => send(Msg::Edited(s.edit_command(&e))),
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
    if let Some(f) = st.form.as_mut() {
        match m {
            Msg::Edited(_) | Msg::Loaded(_) | Msg::Back => {}
            Msg::Open | Msg::EditOpen(_) => return,
            _ if f.busy => return,
            _ => {}
        }
    }
    match m {
        Msg::Open => {}
        Msg::EditOpen(new) => {
            let st = app.lanes.commands.as_ref().expect("open");
            let all = entries(app, st);
            let sel = all.get(st.sel.min(all.len().saturating_sub(1)));
            let saved = |n: &str| {
                (st.saved.iter().flatten())
                    .find(|c| c.name.eq_ignore_ascii_case(n))
                    .cloned()
            };
            let form = if new {
                Form::of(None, false)
            } else {
                match sel.and_then(|e| match e {
                    Entry::Recent(_, t) => saved(t),
                    Entry::Saved(c) => Some(c.clone()),
                    Entry::Typed(_) => None,
                }) {
                    Some(c) => Form::of(Some(&c), c.source == Source::Repo),
                    None => {
                        let st = app.lanes.commands.as_mut().expect("open");
                        st.warn = Some("Select a saved command to edit (Ctrl+N adds one)".into());
                        return;
                    }
                }
            };
            let st = app.lanes.commands.as_mut().expect("open");
            st.warn = None;
            st.form = Some(form);
        }
        Msg::FType(c) => {
            let f = st.form.as_mut().expect("form");
            f.del = false;
            if f.cycles() {
                return;
            }
            let s = &mut f.f[f.sel];
            match c {
                Some(c) if s.chars().count() < MAX_QUERY => s.push(c),
                Some(_) => {}
                None => {
                    s.pop();
                }
            }
        }
        Msg::FPaste(t) => {
            let f = st.form.as_mut().expect("form");
            if !f.cycles() {
                let s = &mut f.f[f.sel];
                let room = MAX_QUERY.saturating_sub(s.chars().count());
                s.extend(t.chars().filter(|c| !c.is_control()).take(room));
            }
        }
        Msg::FMove(next) => {
            let f = st.form.as_mut().expect("form");
            f.del = false;
            let n = LABELS.len();
            f.sel = if next {
                (f.sel + 1) % n
            } else {
                (f.sel + n - 1) % n
            };
        }
        Msg::FCycle(next) => {
            let f = st.form.as_mut().expect("form");
            let all: &[&str] = if f.sel == KIND { &KINDS } else { &NOTIFYS };
            if f.cycles() {
                let i = all.iter().position(|v| *v == f.f[f.sel]).unwrap_or(0);
                let n = all.len();
                f.f[f.sel] = all[if next { (i + 1) % n } else { (i + n - 1) % n }].into();
            }
        }
        Msg::FCancel => st.form = None,
        Msg::FSave => {
            let f = st.form.as_mut().expect("form");
            match f.command() {
                Err(e) => f.err = Some(e),
                Ok(new) => {
                    f.err = None;
                    f.busy = true;
                    let old = (f.old.as_ref()).map(|o| (o.name.clone(), o.project.clone()));
                    st.pending.push(Job::Edit(Edit::Upsert {
                        old,
                        new: Box::new(new),
                    }));
                }
            }
        }
        Msg::FDelete => {
            let f = st.form.as_mut().expect("form");
            let Some(o) = f.old.clone() else {
                f.err = Some("Nothing to delete: this command is not saved yet".into());
                return;
            };
            if !f.del {
                f.del = true;
                f.err = Some("Ctrl+D again to delete it from your config".into());
                return;
            }
            f.busy = true;
            st.pending.push(Job::Edit(Edit::Delete {
                name: o.name,
                project: o.project,
            }));
        }
        Msg::Edited(r) => match r {
            Ok(line) => {
                st.form = None;
                st.pending
                    .push(Job::Load(st.load.0.clone(), st.load.1.clone()));
                app.lanes.status = line;
            }
            Err(e) => {
                if let Some(f) = st.form.as_mut() {
                    f.busy = false;
                    f.del = false;
                    f.err = Some(e);
                } else {
                    st.warn = Some(e);
                }
            }
        },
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
        Msg::Paste(t) if st.form.is_some() => {
            return update(app, Msg::FPaste(t), fx);
        }
        Msg::Paste(t) => {
            let room = MAX_QUERY.saturating_sub(st.query.chars().count());
            (st.query).extend(t.chars().filter(|c| !c.is_control()).take(room));
            st.sel = 0;
        }
        Msg::Back => match st.form {
            Some(_) => st.form = None,
            None => app.lanes.commands = None,
        },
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
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    if let Some(f) = &s.form {
        let m = match (k.code, ctrl) {
            (KeyCode::Char('d'), true) => Msg::FDelete,
            (_, true) => return None,
            (KeyCode::Esc, _) => Msg::FCancel,
            (KeyCode::Enter, _) => Msg::FSave,
            (KeyCode::Tab | KeyCode::Down, _) => Msg::FMove(true),
            (KeyCode::BackTab | KeyCode::Up, _) => Msg::FMove(false),
            (KeyCode::Left, _) if f.cycles() => Msg::FCycle(false),
            (KeyCode::Right, _) if f.cycles() => Msg::FCycle(true),
            (KeyCode::Char(' '), _) if f.cycles() => Msg::FCycle(true),
            (KeyCode::Backspace, _) => Msg::FType(None),
            (KeyCode::Char(c), _) => Msg::FType(Some(c)),
            _ => return None,
        };
        return Some(wrap(m));
    }
    match (k.code, ctrl) {
        (KeyCode::Char('e'), true) => return Some(wrap(Msg::EditOpen(false))),
        (KeyCode::Char('n'), true) => return Some(wrap(Msg::EditOpen(true))),
        _ => {}
    }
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

/// The edit form.
fn form_view(app: &App, f: &Form) -> Node<Root> {
    let title = match (&f.old, f.copy) {
        (Some(_), _) => "Edit command",
        (None, true) => "Copy to your config",
        (None, false) => "Add command",
    };
    let mut body: Vec<Node<Root>> = vec![];
    if f.copy {
        body.push(
            text("repo command: read only; saving a copy to your config")
                .class("text-muted truncate shrink-0")
                .into(),
        );
    }
    for (i, l) in LABELS.iter().enumerate() {
        let v = &f.f[i];
        let shown = if i == KIND || i == NOTIFY {
            format!("‹ {v} ›")
        } else if i == f.sel {
            format!("{v}▏")
        } else if v.is_empty() && i >= 3 {
            "·".to_string()
        } else {
            v.clone()
        };
        let mark = if i == f.sel { "›" } else { " " };
        let class = if i == f.sel {
            "text-accent truncate shrink-0"
        } else {
            "truncate shrink-0"
        };
        body.push(text(format!("{mark} {l:<8}{shown}")).class(class).into());
    }
    body.push(
        text("Your config file only; comments stay")
            .class("text-muted truncate shrink-0")
            .into(),
    );
    if let Some(e) = &f.err {
        body.push(text(e.clone()).class("text-warning wrap shrink-0").into());
    } else if f.busy {
        body.push(text("Saving…").class("text-muted shrink-0").into());
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    let hint: &[(&str, &str)] = if f.old.is_some() {
        hints::COMMAND_FORM_EDIT
    } else {
        hints::COMMAND_FORM
    };
    body.push(
        text(hints::fit(&[hint], usize::from(wd.saturating_sub(4))))
            .class("text-muted truncate shrink-0")
            .into(),
    );
    let h = app.rows.saturating_sub(6).clamp(8, 18);
    modal(
        title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::FCancel),
    )
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.commands.as_ref()?;
    if let Some(f) = &s.form {
        return Some(form_view(app, f));
    }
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
        type Row = (String, String, (&'static str, Role));
        let rows: Rc<Vec<Row>> = Rc::new(
            (all.iter())
                .map(|e| {
                    let (t, d) = e.label();
                    match live(app, s.project, e) {
                        Some((g, r)) => (t, r, g),
                        None => (t, d, ("›", Role::Accent)),
                    }
                })
                .collect(),
        );
        let r2 = rows.clone();
        let list = VList::new(
            ID,
            rows.len(),
            s.sel.min(rows.len().saturating_sub(1)),
            s.list.clone(),
            Rc::new(move |i, a, b, cx, sel| {
                let (t, d, m) = &r2[i];
                paint(a, b, cx, sel, *m, t, d);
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
