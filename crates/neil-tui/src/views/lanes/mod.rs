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

pub mod catchup;
pub mod commands;
pub mod find;
pub mod grants;
pub mod handoff;
pub mod instances;
pub mod kinds;
pub mod local;
pub mod menu;
pub mod open;
pub mod picker;
pub mod profiles;
pub mod remind;
pub mod review;
pub mod rows;
pub mod status;
pub mod subs;
pub mod usage;
pub mod view;
pub mod watchlog;

use crate::rt::{Fx, MouseAct, MouseIn};
use crate::term::{self, TermKey};
use crate::ui::tree::{Act, key_act};
use crate::views::home::{self, store::Store};
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use rows::{ARow, ASel, LOOSE, PRow};
use std::collections::{BTreeMap, BTreeSet};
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
    /// `y` archives this project, its sub-projects and their activities.
    Archive(ProjectId),
    /// Picking a new parent for this project.
    Move(ProjectId),
    /// Picking the project this activity moves into (Projects lane).
    MoveAct(ActivityId),
    /// `T`: the remind prompt of this row ("Remind me: 1h check CI", `remind::parse`).
    Remind { act: ActivityId, text: String },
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
    /// Archive an activity of any kind (and what is filed under it).
    Archive(ActivityId),
    ArchiveProject(ProjectId),
    Start {
        project: ProjectId,
        prompt: String,
        cloud: bool,
    },
    Add(ProjectId, neil_core::plan::Step),
    /// A session started from row `parent` (the brief form), filed under it.
    StartUnder {
        parent: ActivityId,
        project: ProjectId,
        prompt: String,
        cloud: bool,
    },
    /// A loose local session (no project) from a session profile.
    Quick(String),
    /// An action on a service row (`kinds::service`).
    Service(ActivityId, neil_orchestrator::service::Act),
    /// Start a saved or typed command in a project as a service row (`commands`), with the
    /// project's first repository.
    Command(ProjectId, Box<neil_core::commands::Command>, Option<String>),
    /// A reminder on a row, as typed (parsed again here, in the local zone).
    Remind(ActivityId, String),
}

/// What an [`Op`] did: the status line, and the project to select after the reload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub line: String,
    pub select: Option<ProjectId>,
    /// Also a toast (the line is the answer of a prompt that closed).
    pub toast: bool,
}

