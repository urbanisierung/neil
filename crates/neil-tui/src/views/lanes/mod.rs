//! The main screen: three lanes, **Projects | Activities | Details**
//! (docs/design/tui/05-lanes.md).
//!
//! Projects is a tree (sub-projects of any depth). Activities is the selected project's
//! activities, children under parents, then each sub-project as a group with its own.
//! Details shows the selected activity: a session's terminal pane, or its facts. Only
//! activities filed in a project are listed; discovered sessions appear only in the
//! add-activity picker until they are assigned.
//!
//! Data is the Home snapshot (`app.home.snap`, read off the loop by `home::Msg::Reload`).
//! Every write is an [`Op`] run on a blocking job; the answer comes back as [`Msg::Ran`].

pub mod open;
pub mod picker;
pub mod rows;
pub mod view;

use crate::rt::{Fx, MouseAct, MouseIn};
use crate::term::{self, TermKey};
use crate::ui::tree::{Act, key_act};
use crate::views::home::{self, store::Store};
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rows::{ARow, ASel, PRow};
use std::collections::BTreeSet;
use std::rc::Rc;

/// Hit and focus ids.
pub const ID: &str = "lanes";
pub const ID_P: &str = "lanes.p";
pub const ID_A: &str = "lanes.a";
pub const ID_D: &str = "lanes.d";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lane {
    #[default]
    Projects,
    Activities,
    Details,
}

impl Lane {
    fn next(self, by: i8) -> Self {
        let all = [Lane::Projects, Lane::Activities, Lane::Details];
        let i = all.iter().position(|l| *l == self).unwrap_or(0) as i8;
        all[(i + by).rem_euclid(3) as usize]
    }
    pub fn id(self) -> &'static str {
        match self {
            Lane::Projects => ID_P,
            Lane::Activities => ID_A,
            Lane::Details => ID_D,
        }
    }
}

/// A one-line edit or a pending confirm in the Projects lane.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    /// Typing a name: a new project (under `parent`) or a rename of `rename`.
    Name {
        parent: Option<ProjectId>,
        rename: Option<ProjectId>,
        text: String,
    },
    /// `y` deletes this project and its sub-projects.
    Delete(ProjectId),
    /// Picking a new parent for this project.
    Move(ProjectId),
}

/// A write, run off the loop against the store.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Create {
        name: String,
        parent: Option<ProjectId>,
    },
    Rename(ProjectId, String),
    Delete(ProjectId),
    Move(ProjectId, Option<ProjectId>),
    Assign(Vec<ActivityId>, ProjectId),
    Unassign(ActivityId),
    Start {
        project: ProjectId,
        prompt: String,
        cloud: bool,
    },
    Add(ProjectId, neil_core::plan::Step),
}

/// What an [`Op`] did: the status line, and the project to select after the reload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub line: String,
    pub select: Option<ProjectId>,
}

