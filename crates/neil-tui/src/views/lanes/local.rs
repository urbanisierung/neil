//! New local Claude session (docs/design/tui/08-local-repos.md): pick the repositories
//! (filter as you type, `Space` marks several), then the one the session runs in when there
//! are several (the others go to `claude --add-dir`), then the prompt (saved prompts are
//! listed under it: `→` takes one). Opened from the add-activity picker, `L` in the lanes
//! and Ctrl+K "lanes: new local session".
//!
//! The same flow watches a pull request ([`Purpose::WatchPr`]): pick one repository from the
//! same suggestions, then one of its open pull requests (typing a number works too).
//!
//! Suggestions come best first: checked out on this machine, then the config's preferences,
//! then GitHub's list; typing filters them fuzzily (in memory, on the loop).
//!
//! Every read and the start run off the loop ([`Job`]): the list fills in two answers
//! (config and this machine, then GitHub); a clone sends git's progress lines.

use super::Msg as Lanes;
use crate::ui::vlist::{ListState, VList};
use crate::ui::{Node, Role, col, modal, text};
use crate::views::home::store::{
    AgentChoice, LocalStart, PrLine, PromptLine, RepoCand, RepoKind, Store,
};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::Agent;
use neil_core::onboard::pick::fuzzy_score;
use neil_core::project::ProjectId;
use neil_ui::stage::keys::lanes as hints;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;

pub const ID: &str = "lanes.local";

/// Model suggestions after the ones used before (`claude --model` takes these aliases).
const MODEL_ALIASES: [&str; 3] = ["opus", "sonnet", "haiku"];

/// The row for "no `--model` flag".
const DEFAULT_MODEL: &str = "default";

/// A typed model name: no spaces, no leading dash (it must not read as another flag).
fn typed_model(t: &str) -> Option<String> {
    let t = t.trim();
    (!t.is_empty() && !t.starts_with('-') && !t.contains(char::is_whitespace))
        .then(|| t.to_string())
}

/// Saved prompts listed under the prompt field.
const PROMPT_ROWS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Purpose {
    /// A new local session.
    #[default]
    Local,
    /// Watch a pull request: one repository, then one of its open pull requests.
    WatchPr,
    /// Add an issue: one repository (skipped when the project has one), then one of its
    /// open issues, the user's own first; `owner/name#12` typed in full works too.
    Issue,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Repos,
    /// Which picked repository is the working folder (only with two or more).
    Cwd,
    /// Which coding agent (only with more than one installed, and none preset).
    Agent,
    /// Which model (`claude --model`): last used first, then the aliases; typing filters or
    /// names another.
    Model,
    /// Which session profile it starts from (only when there are profiles).
    Profile,
    Prompt,
    /// The checkouts and the start run; progress lines arrive.
    Starting,
    /// Watch: the open pull requests of the picked repository.
    Pr,
}

/// Work off the loop; the test driver runs [`State::pending`] itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Load(ProjectId),
    Gh,
    Prompts,
    Models,
    Profiles,
    Agents,
    Prs(String),
    /// The open issues of a repository (in the `prs` list: number and title).
    Issues(String),
    Start(LocalStart),
}

#[derive(Debug, Default)]
pub struct State {
    pub project: ProjectId,
    pub purpose: Purpose,
    pub step: Step,
    /// Every candidate, unique (case-insensitive), best first (by [`RepoKind`], then as
    /// they arrived).
    pub cands: Vec<RepoCand>,
    pub filter: String,
    /// Picked, in the order marked.
    pub marked: Vec<String>,
    /// Row in [`State::rows`] (Repos), `marked` (Cwd), [`State::pr_rows`] (Pr) or
    /// [`State::prompt_rows`] (Prompt).
    pub sel: usize,
    /// The working folder: an index into `marked`.
    pub cwd: usize,
    pub prompt: String,
    pub loading_local: bool,
    pub loading_gh: bool,
    pub gh_missing: bool,
    /// Watch: the repository picked, and its open pull requests (`None`: loading).
    pub repo: String,
    pub prs: Option<Result<Vec<PrLine>, String>>,
    /// Saved prompts.
    pub prompts: Vec<PromptLine>,
    /// Models earlier sessions started with, last used first.
    pub recent: Vec<String>,
    /// The model step's filter / typed name, and the model picked ("" = default).
    pub model_filter: String,
    pub model: String,
    /// Session profile names, most recently used first.
    pub profiles: Vec<String>,
    /// The profile picked (`None`: none).
    pub profile: Option<String>,
    /// Agents installed or configured, and the default (job `Agents`); empty until it
    /// answers. The default is the project's last agent when it is installed.
    pub agents: Vec<AgentChoice>,
    /// The agent of the project's newest local session (set when the flow opens).
    pub last_agent: Option<Agent>,
    pub default_agent: Agent,
    /// The agent picked, or preset by `a o` (`None`: the default).
    pub agent: Option<Agent>,
    pub agent_preset: bool,
    /// Watch: what was picked; [`update`] adds the watch and closes.
    pub done: Option<(String, u64)>,
    /// Issue: the title of the one picked (empty when typed).
    pub done_title: String,
    pub progress: String,
    pub error: Option<String>,
    /// Jobs not yet handed to a runner (tests drain them).
    pub pending: Vec<Job>,
    pub list: Rc<ListState>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open(ProjectId),
    /// Watch a pull request of the project.
    OpenWatch(ProjectId),
    /// Add an issue to the project; `Some`: its only repository (the repository step is
    /// skipped).
    OpenIssue(ProjectId),
    /// Candidates from this machine and config.
    Loaded(Vec<RepoCand>),
    /// GitHub's; `None`: gh missing or signed out.
    Gh(Option<Vec<String>>),
    /// The open pull requests of a repository.
    Prs(String, Result<Vec<PrLine>, String>),
    Prompts(Vec<PromptLine>),
    Models(Vec<String>),
    /// Session profile names, most recently used first.
    Profiles(Vec<String>),
    /// The installed (or configured) agents and the default one.
    Agents(Vec<AgentChoice>, Agent),
    /// A new session of this agent (`a o`): no Agent step.
    OpenAgent(ProjectId, Agent),
    Sel(usize),
    Mark,
    Enter,
    /// `→` in the prompt: the selected saved prompt becomes the prompt.
    Fill,
    /// `Esc`: clear the filter, a step back, or close.
    Back,
    Type(Option<char>),
    Paste(String),
    Progress(String),
    Done(Result<String, String>),
}