impl Op {
    /// BLOCKS (storage, a child process): a job thread only.
    pub fn run(self, s: &dyn Store) -> Result<Outcome, String> {
        let done = |line: String, select| Outcome {
            line,
            select,
            toast: false,
        };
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
            Op::Archive(a) => Ok(done(s.archive_activity(a)?, None)),
            Op::ArchiveProject(p) => Ok(done(s.archive_project(p)?, None)),
            Op::Start {
                project,
                prompt,
                cloud,
            } => Ok(done(
                s.start_session(project, &prompt, cloud)?,
                Some(project),
            )),
            Op::Add(p, step) => Ok(done(s.add_activity(p, &step)?, Some(p))),
            Op::StartUnder {
                parent,
                project,
                prompt,
                cloud,
            } => Ok(done(
                s.start_under(parent, project, &prompt, cloud)?,
                Some(project),
            )),
            Op::Quick(name) => Ok(done(s.start_quick(&name)?, Some(LOOSE))),
            Op::Service(a, act) => Ok(done(s.service(a, act)?, None)),
            Op::Command(p, c, repo) => Ok(done(s.run_command(p, &c, repo)?, Some(p))),
            Op::Remind(a, text) => {
                let (now, off) = (home::store::time_now(), s.utc_offset());
                let r = remind::parse(&text, now, off)?;
                s.row_remind(a, Some(r.at), &r.text)?;
                Ok(Outcome {
                    line: format!("Reminder set for {}", remind::when(r.at, now, off)),
                    select: None,
                    toast: true,
                })
            }
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Lanes on (`true`) or the classic Stage (`false`).
    Show(bool),
    /// `z`: zoom the focused lane to the full width, or back.
    Zoom,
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
    /// `@` / `Ctrl+V` on a local session: stage a file (`false`) or the clipboard image.
    Attach(bool),
    Picker(picker::Msg),
    /// `o`: the cloud session of this activity on claude.ai (a process spawn, off the loop).
    Open(ActivityId),
    /// The opener finished: the URL it was given, and whether the page opened.
    Opened(String, Result<(), String>),
    Local(local::Msg),
    /// The Subscriptions view.
    Subs(subs::Msg),
    /// The session profiles view (quick session).
    Profiles(profiles::Msg),
    /// The command palette (`!`).
    Commands(commands::Msg),
    /// Session grants (`G`, `docs/GRANTS.md`).
    Grants(grants::Msg),
    Scroll(Lane, i32),
    /// Give the Details lane's terminal the keyboard (a terminal activity's shell starts,
    /// or starts again once ended).
    EnterTerm,
    /// A terminal activity's shell started (made off the loop).
    TermUp(TermKey, term::HostRef),
    TermFailed(TermKey, String),
    /// Open the context menu of row `i` of `lane` (`None`: the selected row), hanging from
    /// cell `at` (`None`: under the row).
    OpenMenu {
        lane: Lane,
        i: Option<usize>,
        at: Option<(u16, u16)>,
    },
    Menu(menu::CMsg),
    /// Select project `p` in Projects (a sub-project group's "open").
    GoProject(ProjectId),
    /// A watched PR's status was read (`repo#number`; `None`: gh could not say).
    PrStatus(String, Option<neil_core::pr_status::PrStatus>),
    /// A polled row was read (`kinds/poll.rs`): activity, its key, the value.
    Polled(ActivityId, String, kinds::poll::Polled),
    /// The batch of polled reads ended.
    PollDone,
    /// A Run row's failed log or brief (`kinds/run.rs`).
    RunKind(kinds::run::Msg),
    /// The branches and PRs of a session activity were read (at `Snapshot::now`).
    Refs(
        ActivityId,
        i64,
        Result<Vec<home::store::BranchLine>, String>,
    ),
    /// The token usage of a local codex or gemini session was read (at `Snapshot::now`).
    AgentUse(
        ActivityId,
        i64,
        Option<neil_core::ledger::agents::AgentUsage>,
    ),
    /// Open a branch or PR row on GitHub (the PR, else the branch's compare page).
    OpenRef(ASel),
    /// Enter or a click on row `i` of `lane` (a PR row opens; others go to the next lane).
    Activate(Lane, usize),
    /// Copy this text to the terminal's clipboard (OSC 52), e.g. a branch name.
    Copy(String),
    /// Find across projects (`/`) and the needs-you jump (`g`).
    Find(find::Msg),
    /// The catch-up card (`w`).
    CatchUp(catchup::Msg),
    /// The review view (`R`, `docs/REVIEW.md`).
    Review(review::Msg),
    /// The handoff card (`H`, S4).
    Handoff(handoff::Msg),
    /// `%`: the usage card in Details, open or closed.
    UsageCard,
    /// The plan limits were read (`None`: the app has no hub).
    UsageRead(Option<std::sync::Arc<neil_ui::views::ledger::limits::LimitsView>>),
    /// Instances that know each other (`I`, docs/PROFILES.md).
    Instances(instances::Msg),
    /// The note kind: its editor, line cursor and ticks (`kinds/note.rs`).
    Note(kinds::note::Msg),
    /// The brief form of a session started from a row (`kinds/brief.rs`).
    Brief(kinds::brief::Msg),
    /// Add a plugin item (`a e`) and its row's keys.
    Ext(kinds::ext::Msg),
    /// A Slack thread row's keys and its reply field (`kinds/slack.rs`).
    Slack(kinds::slack::Msg),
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
    /// Scroll of a command watch's log in Details; it follows the newest line until the
    /// user scrolls up (`log_pinned`), and follows again at the bottom.
    pub dlist: Rc<crate::ui::vlist::ListState>,
    pub log_pinned: std::cell::Cell<bool>,
    pub mode: Mode,
    pub picker: Option<picker::State>,
    /// The context menu of a project or an activity.
    pub menu: Option<menu::State>,
    /// The new-local-session flow (docs/design/tui/08-local-repos.md).
    pub local: Option<local::State>,
    /// The Subscriptions view (`S`).
    pub subs: Option<subs::State>,
    /// The session profiles view (`Q`).
    pub profiles: Option<profiles::State>,
    /// The command palette (`!`).
    pub commands: Option<commands::State>,
    /// The brief form of a session started from a row (`kinds/brief.rs`).
    pub brief: Option<kinds::brief::State>,
    /// Add a plugin item (`a e`).
    pub ext: Option<kinds::ext::Pick>,
    /// The reply field of a Slack thread row (`kinds/slack.rs`).
    pub slack: Option<kinds::slack::Reply>,
    /// Where a reply goes (`NoPort` until the thread lane wires the real one).
    pub slack_port: kinds::slack::Port,
    /// The plugins' item actions (`.` on a plugin item row), read when that menu opens.
    pub ext_acts: Vec<crate::views::home::store::ItemActionLine>,
    /// The last result or error.
    pub status: String,
    /// `z`: the focused lane has the whole width.
    pub zoom: bool,
    /// The text of `status` when it is an error (drawn in `danger`; a result is `muted`).
    pub status_err: Option<String>,
    /// Ops waiting for a runner: only without `Jobs` (the test driver runs them).
    pub pending: Vec<Op>,
    /// The session whose pane the Details lane opened (closed again when it changes).
    pub opened: Option<SessionId>,
    /// The terminal (a terminal activity's shell) the Details lane shows.
    pub term: Option<TermKey>,
    /// Terminal activities whose shell is starting off the loop.
    pub starting: Vec<TermKey>,
    /// Replaces the shell's browser opener (tests).
    pub opener: Option<open::Opener>,
    /// Watched PRs' status (read by gh off the loop, cached).
    pub status_cache: status::Cache,
    /// The generic poll of polled kinds (`kinds/poll.rs`).
    pub poll: kinds::poll::Cache,
    /// The failed logs of Run rows (`kinds/run.rs`).
    pub run: kinds::run::Logs,
    /// The read branches and PRs of session activities (shown under each).
    pub refs: rows::RefMap,
    /// Session activities whose branches are being read off the loop.
    pub refs_busy: BTreeSet<ActivityId>,
    /// Token usage of local codex and gemini sessions, read off the loop from the agent's
    /// own files: when it was read and what it said (`None`: nothing found).
    pub agent_use: BTreeMap<ActivityId, (i64, Option<neil_core::ledger::agents::AgentUsage>)>,
    /// Sessions whose usage is being read off the loop.
    pub agent_use_busy: BTreeSet<ActivityId>,
    /// The find bar (`/`), while open.
    pub find: Option<find::State>,
    /// Session grants: the live list and the `G` dialog.
    pub grants: grants::State,
    /// Title groups the user opened (S2; closed until opened), kept per project by key.
    pub open_titles: BTreeSet<u64>,
    /// The catch-up card (`w`) and what it compares against.
    pub catchup: catchup::State,
    /// The review view in Details (`R`), while open.
    pub review: Option<review::State>,
    /// Changed files and what was seen of them, per local session (in memory only).
    pub reviews: review::Memory,
    /// The handoff card and the handoff links (`H`).
    pub handoff: handoff::State,
    /// The plan limits and the `%` card.
    pub usage: usage::State,
    /// Other instances: the `I` card, `⧉` rows, the ask before taking the keyboard.
    pub instances: instances::State,
    /// The note editor and the note cursor (`kinds/note.rs`).
    pub note: kinds::note::State,
}

impl State {
    /// An error line for the status row (`danger`); a result is assigned to `status` (`muted`).
    pub fn fail(&mut self, text: impl Into<String>) {
        let t = text.into();
        self.status_err = Some(t.clone());
        self.status = t;
    }
}

/// How long read branches stay fresh, in seconds of `Snapshot::now`: a reload or a project
/// change reads them again only after this (no polling of its own).
pub const REFS_TTL: i64 = 120;

/// How long a read usage of a codex or gemini session stays fresh, in seconds.
pub const AGENT_USE_TTL: i64 = 20;

/// Reads, off the loop, the usage of the shown local codex and gemini sessions that are not
/// fresh (one job). The files are the agent's own; nothing is written.
fn want_agent_use(app: &mut App) {
    let now = app.home.snap.now;
    let (r, _) = act_rows(app);
    let l = &app.lanes;
    let want: Vec<neil_storage::ActivityRow> = (r.iter())
        .filter_map(|x| match x {
            ARow::Act { idx, .. } => app.home.snap.acts.get(*idx),
            _ => None,
        })
        .filter(|a| a.kind.is_session() && !l.agent_use_busy.contains(&a.id))
        .filter(|a| {
            neil_core::agents::spec(&app.host.cfg, app.home.snap.agent_of(a.id))
                .is_some_and(|s| s.usage.reads_files())
        })
        .filter(|a| {
            l.agent_use
                .get(&a.id)
                .is_none_or(|x| now - x.0 >= AGENT_USE_TTL)
        })
        .cloned()
        .collect();
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        return;
    };
    if want.is_empty() {
        return;
    }
    app.lanes.agent_use_busy.extend(want.iter().map(|a| a.id));
    j.run(move |send| {
        for a in want {
            send(root(Msg::AgentUse(a.id, now, s.agent_usage(&a))));
        }
    });
}

