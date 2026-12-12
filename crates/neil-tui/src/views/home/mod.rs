//! Home: projects and activities. Phase 6 views (6.8-6.10).
//!
//! One page at a time takes the Stage (`State::page`), like a hub lens: the menu (`Ctrl+K`,
//! "home") opens the project list, `Esc` closes it (a page may use `Esc` for its own back first). Data comes
//! from a [`store::Store`] through a blocking job; a page never reads storage on the loop.
//!
//! Skeleton layout (the lanes fill their modules, they do not rename these entry points):
//! - `projects` (V1): the project list with Unsorted, filing by key/drag; Left-column rows
//!   are `views/left.rs` (also V1).
//! - `project` (V1): one project's activities, grouped by kind, children under parents.
//! - `plan` (V2): new project from a prompt (checklist, confirm, Create), "create empty",
//!   add activity.
//! - `accounts`, `prompts` (V2): the two list views; add-account opens a `TermPane`.

pub mod accounts;
pub mod paste;
pub mod plan;
pub mod project;
pub mod projects;
pub mod prompts;
pub mod store;

use crate::rt::{Fx, MouseIn};
use crate::ui::Node;
use crate::{App, Msg as Root};
use neil_core::project::{ActivityId, ProjectId};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;
use store::{Shared, Snapshot};

/// The focus and hit id of every Home page (`home` or `home.<part>`).
pub const ID: &str = "home";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// All projects and Unsorted.
    Projects,
    /// One project.
    Project(ProjectId),
    /// New project from a prompt (6.9).
    Plan,
    Accounts,
    Prompts,
}

/// Messages of this area (its lanes add them).
#[derive(Clone, Debug)]
pub enum Msg {
    /// Show `Page` (reads the snapshot again).
    Open(Page),
    /// Leave Home; the Stage is shown again.
    Close,
    /// Read the snapshot again.
    Reload,
    /// A snapshot read by [`Reload`](Msg::Reload).
    Loaded(Result<Arc<Snapshot>, String>),
    /// A write ended: the toast line (error or ok), then the snapshot is read again.
    Done(Result<String, String>),
    /// File this activity (`None`: Unsorted). Runs off the loop; ends in `Done`.
    File(ActivityId, Option<ProjectId>),
    Projects(projects::Msg),
    Project(project::Msg),
    Plan(plan::Msg),
    Accounts(accounts::Msg),
    Prompts(prompts::Msg),
    /// `Ctrl+P` picker (6.7).
    Paste(paste::Msg),
    /// A command watch fired (the title): a one-line toast, whatever page is open.
    Fired(String),
    /// A command watch wrote output (`watch.out` on the bus): the lanes re-read the log.
    WatchOut,
}

/// Whether bus event `e` is a command watch's or a service's output (the Details log
/// reloads when one is shown).
pub fn watch_out(e: &neil_core::Event) -> bool {
    e.kind == "watch.out" || e.kind == "service.out"
}

/// Whether bus event `e` is a service that started, stopped or ended, or notes the sync folder
/// changed (the rows reload).
pub fn service_state(e: &neil_core::Event) -> bool {
    e.kind == "service.state" || e.kind == "notes.synced"
}

/// Whether bus event `e` says external (plugin item) rows got a new state (the rows reload).
pub fn ext_state(e: &neil_core::Event) -> bool {
    e.kind == "ext.state"
}

/// The title of a fired command watch, from the bus event the scheduler appends
/// (`watch.fired` with `data.title`).
pub fn fired(e: &neil_core::Event) -> Option<String> {
    (e.kind == "watch.fired").then(|| e.data["title"].as_str().unwrap_or("").to_string())
}

#[derive(Debug, Default)]
pub struct State {
    /// Set by `app::launch` (and tests); `None`: no projects here (the pages say so).
    pub store: Option<Shared>,
    pub page: Option<Page>,
    pub snap: Arc<Snapshot>,
    pub loaded: bool,
    /// A line for the page's status row (the last error or result).
    pub status: String,
    pub projects: projects::State,
    pub project: project::State,
    pub plan: plan::State,
    pub accounts: accounts::State,
    pub prompts: prompts::State,
    /// Prompt picker and its variables (`Ctrl+P`, 6.7).
    pub paste: paste::State,
    /// Runs jobs in place of `Jobs` (tests): gets the store and the job.
    pub runner: Option<Runner>,
}

/// A job the store runs (see [`job`]).
pub type JobFn = Box<dyn FnOnce(&dyn store::Store) -> Msg + Send>;

/// A test seam: where [`job`] sends its work when set.
#[derive(Clone)]
pub struct Runner(pub Arc<dyn Fn(Shared, JobFn)>);

impl std::fmt::Debug for Runner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Runner")
    }
}

impl std::fmt::Debug for dyn store::Store {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Store")
    }
}

pub fn open(app: &App) -> Option<Page> {
    app.home.page
}