impl Op {
    /// BLOCKS (storage, a child process): a job thread only.
    pub fn run(self, s: &dyn Store) -> Result<Outcome, String> {
        let done = |line: String, select| Outcome { line, select };
        match self {
            Op::Create { name, parent } => {
                let id = s.create_project_under(name.trim(), parent)?;
                Ok(done(format!("Created {}", name.trim()), Some(id)))
            }
            Op::Rename(id, name) => {
                s.rename_project(id, name.trim())?;
                Ok(done(format!("Renamed to {}", name.trim()), Some(id)))
            }
            Op::Delete(id) => {
                s.delete_project(id)?;
                Ok(done("Deleted".into(), None))
            }
            Op::Move(id, to) => {
                s.move_project(id, to)?;
                Ok(done("Moved".into(), Some(id)))
            }
            Op::Assign(acts, p) => {
                let n = s.assign(&acts, p)?;
                Ok(done(format!("Added {n} to the project"), Some(p)))
            }
            Op::Unassign(a) => {
                s.file(a, None)?;
                Ok(done(
                    "Removed from the project (back in Add activity)".into(),
                    None,
                ))
            }
            Op::Start {
                project,
                prompt,
                cloud,
            } => Ok(done(
                s.start_session(project, &prompt, cloud)?,
                Some(project),
            )),
            Op::Add(p, step) => Ok(done(s.add_activity(p, &step)?, Some(p))),
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Lanes on (`true`) or the classic Stage (`false`).
    Show(bool),
    Focus(Lane),
    /// Projects row `i` selected.
    SelProject(usize),
    /// Activities row `i` selected.
    SelAct(usize),
    /// Fold (`false`) or open row `i` of a lane.
    Fold(Lane, usize, bool),
    Begin(Mode),
    /// A key of the name field: a character, or `None` for Backspace.
    Type(Option<char>),
    /// Text pasted into the name field.
    Paste(String),
    Submit,
    Cancel,
    Run(Op),
    Ran(Result<Outcome, String>),
    /// Open the add-activity picker for the selected project.
    Add,
    Picker(picker::Msg),
    /// `o`: the cloud session of this activity on claude.ai (a process spawn, off the loop).
    Open(ActivityId),
    /// The opener finished: the URL it was given, and whether the page opened.
    Opened(String, Result<(), String>),
    Scroll(Lane, i32),
}

#[derive(Debug, Default)]
pub struct State {
    /// The lanes are the main screen (set by `app::launch`; tests opt in).
    pub on: bool,
    pub focus: Lane,
    pub proj: Option<ProjectId>,
    pub act: Option<ASel>,
    pub folded: BTreeSet<ProjectId>,
    pub folded_groups: BTreeSet<ProjectId>,
    pub folded_acts: BTreeSet<ActivityId>,
    pub plist: Rc<crate::ui::vlist::ListState>,
    pub alist: Rc<crate::ui::vlist::ListState>,
    pub mode: Mode,
    pub picker: Option<picker::State>,
    /// The last result or error.
    pub status: String,
    /// Ops waiting for a runner: only without `Jobs` (the test driver runs them).
    pub pending: Vec<Op>,
    /// The session whose pane the Details lane opened (closed again when it changes).
    pub opened: Option<SessionId>,
    /// Replaces the shell's browser opener (tests).
    pub opener: Option<open::Opener>,
}

/// Turns the lanes on as the main screen and reads the snapshot (`app::launch`).
pub fn start(app: &mut App) {
    app.lanes.on = true;
    let mut fx = Fx::default();
    home::update(app, home::Msg::Reload, &mut fx);
}

/// The lanes are what the screen shows now: on, and no Home page, lens, PR or watch pane
/// opened over them (those come from Ctrl+K and give the screen back on Esc).
pub fn on(app: &App) -> bool {
    app.lanes.on
        && app.home.page.is_none()
        && !app.settings.open
        && app.host.lens().is_none()
        && app.host.pr_id().is_none()
        && crate::views::stage::watched::shown(app).is_none()
        && app.term.full.is_none()
}

pub fn project_rows(app: &App) -> (Vec<PRow>, usize) {
    let r = rows::projects(&app.home.snap, &app.lanes.folded);
    let i = (app.lanes.proj)
        .and_then(|p| r.iter().position(|x| x.id == p))
        .unwrap_or(0);
    (r, i)
}

/// The selected project (the first one when none was chosen).
pub fn project(app: &App) -> Option<ProjectId> {
    let (r, i) = project_rows(app);
    r.get(i).map(|x| x.id)
}

pub fn act_rows(app: &App) -> (Vec<ARow>, usize) {
    let Some(p) = project(app) else {
        return (Vec::new(), 0);
    };
    let l = &app.lanes;
    let r = rows::activities(&app.home.snap, p, &l.folded_groups, &l.folded_acts);
    let i = (l.act)
        .and_then(|a| r.iter().position(|x| x.sel() == a))
        .unwrap_or(0);
    (r, i)
}

/// The activity the Details lane shows.
pub fn selected(app: &App) -> Option<ASel> {
    let (r, i) = act_rows(app);
    r.get(i).map(ARow::sel)
}

/// The session of a session activity, when the board knows it (its pane can be drawn).
pub fn session_of(app: &App, a: ActivityId) -> Option<SessionId> {
    let x = app.home.snap.acts.iter().find(|x| x.id == a)?;
    if !matches!(x.kind, ActivityKind::Local | ActivityKind::Cloud) {
        return None;
    }
    let id: SessionId = x.key.parse().ok()?;
    crate::views::stage::drive::view_of(app, &id).map(|_| id)
}

fn root(m: Msg) -> Root {
    Root::Lanes(m)
}

fn focus(app: &mut App, l: Lane, fx: &mut Fx) {
    app.lanes.focus = l;
    fx.focus = Some(l.id().into());
}

fn run(app: &mut App, op: Op) {
    if app.home.store.is_some() && app.jobs.is_none() {
        // No job runner (tests): the op waits in `pending` for the driver.
        app.lanes.pending.push(op);
        return;
    }
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        app.lanes.status = "Projects are not available in this session".into();
        return;
    };
    j.run(move |send| send(root(Msg::Ran(op.run(s.as_ref())))));
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Show(on) => {
            app.lanes.on = on;
            if on {
                home::update(app, home::Msg::Reload, fx);
                focus(app, app.lanes.focus, fx);
            } else {
                fx.focus = Some(crate::views::stage::ID.into());
            }
        }
        Msg::Focus(l) => focus(app, l, fx),
        Msg::SelProject(i) => {
            let (r, _) = project_rows(app);
            if let Some(x) = r.get(i) {
                if app.lanes.proj != Some(x.id) {
                    app.lanes.act = None;
                }
                app.lanes.proj = Some(x.id);
                app.lanes.plist.follow();
            }
            focus(app, Lane::Projects, fx);
        }
        Msg::SelAct(i) => {
            let (r, _) = act_rows(app);
            if let Some(x) = r.get(i) {
                app.lanes.act = Some(x.sel());
                app.lanes.alist.follow();
            }
            focus(app, Lane::Activities, fx);
        }
        Msg::Fold(l, i, open) => {
            let set = |s: &mut BTreeSet<i64>, id: i64| {
                if open {
                    s.remove(&id);
                } else {
                    s.insert(id);
                }
            };
            match l {
                Lane::Projects => {
                    let (r, _) = project_rows(app);
                    if let Some(x) = r.get(i) {
                        set(&mut app.lanes.folded, x.id);
                    }
                }
                _ => {
                    let (r, _) = act_rows(app);
                    match r.get(i).map(ARow::sel) {
                        Some(ASel::Group(g)) => set(&mut app.lanes.folded_groups, g),
                        Some(ASel::Act(a)) => set(&mut app.lanes.folded_acts, a),
                        None => {}
                    }
                }
            }
        }
        Msg::Begin(m) => {
            app.lanes.mode = m;
            focus(app, Lane::Projects, fx);
        }
        Msg::Type(c) => {
            if let Mode::Name { text, .. } = &mut app.lanes.mode {
                match c {
                    Some(c) if text.chars().count() < neil_core::project::MAX_NAME => text.push(c),
                    Some(_) => {}
                    None => {
                        text.pop();
                    }
                }
            }
        }
        Msg::Paste(t) => {
            if let Mode::Name { text, .. } = &mut app.lanes.mode {
                let room = neil_core::project::MAX_NAME.saturating_sub(text.chars().count());
                text.extend(t.chars().filter(|c| !c.is_control()).take(room));
            } else if app.lanes.picker.is_some() {
                picker::update(app, picker::Msg::Paste(t), fx);
            }
        }
        Msg::Submit => match std::mem::take(&mut app.lanes.mode) {
            Mode::Name {
                parent,
                rename,
                text,
            } => {
                if !neil_core::project::valid_name(&text) {
                    app.lanes.status = "A name needs 1-80 characters".into();
                    app.lanes.mode = Mode::Name {
                        parent,
                        rename,
                        text,
                    };
                    return;
                }
                let op = match rename {
                    Some(id) => Op::Rename(id, text),
                    None => Op::Create { name: text, parent },
                };
                update(app, Msg::Run(op), fx);
            }
            Mode::Delete(id) => update(app, Msg::Run(Op::Delete(id)), fx),
            Mode::Move(id) => {
                let to = project(app);
                update(app, move_to(app, id, to), fx);
            }
            Mode::Normal => {}
        },
        Msg::Cancel => {
            app.lanes.mode = Mode::Normal;
        }
        Msg::Run(op) => {
            if let Op::Move(..) = op {
                app.lanes.mode = Mode::Normal;
            }
            app.lanes.status = "Working…".into();
            run(app, op);
        }
        Msg::Ran(r) => {
            match r {
                Ok(o) => {
                    app.lanes.status = o.line;
                    if let Some(p) = o.select {
                        app.lanes.proj = Some(p);
                    }
                }
                Err(e) => app.lanes.status = e,
            }
            home::update(app, home::Msg::Reload, fx);
        }
        Msg::Add => {
            if let Some(p) = project(app) {
                app.lanes.picker = Some(picker::State::new(p));
                home::update(app, home::Msg::Reload, fx);
            } else {
                app.lanes.status = "Create a project first: press n".into();
            }
        }
        Msg::Picker(m) => picker::update(app, m, fx),
        Msg::Open(a) => open::start(app, a, fx),
        Msg::Opened(url, r) => open::done(app, &url, r, fx),
        Msg::Scroll(l, d) => match l {
            Lane::Projects => app.lanes.plist.scroll(d),
            _ => app.lanes.alist.scroll(d),
        },
    }
    sync_details(app, fx);
}