/// Reads, off the loop, the branches and PRs of the shown session activities (Local and
/// Cloud) that are not fresh: one job for all of them. Asked on a reload and on a project
/// change; nothing when a read is under way or there is no job runner (tests send `Refs`).
pub fn want_refs(app: &mut App) {
    if !app.lanes.on {
        return;
    }
    grants::want(app);
    catchup::baseline(app);
    review::want(app);
    handoff::want(app);
    want_agent_use(app);
    let live: BTreeSet<ActivityId> = app.home.snap.acts.iter().map(|a| a.id).collect();
    app.lanes.refs.retain(|a, _| live.contains(a));
    let now = app.home.snap.now;
    let (r, _) = act_rows(app);
    let l = &app.lanes;
    let want: Vec<neil_storage::ActivityRow> = (r.iter())
        .filter_map(|x| match x {
            ARow::Act { idx, .. } => app.home.snap.acts.get(*idx),
            _ => None,
        })
        .filter(|a| a.kind.is_session())
        .filter(|a| !l.refs_busy.contains(&a.id))
        .filter(|a| l.refs.get(&a.id).is_none_or(|x| now - x.at >= REFS_TTL))
        .cloned()
        .collect();
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        return;
    };
    if want.is_empty() {
        return;
    }
    app.lanes.refs_busy.extend(want.iter().map(|a| a.id));
    j.run(move |send| {
        for a in want {
            send(root(Msg::Refs(a.id, now, s.session_refs(&a))));
        }
    });
}

/// The session-id prefix of a terminal activity's own shell (`term:<activity id>`).
const TERM_ID: &str = "term:";

/// Whether `s` names a terminal activity's shell, not a session.
pub fn is_term_id(s: &SessionId) -> bool {
    s.as_str().starts_with(TERM_ID)
}

/// The terminal of a terminal activity: the session shell it was discovered from when that
/// runs here, else a shell of its own (started when Details shows it).
pub fn term_of(app: &App, a: ActivityId) -> Option<TermKey> {
    let x = app.home.snap.acts.iter().find(|x| x.id == a)?;
    if x.kind != ActivityKind::Terminal {
        return None;
    }
    if let Some((s, n)) = x.key.split_once('/')
        && let (Ok(session), Ok(n)) = (s.parse::<SessionId>(), n.parse::<u8>())
    {
        let k = TermKey {
            session,
            tab: term::Tab::Shell(n),
        };
        if app.term.views.contains_key(&k) {
            return Some(k);
        }
    }
    Some(TermKey {
        session: format!("{TERM_ID}{a}").parse().ok()?,
        tab: term::Tab::Shell(0),
    })
}

/// The terminal the Details lane shows: a terminal activity's shell or the opened
/// session's selected tab.
pub fn shown_term(app: &App) -> Option<TermKey> {
    if let Some(k) = &app.lanes.term {
        return Some(k.clone());
    }
    let id = app.lanes.opened.as_ref()?;
    Some(crate::views::stage::session::shown_of(app, id))
}

