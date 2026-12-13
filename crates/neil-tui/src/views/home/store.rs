//! What the Home views read and write (6.8-6.10): projects, activities, accounts, prompts.
//!
//! Every method BLOCKS (storage, a child process): call it from `Jobs::run` / a blocking
//! thread, never from the loop (H3). The app supplies one `Store` (`app::launch`); the plain
//! `neil_storage::Db` implements the parts that are local metadata. The planner call, running
//! a confirmed plan and the login need the app's wiring and default to "not available".
//!
//! Neil never reads a token or a credential file here (the `rg` gate in `tests/credentials.rs`).
use neil_core::plan::Plan;
use neil_core::project::{ActivityId, ProjectId};
use neil_storage::{ActivityEventRow, ActivityRow, ProjectRow};
use std::path::PathBuf;
use std::sync::Arc;

pub use neil_core::session_profile::SessionProfile;

/// One `[[subscription]]` of the config, as the Subscriptions view lists it (edited in
/// Settings, not there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigSubLine {
    pub id: String,
    /// `github` | `claude` | `plugin`.
    pub kind: String,
    /// What it watches, one line (repositories, connector and target, plugin).
    pub what: String,
    pub enabled: bool,
}

/// One account (`[profiles.<name>]`) as the Accounts view shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountLine {
    pub name: String,
    pub label: String,
    /// `None`: not asked yet (the view asks with [`Store::auth_status`]).
    pub login: Option<String>,
    /// The account's Claude config folder (a path; never read for a credential).
    pub dir: Option<String>,
    /// Repositories this account is the default for (`repos` of its profile).
    pub repos: Vec<String>,
}

/// One saved prompt (`~/.config/neil/prompts/<name>.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromptLine {
    pub name: String,
    pub body: String,
    pub vars: Vec<String>,
}

/// Everything the Home views draw, read in one blocking call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub projects: Vec<ProjectRow>,
    /// All activities (children carry `parent_id`).
    pub acts: Vec<ActivityRow>,
    /// Unsorted activity -> the project suggested for it.
    pub suggest: Vec<(ActivityId, ProjectId)>,
    /// Unassigned top-level Local and Cloud activities the lanes picker offers: Cloud first,
    /// then Local, each in `acts` order (newest first). The desktop store applies the scope
    /// filter; the plain `Db` lists all.
    pub candidates: Vec<ActivityId>,
    /// The live log of each command watch (newest [`LOG_ROWS`] rows, oldest first).
    pub logs: Vec<(ActivityId, Vec<ActivityEventRow>)>,
    /// Loose sessions: unassigned top-level Local activities started from a session profile
    /// (or as a quick session), newest first. The lanes list them under "Loose sessions".
    pub loose: Vec<ActivityId>,
    /// Local activities whose session runs opencode (the row mark and Details say so).
    pub opencode: Vec<ActivityId>,
    /// Local activities whose session runs an agent other than Claude Code, with the agent
    /// (opencode included). See [`Snapshot::agent_of`].
    pub agents: Vec<(ActivityId, neil_core::Agent)>,
    /// The last known state of polled rows (`activity_state`): what another instance, or an
    /// earlier run, read. This run's reads win (`views::lanes::kinds::state`).
    pub states: Vec<(ActivityId, neil_core::kind::ItemState)>,
    /// Rows of a kind with `parent_of_sessions`: (row, tokens of the sessions filed under
    /// it from the ledger, how many sessions).
    pub tokens: Vec<(ActivityId, u64, usize)>,
    /// The text of note rows (`activity_spec`), for Details and Find; local, never synced.
    pub notes: Vec<(ActivityId, String)>,
    /// One entry per followed Slack thread (`kinds/slack.rs`): the row key
    /// `<channel>:<thread>` and what the mention inbox knows of it.
    pub mentions: Vec<(String, neil_storage::MentionThread)>,
    /// Watched PRs (`owner/name#12`, lower case) whose review is requested from the user:
    /// the matches of the "review requested" subscriptions. They need the user until the
    /// review is on them (the next poll drops them).
    pub review: Vec<String>,
    /// The services this Neil started, as their host sees them (the desktop store fills
    /// it; `views::lanes::kinds::service`).
    pub services: Vec<(ActivityId, neil_orchestrator::service::View)>,
    /// Rows hidden at `now` (`row_overlay` snooze), sorted: the lanes leave them out until
    /// a read after their time.
    pub snoozed: Vec<ActivityId>,
    /// Reminders set on rows (`row_overlay`): row, unix time, text. Details shows them.
    pub reminders: Vec<(ActivityId, i64, String)>,
    pub now: i64,
    /// The find index (`/` in the lanes): one lowercase string per project and activity,
    /// archived projects included; built on the job that reads the snapshot
    /// ([`Snapshot::indexed`]), only scanned on the loop.
    pub find: std::sync::Arc<crate::views::lanes::find::Index>,
}

/// Log rows per command watch the snapshot carries.
pub const LOG_ROWS: usize = 400;