/// The message that moves `id` under `to` (`None`: top level), or a status line when that
/// would put a project inside itself.
fn move_to(app: &App, id: ProjectId, to: Option<ProjectId>) -> Msg {
    let parents: Vec<(ProjectId, Option<ProjectId>)> = (app.home.snap.projects.iter())
        .map(|p| (p.id, p.parent_id))
        .collect();
    if neil_core::project::creates_cycle(&parents, id, to) {
        return Msg::Ran(Err("A project cannot move into itself".into()));
    }
    Msg::Run(Op::Move(id, to))
}

/// Keeps the Details lane's session pane open for the selected session activity.
fn sync_details(app: &mut App, fx: &mut Fx) {
    if !app.lanes.on {
        return;
    }
    let want = match selected(app) {
        Some(ASel::Act(a)) => session_of(app, a),
        _ => None,
    };
    if want == app.lanes.opened {
        return;
    }
    let keep = fx.focus.take();
    let sm = |m| term::Msg::Session(m);
    use crate::views::stage::session::SMsg;
    match &want {
        Some(id) => term::update(app, sm(SMsg::Open(id.clone())), fx),
        None if app.lanes.opened.is_some() && app.term.focus.is_none() => {
            term::update(app, sm(SMsg::Close), fx)
        }
        None => {}
    }
    app.lanes.opened = want;
    fx.focus = keep.or_else(|| Some(app.lanes.focus.id().into()));
}