pub fn wrap(m: Msg) -> Root {
    Root::Lanes(Lanes::Local(m))
}

fn key_of(s: &str) -> String {
    s.trim().to_ascii_lowercase()
}

/// A typed `owner/name` that can be taken as is.
fn typed_slug(t: &str) -> Option<String> {
    let t = t.trim();
    let (o, n) = t.split_once('/')?;
    neil_core::checkout::parse_remote(&format!("https://github.com/{o}/{n}")).map(|_| t.to_string())
}

/// A typed pull request number (`12` or `#12`).
fn typed_number(t: &str) -> Option<u64> {
    let t = t.trim();
    t.strip_prefix('#')
        .unwrap_or(t)
        .parse()
        .ok()
        .filter(|n| *n > 0)
}

/// `items` whose text fuzzily matches `f`, best first; ties keep their order. All of them
/// when `f` is empty.
fn fuzzy<T: Clone>(f: &str, items: &[T], text: impl Fn(&T) -> String) -> Vec<T> {
    if f.trim().is_empty() {
        return items.to_vec();
    }
    let mut v: Vec<(i64, usize, &T)> = (items.iter().enumerate())
        .filter_map(|(i, x)| fuzzy_score(f, &text(x)).map(|s| (s, i, x)))
        .collect();
    v.sort_by_key(|(s, i, _)| (std::cmp::Reverse(*s), *i));
    v.into_iter().map(|(_, _, x)| x.clone()).collect()
}

impl State {
    pub fn new(project: ProjectId) -> Self {
        Self {
            project,
            loading_local: true,
            loading_gh: true,
            pending: vec![
                Job::Load(project),
                Job::Gh,
                Job::Prompts,
                Job::Models,
                Job::Profiles,
                Job::Agents,
            ],
            ..Default::default()
        }
    }

    /// The agent the session runs: the pick, else the default.
    pub fn effective_agent(&self) -> Agent {
        self.agent.unwrap_or(self.default_agent)
    }

    /// Whether the Agent step shows: more than one agent installed or configured, none
    /// preset.
    pub fn shows_agent(&self) -> bool {
        !self.agent_preset && self.agents.len() > 1
    }

    /// The Agent rows: the agents, the default first.
    pub fn agent_rows(&self) -> Vec<Agent> {
        (std::iter::once(self.default_agent))
            .chain(
                (self.agents.iter())
                    .map(|c| c.agent)
                    .filter(|a| *a != self.default_agent),
            )
            .collect()
    }

    /// The picker row of agent `a`, if listed.
    pub fn choice(&self, a: Agent) -> Option<&AgentChoice> {
        self.agents.iter().find(|c| c.agent == a)
    }

    /// The step after the repositories (and the working folder).
    fn after_repos(&self) -> Step {
        if self.shows_agent() {
            Step::Agent
        } else {
            self.after_agent()
        }
    }

    /// The step after the agent: Model (claude only; other agents have no `--model` here).
    fn after_agent(&self) -> Step {
        if self.effective_agent() != Agent::Claude {
            self.after_cwd()
        } else {
            Step::Model
        }
    }

    /// Where Back from the first step after the agent goes.
    fn back_to_agent(&mut self) {
        self.sel = 0;
        if self.shows_agent() {
            self.step = Step::Agent;
            self.sel = (self.agent_rows().iter())
                .position(|a| *a == self.effective_agent())
                .unwrap_or(0);
        } else if self.marked.len() > 1 {
            self.step = Step::Cwd;
        } else {
            self.step = Step::Repos;
            self.marked.clear();
        }
    }

    /// The watch flow: the same repository suggestions, then pull requests.
    pub fn watch(project: ProjectId) -> Self {
        Self {
            purpose: Purpose::WatchPr,
            pending: vec![Job::Load(project), Job::Gh],
            ..Self::new(project)
        }
    }

    /// The add-an-issue flow; with `repo` (the project's only one) it starts at the list.
    pub fn issue(project: ProjectId, repo: Option<String>) -> Self {
        let mut s = Self {
            purpose: Purpose::Issue,
            pending: vec![Job::Load(project), Job::Gh],
            ..Self::new(project)
        };
        if let Some(r) = repo {
            s.pick_repo(r);
        }
        s
    }

    /// One repository picked (watch, issue): its list loads.
    fn pick_repo(&mut self, r: String) {
        self.error = None;
        self.repo = r.clone();
        self.prs = None;
        self.filter.clear();
        self.sel = 0;
        self.step = Step::Pr;
        self.pending.push(if self.purpose == Purpose::Issue {
            Job::Issues(r)
        } else {
            Job::Prs(r)
        });
    }

    /// Issue: `owner/name#12` typed in full is picked as is.
    fn typed_issue(&mut self) -> bool {
        if self.purpose != Purpose::Issue {
            return false;
        }
        match super::kinds::issue::typed(&self.filter) {
            Some((r, n)) => {
                self.done = Some((r, n));
                self.done_title.clear();
                true
            }
            None => false,
        }
    }

    /// Adds candidates (deduplicated; a better kind wins), best kind first, stable.
    pub fn add(&mut self, v: impl IntoIterator<Item = RepoCand>) {
        for c in v {
            let slug = c.slug.trim().to_string();
            if slug.is_empty() {
                continue;
            }
            match self
                .cands
                .iter_mut()
                .find(|x| key_of(&x.slug) == key_of(&slug))
            {
                Some(x) => x.kind = x.kind.min(c.kind),
                None => self.cands.push(RepoCand::new(slug, c.kind)),
            }
        }
        self.cands.sort_by_key(|c| c.kind);
    }

    /// The Repos rows: candidates matching the filter (fuzzy, best first), then the typed
    /// `owner/name` when it is not among them.
    pub fn rows(&self) -> Vec<String> {
        let slugs: Vec<String> = self.cands.iter().map(|c| c.slug.clone()).collect();
        let mut v = fuzzy(&self.filter, &slugs, Clone::clone);
        if let Some(t) = typed_slug(&self.filter)
            && !v.iter().any(|c| key_of(c) == key_of(&t))
        {
            v.push(t);
        }
        v
    }

    fn kind_of(&self, slug: &str) -> Option<RepoKind> {
        (self.cands.iter())
            .find(|c| key_of(&c.slug) == key_of(slug))
            .map(|c| c.kind)
    }