/// Turns the lanes on as the main screen and reads the snapshot (`app::launch`).
pub fn start(app: &mut App) {
    app.lanes.on = true;
    catchup::load(app);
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

/// The selected project (the first one when none was chosen); may be [`LOOSE`].
pub fn project(app: &App) -> Option<ProjectId> {
    let (r, i) = project_rows(app);
    r.get(i).map(|x| x.id)
}

/// The selected project when it is a real one (not "Loose sessions").
pub fn real_project(app: &App) -> Option<ProjectId> {
    project(app).filter(|p| *p != LOOSE)
}

/// Said when a project key is used on "Loose sessions".
const NOT_A_PROJECT: &str =
    "Loose sessions is not a project: select a project, or m on a session moves it into one";

pub fn act_rows(app: &App) -> (Vec<ARow>, usize) {
    let Some(p) = project(app) else {
        return (Vec::new(), 0);
    };
    let l = &app.lanes;
    let r = rows::activities(
        &app.home.snap,
        p,
        &l.folded_groups,
        &l.folded_acts,
        &l.open_titles,
        &|x| status::needs(app, x),
        &l.refs,
    );
    let i = (l.act)
        .and_then(|a| r.iter().position(|x| x.sel() == a))
        .unwrap_or(0);
    (r, i)
}

/// The activity the Details lane shows.
fn selected_is(app: &App, kind: ActivityKind) -> bool {
    matches!(selected(app), Some(ASel::Act(a))
        if app.home.snap.acts.iter().any(|x| x.id == a && x.kind == kind))
}

/// Whether the Details lane shows a command watch (its log is what a reload refreshes).
pub fn shown_watch(app: &App) -> bool {
    app.lanes.on
        && (selected_is(app, ActivityKind::WatchCmd) || selected_is(app, ActivityKind::Service))
}

pub fn selected(app: &App) -> Option<ASel> {
    let (r, i) = act_rows(app);
    r.get(i).map(ARow::sel)
}

/// The session of a session activity, when the board knows it (its pane can be drawn).
pub fn session_of(app: &App, a: ActivityId) -> Option<SessionId> {
    let x = app.home.snap.acts.iter().find(|x| x.id == a)?;
    if !x.kind.is_session() {
        return None;
    }
    let id: SessionId = x.key.parse().ok()?;
    crate::views::stage::drive::view_of(app, &id).map(|_| id)
}

fn root(m: Msg) -> Root {
    Root::Lanes(m)
}

fn focus(app: &mut App, l: Lane, fx: &mut Fx) {
    // Another lane takes the keyboard back from the Details terminal.
    if l != Lane::Details && app.term.focus.is_some() {
        term::update(app, term::Msg::Leave, fx);
    }
    app.lanes.focus = l;
    fx.focus = Some(l.id().into());
}

/// Starts the shell of terminal activity `k` off the loop (in the home folder).
fn spawn(app: &mut App, k: TermKey, fx: &mut Fx) {
    if app.lanes.starting.contains(&k) {
        return;
    }
    let size = (app.term.views.values())
        .map(|v| v.pane.area.get())
        .find(|a| a.width > 0)
        .map_or((24, 80), |a| (a.height, a.width));
    let Some(j) = app.jobs.as_ref() else {
        // No job runner (tests): an engine of Neil's own, up at once.
        let e = term::host::Engine::test(size.0, size.1);
        term_up(app, k, term::HostRef(e), fx);
        return;
    };
    app.lanes.starting.push(k.clone());
    let (h, w) = (j.handle().clone(), j.wake().clone());
    let rt = h.rt.clone();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let data = neil_core::config::expand_home(&h.cfg.global.data_dir, home.as_deref());
    h.rt.spawn_blocking(neil_core::task::blocking(move || {
        let dir = home.filter(|d| d.is_dir()).unwrap_or_else(|| "/".into());
        // A terminal activity's own shell keeps its history, scrollback and folder.
        let r = match term::persist::activity_of(k.session.as_str()) {
            Some(id) => {
                let keep = term::persist::dir(&data, id);
                term::host::Engine::activity_shell(&rt, &k.session, keep, id, &dir, size)
            }
            None => term::host::Engine::shell(&rt, &k.session, &dir, size.0, size.1, None),
        };
        let m = match r {
            Ok(e) => Msg::TermUp(k, term::HostRef(e)),
            Err(e) => Msg::TermFailed(k, e),
        };
        w.send(root(m));
    }));
}

/// Removes the kept terminal folders of activities that are gone (deleted), off the loop.
pub fn prune_terms(app: &App) {
    let Some(j) = app.jobs.as_ref() else { return };
    let live: Vec<ActivityId> = app.home.snap.acts.iter().map(|a| a.id).collect();
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let data = neil_core::config::expand_home(&j.handle().cfg.global.data_dir, home.as_deref());
    j.run(move |_| {
        term::persist::prune(&data, &live);
    });
}

/// A terminal activity's shell is up: shown, ended when Neil quits, and given the keyboard
/// when the Details lane has the focus on it.
fn term_up(app: &mut App, k: TermKey, h: term::HostRef, fx: &mut Fx) {
    app.lanes.starting.retain(|x| *x != k);
    app.term.shells.push(h.clone());
    term::update(app, term::Msg::Watch(k.clone(), h), fx);
    if app.lanes.focus == Lane::Details && app.lanes.term.as_ref() == Some(&k) {
        term::update(app, term::Msg::Enter(k), fx);
    }
}

/// Gives the Details terminal the keyboard; a terminal activity's shell that ended (or
/// never started) starts again first.
fn enter_term(app: &mut App, fx: &mut Fx) {
    let Some(k) = shown_term(app) else {
        return;
    };
    // A local session a restart left behind (status failed, no process): Enter resumes it
    // (`claude --resume`, off the loop through the stage's command runner); the pane
    // follows the orchestrator by id, so it shows the agent once it runs.
    if let Some(id) = left_over(app) {
        crate::views::stage::drive::run(app, vec![neil_ui::Cmd::Resume(id)], fx);
        return;
    }
    let ended = app.term.views.get(&k).map(|v| v.frame.ended);
    if app.lanes.term.as_ref() == Some(&k) && ended != Some(false) {
        if ended.is_some() {
            term::update(app, term::Msg::Unwatch(k.clone()), fx);
        }
        spawn(app, k, fx);
        return;
    }
    if ended.is_some() {
        term::update(app, term::Msg::Enter(k), fx);
    }
}

/// The opened local session when it is not running (failed: what a restart leaves).
fn left_over(app: &App) -> Option<SessionId> {
    let id = app.lanes.opened.as_ref()?;
    let v = crate::views::stage::drive::view_of(app, id)?;
    (v.location == neil_core::Location::Local && v.facts.status == "failed").then(|| id.clone())
}

/// Closes the shell of terminal activity `a` (its own shell, or the one of a session it was
/// found in): the pane goes and the program ends. Nothing when `a` has no terminal.
fn end_term(app: &mut App, a: ActivityId, fx: &mut Fx) {
    let Some(k) = term_of(app, a) else { return };
    if app.lanes.term.as_ref() == Some(&k) {
        app.lanes.term = None;
    }
    if app.term.views.contains_key(&k) {
        term::update(app, term::Msg::Unwatch(k.clone()), fx);
    }
    term::stop(app, &k);
}

fn run(app: &mut App, op: Op) {
    if app.home.store.is_some() && app.jobs.is_none() {
        // No job runner (tests): the op waits in `pending` for the driver.
        app.lanes.pending.push(op);
        return;
    }
    let (Some(j), Some(s)) = (app.jobs.as_ref(), app.home.store.clone()) else {
        app.lanes.fail("Projects are not available in this session");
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
                want_refs(app);
                focus(app, app.lanes.focus, fx);
            } else {
                fx.focus = Some(crate::views::stage::ID.into());
            }
        }
        Msg::Focus(l) => {
            focus(app, l, fx);
            // Only a local shell takes the keyboard on focus; a cloud session's Details keep
            // the lane keys (o opens it in the browser, Enter still types).
            // A session live in another instance stays read-only until `i` asks.
            if l == Lane::Details
                && !selected_is(app, ActivityKind::Cloud)
                && !instances::elsewhere(app)
            {
                enter_term(app, fx);
            }
        }
        Msg::SelProject(i) => {
            let (r, _) = project_rows(app);
            if let Some(x) = r.get(i) {
                if app.lanes.proj != Some(x.id) {
                    app.lanes.act = None;
                }
                app.lanes.proj = Some(x.id);
                app.lanes.plist.follow();
                want_refs(app);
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
            status::mark_seen(app);
            status::refresh(app);
        }
        Msg::PrStatus(k, st) => status::got(app, k, st, fx),
        Msg::Polled(a, k, v) => kinds::poll::got(app, a, k, v, fx),
        Msg::PollDone => app.lanes.poll.busy = false,
        Msg::RunKind(m) => kinds::run::update(app, m, fx),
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
                        Some(ASel::Title(k)) => catchup::fold_title(app, k, open),
                        _ => {}
                    }
                }
            }
        }
        Msg::Begin(m) => {
            // The remind prompt sits over the Activities lane, the others over Projects.
            let lane = match m {
                Mode::Remind { .. } => Lane::Activities,
                _ => Lane::Projects,
            };
            app.lanes.mode = m;
            focus(app, lane, fx);
        }
        Msg::Type(c) => {
            let max = max_text(&app.lanes.mode);
            if let Mode::Name { text, .. } | Mode::Remind { text, .. } = &mut app.lanes.mode {
                match c {
                    Some(c) if text.chars().count() < max => text.push(c),
                    Some(_) => {}
                    None => {
                        text.pop();
                    }
                }
            }
        }
        Msg::Paste(t) => {
            let max = max_text(&app.lanes.mode);
            if let Mode::Name { text, .. } | Mode::Remind { text, .. } = &mut app.lanes.mode {
                let room = max.saturating_sub(text.chars().count());
                text.extend(t.chars().filter(|c| !c.is_control()).take(room));
            } else if app.lanes.picker.is_some() {
                picker::update(app, picker::Msg::Paste(t), fx);
            }
        }
        Msg::Submit => match std::mem::take(&mut app.lanes.mode) {
            // Checked here (pure); the job parses again in the local zone.
            Mode::Remind { act, text } => match remind::parse(&text, app.home.snap.now, 0) {
                Ok(_) => update(app, Msg::Run(Op::Remind(act, text)), fx),
                Err(e) => {
                    app.lanes.fail(e);
                    app.lanes.mode = Mode::Remind { act, text };
                }
            },
            Mode::Name {
                parent,
                rename,
                text,
            } => {
                if !neil_core::project::valid_name(&text) {
                    app.lanes.fail("A name needs 1-80 characters");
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
            Mode::Archive(id) => update(app, Msg::Run(Op::ArchiveProject(id)), fx),
            Mode::Move(id) => {
                let to = project(app);
                update(app, move_to(app, id, to), fx);
            }
            Mode::MoveAct(a) => match real_project(app) {
                Some(p) => update(app, Msg::Run(Op::Assign(vec![a], p)), fx),
                None => {
                    app.lanes.status = "Pick a project to move it into".into();
                    app.lanes.mode = Mode::MoveAct(a);
                }
            },
            Mode::Normal => {}
        },
        Msg::Cancel => {
            if let Mode::Delete(_) | Mode::Archive(_) = app.lanes.mode {
                app.lanes.status = CANCELLED.into();
            }
            app.lanes.mode = Mode::Normal;
        }
        Msg::Run(op) => {
            if let Op::Move(..) | Op::Assign(..) = op {
                app.lanes.mode = Mode::Normal;
            }
            // The shell of an archived terminal ends with it (off the loop: a `Stop` command).
            if let Op::Archive(a) = op {
                end_term(app, a, fx);
            }
            app.lanes.status = "Working…".into();
            run(app, op);
        }
        Msg::Ran(r) => {
            match r {
                Ok(o) => {
                    if o.toast {
                        crate::views::toasts::toast(app, crate::ui::Kind::Success, &o.line);
                    }
                    app.lanes.status = o.line;
                    if let Some(p) = o.select {
                        app.lanes.proj = Some(p);
                    }
                }
                Err(e) => app.lanes.fail(e),
            }
            home::update(app, home::Msg::Reload, fx);
        }
        Msg::Add if project(app) == Some(LOOSE) => {
            app.lanes.fail(NOT_A_PROJECT);
        }
        Msg::Add => {
            if let Some(p) = project(app) {
                app.lanes.picker = Some(picker::State::new(p));
                home::update(app, home::Msg::Reload, fx);
            } else {
                app.lanes.fail("Create a project first: press n");
            }
        }
        Msg::Attach(clip) => attach(app, clip, fx),
        Msg::Picker(m) => picker::update(app, m, fx),
        Msg::Zoom => app.lanes.zoom = !app.lanes.zoom,
        Msg::Open(a) => open::start(app, a, fx),
        Msg::Activate(l, i) => {
            let m = activate(app, l, i);
            return update(app, m, fx);
        }
        Msg::OpenRef(sel) => open::start_ref(app, sel, fx),
        Msg::Copy(t) => {
            fx.emit.extend(crate::term::select::osc52(&t));
            crate::views::toasts::toast(app, crate::ui::Kind::Success, &format!("Copied {t}"));
        }
        Msg::Refs(a, at, r) => {
            app.lanes.refs_busy.remove(&a);
            // A failed read keeps what was shown and waits its time like a good one.
            let rows = match r {
                Ok(v) => v,
                Err(_) => app
                    .lanes
                    .refs
                    .remove(&a)
                    .map(|x| x.rows)
                    .unwrap_or_default(),
            };
            app.lanes.refs.insert(a, rows::Refs { at, rows });
        }
        Msg::AgentUse(a, at, u) => {
            app.lanes.agent_use_busy.remove(&a);
            // A read that found nothing keeps what was shown (the file may be mid-write).
            let old = app.lanes.agent_use.remove(&a).and_then(|x| x.1);
            app.lanes.agent_use.insert(a, (at, u.or(old)));
        }
        Msg::Opened(url, r) => open::done(app, &url, r, fx),
        Msg::Local(m) => local::update(app, m, fx),
        Msg::Subs(m) => subs::update(app, m, fx),
        Msg::Profiles(m) => profiles::update(app, m, fx),
        Msg::Commands(m) => commands::update(app, m, fx),
        Msg::Grants(m) => grants::update(app, m, fx),
        Msg::Handoff(m) => handoff::update(app, m, fx),
        Msg::Note(m) => kinds::note::update(app, m, fx),
        Msg::Instances(m) => instances::update(app, m, fx),
        Msg::Brief(m) => kinds::brief::update(app, m, fx),
        Msg::Ext(m) => kinds::ext::update(app, m, fx),
        Msg::Slack(m) => kinds::slack::update(app, m, fx),
        Msg::Scroll(l, d) => match l {
            Lane::Projects => app.lanes.plist.scroll(d),
            Lane::Details => {
                app.lanes.dlist.scroll(d);
                if d < 0 {
                    app.lanes.log_pinned.set(true);
                }
            }
            _ => app.lanes.alist.scroll(d),
        },
        Msg::EnterTerm => {
            focus(app, Lane::Details, fx);
            if !instances::asks(app) {
                enter_term(app, fx);
            }
        }
        Msg::TermUp(k, h) => term_up(app, k, h, fx),
        Msg::TermFailed(k, e) => {
            app.lanes.starting.retain(|x| *x != k);
            app.lanes.fail(e);
        }
        Msg::OpenMenu { lane, i, at } => open_menu(app, lane, i, at, fx),
        Msg::Menu(m) => menu::update(app, m, fx),
        Msg::Find(m) => find::update(app, m, fx),
        Msg::CatchUp(m) => catchup::update(app, m, fx),
        Msg::Review(m) => review::update(app, m, fx),
        Msg::UsageCard => usage::toggle(app),
        Msg::UsageRead(v) => usage::got(app, v),
        Msg::GoProject(g) => {
            // Unfold the ancestors so the row is there to select.
            let mut up = Some(g);
            while let Some(p) = up {
                up = (app.home.snap.projects.iter())
                    .find(|x| x.id == p)
                    .and_then(|x| x.parent_id);
                if let Some(u) = up {
                    app.lanes.folded.remove(&u);
                }
            }
            app.lanes.proj = Some(g);
            app.lanes.act = None;
            app.lanes.plist.follow();
            focus(app, Lane::Projects, fx);
        }
    }
    sync_details(app, fx);
}