/// The action a menu command (`Cmd::OpenHome("lanes…")`) stands for; true when taken.
pub fn open_cmd(app: &mut App, page: &str, fx: &mut Fx) -> bool {
    let m = match page {
        "lanes" => Msg::Show(true),
        "lanes_classic" => Msg::Show(false),
        "lanes_new_project" => Msg::Begin(Mode::Name {
            parent: None,
            rename: None,
            text: String::new(),
        }),
        "lanes_new_sub" => match project(app) {
            Some(p) => Msg::Begin(Mode::Name {
                parent: Some(p),
                rename: None,
                text: String::new(),
            }),
            None => Msg::Ran(Err("Create a project first: press n".into())),
        },
        "lanes_add" => Msg::Add,
        "lanes_open" => match selected(app) {
            Some(ASel::Act(a)) => Msg::Open(a),
            _ => Msg::Ran(Err("Select a cloud session in Activities first".into())),
        },
        _ => return false,
    };
    if !matches!(m, Msg::Show(_)) && !app.lanes.on {
        update(app, Msg::Show(true), fx);
    }
    update(app, m, fx);
    true
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

/// Keys while the lanes are the screen. `None`: not the lanes' (Ctrl and Alt chords, `?`,
/// F-keys go on to the shell: Ctrl+K, help). `Some(None)`: taken, nothing to do.
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    if !on(app) {
        return None;
    }
    if app.lanes.picker.is_some() {
        return Some(picker::key(app, k));
    }
    let l = &app.lanes;
    if let Mode::Name { .. } = l.mode {
        if !plain(k) {
            return None;
        }
        return Some(match k.code {
            KeyCode::Enter => Some(root(Msg::Submit)),
            KeyCode::Esc => Some(root(Msg::Cancel)),
            KeyCode::Backspace => Some(root(Msg::Type(None))),
            KeyCode::Char(c) => Some(root(Msg::Type(Some(c)))),
            _ => None,
        });
    }
    if let Mode::Delete(_) = l.mode {
        return Some(match k.code {
            KeyCode::Char('y') | KeyCode::Enter => Some(root(Msg::Submit)),
            _ => Some(root(Msg::Cancel)),
        });
    }
    if !plain(k) || matches!(k.code, KeyCode::F(_) | KeyCode::Char('?')) {
        return None;
    }
    let m = match k.code {
        KeyCode::Tab => Some(Msg::Focus(l.focus.next(1))),
        KeyCode::BackTab => Some(Msg::Focus(l.focus.next(-1))),
        _ => None,
    };
    if let Some(m) = m {
        return Some(Some(root(m)));
    }
    if let Mode::Move(id) = l.mode {
        let m = match k.code {
            KeyCode::Enter => Some(Msg::Submit),
            KeyCode::Char('t') => Some(move_to(app, id, None)),
            KeyCode::Esc => Some(Msg::Cancel),
            _ => tree_key(app, Lane::Projects, k).flatten(),
        };
        return Some(m.map(root));
    }
    let name = |parent, rename, text: String| {
        Msg::Begin(Mode::Name {
            parent,
            rename,
            text,
        })
    };
    let p = project(app);
    let m = match (k.code, l.focus) {
        (KeyCode::Char('n'), _) => Some(name(None, None, String::new())),
        (KeyCode::Char('N'), _) => match p {
            Some(p) => Some(name(Some(p), None, String::new())),
            None => Some(Msg::Ran(Err("Create a project first: press n".into()))),
        },
        (KeyCode::Char('a'), _) => Some(Msg::Add),
        (KeyCode::Char('r'), Lane::Projects) => p.map(|p| {
            let n = (app.home.snap.projects.iter())
                .find(|x| x.id == p)
                .map(|x| x.name.clone())
                .unwrap_or_default();
            name(None, Some(p), n)
        }),
        (KeyCode::Char('d') | KeyCode::Delete, Lane::Projects) => {
            p.map(|p| Msg::Begin(Mode::Delete(p)))
        }
        (KeyCode::Char('m'), Lane::Projects) => p.map(|p| Msg::Begin(Mode::Move(p))),
        (KeyCode::Char('o'), Lane::Activities | Lane::Details) => match selected(app) {
            Some(ASel::Act(a)) => Some(Msg::Open(a)),
            _ => None,
        },
        (KeyCode::Char('u'), Lane::Activities) => match selected(app) {
            Some(ASel::Act(a)) => Some(Msg::Run(Op::Unassign(a))),
            _ => None,
        },
        (_, Lane::Details) => return Some(details_key(app, k)),
        (_, lane) => match tree_key(app, lane, k) {
            Some(m) => m,
            None => edge(lane, k),
        },
    };
    Some(m.map(root))
}