impl Snapshot {
    /// The agent activity `a`'s session runs (Claude Code unless listed in `agents`).
    pub fn agent_of(&self, a: ActivityId) -> neil_core::Agent {
        (self.agents.iter())
            .find(|(id, _)| *id == a)
            .map(|(_, ag)| *ag)
            .or_else(|| {
                self.opencode
                    .contains(&a)
                    .then_some(neil_core::Agent::Opencode)
            })
            .unwrap_or_default()
    }
    /// The agent of the newest local session in project `p` (the picker remembers it);
    /// `None` when the project has no local session.
    pub fn last_agent(&self, p: ProjectId) -> Option<neil_core::Agent> {
        (self.in_project(p))
            .filter(|a| a.kind == neil_core::project::ActivityKind::Local)
            .max_by_key(|a| (a.created_at, a.id))
            .map(|a| self.agent_of(a.id))
    }
    pub fn unsorted(&self) -> impl Iterator<Item = &ActivityRow> {
        self.acts.iter().filter(|a| a.project_id.is_none())
    }
    pub fn in_project(&self, p: ProjectId) -> impl Iterator<Item = &ActivityRow> {
        self.acts.iter().filter(move |a| a.project_id == Some(p))
    }
    /// Whether row `a` is snoozed (`row_overlay`), itself or through its parent.
    pub fn is_snoozed(&self, a: &ActivityRow) -> bool {
        let z = |id: ActivityId| self.snoozed.binary_search(&id).is_ok();
        z(a.id) || a.parent_id.is_some_and(z)
    }
    /// The rows of project `p` that are shown: snoozed rows are out until they wake.
    pub fn shown_in_project(&self, p: ProjectId) -> impl Iterator<Item = &ActivityRow> {
        self.in_project(p).filter(|a| !self.is_snoozed(a))
    }
    /// How many unsorted rows are shown (snoozed rows are out).
    pub fn shown_loose(&self) -> usize {
        let z = |id: &ActivityId| self.snoozed.binary_search(id).is_ok();
        self.loose.iter().filter(|a| !z(a)).count()
    }
    /// The live log of command watch `a`.
    /// The text of note `a` (empty without one).
    pub fn note(&self, a: ActivityId) -> &str {
        (self.notes.iter().find(|(x, _)| *x == a)).map_or("", |(_, t)| t.as_str())
    }
    pub fn log(&self, a: ActivityId) -> &[ActivityEventRow] {
        (self.logs.iter().find(|(x, _)| *x == a)).map_or(&[], |(_, v)| v.as_slice())
    }
    /// Builds the find index over these rows and the archived `projects` (O(rows): call it
    /// off the loop, where the snapshot is read).
    pub fn indexed(mut self, archived: &[neil_storage::ProjectRow]) -> Self {
        let mut all = self.projects.clone();
        all.extend(archived.iter().filter(|p| p.archived_at.is_some()).cloned());
        self.find = std::sync::Arc::new(crate::views::lanes::find::Index::build_with(
            &all,
            &self.acts,
            &self.loose,
            &self.notes,
        ));
        self
    }
    pub fn suggestion(&self, a: ActivityId) -> Option<ProjectId> {
        self.suggest.iter().find(|(x, _)| *x == a).map(|(_, p)| *p)
    }
}

/// A command to run in a pane (argv, never a shell line) with the variables to add.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub argv: Vec<String>,
    pub env: Vec<(String, String)>,
}

/// Where a repository suggestion comes from; the lists show them in this order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum RepoKind {
    /// Checked out under a work folder of this machine.
    Checkout,
    /// Named by the config (`repos`, `cloud_scope`, `[[repos]]`, the project), wildcards
    /// expanded over the repositories Neil already knows.
    Preferred,
    /// Anything else (GitHub's list).
    #[default]
    Other,
}

/// One repository suggestion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoCand {
    pub slug: String,
    pub kind: RepoKind,
}

impl RepoCand {
    pub fn new(slug: impl Into<String>, kind: RepoKind) -> Self {
        Self {
            slug: slug.into(),
            kind,
        }
    }
}

/// An item kind a plugin offers (`[[activity]]`, capability `activities`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemKindLine {
    pub plugin: String,
    /// `<plugin>.<name>`.
    pub kind: String,
    pub label: String,
}

/// An item action a plugin offers (`[[action]]` with `kind`) for the `.` menu.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemActionLine {
    pub plugin: String,
    /// The `[[activity]]` kind whose rows show it.
    pub kind: String,
    pub id: String,
    pub label: String,
    /// The menu key (a capital letter or a digit).
    pub key: Option<char>,
    /// It changes something outside Neil (needs the `request-write` grant).
    pub write: bool,
    /// Whether it may run: false for a write without the `request-write` grant.
    pub granted: bool,
}

/// One item a plugin listed (`list-items`), cleaned by the host.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ListedItem {
    pub id: String,
    pub title: String,
    pub state: neil_core::kind::ItemState,
}

/// One open pull request (`gh pr list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrLine {
    pub number: u64,
    pub title: String,
}

/// One branch of a session (docs/design/tui/05-lanes.md L14): the branch its folder is on,
/// or one the session record names (a cloud session's outcome branch), with its PRs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BranchLine {
    pub name: String,
    /// `owner/name` it lives in, when known.
    pub repo: Option<String>,
    /// Against its upstream: `↑2 ↓1`, `pushed`, `not pushed`, `upstream gone`; empty when
    /// the branch is not in a folder here (a cloud session's).
    pub sync: String,
    pub prs: Vec<PrRef>,
}

/// A pull request whose head is a session's branch (`gh pr list --head`). The number and
/// title are the subscriptions' [`neil_storage::PrMatch`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrRef {
    pub pr: neil_storage::PrMatch,
    /// `open`, `draft`, `merged` or `closed`.
    pub state: String,
}