    /// The Pr rows: open pull requests matching the filter (a number matches by its
    /// digits, words fuzzily), then the typed number when it is not among them.
    pub fn pr_rows(&self) -> Vec<PrLine> {
        let all = match &self.prs {
            Some(Ok(v)) => v.as_slice(),
            _ => &[],
        };
        let f = self.filter.trim().trim_start_matches('#');
        let mut v: Vec<PrLine> = if !f.is_empty() && f.bytes().all(|b| b.is_ascii_digit()) {
            (all.iter())
                .filter(|p| p.number.to_string().starts_with(f))
                .cloned()
                .collect()
        } else {
            fuzzy(f, all, |p| format!("{} {}", p.number, p.title))
        };
        if let Some(n) = typed_number(&self.filter)
            && !v.iter().any(|p| p.number == n)
        {
            v.push(PrLine {
                number: n,
                title: String::new(),
            });
        }
        v
    }

    /// The Model rows: last used first, then claude's default (no flag), then the aliases;
    /// the typed name when it is not among them. `None` is the default.
    pub fn model_rows(&self) -> Vec<Option<String>> {
        let mut all: Vec<String> = vec![];
        let tail = std::iter::once(DEFAULT_MODEL).chain(MODEL_ALIASES);
        for m in self.recent.iter().map(String::as_str).chain(tail) {
            if !all.iter().any(|a| key_of(a) == key_of(m)) {
                all.push(m.to_string());
            }
        }
        let mut v: Vec<Option<String>> = fuzzy(&self.model_filter, &all, Clone::clone)
            .into_iter()
            .map(|m| (m != DEFAULT_MODEL).then_some(m))
            .collect();
        if let Some(t) = typed_model(&self.model_filter)
            && !v.iter().flatten().any(|m| key_of(m) == key_of(&t))
            && key_of(&t) != DEFAULT_MODEL
        {
            v.push(Some(t));
        }
        v
    }

    /// The saved prompts matching what is typed (fuzzy on name and text), best first.
    pub fn prompt_rows(&self) -> Vec<PromptLine> {
        let mut v = fuzzy(&self.prompt, &self.prompts, |p| {
            format!("{} {}", p.name, p.body)
        });
        v.truncate(PROMPT_ROWS);
        v
    }

    pub fn is_marked(&self, s: &str) -> bool {
        self.marked.iter().any(|m| key_of(m) == key_of(s))
    }

    /// The start request, once a prompt is typed.
    pub fn request(&self) -> Result<LocalStart, String> {
        let cwd = (self.marked.get(self.cwd))
            .ok_or("Pick a repository first")?
            .clone();
        let prompt = self.prompt.trim();
        if prompt.is_empty() {
            return Err("Type a prompt first".into());
        }
        let opencode = self.effective_agent() != Agent::Claude;
        Ok(LocalStart {
            project: self.project,
            agent: (self.agent.is_some() || self.agent_preset).then(|| self.effective_agent()),
            repos: self.marked.clone(),
            cwd,
            prompt: prompt.into(),
            model: (!opencode && !self.model.is_empty()).then(|| self.model.clone()),
            profile: self.profile.clone(),
        })
    }

    /// The Profile rows: the profiles, most recently used first, then "no profile" (`None`).
    pub fn profile_rows(&self) -> Vec<Option<String>> {
        (self.profiles.iter().cloned().map(Some))
            .chain([None])
            .collect()
    }

    /// The agent row to preselect: the one in use.
    fn agent_sel(&self) -> usize {
        (self.agent_rows().iter())
            .position(|a| *a == self.effective_agent())
            .unwrap_or(0)
    }

    /// Back from Profile (or Prompt without profiles): Model for claude, else further.
    fn back_from_prompt_flow(&mut self) {
        if self.effective_agent() != Agent::Claude {
            self.back_to_agent();
        } else {
            self.sel = 0;
            self.step = Step::Model;
        }
    }

    /// The step after the working folder: Profile when there are profiles.
    fn after_cwd(&self) -> Step {
        if self.profiles.is_empty() {
            Step::Prompt
        } else {
            Step::Profile
        }
    }

    fn rows_len(&self) -> usize {
        match self.step {
            Step::Repos => self.rows().len(),
            Step::Cwd => self.marked.len(),
            Step::Agent => self.agent_rows().len(),
            Step::Model => self.model_rows().len(),
            Step::Profile => self.profile_rows().len(),
            Step::Pr => self.pr_rows().len(),
            Step::Prompt => self.prompt_rows().len(),
            Step::Starting => 0,
        }
    }