/// Left/Right where the tree has nowhere to go: the next lane.
fn edge(lane: Lane, k: &KeyEvent) -> Option<Msg> {
    match (k.code, lane) {
        (KeyCode::Right | KeyCode::Char('l'), Lane::Projects) => Some(Msg::Focus(Lane::Activities)),
        (KeyCode::Right | KeyCode::Char('l'), Lane::Activities) => Some(Msg::Focus(Lane::Details)),
        (KeyCode::Left | KeyCode::Char('h'), Lane::Activities) => Some(Msg::Focus(Lane::Projects)),
        _ => None,
    }
}

/// A tree key of a lane: `Some(m)` when the tree took it, `None` when it is not a tree key
/// there (an edge).
fn tree_key(app: &App, lane: Lane, k: &KeyEvent) -> Option<Option<Msg>> {
    let (a, len) = match lane {
        Lane::Projects => {
            let (r, i) = project_rows(app);
            let d = rows::PData(r);
            let n = d.0.len();
            (key_act(k, &d, i, app.lanes.plist.rows()), n)
        }
        _ => {
            let (r, i) = act_rows(app);
            let n = r.len();
            let d = rows::AData(r, app.home.snap.clone());
            (key_act(k, &d, i, app.lanes.alist.rows()), n)
        }
    };
    if len == 0 {
        return None;
    }
    Some(match a? {
        Act::Move(i) => Some(match lane {
            Lane::Projects => Msg::SelProject(i),
            _ => Msg::SelAct(i),
        }),
        Act::Fold(i, open) => Some(Msg::Fold(lane, i, open)),
        Act::Activate(_) => Some(Msg::Focus(lane.next(1))),
    })
}