/// A new local session over picked repositories (docs/design/tui/08-local-repos.md): each is
/// checked out (reused or cloned), the session runs in `cwd`'s, the others are added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocalStart {
    pub project: ProjectId,
    /// `owner/name`, in the order picked.
    pub repos: Vec<String>,
    /// The repository the session runs in (one of `repos`).
    pub cwd: String,
    pub prompt: String,
    /// `claude --model` (`None`: claude's own default). Remembered per spawn, so a resume
    /// repeats it.
    pub model: Option<String>,
    /// The session profile it starts from (`None`: none).
    pub profile: Option<String>,
    /// The coding agent (`None`: the profile's default).
    pub agent: Option<neil_core::Agent>,
}

/// One row of the agent picker: an agent that is installed or named in the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentChoice {
    pub agent: neil_core::Agent,
    pub label: String,
    pub mark: &'static str,
    /// The program was found; a missing one cannot be picked.
    pub installed: bool,
    /// Why it cannot be picked and how to fix it (empty when installed).
    pub hint: String,
}

impl AgentChoice {
    /// An installed agent with its built-in label and mark.
    pub fn installed(a: neil_core::Agent) -> Self {
        let b = neil_core::agents::builtin(a);
        Self {
            agent: a,
            label: b
                .as_ref()
                .map_or(a.as_str().to_string(), |b| b.label.clone()),
            mark: b.map_or("◇", |b| b.mark),
            installed: true,
            hint: String::new(),
        }
    }
    /// An agent whose program `bin` is missing.
    pub fn missing(a: neil_core::Agent, bin: &str) -> Self {
        Self {
            installed: false,
            hint: format!("{bin} not found: install it or set bin in [[agent]]"),
            ..Self::installed(a)
        }
    }
}