/// Selects row `i` (when given) and opens its context menu.
fn open_menu(app: &mut App, lane: Lane, i: Option<usize>, at: Option<(u16, u16)>, fx: &mut Fx) {
    let lane = if lane == Lane::Projects {
        lane
    } else {
        Lane::Activities
    };
    if let Some(i) = i {
        let m = match lane {
            Lane::Projects => Msg::SelProject(i),
            _ => Msg::SelAct(i),
        };
        update(app, m, fx);
    }
    let s = match lane {
        Lane::Projects => project(app).map(|p| menu::for_project(app, p)),
        _ => selected(app).map(|s| menu::for_activity(app, s)),
    };
    let Some(mut s) = s else {
        app.lanes.status = match lane {
            Lane::Projects => "No project yet: press n to create one",
            _ => "No activity here yet: press a to add one",
        }
        .into();
        return;
    };
    s.at = at.unwrap_or_else(|| menu::anchor(app, lane));
    app.lanes.menu = Some(s);
    // A plugin item row: read its plugin's actions off the loop; they join the open menu.
    if let Some(ASel::Act(a)) = selected(app) {
        kinds::ext::load_actions(app, a, fx);
    }
}

/// The message that moves `id` under `to` (`None`: top level), or a status line when that
/// would put a project inside itself.
fn move_to(app: &App, id: ProjectId, to: Option<ProjectId>) -> Msg {
    if to == Some(LOOSE) {
        return Msg::Ran(Err(NOT_A_PROJECT.into()));
    }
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
    let sel = match selected(app) {
        Some(ASel::Act(a)) => Some(a),
        _ => None,
    };
    let want_term = sel.and_then(|a| term_of(app, a));
    if want_term != app.lanes.term {
        app.lanes.term = want_term.clone();
        if let Some(k) = want_term
            && !app.term.views.contains_key(&k)
        {
            let keep = fx.focus.take();
            spawn(app, k, fx);
            fx.focus = keep.or_else(|| Some(app.lanes.focus.id().into()));
        }
    }
    let want = sel.and_then(|a| session_of(app, a));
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
        "lanes_new_sub" => match real_project(app) {
            Some(p) => Msg::Begin(Mode::Name {
                parent: Some(p),
                rename: None,
                text: String::new(),
            }),
            None => Msg::Ran(Err("Create a project first: press n".into())),
        },
        "lanes_add" => Msg::Add,
        "lanes_find" => Msg::Find(find::Msg::Open),
        "lanes_terminal" => Msg::EnterTerm,
        "lanes_open" => match selected(app) {
            Some(ASel::Act(a)) => Msg::Open(a),
            _ => Msg::Ran(Err("Select an activity first".into())),
        },
        "lanes_local" => match real_project(app) {
            Some(p) => Msg::Local(local::Msg::Open(p)),
            None => Msg::Ran(Err("Create a project first: press n".into())),
        },
        "lanes_subs" => Msg::Subs(subs::Msg::Open(real_project(app))),
        "lanes_quick" | "lanes_profiles" => Msg::Profiles(profiles::Msg::Open),
        "grants_revoke_all" => Msg::Grants(grants::Msg::RevokeAll),
        _ => return false,
    };
    if !matches!(m, Msg::Show(_)) && !app.lanes.on {
        update(app, Msg::Show(true), fx);
    }
    update(app, m, fx);
    true
}