    /// One reduction step of the model (no I/O): what [`update`] does to the state.
    pub fn apply(&mut self, m: Msg) {
        let len = self.rows_len();
        let watch = self.purpose != Purpose::Local;
        match m {
            Msg::Open(_)
            | Msg::OpenWatch(_)
            | Msg::OpenIssue(_)
            | Msg::OpenAgent(..)
            | Msg::Done(_) => {}
            Msg::Loaded(v) => {
                self.loading_local = false;
                self.add(v);
            }
            Msg::Gh(v) => {
                self.loading_gh = false;
                match v {
                    Some(v) => self.add(v.into_iter().map(|s| RepoCand::new(s, RepoKind::Other))),
                    None => self.gh_missing = true,
                }
            }
            Msg::Prs(repo, r) => {
                // An answer for a repository no longer picked is dropped.
                if self.step == Step::Pr && key_of(&repo) == key_of(&self.repo) {
                    self.prs = Some(r);
                    self.sel = 0;
                }
            }
            Msg::Prompts(v) => self.prompts = v,
            Msg::Models(v) => self.recent = v,
            Msg::Profiles(v) => self.profiles = v,
            Msg::Agents(v, d) => {
                let ok = |a: Agent| v.iter().any(|c| c.agent == a && c.installed);
                self.default_agent = match self.last_agent {
                    Some(l) if ok(l) => l,
                    _ => d,
                };
                self.agents = v;
            }
            Msg::Sel(i) => {
                let i = i.min(len.saturating_sub(1));
                match self.step {
                    Step::Cwd => self.cwd = i,
                    _ => self.sel = i,
                }
                self.list.follow();
            }
            Msg::Mark => {
                if self.step == Step::Repos
                    && !watch
                    && let Some(r) = self.rows().get(self.sel).cloned()
                {
                    match self.marked.iter().position(|m| key_of(m) == key_of(&r)) {
                        Some(i) => {
                            self.marked.remove(i);
                        }
                        None => self.marked.push(r),
                    }
                }
            }
            Msg::Fill => {
                if self.step == Step::Prompt
                    && let Some(p) = self.prompt_rows().get(self.sel)
                {
                    self.prompt = p.body.trim().to_string();
                    self.sel = 0;
                }
            }
            // Issue: `owner/name#12` typed in full is picked at once.
            Msg::Enter if matches!(self.step, Step::Repos | Step::Pr) && self.typed_issue() => {}
            Msg::Enter => match self.step {
                Step::Repos if watch => match self.rows().get(self.sel) {
                    Some(r) => self.pick_repo(r.clone()),
                    None => self.error = Some("No repository matches".into()),
                },
                Step::Repos => {
                    if self.marked.is_empty() {
                        match self.rows().get(self.sel) {
                            Some(r) => self.marked.push(r.clone()),
                            None => {
                                self.error = Some("No repository matches".into());
                                return;
                            }
                        }
                    }
                    self.error = None;
                    self.cwd = 0;
                    self.sel = 0;
                    if self.marked.len() > 1 {
                        self.step = Step::Cwd;
                    } else {
                        self.step = self.after_repos();
                        self.sel = self.agent_sel();
                    }
                }
                Step::Cwd => {
                    self.step = self.after_repos();
                    self.sel = self.agent_sel();
                }
                Step::Agent => {
                    let a = self.agent_rows().get(self.sel).copied();
                    if let Some(c) = a.and_then(|a| self.choice(a)).filter(|c| !c.installed) {
                        self.error = Some(c.hint.clone());
                        return;
                    }
                    self.error = None;
                    self.agent = a;
                    self.sel = 0;
                    self.step = self.after_agent();
                }
                Step::Profile => {
                    self.profile = self.profile_rows().get(self.sel).cloned().flatten();
                    self.sel = 0;
                    self.step = Step::Prompt;
                }
                Step::Model => match self.model_rows().get(self.sel) {
                    Some(m) => {
                        self.error = None;
                        self.model = m.clone().unwrap_or_default();
                        self.sel = 0;
                        self.step = self.after_cwd();
                    }
                    None => self.error = Some("Type a model name without spaces".into()),
                },
                Step::Prompt => {
                    // Nothing typed: the selected saved prompt is the prompt.
                    if self.prompt.trim().is_empty() {
                        self.apply(Msg::Fill);
                    }
                    match self.request() {
                        Ok(r) => {
                            self.error = None;
                            self.progress = "Getting the repositories…".into();
                            self.step = Step::Starting;
                            self.pending.push(Job::Start(r));
                        }
                        Err(e) => self.error = Some(e),
                    }
                }
                Step::Pr => match self.pr_rows().get(self.sel) {
                    Some(p) => {
                        self.done_title = p.title.clone();
                        self.done = Some((self.repo.clone(), p.number));
                    }
                    None => self.error = Some("Type a pull request number".into()),
                },
                Step::Starting => {}
            },
            Msg::Back => {
                self.error = None;
                match self.step {
                    Step::Repos => self.filter.clear(),
                    Step::Cwd => self.step = Step::Repos,
                    Step::Model if !self.model_filter.is_empty() => self.model_filter.clear(),
                    // A single repository taken from the selection is not kept marked.
                    Step::Model | Step::Agent => self.back_to_agent(),
                    Step::Profile => self.back_from_prompt_flow(),
                    Step::Prompt if !self.profiles.is_empty() => {
                        self.step = Step::Profile;
                        self.sel = (self.profile_rows().iter())
                            .position(|p| *p == self.profile)
                            .unwrap_or(0);
                    }
                    Step::Prompt => self.back_from_prompt_flow(),
                    Step::Pr if !self.filter.is_empty() => self.filter.clear(),
                    Step::Pr => {
                        self.step = Step::Repos;
                        self.sel = 0;
                    }
                    Step::Starting => {}
                }
            }
            // A repository name has no spaces: in the list, Space is always the mark.
            Msg::Type(Some(c)) if self.step == Step::Repos && c.is_whitespace() => {
                self.apply(Msg::Mark);
            }
            Msg::Type(c) => {
                let t = match self.step {
                    Step::Repos | Step::Pr => &mut self.filter,
                    Step::Model => &mut self.model_filter,
                    Step::Prompt => &mut self.prompt,
                    _ => return,
                };
                match c {
                    Some(c) if t.len() < 4096 => t.push(c),
                    Some(_) => {}
                    None => {
                        t.pop();
                    }
                }
                self.sel = 0;
                self.list.follow();
            }
            Msg::Paste(p) => {
                let t = match self.step {
                    Step::Repos | Step::Pr => &mut self.filter,
                    Step::Model => &mut self.model_filter,
                    Step::Prompt => &mut self.prompt,
                    _ => return,
                };
                let one_word = matches!(self.step, Step::Repos | Step::Pr);
                t.extend(
                    (p.chars())
                        .filter(|c| !c.is_control() && !(one_word && c.is_whitespace()))
                        .take(4096),
                );
                self.sel = 0;
                self.list.follow();
            }
            Msg::Progress(l) => self.progress = l,
        }
    }
}

/// Opens the flow for `project` and starts the reads.
pub fn open(app: &mut App, project: ProjectId) {
    let mut s = State::new(project);
    s.last_agent = app.home.snap.last_agent(project);
    app.lanes.local = Some(s);
    run_pending(app);
}

/// Opens the watch-a-pull-request flow for `project`.
pub fn open_watch(app: &mut App, project: ProjectId) {
    app.lanes.local = Some(State::watch(project));
    run_pending(app);
}

/// Opens the add-an-issue flow for `project` (at the list when it has one repository).
pub fn open_issue(app: &mut App, project: ProjectId) {
    let one = (app.home.snap.projects.iter())
        .find(|x| x.id == project)
        .map(|p| {
            (p.repos.iter())
                .filter(|r| !r.contains('*'))
                .cloned()
                .collect::<Vec<_>>()
        })
        .filter(|v| v.len() == 1)
        .and_then(|mut v| v.pop());
    app.lanes.local = Some(State::issue(project, one));
    run_pending(app);
}

