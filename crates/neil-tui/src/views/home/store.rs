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
        Ok(Snapshot {
            projects: self
                .projects_all()
                .map_err(e)?
                .into_iter()
                .filter(|p| p.archived_at.is_none())
                .collect(),
            acts: self.activities(ActivityScope::All).map_err(e)?,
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
}

pub fn time_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub type Shared = Arc<dyn Store>;