/// Runs `f` on a blocking thread with the store; the answer is a `Home` message.
/// With no store or no jobs (tests that do not wire them) the answer is an error line.
pub fn job(app: &App, f: impl FnOnce(&dyn store::Store) -> Msg + Send + 'static) {
    if let (Some(r), Some(s)) = (&app.home.runner, app.home.store.clone()) {
        r.0(s, Box::new(f));
        return;
    }
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        return;
    };
    j.run(move |send| send(Root::Home(f(s.as_ref()))));
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open(p) => {
            app.home.page = Some(p);
            fx.focus = Some(ID.into());
            update(app, Msg::Reload, fx);
            match p {
                Page::Project(_) => project::update(app, project::Msg::Opened, fx),
                Page::Plan => plan::update(app, plan::Msg::Opened, fx),
                Page::Accounts => accounts::update(app, accounts::Msg::Opened, fx),
                Page::Prompts => prompts::update(app, prompts::Msg::Opened, fx),
                _ => {}
            }
        }
        Msg::Close => {
            accounts::close_pane(app);
            app.home.page = None;
            fx.focus = Some(crate::views::stage::ID.into());
        }
        Msg::Reload => {
            if app.home.store.is_none() {
                app.home.status = "Projects are not available in this session".into();
            }
            job(app, |s| Msg::Loaded(s.snapshot().map(Arc::new)));
        }
        Msg::Loaded(r) => match r {
            Ok(s) => {
                app.home.snap = s;
                app.home.loaded = true;
                crate::views::lanes::prune_terms(app);
                crate::views::lanes::status::refresh(app);
                crate::views::lanes::want_refs(app);
                projects::update(app, projects::Msg::Snapshot, fx);
                project::update(app, project::Msg::Snapshot, fx);
            }
            Err(e) => app.home.status = e,
        },
        Msg::Done(r) => {
            app.home.status = match r {
                Ok(t) | Err(t) => t,
            };
            update(app, Msg::Reload, fx);
        }
        Msg::File(a, to) => job(app, move |s| {
            Msg::Done(s.file(a, to).map(|()| "Filed".into()))
        }),
        Msg::Projects(m) => projects::update(app, m, fx),
        Msg::Project(m) => project::update(app, m, fx),
        Msg::Plan(m) => plan::update(app, m, fx),
        Msg::Accounts(m) => accounts::update(app, m, fx),
        Msg::Prompts(m) => prompts::update(app, m, fx),
        Msg::Paste(m) => paste::update(app, m, fx),
        Msg::WatchOut => {
            // Only when a watch is on screen: nothing else reads the log.
            if crate::views::lanes::shown_watch(app) {
                update(app, Msg::Reload, fx);
            }
        }
        Msg::Fired(t) => {
            let line = if t.is_empty() {
                "watch fired".to_string()
            } else {
                format!("watch fired: {t}")
            };
            crate::views::toasts::toast(app, crate::ui::Kind::Warning, &line);
        }
    }
}

/// The registry actions that open a Home page (`OpenHome`, `NewProject`, `OpenAccounts`,
/// `OpenPrompts`; no chord, the menu lists them): the dispatcher asks here. True when taken.
pub fn open_action(app: &mut App, a: &neil_ui::keymap::Action, fx: &mut Fx) -> bool {
    use neil_ui::keymap::Action as A;
    let page = match a {
        A::OpenHome => Page::Projects,
        A::NewProject => Page::Plan,
        A::OpenAccounts => Page::Accounts,
        A::OpenPrompts => Page::Prompts,
        _ => return false,
    };
    update(app, Msg::Open(page), fx);
    true
}

/// The action a menu command (`Cmd::OpenHome(page)`) stands for.
pub fn action_of(page: &str) -> Option<neil_ui::keymap::Action> {
    use neil_ui::keymap::Action as A;
    Some(match page {
        "projects" => A::OpenHome,
        "plan" => A::NewProject,
        "accounts" => A::OpenAccounts,
        "prompts" => A::OpenPrompts,
        _ => return None,
    })
}

/// Keys while a page is open. `None`: not Home's (no page open). `Some(None)`: taken, no
/// message. A page takes every key; `Ctrl+Q` is the shell's (the caller handles it first).
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    let page = app.home.page?;
    Some(match page {
        Page::Projects => projects::key(app, k),
        Page::Project(_) => project::key(app, k),
        Page::Plan => plan::key(app, k),
        Page::Accounts => accounts::key(app, k),
        Page::Prompts => prompts::key(app, k),
    })
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    if let Some(m) = paste::mouse(app, ev) {
        return Some(m);
    }
    match app.home.page? {
        Page::Projects => projects::mouse(app, ev),
        Page::Project(_) => project::mouse(app, ev),
        Page::Plan => plan::mouse(app, ev),
        Page::Accounts => accounts::mouse(app, ev),
        Page::Prompts => prompts::mouse(app, ev),
    }
}

/// Text pasted while a page is open (a field of the plan page takes it).
pub fn paste(app: &App, t: String) -> Option<Root> {
    match app.home.page? {
        Page::Plan => plan::paste(app, t),
        Page::Prompts => prompts::paste(app, t),
        _ => None,
    }
}

/// The open page, drawn on the Stage; `None` while Home is closed.
pub fn view(app: &App) -> Option<Node<Root>> {
    Some(match app.home.page? {
        Page::Projects => projects::view(app),
        Page::Project(_) => project::view(app),
        Page::Plan => plan::view(app),
        Page::Accounts => accounts::view(app),
        Page::Prompts => prompts::view(app),
    })
}