/// Why `a` takes no attachment, or its session and title.
pub fn attach_target(app: &App, a: ActivityId) -> Result<(SessionId, String), String> {
    let x = (app.home.snap.acts.iter().find(|x| x.id == a)).ok_or("Gone")?;
    if x.kind == ActivityKind::Cloud {
        return Err("Cloud sessions take no attachments here: o opens it on claude.ai".into());
    }
    if x.kind != ActivityKind::Local {
        return Err("Attach works on a local session".into());
    }
    let id = session_of(app, a)
        .ok_or("The session is not running here: start or resume it, then attach")?;
    Ok((id, x.title.clone()))
}

/// `@` / `Ctrl+V` in the Activities lane.
fn attach(app: &mut App, clip: bool, fx: &mut Fx) {
    let Some(ASel::Act(a)) = selected(app) else {
        app.lanes.status = "Select a local session to attach to".into();
        return;
    };
    match attach_target(app, a) {
        Ok((id, title)) => crate::views::dialogs::attach::from_lane(app, id, title, clip, fx),
        Err(e) => app.lanes.status = e,
    }
}

fn plain(k: &KeyEvent) -> bool {
    !k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
}

/// A typed key while a text field of the lanes has the keyboard (the picker's filter or
/// start input, a name, the local-session flow): the field's, before the list widgets.
pub fn text_key(app: &App, k: &KeyEvent) -> Option<Root> {
    if typing(app) {
        key(app, k).flatten()
    } else {
        None
    }
}

/// Whether a text field of the lanes has the keyboard.
pub fn typing(app: &App) -> bool {
    let l = &app.lanes;
    on(app)
        && (l.local.is_some()
            || l.profiles
                .as_ref()
                .is_some_and(|p| matches!(p.mode, profiles::Mode::Name { .. }))
            || l.commands.is_some()
            || l.picker.as_ref().is_some_and(picker::typing)
            || matches!(l.mode, Mode::Name { .. } | Mode::Remind { .. })
            || l.find.is_some()
            || review::typing(app)
            || handoff::typing(app)
            || kinds::note::typing(app)
            || kinds::slack::typing(app)
            || kinds::ext::typing(app))
}