pub trait Store: Send + Sync {
    fn snapshot(&self) -> Result<Snapshot, String>;
    /// The coding agents installed on this machine and the default one (a probe: runs on
    /// a job). The default impl knows only Claude.
    fn agents(&self) -> (Vec<AgentChoice>, neil_core::Agent) {
        (
            vec![AgentChoice::installed(neil_core::Agent::Claude)],
            neil_core::Agent::Claude,
        )
    }
    /// Live session grants (`docs/GRANTS.md`), oldest first.
    fn grants(&self) -> Result<Vec<neil_orchestrator::grants::Grant>, String> {
        Ok(vec![])
    }
    /// The MCP call session `s` waits on, or why it cannot get a grant now.
    fn grant_call(
        &self,
        _s: &neil_core::SessionId,
    ) -> Result<neil_orchestrator::grants::Pending, String> {
        Err("grants are not available here".into())
    }
    /// Creates a grant (local terminal UI only) and answers the waiting prompt once.
    fn grant_create(&self, _spec: neil_orchestrator::grants::Spec) -> Result<String, String> {
        Err("grants are not available here".into())
    }
    /// Revokes one grant (`Some(id)`) or all (`None`); how many.
    fn grant_revoke(&self, _id: Option<&str>) -> Result<usize, String> {
        Err("grants are not available here".into())
    }
    /// Handoff links Neil recorded (S4, its own database only).
    fn handoff_links(&self) -> Result<Vec<neil_orchestrator::handoff::Link>, String> {
        Ok(vec![])
    }
    /// The read-only local-to-cloud checks of local session `s` and its brief (no model).
    fn handoff_checks(
        &self,
        _s: &neil_core::SessionId,
    ) -> Result<(Vec<neil_orchestrator::handoff::Check>, String), String> {
        Err("handoff is not available here".into())
    }
    /// Sends the "commit and push" request to local session `s` (a line in its pane).
    fn handoff_ask_push(&self, _s: &neil_core::SessionId) -> Result<String, String> {
        Err("handoff is not available here".into())
    }
    /// Starts the cloud session that continues local session `s` with `brief`; links both.
    fn handoff_cloud(&self, _s: &neil_core::SessionId, _brief: &str) -> Result<String, String> {
        Err("handoff is not available here".into())
    }
    /// Where cloud session `s` would land on this machine (read-only).
    fn handoff_route(
        &self,
        _s: &neil_core::SessionId,
    ) -> Result<neil_orchestrator::branch_here::LocalRoute, String> {
        Err("handoff is not available here".into())
    }
    /// Continues cloud session `s` here: teleport (`true`) or a new session alongside.
    fn handoff_local(&self, _s: &neil_core::SessionId, _teleport: bool) -> Result<String, String> {
        Err("handoff is not available here".into())
    }
    /// Every PR subscription with its cached poll result (`pr_subs`).
    fn pr_subs(&self) -> Result<Vec<neil_storage::PrSubRow>, String> {
        Ok(vec![])
    }
    /// The config's `[[subscription]]` entries (read-only here).
    fn config_subs(&self) -> Vec<ConfigSubLine> {
        vec![]
    }
    /// Creates (`id == 0`) or changes a PR subscription; returns its id. Validates first.
    fn pr_sub_save(&self, _s: &neil_storage::PrSubRow) -> Result<i64, String> {
        Err("subscriptions are not available here".into())
    }
    fn pr_sub_remove(&self, _id: i64) -> Result<(), String> {
        Err("subscriptions are not available here".into())
    }
    fn pr_sub_pause(&self, _id: i64, _paused: bool) -> Result<(), String> {
        Err("subscriptions are not available here".into())
    }
    /// The labels of `repo` (`gh label list`, read-only), sorted.
    fn repo_labels(&self, _repo: &str) -> Result<Vec<String>, String> {
        Err("gh is not available here: type the label".into())
    }
    /// `to == None`: back to Unsorted.
    /// The branches and PRs of session activity `a` (a Local or Cloud one), sorted by name.
    /// BLOCKS (git, `gh`): a job thread only. Read-only: never fetches, pushes or writes.
    fn session_refs(&self, _a: &ActivityRow) -> Result<Vec<BranchLine>, String> {
        Ok(vec![])
    }
    /// The token usage of a local codex or gemini session, read from that agent's own
    /// session files (`neil_core::ledger::agents`). `None`: no file, or no reader here.
    /// BLOCKS (disk): a job thread only. Read-only.
    fn agent_usage(&self, _a: &ActivityRow) -> Option<neil_core::ledger::agents::AgentUsage> {
        None
    }
    fn file(&self, activity: ActivityId, to: Option<ProjectId>) -> Result<(), String>;
    fn create_project(&self, name: &str, note: &str, repos: &[String])
    -> Result<ProjectId, String>;
    /// `neil plan "<prompt>" --json` (closed step set, no tools, cost cap). Long: minutes.
    fn plan(&self, _prompt: &str) -> Result<Plan, String> {
        Err("planning is not available here".into())
    }
    /// Ends the running [`Store::plan`] child at once (Esc while planning). No-op when none runs.
    fn plan_cancel(&self) {}
    /// Runs a confirmed plan (its steps, then its sessions). Returns one line per step.
    fn apply(&self, _plan: &Plan) -> Result<Vec<String>, String> {
        Err("running a plan is not available here".into())
    }
    /// Adds one activity (terminal, watched PR, command watch) to `project`: the same steps
    /// as a plan, one at a time.
    fn add_activity(
        &self,
        _project: ProjectId,
        _step: &neil_core::plan::Step,
    ) -> Result<String, String> {
        Err("adding an activity is not available here".into())
    }
    /// Archives an activity (and what is filed under it): it leaves every list and what runs
    /// behind it stops (a session, a watch). Returns the status line. Blocks.
    fn archive_activity(&self, _a: ActivityId) -> Result<String, String> {
        Err("archiving is not available here".into())
    }
    /// Archives a project, its sub-projects and every activity in them. Blocks.
    fn archive_project(&self, _p: ProjectId) -> Result<String, String> {
        Err("archiving is not available here".into())
    }
    /// Creates a project under `parent` (`None`: top level). Blocks.
    fn create_project_under(
        &self,
        _name: &str,
        _parent: Option<ProjectId>,
    ) -> Result<ProjectId, String> {
        Err("creating a project is not available here".into())
    }
    /// Renames a project. Blocks.
    fn rename_project(&self, _id: ProjectId, _name: &str) -> Result<(), String> {
        Err("renaming a project is not available here".into())
    }
    /// Deletes a project and its sub-projects; their activities become unassigned. Blocks.
    fn delete_project(&self, _id: ProjectId) -> Result<(), String> {
        Err("deleting a project is not available here".into())
    }
    /// Moves a project under `parent` (`None`: top level); a cycle is refused. Blocks.
    fn move_project(&self, _id: ProjectId, _parent: Option<ProjectId>) -> Result<(), String> {
        Err("moving a project is not available here".into())
    }
    /// Files each activity (its children follow) into `project`; returns how many moved. Blocks.
    fn assign(&self, _acts: &[ActivityId], _project: ProjectId) -> Result<usize, String> {
        Err("assigning activities is not available here".into())
    }
    /// Starts a local or cloud session in `project` with `prompt`. Returns one line. Blocks.
    fn start_session(
        &self,
        _project: ProjectId,
        _prompt: &str,
        _cloud: bool,
    ) -> Result<String, String> {
        Err("starting a session is not available here".into())
    }
    /// The repositories a new local session (or a PR watch) in `project` may use, from this
    /// machine and config (scope applied, no network), best first: checked out, then the
    /// configured preferences. Blocks.
    fn local_repos(&self, _project: ProjectId) -> Vec<RepoCand> {
        Vec::new()
    }
    /// The open pull requests of `repo` (`owner/name`), newest first (gh CLI; Neil reads no
    /// token). `Err`: why none can be listed. Blocks (network).
    fn open_prs(&self, _repo: &str) -> Result<Vec<PrLine>, String> {
        Err("listing pull requests is not available here".into())
    }
    /// How pull request `repo`#`number` stands (state, CI, review, mergeability; gh CLI,
    /// read-only). `None`: not known (gh missing, signed out, offline). Blocks (network).
    fn pr_status(&self, _repo: &str, _number: u64) -> Option<neil_core::pr_status::PrStatus> {
        None
    }
    /// The latest runs of Run row `a` in `repo` (gh CLI through the read-only runner; its
    /// spec is read from `activity_spec`), or why there is none. Blocks (network).
    fn runs(&self, _a: ActivityId, _repo: &str) -> Result<neil_core::run::RunRead, String> {
        Err("reading runs is not available here".into())
    }
    /// The failed log of run `id` of `repo`, cleaned and capped (64 KiB). Blocks (network).
    fn run_log(&self, _repo: &str, _id: u64) -> Result<String, String> {
        Err("reading logs is not available here".into())
    }
    /// The `job · step` of the first failed step of run `id` (a bonus: `None` when the log
    /// does not say). Blocks (network).
    fn run_failed_step(&self, _repo: &str, _id: u64) -> Option<String> {
        None
    }
    /// The state stored for a polled row (`activity_state`), when there is one.
    fn activity_state_get(&self, _a: ActivityId) -> Option<neil_core::kind::ItemState> {
        None
    }
    /// One OS notification (title, one line); the desktop sends it through the notify path
    /// (its quiet hours and mute apply). A failed send costs nothing.
    fn notify_failure(&self, _title: &str, _body: &str) {}
    /// Stores the last known state of a polled row (`activity_state`; the poll's job, the
    /// leader instance only). Blocks.
    fn activity_state_put(
        &self,
        _a: ActivityId,
        _s: &neil_core::kind::ItemState,
    ) -> Result<(), String> {
        Ok(())
    }
    /// The open issues of `repo` (`owner/name`), the user's own first (gh CLI, read-only;
    /// titles redacted). `Err`: why none can be listed. Blocks (network).
    fn open_issues(&self, _repo: &str) -> Result<Vec<PrLine>, String> {
        Err("listing issues is not available here".into())
    }
    /// How issue `repo`#`number` stands (gh CLI, read-only). `None`: not known (gh missing,
    /// signed out, offline). Blocks (network).
    fn issue_state(&self, _repo: &str, _number: u64) -> Option<neil_core::kind::ItemState> {
        None
    }
    /// The brief of issue `repo`#`number` for a session: title, address and at most 4,000
    /// characters of its body, redacted (gh CLI, read-only). Blocks (network).
    fn issue_brief(&self, _repo: &str, _number: u64) -> Result<String, String> {
        Err("reading an issue is not available here".into())
    }
    /// Starts a local or cloud session in `project` with `prompt` and files it under row
    /// `parent` (a kind with `parent_of_sessions`). Returns one line. Blocks.
    fn start_under(
        &self,
        _parent: ActivityId,
        _project: ProjectId,
        _prompt: &str,
        _cloud: bool,
    ) -> Result<String, String> {
        Err("starting a session is not available here".into())
    }
    /// The item kinds of the running plugins granted `activities` (no plugin call). Blocks
    /// briefly (a lock).
    fn item_kinds(&self) -> Vec<ItemKindLine> {
        Vec::new()
    }
    /// The items of `kind` that match `query`: one plugin call, bounded by a timeout
    /// (`Err("plugin did not answer")`). Blocks: a job thread only.
    fn list_items(
        &self,
        _plugin: &str,
        _kind: &str,
        _query: &str,
    ) -> Result<Vec<ListedItem>, String> {
        Err("no plugin lists items here".into())
    }
    /// The item actions of the running plugins granted `activities` (no plugin call), for
    /// the `.` menu of an item row. Blocks briefly (a lock).
    fn item_actions(&self) -> Vec<ItemActionLine> {
        Vec::new()
    }
    /// Runs item action `action` of `kind` on item `id`: one plugin call, bounded by a
    /// deadline. `Ok(Some(state))`: the plugin answered with the item's new state.
    /// `Ok(None)`: done, the next poll shows the change. Blocks: a job thread only.
    fn run_item_action(
        &self,
        _plugin: &str,
        _kind: &str,
        _id: &str,
        _action: &str,
    ) -> Result<Option<neil_core::kind::ItemState>, String> {
        Err("no plugin runs actions here".into())
    }
    /// Files session row `child` under row `parent` (a kind with `parent_of_sessions`;
    /// `views::lanes::kinds::can_nest` checks first). Blocks.
    /// An action on a service row: start or stop, restart, open its port, "start with
    /// Neil" (`views::lanes::kinds::service`). The status line.
    fn service(
        &self,
        _a: ActivityId,
        _act: neil_orchestrator::service::Act,
    ) -> Result<String, String> {
        Err("Services run only in the app".into())
    }
    /// The saved commands of the project named `project` with `repos` (`[[command]]`, then
    /// the first checkout's `.neil/commands.toml`, read only), and a problem with that file.
    /// Blocks (a file read).
    fn commands(
        &self,
        _project: &str,
        _repos: &[String],
    ) -> Result<(Vec<neil_core::commands::Command>, Option<String>), String> {
        Err("Saved commands run only in the app".into())
    }
    /// Makes one change to the saved commands of the user's config file (never a
    /// repository's), checked first, written through a temporary file. The status line.
    /// Blocks (file I/O).
    fn edit_command(&self, _e: &neil_core::commands::Edit) -> Result<String, String> {
        Err("Saved commands are edited only in the app".into())
    }
    /// Starts command `c` in `project` as a service row (one row per command: run again, it
    /// restarts). `repo`: the project's first repository. The status line. Blocks (a fork).
    fn run_command(
        &self,
        _project: ProjectId,
        _c: &neil_core::commands::Command,
        _repo: Option<String>,
    ) -> Result<String, String> {
        Err("Commands run only in the app".into())
    }
    fn nest(&self, _child: ActivityId, _parent: ActivityId) -> Result<(), String> {
        Err("filing under a row is not available here".into())
    }
    /// Sets the state of one Slack mention (`mention`). Blocks.
    fn mention_state(
        &self,
        _channel: &str,
        _ts: &str,
        _state: neil_storage::MentionState,
    ) -> Result<(), String> {
        Err("the mention inbox is not available here".into())
    }
    /// Hides row `a` until `until` (unix seconds; `row_overlay`). Blocks.
    fn row_snooze(&self, _a: ActivityId, _until: i64) -> Result<(), String> {
        Err("snoozing is not available here".into())
    }
    /// Seconds east of UTC of the person's zone (the remind prompt's `tomorrow 9`). The
    /// default is UTC.
    fn utc_offset(&self) -> i64 {
        0
    }
    /// Sets (`Some`) or clears the reminder of row `a` (`row_overlay`). Blocks.
    fn row_remind(&self, _a: ActivityId, _at: Option<i64>, _text: &str) -> Result<(), String> {
        Err("reminders are not available here".into())
    }
    /// The user's GitHub repositories in scope (gh CLI; Neil reads no token). `None`: gh is
    /// missing or not signed in. Blocks (network).
    fn gh_repos(&self) -> Option<Vec<String>> {
        None
    }
    /// Checks out every repository of `s` (reuse or clone; `progress` gets git's lines) and
    /// starts the local session in `project`. Returns one line. Blocks (minutes for a clone).
    fn start_local(
        &self,
        _s: &LocalStart,
        _progress: &(dyn Fn(String) + Sync),
    ) -> Result<String, String> {
        Err("starting a session is not available here".into())
    }
    fn accounts(&self) -> Vec<AccountLine> {
        Vec::new()
    }
    /// Asks the account's own `claude auth status` (a child process; never a file read).
    fn auth_status(&self, _account: &str) -> String {
        "unknown".into()
    }
    /// The argv and environment of `claude auth login` for an account; run in a `TermPane`.
    fn login(&self, _account: &str) -> Option<Login> {
        None
    }
    /// Writes `[profiles.<name>]` (`claude_config_dir = "~/.claude-<name>"`) to the user's
    /// config; never overwrites an existing profile. Returns the summary line.
    fn add_account(&self, _name: &str) -> Result<String, String> {
        Err("adding an account is not available here".into())
    }
    fn prompts(&self) -> Vec<PromptLine> {
        Vec::new()
    }
    /// `--model` values earlier sessions were started with, last used first.
    fn recent_models(&self) -> Vec<String> {
        Vec::new()
    }
    /// Saves prompt `name` (a file in the prompts folder), replacing one of that name.
    fn prompt_save(&self, _name: &str, _body: &str) -> Result<(), String> {
        Err("prompts are not available here".into())
    }
    /// Deletes the saved prompt `name`.
    fn prompt_remove(&self, _name: &str) -> Result<(), String> {
        Err("prompts are not available here".into())
    }
    /// The session profiles, most recently used first (the example one is written when
    /// none exist). Blocks (files, storage).
    fn session_profiles(&self) -> Result<Vec<SessionProfile>, String> {
        Ok(Vec::new())
    }
    /// The file of session profile `name` (to open in `$EDITOR`), created with a stub
    /// when `create` (refused when it exists). Blocks.
    fn session_profile_file(&self, _name: &str, _create: bool) -> Result<PathBuf, String> {
        Err("session profiles are not available here".into())
    }
    fn session_profile_rename(&self, _from: &str, _to: &str) -> Result<(), String> {
        Err("session profiles are not available here".into())
    }
    fn session_profile_remove(&self, _name: &str) -> Result<(), String> {
        Err("session profiles are not available here".into())
    }
    /// Starts a loose local session (in no project) from session profile `name`: its
    /// working folder, else a fresh scratch folder. Returns one line. Blocks.
    fn start_quick(&self, _name: &str) -> Result<String, String> {
        Err("starting a session is not available here".into())
    }
}

