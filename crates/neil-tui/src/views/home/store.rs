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
use neil_storage::{ActivityRow, ProjectRow};
use std::sync::Arc;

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
    pub now: i64,
}

impl Snapshot {
    pub fn unsorted(&self) -> impl Iterator<Item = &ActivityRow> {
        self.acts.iter().filter(|a| a.project_id.is_none())
    }
    pub fn in_project(&self, p: ProjectId) -> impl Iterator<Item = &ActivityRow> {
        self.acts.iter().filter(move |a| a.project_id == Some(p))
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

/// One open pull request (`gh pr list`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrLine {
    pub number: u64,
    pub title: String,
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
}

pub trait Store: Send + Sync {
    fn snapshot(&self) -> Result<Snapshot, String>;
    /// `to == None`: back to Unsorted.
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
    /// Saves prompt `name` (a file in the prompts folder), replacing one of that name.
    fn prompt_save(&self, _name: &str, _body: &str) -> Result<(), String> {
        Err("prompts are not available here".into())
    }
    /// Deletes the saved prompt `name`.
    fn prompt_remove(&self, _name: &str) -> Result<(), String> {
        Err("prompts are not available here".into())
    }
}

fn e(x: impl std::fmt::Display) -> String {
    x.to_string()
}

impl Store for neil_storage::Db {
    fn snapshot(&self) -> Result<Snapshot, String> {
        use neil_storage::ActivityScope;
        let now = time_now();
        // Derive first, so a session that appeared since the last read has its activity.
        self.activities_refresh(&[], now).map_err(e)?;
        let un = self.unsorted_with_suggestions().map_err(e)?;
        let acts = self.activities(ActivityScope::All).map_err(e)?;
        let candidates = candidates(&acts, |_| true);
        Ok(Snapshot {
            projects: self
                .projects_all()
                .map_err(e)?
                .into_iter()
                .filter(|p| p.archived_at.is_none())
                .collect(),
            acts,
            candidates,
            suggest: un
                .into_iter()
                .filter_map(|(a, p)| Some((a.id, p?)))
                .collect(),
            now,
        })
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
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub type Shared = Arc<dyn Store>;