/// Keys while the lanes are the screen. `None`: not the lanes' (Ctrl and Alt chords, `?`,
/// F-keys go on to the shell: Ctrl+K, help). `Some(None)`: taken, nothing to do.
pub fn key(app: &App, k: &KeyEvent) -> Option<Option<Root>> {
    if !on(app) {
        return None;
    }
    // V3: F1 in a modal of the lanes opens help on its keys tab (the modal's keys first).
    let l = &app.lanes;
    let modal = l.local.is_some()
        || l.subs.is_some()
        || l.profiles.is_some()
        || l.commands.is_some()
        || l.picker.is_some()
        || l.brief.is_some()
        || l.slack.is_some()
        || l.ext.is_some();
    if modal && k.code == KeyCode::F(1) {
        return Some(Some(Root::Layer(crate::views::layers::Msg::Chords(vec![
            "?",
        ]))));
    }
    if let Some(r) = instances::key(app, k) {
        return Some(r);
    }
    if app.lanes.brief.is_some() {
        return Some(kinds::brief::key(app, k));
    }
    if app.lanes.slack.is_some() {
        return Some(kinds::slack::key(app, k));
    }
    if app.lanes.local.is_some() {
        return Some(local::key(app, k));
    }
    if app.lanes.ext.is_some() {
        return Some(kinds::ext::key(app, k));
    }
    if app.lanes.subs.is_some() {
        return Some(subs::key(app, k));
    }
    if app.lanes.profiles.is_some() {
        return Some(profiles::key(app, k));
    }
    if app.lanes.commands.is_some() {
        return Some(commands::key(app, k));
    }
    if app.lanes.grants.dialog.is_some() {
        return Some(grants::key(app, k));
    }
    if app.lanes.handoff.card.is_some() {
        return Some(handoff::key(app, k));
    }
    if kinds::note::typing(app) {
        return Some(kinds::note::key(app, k));
    }
    if app.lanes.picker.is_some() {
        return Some(picker::key(app, k));
    }
    if app.lanes.review.is_some() && app.lanes.menu.is_none() && app.lanes.find.is_none() {
        return review::key(app, k);
    }
    if app.lanes.find.is_some() {
        return find::key(app, k);
    }
    if let Some(r) = catchup::key(app, k) {
        return Some(r);
    }
    if app.lanes.menu.is_some() {
        if !plain(k) {
            return None;
        }
        return Some(menu::key(app, k));
    }
    let l = &app.lanes;
    if l.mode == Mode::Normal && menu::opens(k) {
        let m = Msg::OpenMenu {
            lane: l.focus,
            i: None,
            at: None,
        };
        return Some(Some(root(m)));
    }
    if let Mode::Name { .. } | Mode::Remind { .. } = l.mode {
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
    // V4: `y` (or the commit key) answers a confirm; any other key cancels it.
    if let Mode::Delete(_) | Mode::Archive(_) = l.mode {
        return Some(Some(root(if confirms(k) {
            Msg::Submit
        } else {
            Msg::Cancel
        })));
    }
    if l.mode == Mode::Normal
        && l.focus == Lane::Activities
        && k.modifiers == KeyModifiers::CONTROL
        && k.code == KeyCode::Char('v')
    {
        return Some(Some(root(Msg::Attach(true))));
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
    if let Mode::MoveAct(_) = l.mode {
        let m = match k.code {
            KeyCode::Enter => Some(Msg::Submit),
            KeyCode::Esc => Some(Msg::Cancel),
            _ => tree_key(app, Lane::Projects, k).flatten(),
        };
        return Some(m.map(root));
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
    let loose = p == Some(LOOSE);
    let m = match (k.code, l.focus) {
        (KeyCode::Char('z'), Lane::Projects | Lane::Activities)
            if app.term.focus.is_none() && app.lanes.term.is_none() =>
        {
            Some(Msg::Zoom)
        }
        (KeyCode::Esc, _) if l.zoom && app.term.focus.is_none() => Some(Msg::Zoom),
        (KeyCode::Char('%'), _) => Some(Msg::UsageCard),
        (KeyCode::Esc, _) if l.usage.card && app.term.focus.is_none() => Some(Msg::UsageCard),
        (KeyCode::Char('n'), _) => Some(name(None, None, String::new())),
        (KeyCode::Char('Q'), _) => Some(Msg::Profiles(profiles::Msg::Open)),
        (KeyCode::Char('!'), Lane::Projects | Lane::Activities | Lane::Details) => {
            Some(Msg::Commands(commands::Msg::Open))
        }
        (KeyCode::Char('I'), _) => Some(Msg::Instances(instances::Msg::Open)),
        (KeyCode::Char('G'), Lane::Activities | Lane::Details) => {
            Some(Msg::Grants(grants::Msg::Open))
        }
        // On "Loose sessions": a new local session there is a quick one.
        (KeyCode::Char('L'), _) if loose => Some(Msg::Profiles(profiles::Msg::Open)),
        (KeyCode::Char('m'), Lane::Activities) => match selected(app) {
            Some(ASel::Act(a)) => Some(Msg::Begin(Mode::MoveAct(a))),
            _ => None,
        },
        (KeyCode::Char('N' | 'r' | 'd' | 'x' | 'm') | KeyCode::Delete, Lane::Projects) if loose => {
            Some(Msg::Ran(Err(NOT_A_PROJECT.into())))
        }
        (KeyCode::Char('N'), _) => match p {
            Some(p) => Some(name(Some(p), None, String::new())),
            None => Some(Msg::Ran(Err("Create a project first: press n".into()))),
        },
        (KeyCode::Char('a'), _) => Some(Msg::Add),
        (KeyCode::Char('@'), Lane::Activities) => Some(Msg::Attach(false)),
        (KeyCode::Char('/'), Lane::Projects | Lane::Activities) => Some(Msg::Find(find::Msg::Open)),
        (KeyCode::Char('g'), _) if !(l.focus == Lane::Details && shown_watch(app)) => {
            Some(Msg::Find(find::Msg::Next))
        }
        (KeyCode::Char('S'), _) => Some(Msg::Subs(subs::Msg::Open(p.filter(|p| *p != LOOSE)))),
        (KeyCode::Char('L'), _) => match p {
            Some(p) => Some(Msg::Local(local::Msg::Open(p))),
            None => Some(Msg::Ran(Err("Create a project first: press n".into()))),
        },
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
        (KeyCode::Char('x'), Lane::Projects) => p.map(|p| Msg::Begin(Mode::Archive(p))),
        (KeyCode::Char('x'), Lane::Activities) => match selected(app) {
            Some(ASel::Act(a)) => Some(Msg::Run(Op::Archive(a))),
            _ => None,
        },
        (KeyCode::Char('m'), Lane::Projects) => p.map(|p| Msg::Begin(Mode::Move(p))),
        (KeyCode::Char('H'), Lane::Activities | Lane::Details) => {
            Some(Msg::Handoff(handoff::Msg::Open))
        }
        (KeyCode::Char('o'), Lane::Activities | Lane::Details) => match selected(app) {
            Some(ASel::Act(a)) => {
                Some(handoff::jump_target(app, a).map_or(Msg::Open(a), Msg::Handoff))
            }
            Some(r @ (ASel::Branch(..) | ASel::Pr(..))) => Some(Msg::OpenRef(r)),
            _ => None,
        },
        (KeyCode::Char('c'), Lane::Activities | Lane::Details) => selected(app)
            .and_then(|r| rows::ref_of(&l.refs, r))
            .map(|(b, _)| Msg::Copy(b.name.clone())),
        (KeyCode::Char('R'), Lane::Activities | Lane::Details) => {
            Some(Msg::Review(review::Msg::Open))
        }
        (KeyCode::Char('T'), Lane::Activities | Lane::Details) => match selected(app) {
            Some(ASel::Act(act)) => Some(Msg::Begin(Mode::Remind {
                act,
                text: String::new(),
            })),
            _ => None,
        },
        (KeyCode::Char('u'), Lane::Activities) => match selected(app) {
            Some(ASel::Act(a)) => Some(Msg::Run(Op::Unassign(a))),
            _ => None,
        },
        (_, Lane::Details) => return Some(details_key(app, k)),
        (_, lane) => match tree_key(app, lane, k) {
            Some(m) => m,
            // A key no lane arm took goes to the selected row's kind.
            None => match (lane == Lane::Activities)
                .then(|| kind_key(app, k))
                .flatten()
            {
                Some(r) => return Some(Some(r)),
                None => edge(lane, k),
            },
        },
    };
    Some(m.map(root))
}

/// The longest text of the one-line field of `m`.
fn max_text(m: &Mode) -> usize {
    match m {
        Mode::Remind { .. } => 40 + neil_storage::MAX_REMIND_TEXT,
        _ => neil_core::project::MAX_NAME,
    }
}

/// The selected activity row, when one is selected.
fn selected_row(app: &App) -> Option<&neil_storage::ActivityRow> {
    let Some(ASel::Act(a)) = selected(app) else {
        return None;
    };
    app.home.snap.acts.iter().find(|x| x.id == a)
}

/// The selected row's kind's own key (`KindView::key`).
fn kind_key(app: &App, k: &KeyEvent) -> Option<Root> {
    let x = selected_row(app)?;
    kinds::view_of(x.kind).key(app, x, k)
}

/// What a lanes confirm says when a key other than its answer closed it (V4).
pub const CANCELLED: &str = "cancelled";

/// V4: the keys that answer a lanes confirm: `y`, or the commit key (E1). A repeat of a
/// held key never answers.
pub fn confirms(k: &KeyEvent) -> bool {
    if k.kind == ratatui::crossterm::event::KeyEventKind::Repeat {
        return false;
    }
    (k.code == KeyCode::Char('y') && plain(k)) || crate::ui::textarea::is_commit(k)
}

/// Left/Right where the tree has nowhere to go: the next lane.
fn edge(lane: Lane, k: &KeyEvent) -> Option<Msg> {
    match (k.code, lane) {
        (KeyCode::Right | KeyCode::Char('l'), Lane::Projects) => Some(Msg::Focus(Lane::Activities)),
        (KeyCode::Right | KeyCode::Char('l'), Lane::Activities) => Some(Msg::Focus(Lane::Details)),
        // V8: Esc with nothing typed and nothing open moves one lane left.
        (KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc, Lane::Activities) => {
            Some(Msg::Focus(Lane::Projects))
        }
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
            let d = rows::AData(
                r,
                app.home.snap.clone(),
                vec![Default::default(); n],
                Default::default(),
            );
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
        Act::Activate(i) => Some(Msg::Activate(lane, i)),
    })
}

/// Enter (or a click) on row `i`: a PR row opens the PR, any other row the next lane.
fn activate(app: &App, lane: Lane, i: usize) -> Msg {
    if lane == Lane::Activities
        && let Some(ARow::Title { fold, .. }) = act_rows(app).0.get(i)
    {
        return Msg::Fold(lane, i, *fold == crate::ui::tree::Fold::Closed);
    }
    if lane == Lane::Activities
        && let Some(r @ ASel::Pr(..)) = act_rows(app).0.get(i).map(ARow::sel)
    {
        return Msg::OpenRef(r);
    }
    // Enter on a page-kind activity opens its page; the others show their pane.
    if lane == Lane::Activities
        && let Some(ASel::Act(a)) = act_rows(app).0.get(i).map(ARow::sel)
        && open::is_link(app, a)
    {
        return Msg::Open(a);
    }
    Msg::Focus(lane.next(1))
}

fn details_key(app: &App, k: &KeyEvent) -> Option<Root> {
    // The kind's own Details keys first (a command watch's log scrolls).
    if let Some(x) = selected_row(app)
        && let Some(r) = kinds::view_of(x.kind).details_key(app, x, k)
    {
        return Some(r);
    }
    match k.code {
        KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc => {
            Some(root(Msg::Focus(Lane::Activities)))
        }
        KeyCode::Enter | KeyCode::Char('i') => Some(root(Msg::EnterTerm)),
        // The pane's own keys outside terminal focus: history, live end, find.
        KeyCode::End | KeyCode::PageUp | KeyCode::PageDown | KeyCode::Char('/') => {
            let t = shown_term(app)?;
            let mut e = *k;
            if matches!(e.code, KeyCode::PageUp | KeyCode::PageDown) {
                e.modifiers |= KeyModifiers::SHIFT;
            }
            Some(Root::Term(term::Msg::Key(t, e)))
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
    if kinds::brief::typing(app) {
        return kinds::brief::paste(app, t);
    }
    if kinds::slack::typing(app) {
        return kinds::slack::paste(app, t);
    }
    if subs::takes_text(app) {
        return Some(subs::wrap(subs::Msg::Paste(t)));
    }
    if local::takes_text(app) {
        return Some(local::wrap(local::Msg::Paste(t)));
    }
    if profiles::takes_text(app) {
        return Some(profiles::wrap(profiles::Msg::Paste(t)));
    }
    if commands::takes_text(app) {
        return Some(commands::wrap(commands::Msg::Paste(t)));
    }
    if kinds::ext::typing(app) {
        return Some(kinds::ext::wrap(kinds::ext::Msg::Paste(t)));
    }
    if app.lanes.find.is_some() {
        return Some(find::wrap(find::Msg::Paste(t)));
    }
    if review::typing(app) {
        return Some(review::wrap(review::Msg::Paste(t)));
    }
    if let Some(m) = handoff::paste(app, t.clone()) {
        return Some(m);
    }
    if let Some(m) = kinds::note::paste(app, t.clone()) {
        return Some(m);
    }
    let field = matches!(app.lanes.mode, Mode::Name { .. } | Mode::Remind { .. })
        || app.lanes.picker.as_ref().is_some_and(|p| p.input.is_some());
    field.then(|| root(Msg::Paste(t)))
}

/// A pointer event on a lane (`lanes.p`, `lanes.a`, `lanes.d`, `lanes.pick`).
pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    if kinds::note::typing(app) {
        return kinds::note::mouse(app, ev);
    }
    let t = ev.target.as_ref()?;
    let id = t.id.as_ref();
    if id == picker::ID {
        return picker::mouse(app, ev);
    }
    if id == find::ID {
        return find::mouse(app, ev);
    }
    if app.lanes.menu.is_some() {
        return menu::mouse(app, ev);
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
        (MouseAct::Right, Some(i)) if lane != Lane::Details => Some(root(Msg::OpenMenu {
            lane,
            i: Some(i),
            at: Some((ev.x, ev.y)),
        })),
        (MouseAct::Wheel(n), _) => Some(root(Msg::Scroll(lane, i32::from(*n) * 3))),
        _ => None,
    }
}