/// The PRs whose review is requested from the user: the matches of the active "review
/// requested" subscriptions, as `owner/name#12` in lower case.
pub fn review_wanted(subs: &[neil_storage::PrSubRow]) -> Vec<String> {
    let mut v: Vec<String> = (subs.iter())
        .filter(|s| s.condition == "review" && !s.paused)
        .flat_map(|s| {
            let repo = s.repo.to_ascii_lowercase();
            s.matches
                .iter()
                .map(move |m| format!("{repo}#{}", m.number))
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}

impl Store for neil_storage::Db {
    fn activity_state_put(
        &self,
        a: ActivityId,
        st: &neil_core::kind::ItemState,
    ) -> Result<(), String> {
        neil_storage::Db::activity_state_put(self, a, st).map_err(e)
    }
    fn nest(&self, child: ActivityId, parent: ActivityId) -> Result<(), String> {
        self.activity_nest(child, parent, time_now()).map_err(e)
    }
    fn mention_state(
        &self,
        channel: &str,
        ts: &str,
        state: neil_storage::MentionState,
    ) -> Result<(), String> {
        match self.mention_set_state(channel, ts, state) {
            Ok(true) => Ok(()),
            Ok(false) => Err("that mention is gone".into()),
            Err(x) => Err(e(x)),
        }
    }
    fn row_snooze(&self, a: ActivityId, until: i64) -> Result<(), String> {
        self.row_overlay_snooze(a, until).map_err(e)
    }
    fn row_remind(&self, a: ActivityId, at: Option<i64>, text: &str) -> Result<(), String> {
        neil_storage::Db::row_remind(self, a, at, text).map_err(e)
    }
    fn activity_state_get(&self, a: ActivityId) -> Option<neil_core::kind::ItemState> {
        neil_storage::Db::activity_state(self, a).ok().flatten()
    }
    fn pr_subs(&self) -> Result<Vec<neil_storage::PrSubRow>, String> {
        neil_storage::Db::pr_subs(self).map_err(e)
    }
    fn pr_sub_save(&self, s: &neil_storage::PrSubRow) -> Result<i64, String> {
        s.validate()?;
        self.pr_sub_put(s, time_now()).map_err(e)
    }
    fn pr_sub_remove(&self, id: i64) -> Result<(), String> {
        neil_storage::Db::pr_sub_remove(self, id)
            .map(|_| ())
            .map_err(e)
    }
    fn pr_sub_pause(&self, id: i64, paused: bool) -> Result<(), String> {
        self.pr_sub_set_paused(id, paused).map_err(e)
    }
    fn snapshot(&self) -> Result<Snapshot, String> {
        use neil_storage::ActivityScope;
        let now = time_now();
        // Derive first, so a session that appeared since the last read has its activity.
        self.activities_refresh(&[], now).map_err(e)?;
        let un = self.unsorted_with_suggestions().map_err(e)?;
        let acts = self.activities(ActivityScope::All).map_err(e)?;
        let candidates = candidates(&acts, |_| true);
        let logs = logs(self, &acts);
        let profiled: std::collections::HashSet<String> =
            self.profiled_sessions().map_err(e)?.into_iter().collect();
        let loose = (acts.iter())
            .filter(|a| a.kind == neil_core::project::ActivityKind::Local)
            .filter(|a| a.project_id.is_none() && a.parent_id.is_none())
            .filter(|a| profiled.contains(&a.key))
            .map(|a| a.id)
            .collect();
        let by_agent: std::collections::HashMap<String, neil_core::Agent> =
            (self.agent_sessions().map_err(e)?.into_iter())
                .filter_map(|(id, a)| Some((id, a.parse().ok()?)))
                .collect();
        let agents: Vec<(ActivityId, neil_core::Agent)> = (acts.iter())
            .filter(|a| a.kind == neil_core::project::ActivityKind::Local)
            .filter_map(|a| Some((a.id, *by_agent.get(&a.key)?)))
            .collect();
        let opencode = (agents.iter())
            .filter(|(_, a)| *a == neil_core::Agent::Opencode)
            .map(|(id, _)| *id)
            .collect();
        let (projects, archived): (Vec<_>, Vec<_>) = (self.projects_all().map_err(e)?)
            .into_iter()
            .partition(|p| p.archived_at.is_none());
        let states = self.activity_states().map_err(e)?;
        let mut notes = vec![];
        for a in acts
            .iter()
            .filter(|a| a.kind == neil_core::project::ActivityKind::Note)
        {
            if let Some(t) = self.activity_spec(a.id).map_err(e)? {
                notes.push((a.id, crate::views::lanes::kinds::note::text_of(&t)));
            }
        }
        let mentions = (self.mention_thread_rows().map_err(e)?.into_iter())
            .map(|t| (format!("{}:{}", t.newest.channel, t.thread), t))
            .collect();
        let mut tokens = vec![];
        for p in acts.iter().filter(|a| a.kind.spec().parent_of_sessions) {
            let ids: Vec<String> = (acts.iter())
                .filter(|c| c.parent_id == Some(p.id) && c.kind.is_session())
                .map(|c| c.key.clone())
                .collect();
            let t = self.session_tokens(&ids).map_err(e)?;
            tokens.push((p.id, t, ids.len()));
        }
        let review = review_wanted(&neil_storage::Db::pr_subs(self).map_err(e)?);
        let snoozed = self.rows_snoozed(now).map_err(e)?;
        let reminders = (self.reminders_due(i64::MAX, 500).map_err(e)?.into_iter())
            .map(|r| (r.activity_id, r.remind_at, r.text))
            .collect();
        let s = Snapshot {
            snoozed,
            reminders,
            states,
            services: Vec::new(),
            tokens,
            notes,
            mentions,
            review,
            projects,
            acts,
            candidates,
            logs,
            loose,
            opencode,
            agents,
            suggest: un
                .into_iter()
                .filter_map(|(a, p)| Some((a.id, p?)))
                .collect(),
            now,
            find: Default::default(),
        };
        Ok(s.indexed(&archived))
    }
    fn file(&self, activity: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.activity_file(activity, to, time_now())
            .map(|_| ())
            .map_err(e)
    }
    fn create_project(
        &self,
        name: &str,
        note: &str,
        repos: &[String],
    ) -> Result<ProjectId, String> {
        self.project_create(name, note, None, repos, time_now())
            .map_err(e)
    }
    fn create_project_under(
        &self,
        name: &str,
        parent: Option<ProjectId>,
    ) -> Result<ProjectId, String> {
        self.project_create_under(name, parent, time_now())
            .map_err(e)
    }
    fn rename_project(&self, id: ProjectId, name: &str) -> Result<(), String> {
        match self.project_rename(id, name) {
            Ok(true) => Ok(()),
            Ok(false) => Err("no such project".into()),
            Err(x) => Err(e(x)),
        }
    }
    fn delete_project(&self, id: ProjectId) -> Result<(), String> {
        match self.project_delete(id) {
            Ok(true) => Ok(()),
            Ok(false) => Err("no such project".into()),
            Err(x) => Err(e(x)),
        }
    }
    fn move_project(&self, id: ProjectId, parent: Option<ProjectId>) -> Result<(), String> {
        match self.project_set_parent(id, parent) {
            Ok(true) => Ok(()),
            Ok(false) => Err("no such project".into()),
            Err(x) => Err(e(x)),
        }
    }
    fn archive_activity(&self, a: ActivityId) -> Result<String, String> {
        archive_rows(self, a, &|_| Ok(()))
    }
    fn archive_project(&self, p: ProjectId) -> Result<String, String> {
        archive_project_with(self, p, &|a| archive_rows(self, a, &|_| Ok(())).map(|_| ()))
    }
    fn assign(&self, acts: &[ActivityId], project: ProjectId) -> Result<usize, String> {
        let now = time_now();
        let mut n = 0;
        for a in acts {
            if self.activity_file(*a, Some(project), now).map_err(e)? {
                n += 1;
            }
        }
        Ok(n)
    }
}

/// The live logs the snapshot carries: one per command watch.
fn logs(db: &neil_storage::Db, acts: &[ActivityRow]) -> Vec<(ActivityId, Vec<ActivityEventRow>)> {
    use neil_core::project::ActivityKind as K;
    (acts.iter().filter(|a| a.kind == K::WatchCmd))
        .filter_map(|a| Some((a.id, db.activity_log(a.id, LOG_ROWS).ok()?)))
        .filter(|(_, v)| !v.is_empty())
        .collect()
}

/// Archives activity `a` and what hangs under it in the database: the rows leave every list;
/// a session's row is archived with it (it is not listed again); a watched PR is no longer
/// polled (its `watch_prs` row goes); a command watch is no longer scheduled (the scheduler
/// reads only listed activities). `stop` ends the session behind a Local/Cloud row first
/// (the orchestrator's archive: it stops the process); when it fails nothing is archived.
pub fn archive_rows(
    db: &neil_storage::Db,
    a: ActivityId,
    stop: &dyn Fn(&neil_core::SessionId) -> Result<(), String>,
) -> Result<String, String> {
    use neil_core::project::ActivityKind as K;
    let now = time_now();
    let rows = db.activity_subtree(a).map_err(e)?;
    let Some(first) = rows.first() else {
        return Err("no such activity".into());
    };
    let line = format!("Archived {}", first.title);
    for r in &rows {
        if r.kind.is_session()
            && let Ok(id) = r.key.parse::<neil_core::SessionId>()
        {
            stop(&id)?;
        }
    }
    db.activity_archive(a, now).map_err(e)?;
    for r in &rows {
        if r.kind.is_session()
            && let Ok(id) = r.key.parse::<neil_core::SessionId>()
        {
            // Already archived by `stop`, or gone: the row is what the lanes read.
            let _ = db.archive(&id, now);
        }
        if r.kind == K::WatchPr
            && let Some((repo, n)) = r.key.split_once('#')
            && let Ok(n) = n.parse::<u64>()
        {
            db.watch_pr_remove(repo, n).map_err(e)?;
        }
    }
    Ok(line)
}

/// Archives `p`, its sub-projects (deepest first) and every activity of them with `one`.
pub fn archive_project_with(
    db: &neil_storage::Db,
    p: ProjectId,
    one: &dyn Fn(ActivityId) -> Result<(), String>,
) -> Result<String, String> {
    let all = db.projects_all().map_err(e)?;
    let parents: Vec<(ProjectId, Option<ProjectId>)> =
        all.iter().map(|x| (x.id, x.parent_id)).collect();
    let mut tree = vec![p];
    let mut i = 0;
    while i < tree.len() {
        let at = tree[i];
        tree.extend(parents.iter().filter(|x| x.1 == Some(at)).map(|x| x.0));
        i += 1;
    }
    if !all.iter().any(|x| x.id == p && x.archived_at.is_none()) {
        return Err("no such project".into());
    }
    let now = time_now();
    for id in tree.iter().rev() {
        for a in db
            .activities(neil_storage::ActivityScope::Project(*id))
            .map_err(e)?
        {
            // A parent's archive already took its children.
            if let Err(x) = one(a.id)
                && x != "no such activity"
            {
                return Err(x);
            }
        }
        db.project_archive(*id, Some(now)).map_err(e)?;
    }
    let name = all
        .iter()
        .find(|x| x.id == p)
        .map_or("", |x| x.name.as_str());
    Ok(format!("Archived project {name}"))
}

/// The picker's candidates: unassigned top-level Local/Cloud activities that `keep` lets
/// through, Cloud first, then Local, each in `acts` order.
pub fn candidates(acts: &[ActivityRow], keep: impl Fn(&ActivityRow) -> bool) -> Vec<ActivityId> {
    use neil_core::project::ActivityKind as K;
    let pick = |k: K| {
        acts.iter()
            .filter(|a| a.kind == k && a.project_id.is_none() && a.parent_id.is_none())
            .filter(|a| keep(a))
            .map(|a| a.id)
            .collect::<Vec<_>>()
    };
    let mut v = pick(K::Cloud);
    v.extend(pick(K::Local));
    v
}

pub fn time_now() -> i64 {
    // Debug builds only: snapshot tests pin the clock (`NEIL_TEST_NOW`, unix seconds).
    #[cfg(debug_assertions)]
    if let Some(t) = std::env::var("NEIL_TEST_NOW")
        .ok()
        .and_then(|v| v.parse().ok())
    {
        return t;
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub type Shared = Arc<dyn Store>;