/// Hands the pending jobs to the job runner (none in tests: they stay for the driver).
fn run_pending(app: &mut App) {
    let Some(st) = app.lanes.local.as_mut() else {
        return;
    };
    let Some(s) = app.home.store.clone() else {
        // Nothing to ask: say so instead of loading for ever.
        let prs = st.pending.iter().find_map(|j| match j {
            Job::Prs(r) | Job::Issues(r) => Some(r.clone()),
            _ => None,
        });
        st.pending.clear();
        st.apply(Msg::Loaded(vec![]));
        st.apply(Msg::Gh(None));
        if let Some(r) = prs {
            st.apply(Msg::Prs(r, Err("no store to list pull requests".into())));
        }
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
        Job::Load(p) => send(Msg::Loaded(s.local_repos(p))),
        Job::Gh => send(Msg::Gh(s.gh_repos())),
        Job::Prompts => send(Msg::Prompts(s.prompts())),
        Job::Models => send(Msg::Models(s.recent_models())),
        Job::Agents => {
            let (v, d) = s.agents();
            send(Msg::Agents(v, d));
        }
        Job::Profiles => send(Msg::Profiles(
            (s.session_profiles().unwrap_or_default().into_iter())
                .map(|p| p.name)
                .collect(),
        )),
        Job::Prs(r) => {
            let v = s.open_prs(&r);
            send(Msg::Prs(r, v));
        }
        Job::Issues(r) => {
            let v = s.open_issues(&r);
            send(Msg::Prs(r, v));
        }
        Job::Start(req) => {
            // The clone reports from its own threads: lines go through a channel.
            let (tx, rx) = std::sync::mpsc::channel::<String>();
            let r = std::thread::scope(|sc| {
                let h = sc.spawn(move || {
                    let tx = std::sync::Mutex::new(tx);
                    let progress = |l: String| {
                        let _ = tx.lock().map(|t| t.send(l));
                    };
                    s.start_local(&req, &progress)
                });
                for l in rx {
                    send(Msg::Progress(l));
                }
                h.join()
                    .unwrap_or_else(|_| Err("the start failed unexpectedly".into()))
            });
            send(Msg::Done(r));
        }
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut crate::rt::Fx) {
    match m {
        Msg::Open(p) => {
            app.lanes.picker = None;
            open(app, p);
            return;
        }
        Msg::OpenWatch(p) => {
            app.lanes.picker = None;
            open_watch(app, p);
            return;
        }
        Msg::OpenIssue(p) => {
            app.lanes.picker = None;
            open_issue(app, p);
            return;
        }
        Msg::OpenAgent(p, a) => {
            app.lanes.picker = None;
            open(app, p);
            if let Some(s) = app.lanes.local.as_mut() {
                s.agent = Some(a);
                s.agent_preset = true;
            }
            return;
        }
        Msg::Back
            if app.lanes.local.as_ref().is_some_and(|s| {
                s.step == Step::Starting || (s.step == Step::Repos && s.filter.is_empty())
            }) =>
        {
            // Closing while starting only hides the flow: the result lands in the status line.
            app.lanes.local = None;
            return;
        }
        Msg::Progress(ref l) => app.lanes.status = l.clone(),
        Msg::Done(r) => {
            let project = app.lanes.local.as_ref().map(|s| s.project);
            match (&r, app.lanes.local.as_mut()) {
                (Err(e), Some(s)) => {
                    s.step = Step::Prompt;
                    s.error = Some(e.clone());
                }
                (Ok(_), Some(_)) => app.lanes.local = None,
                _ => {}
            }
            let r = r.map(|line| super::Outcome {
                line,
                select: project,
                toast: false,
            });
            super::update(app, Lanes::Ran(r), fx);
            return;
        }
        _ => {}
    }
    if let Some(s) = app.lanes.local.as_mut() {
        s.apply(m);
    }
    // Watch: a pull request was picked; the watch is added like the picker's field did.
    if let Some(s) = app.lanes.local.as_mut()
        && let Some((repo, n)) = s.done.take()
    {
        let key = format!("{repo}#{n}");
        let op = if s.purpose == Purpose::Issue {
            super::kinds::issue::op(s.project, &key, &std::mem::take(&mut s.done_title))
        } else {
            super::kinds::watch_pr::op(s.project, &key)
        };
        match op {
            Ok(op) => {
                app.lanes.local = None;
                super::update(app, Lanes::Run(op), fx);
            }
            Err(e) => s.error = Some(e),
        }
        return;
    }
    run_pending(app);
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.local.as_ref()?;
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let len = s.rows_len();
    let cur = if s.step == Step::Cwd { s.cwd } else { s.sel };
    let lists = matches!(
        s.step,
        Step::Repos
            | Step::Cwd
            | Step::Agent
            | Step::Model
            | Step::Profile
            | Step::Pr
            | Step::Prompt
    );
    let m = match (k.code, s.step) {
        (KeyCode::Esc, _) => Msg::Back,
        (KeyCode::Enter, _) => Msg::Enter,
        (KeyCode::Up, _) if lists => Msg::Sel(cur.saturating_sub(1)),
        (KeyCode::Down, _) if lists => Msg::Sel((cur + 1).min(len.saturating_sub(1))),
        (KeyCode::PageUp, Step::Repos | Step::Pr) => Msg::Sel(cur.saturating_sub(10)),
        (KeyCode::PageDown, Step::Repos | Step::Pr) => {
            Msg::Sel((cur + 10).min(len.saturating_sub(1)))
        }
        (KeyCode::Right, Step::Prompt) => Msg::Fill,
        (KeyCode::Char(' '), Step::Repos) => Msg::Mark,
        (KeyCode::Char('j'), Step::Cwd | Step::Agent | Step::Profile) => {
            Msg::Sel((cur + 1).min(len.saturating_sub(1)))
        }
        (KeyCode::Char('k'), Step::Cwd | Step::Agent | Step::Profile) => {
            Msg::Sel(cur.saturating_sub(1))
        }
        (KeyCode::Backspace, Step::Repos | Step::Model | Step::Prompt | Step::Pr) => {
            Msg::Type(None)
        }
        (KeyCode::Char(c), Step::Repos | Step::Model | Step::Prompt | Step::Pr) => {
            Msg::Type(Some(c))
        }
        _ => return None,
    };
    Some(wrap(m))
}

/// Whether typed or pasted text goes to the flow.
pub fn takes_text(app: &App) -> bool {
    (app.lanes.local.as_ref())
        .is_some_and(|s| matches!(s.step, Step::Repos | Step::Model | Step::Prompt | Step::Pr))
}

pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.local.as_ref()?;
    let name = (app.home.snap.projects.iter())
        .find(|x| x.id == s.project)
        .map_or("project", |x| x.name.as_str())
        .to_string();
    let muted = |t: String| -> Node<Root> { text(t).class("text-muted truncate shrink-0").into() };
    let line = |t: String| -> Node<Root> { text(t).class("truncate shrink-0").into() };
    let mut body: Vec<Node<Root>> = vec![];
    let list = |rows: Vec<(String, (&'static str, Role), String)>, sel: usize| -> Node<Root> {
        let rows = Rc::new(rows);
        let r2 = rows.clone();
        let typing = matches!(s.step, Step::Repos | Step::Model | Step::Pr);
        let v = VList::new(
            ID,
            rows.len(),
            sel,
            s.list.clone(),
            Rc::new(move |i, a, b, cx, sel| {
                let (t, m, d) = &r2[i];
                paint(a, b, cx, sel, *m, t, d);
            }),
            Rc::new(|i| wrap(Msg::Sel(i))),
        );
        // The filter types every letter: the list keeps only arrows and pages.
        Node::leaf("grow", if typing { v.arrows_only() } else { v }).id(ID)
    };
    let watch = s.purpose != Purpose::Local;
    let issue = s.purpose == Purpose::Issue;
    let keys = match s.step {
        Step::Repos => {
            body.push(line(format!("Filter or owner/name: {}▏", s.filter)));
            let rows: Vec<_> = (s.rows().into_iter())
                .map(|r| {
                    let m = if watch {
                        ("›", Role::Muted)
                    } else if s.is_marked(&r) {
                        ("[x]", Role::Success)
                    } else {
                        ("[ ]", Role::Muted)
                    };
                    let d = match s.kind_of(&r) {
                        Some(RepoKind::Checkout) => "checked out",
                        Some(RepoKind::Preferred) => "preferred",
                        Some(RepoKind::Other) => "",
                        None => "typed",
                    };
                    (r, m, d.to_string())
                })
                .collect();
            let loading = s.loading_local || s.loading_gh;
            if rows.is_empty() {
                // The empty list says what to do, in the list's place (not a cut-off status).
                let say = if loading {
                    "Loading repositories…"
                } else if s.filter.is_empty() {
                    "No repositories found — type owner/name to add one, or run Setup (Ctrl+K)"
                } else {
                    "No match — type the full owner/name to add it"
                };
                body.push(text(say).class("text-muted grow").into());
            } else {
                body.push(list(rows, s.sel));
            }
            let mut st = vec![];
            if loading {
                st.push("loading…");
            }
            if s.gh_missing {
                st.push("gh not signed in: GitHub repositories not listed");
            }
            if !st.is_empty() {
                body.push(muted(st.join(" · ")));
            }
            if issue {
                hints::ISSUE_REPO
            } else if watch {
                hints::WATCH_REPO
            } else {
                hints::LOCAL_REPOS
            }
        }
        Step::Pr => {
            body.push(line(format!("Filter or number: {}▏", s.filter)));
            let rows: Vec<_> = (s.pr_rows().into_iter())
                .map(|p| {
                    let d = if p.title.is_empty() { "typed" } else { "" };
                    let t = if p.title.is_empty() {
                        format!("#{}", p.number)
                    } else {
                        format!("#{} {}", p.number, p.title)
                    };
                    (t, ("›", Role::Muted), d.to_string())
                })
                .collect();
            if rows.is_empty() {
                let say = match &s.prs {
                    None if issue => "Loading open issues…".to_string(),
                    None => "Loading open pull requests…".to_string(),
                    Some(Err(e)) if issue => format!("{e} — type an issue number"),
                    Some(Err(e)) => format!("{e} — type a pull request number"),
                    Some(Ok(v)) if v.is_empty() && issue => {
                        "No open issues — type a number".to_string()
                    }
                    Some(Ok(v)) if v.is_empty() => {
                        "No open pull requests — type a number".to_string()
                    }
                    Some(Ok(_)) => "No match — type a number".to_string(),
                };
                body.push(text(say).class("text-muted grow").into());
            } else {
                body.push(list(rows, s.sel));
            }
            if s.prs.is_none() {
                body.push(muted("loading…".into()));
            }
            if issue {
                hints::ISSUE_LIST
            } else {
                hints::WATCH_PR
            }
        }
        Step::Cwd => {
            body.push(muted(
                "Which one is the working folder? The others are added.".into(),
            ));
            let rows = (s.marked.iter().enumerate())
                .map(|(i, r)| {
                    let m = if i == s.cwd {
                        ("▸", Role::Accent)
                    } else {
                        ("+", Role::Muted)
                    };
                    let d = if i == s.cwd {
                        "working folder"
                    } else {
                        "added"
                    };
                    (r.clone(), m, d.to_string())
                })
                .collect();
            body.push(list(rows, s.cwd));
            hints::LOCAL_CWD
        }
        Step::Model => {
            body.push(line(format!("Model: {}▏", s.model_filter)));
            let rows: Vec<_> = (s.model_rows().into_iter())
                .map(|m| match m {
                    None => (
                        "default".to_string(),
                        ("›", Role::Muted),
                        "claude's own choice".to_string(),
                    ),
                    Some(m) => {
                        let d = if s.recent.iter().any(|r| key_of(r) == key_of(&m)) {
                            "used before"
                        } else if MODEL_ALIASES.contains(&m.as_str()) {
                            "alias"
                        } else {
                            "typed"
                        };
                        (m, ("›", Role::Muted), d.to_string())
                    }
                })
                .collect();
            if rows.is_empty() {
                body.push(
                    text("No match — type a model name")
                        .class("text-muted grow")
                        .into(),
                );
            } else {
                body.push(list(rows, s.sel));
            }
            hints::LOCAL_MODEL
        }
        Step::Agent => {
            body.push(muted(
                "Which coding agent runs this session? See Details for limits.".into(),
            ));
            let rows = (s.agent_rows().into_iter())
                .map(|a| {
                    let c = (s.choice(a).cloned()).unwrap_or_else(|| AgentChoice::installed(a));
                    let note = if !c.installed {
                        "not installed"
                    } else if a == Agent::Claude {
                        ""
                    } else {
                        "no prompt detection"
                    };
                    let role = if c.installed {
                        Role::Accent
                    } else {
                        Role::Muted
                    };
                    (c.label, (c.mark, role), note.to_string())
                })
                .collect();
            body.push(list(rows, s.sel));
            hints::LOCAL_AGENT
        }
        Step::Profile => {
            body.push(muted(
                "Start from a session profile? Its instructions are added for Claude.".into(),
            ));
            let rows = (s.profile_rows().into_iter())
                .map(|p| match p {
                    Some(n) => (n, ("›", Role::Accent), String::new()),
                    None => (
                        "(no profile)".to_string(),
                        ("›", Role::Muted),
                        String::new(),
                    ),
                })
                .collect();
            body.push(list(rows, s.sel));
            hints::LOCAL_PROFILE
        }
        Step::Prompt | Step::Starting => {
            let cwd = s.marked.get(s.cwd).cloned().unwrap_or_default();
            body.push(line(format!("Working folder: {cwd}")));
            if let Some(p) = &s.profile {
                body.push(line(format!("Profile: {p}")));
            }
            let rest: Vec<&str> = (s.marked.iter().enumerate())
                .filter(|(i, _)| *i != s.cwd)
                .map(|(_, r)| r.as_str())
                .collect();
            if !rest.is_empty() {
                body.push(line(format!("Added: {}", rest.join(", "))));
            }
            let model = if s.model.is_empty() {
                "default"
            } else {
                &s.model
            };
            let ag = s.effective_agent();
            if ag != Agent::Claude {
                let label = s
                    .choice(ag)
                    .map_or(ag.as_str().to_string(), |c| c.label.clone());
                body.push(line(format!("Agent: {label}")));
            } else {
                body.push(line(format!("Model: {model}")));
            }
            let saved = s.prompt_rows();
            if s.step == Step::Prompt {
                body.push(line(format!("Prompt: {}▏", s.prompt)));
                if let Some(t) = super::usage::preflight_line(app) {
                    body.push(muted(t));
                }
            } else {
                body.push(line(format!("Prompt: {}", s.prompt)));
                body.push(muted(s.progress.clone()));
            }
            if s.step == Step::Prompt && !saved.is_empty() {
                body.push(muted("Saved prompts:".into()));
                let rows = (saved.iter())
                    .map(|p| {
                        let first = p.body.lines().next().unwrap_or_default().to_string();
                        (p.name.clone(), ("›", Role::Muted), first)
                    })
                    .collect();
                body.push(list(rows, s.sel));
            } else {
                body.push(text("").class("grow").into());
            }
            match s.step {
                Step::Prompt if saved.is_empty() => hints::LOCAL_PROMPT,
                Step::Prompt => hints::LOCAL_PROMPT_SAVED,
                _ => hints::LOCAL_STARTING,
            }
        }
    };
    if let Some(e) = &s.error {
        body.push(
            text(e.clone())
                .class("text-danger truncate shrink-0")
                .into(),
        );
    }
    let wd = app.cols.saturating_sub(6).clamp(30, 64);
    body.push(muted(hints::fit(
        &[keys],
        usize::from(wd.saturating_sub(4)),
    )));
    let h = app.rows.saturating_sub(6).clamp(8, 20);
    let title = match s.step {
        Step::Repos if issue => format!("Add an issue · {name} · choose the repository"),
        Step::Pr if issue => format!("Add an issue · {name} · {}", s.repo),
        Step::Repos if watch => format!("Watch a pull request · {name} · choose the repository"),
        Step::Pr => format!("Watch a pull request · {name} · {}", s.repo),
        Step::Repos if s.marked.is_empty() => format!("Choose repositories · {name}"),
        Step::Repos => format!("Choose repositories · {name} · {} marked", s.marked.len()),
        Step::Cwd => format!("Choose the working folder · {name}"),
        Step::Agent => format!("Choose the coding agent · {name}"),
        Step::Model => format!("Choose the model · {name}"),
        Step::Profile => format!("Choose a session profile · {name}"),
        Step::Prompt | Step::Starting => format!("New local session in {name}"),
    };
    Some(modal(
        &title,
        col(&format!("w-{wd} h-{h}"), body),
        wrap(Msg::Back),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> State {
        let mut s = State::new(7);
        s.pending.clear();
        s.apply(Msg::Loaded(vec![
            RepoCand::new("acme/widgets", RepoKind::Preferred),
            RepoCand::new("acme/api", RepoKind::Checkout),
        ]));
        s.apply(Msg::Gh(Some(vec!["Acme/API".into(), "acme/docs".into()])));
        s
    }

    fn typed(s: &mut State, t: &str) {
        for c in t.chars() {
            s.apply(Msg::Type(Some(c)));
        }
    }

    #[test]
    fn candidates_merge_and_filter() {
        let mut s = st();
        // checked out first, then preferred, then GitHub's
        assert_eq!(s.rows(), ["acme/api", "acme/widgets", "acme/docs"]);
        typed(&mut s, "WID");
        assert_eq!(s.rows(), ["acme/widgets"]);
        s.apply(Msg::Back);
        // fuzzy: letters in order
        typed(&mut s, "acmdcs");
        assert_eq!(s.rows(), ["acme/docs"]);
        s.apply(Msg::Back);
        assert!(s.filter.is_empty());
        // a typed exact owner/name that is not listed is offered as is
        typed(&mut s, "acme/new-thing");
        assert_eq!(s.rows(), ["acme/new-thing"]);
    }

    #[test]
    fn one_repo_goes_straight_to_the_prompt() {
        let mut s = st();
        s.apply(Msg::Sel(1));
        s.apply(Msg::Enter);
        assert_eq!(
            (s.step, s.marked.clone()),
            (Step::Model, vec!["acme/widgets".to_string()])
        );
        s.apply(Msg::Enter); // the default model
        assert_eq!(s.step, Step::Prompt);
        s.apply(Msg::Enter);
        assert_eq!(s.error.as_deref(), Some("Type a prompt first"));
        typed(&mut s, "fix it");
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Starting);
        assert_eq!(
            s.pending,
            [Job::Start(LocalStart {
                project: 7,
                repos: vec!["acme/widgets".into()],
                cwd: "acme/widgets".into(),
                prompt: "fix it".into(),
                model: None,
                profile: None,
                agent: None,
            })]
        );
    }

    #[test]
    fn several_repos_ask_for_the_working_folder() {
        let mut s = st();
        s.apply(Msg::Mark); // acme/api
        s.apply(Msg::Sel(1));
        s.apply(Msg::Mark); // acme/widgets
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Cwd);
        s.apply(Msg::Sel(1));
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Model);
        s.apply(Msg::Enter);
        typed(&mut s, "go");
        let r = s.request().unwrap();
        assert_eq!(r.repos, ["acme/api", "acme/widgets"]);
        assert_eq!(r.cwd, "acme/widgets");
        // back walks the steps: prompt -> model -> working folder -> repositories
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Model);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Cwd);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Repos);
        assert_eq!(s.marked.len(), 2);
        // Space unmarks (the cursor is back on the first row)
        s.apply(Msg::Mark);
        assert_eq!(s.marked, ["acme/widgets"]);
    }

    #[test]
    fn models_list_last_used_first_then_aliases_and_default() {
        let mut s = st();
        s.apply(Msg::Models(vec!["claude-x-1".into(), "sonnet".into()]));
        s.step = Step::Model;
        let rows: Vec<_> = s
            .model_rows()
            .into_iter()
            .map(|m| m.unwrap_or_default())
            .collect();
        // used before first (no duplicate of sonnet), then default, then the other aliases
        assert_eq!(rows, ["claude-x-1", "sonnet", "", "opus", "haiku"]);
        typed(&mut s, "hai");
        assert_eq!(s.model_rows(), [Some("haiku".into()), Some("hai".into())]);
        s.model_filter.clear();
        typed(&mut s, "-rm");
        assert!(s.model_rows().is_empty(), "a flag-like name is no model");
    }

    #[test]
    fn a_space_marks_and_never_filters() {
        let mut s = st();
        s.apply(Msg::Type(Some(' ')));
        assert_eq!(
            (s.filter.as_str(), s.marked.clone()),
            ("", vec!["acme/api".to_string()])
        );
        s.apply(Msg::Paste(" acme/ docs ".into()));
        assert_eq!(s.filter, "acme/docs");
        // the prompt keeps its spaces
        s.step = Step::Prompt;
        typed(&mut s, "a b");
        assert_eq!(s.prompt, "a b");
    }

    #[test]
    fn a_saved_prompt_is_taken_with_tab_or_an_empty_enter() {
        let mut s = st();
        s.apply(Msg::Enter);
        s.apply(Msg::Enter); // the default model
        let p = |n: &str, b: &str| PromptLine {
            name: n.into(),
            body: b.into(),
            vars: vec![],
        };
        s.apply(Msg::Prompts(vec![
            p("review", "Review the diff"),
            p("tests", "Add tests"),
        ]));
        typed(&mut s, "tst");
        assert_eq!(s.prompt_rows()[0].name, "tests");
        s.apply(Msg::Fill);
        assert_eq!(s.prompt, "Add tests");
        s.prompt.clear();
        s.apply(Msg::Sel(0));
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Starting);
        assert!(matches!(&s.pending[..], [Job::Start(r)] if r.prompt == "Review the diff"));
    }

    #[test]
    fn watch_picks_a_repository_then_a_pull_request() {
        let mut s = State::watch(7);
        assert_eq!(s.pending, [Job::Load(7), Job::Gh]);
        s.pending.clear();
        s.apply(Msg::Loaded(vec![RepoCand::new(
            "acme/widgets",
            RepoKind::Checkout,
        )]));
        // Space never marks here: one repository.
        s.apply(Msg::Mark);
        assert!(s.marked.is_empty());
        s.apply(Msg::Enter);
        assert_eq!((s.step, s.repo.as_str()), (Step::Pr, "acme/widgets"));
        assert_eq!(s.pending, [Job::Prs("acme/widgets".into())]);
        assert!(s.prs.is_none());
        // A stale answer for another repository is dropped.
        s.apply(Msg::Prs("acme/api".into(), Ok(vec![])));
        assert!(s.prs.is_none());
        let pr = |n, t: &str| PrLine {
            number: n,
            title: t.into(),
        };
        s.apply(Msg::Prs(
            "acme/widgets".into(),
            Ok(vec![pr(12, "Fix the build"), pr(31, "Add docs")]),
        ));
        typed(&mut s, "docs");
        assert_eq!(s.pr_rows(), [pr(31, "Add docs")]);
        s.apply(Msg::Back);
        typed(&mut s, "1");
        assert_eq!(s.pr_rows(), [pr(12, "Fix the build"), pr(1, "")]);
        s.apply(Msg::Enter);
        assert_eq!(s.done, Some(("acme/widgets".into(), 12)));
        // A typed number works without the list (gh missing).
        let mut s = State::watch(7);
        s.apply(Msg::Loaded(vec![RepoCand::new(
            "acme/api",
            RepoKind::Preferred,
        )]));
        s.apply(Msg::Enter);
        s.apply(Msg::Prs(
            "acme/api".into(),
            Err("gh is not installed".into()),
        ));
        typed(&mut s, "#77");
        s.apply(Msg::Enter);
        assert_eq!(s.done, Some(("acme/api".into(), 77)));
        // Esc goes back to the repositories.
        s.apply(Msg::Back);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Repos);
    }

    #[test]
    fn gh_missing_is_said_not_fatal() {
        let mut s = State::new(1);
        s.apply(Msg::Gh(None));
        assert!(s.gh_missing && !s.loading_gh && s.loading_local);
    }
}