fn details_key(app: &App, k: &KeyEvent) -> Option<Root> {
    match k.code {
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => {
            Some(root(Msg::Focus(Lane::Activities)))
        }
        KeyCode::Enter => {
            let id = app.lanes.opened.clone()?;
            let k: TermKey = crate::views::stage::session::shown_of(app, &id);
            Some(Root::Term(term::Msg::Enter(k)))
        }
        KeyCode::Char('[') => Some(Root::Term(term::Msg::Session(
            crate::views::stage::session::SMsg::Cycle(-1),
        ))),
        KeyCode::Char(']') => Some(Root::Term(term::Msg::Session(
            crate::views::stage::session::SMsg::Cycle(1),
        ))),
        _ => None,
    }
}

/// Text pasted while the name field or a picker field has the keyboard.
pub fn paste(app: &App, t: String) -> Option<Root> {
    if !on(app) {
        return None;
    }
    let field = matches!(app.lanes.mode, Mode::Name { .. })
        || app.lanes.picker.as_ref().is_some_and(|p| p.input.is_some());
    field.then(|| root(Msg::Paste(t)))
}

/// A pointer event on a lane (`lanes.p`, `lanes.a`, `lanes.d`, `lanes.pick`).
pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    let t = ev.target.as_ref()?;
    let id = t.id.as_ref();
    if id == picker::ID {
        return picker::mouse(app, ev);
    }
    let lane = match id {
        ID_P => Lane::Projects,
        ID_A => Lane::Activities,
        ID_D => Lane::Details,
        _ => return None,
    };
    match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) if lane != Lane::Details => Some(root(match lane {
            Lane::Projects => Msg::SelProject(i),
            _ => Msg::SelAct(i),
        })),
        (MouseAct::Click { .. }, None) => Some(root(Msg::Focus(lane))),
        (MouseAct::Wheel(n), _) => Some(root(Msg::Scroll(lane, i32::from(*n) * 3))),
        _ => None,
    }
}