#[cfg(test)]
mod profile_tests {
    use super::*;

    #[test]
    fn profiles_add_a_step_last_used_first() {
        let mut s = State::new(7);
        s.pending.clear();
        s.apply(Msg::Loaded(vec![RepoCand::new(
            "acme/widgets",
            RepoKind::Checkout,
        )]));
        s.apply(Msg::Profiles(vec!["investigate".into(), "triage".into()]));
        s.apply(Msg::Enter);
        assert_eq!(s.step, Step::Model);
        s.apply(Msg::Enter); // claude's default model
        assert_eq!(s.step, Step::Profile);
        assert_eq!(
            s.profile_rows(),
            [Some("investigate".into()), Some("triage".into()), None]
        );
        // Enter takes the last used one
        s.apply(Msg::Enter);
        assert_eq!(
            (s.step, s.profile.as_deref()),
            (Step::Prompt, Some("investigate"))
        );
        // back to the step, pick "no profile"
        s.apply(Msg::Back);
        assert_eq!((s.step, s.sel), (Step::Profile, 0));
        s.apply(Msg::Sel(2));
        s.apply(Msg::Enter);
        assert_eq!(s.profile, None);
        for c in "look".chars() {
            s.apply(Msg::Type(Some(c)));
        }
        assert_eq!(s.request().unwrap().profile, None);
        s.apply(Msg::Back);
        s.apply(Msg::Sel(1));
        s.apply(Msg::Enter);
        assert_eq!(s.request().unwrap().profile.as_deref(), Some("triage"));
        // back: prompt -> profile -> model -> repositories
        s.apply(Msg::Back);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Model);
        s.apply(Msg::Back);
        assert_eq!(s.step, Step::Repos);
    }
}
