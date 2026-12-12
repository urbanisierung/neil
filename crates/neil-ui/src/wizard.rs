use neil_core::{
    EnvId, RepoSlug,
    config::{Config, Wizard},
};
use neil_orchestrator::SpawnRequest;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default)]
pub struct WizardRun {
    pub id: String,
    pub step: usize,
    pub answers: BTreeMap<String, String>,
    /// Profile the session will run as (`None` = the orchestrator's active one). Only
    /// repositories and environments this profile allows are offered.
    pub profile: Option<String>,
    /// Steps answered without asking (the agent step when only claude can run).
    pub auto: Vec<String>,
    /// This profile's recent repository picks, newest first (offered first).
    pub recent: Vec<String>,
    /// Background search results for `found_for`.
    pub found: Vec<(String, RepoTag)>,
    /// The query `found` answers.
    pub found_for: String,
    /// A background search for this query is running.
    pub searching: Option<String>,
    /// Local checkouts of repositories the search found: a session on that repository,
    /// cloud or local, starts there unless the wizard asks for a directory.
    pub checkouts: BTreeMap<String, std::path::PathBuf>,
    /// Working directories offered first on a directory step, newest first.
    pub recent_dirs: Vec<String>,
}

/// Recent picks offered first on the repository step.
pub const RECENT_SHOWN: usize = 5;
/// Quiet time after the last key before the background search runs.
pub const SEARCH_DEBOUNCE_MS: u64 = 250;
/// Background search results kept.
pub const FOUND_MAX: usize = 12;
/// Rows of the picker on screen at once (the list follows the highlight).
pub const ROWS_SHOWN: usize = 8;
/// Shortest query the background search runs for.
pub const SEARCH_MIN_CHARS: usize = 2;

/// Where a repository row of the picker comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RepoTag {
    Recent,
    Configured,
    Local,
    GitHub,
    /// What was typed: a valid `owner/name` in no list.
    Typed,
    /// A folder on this machine (the directory step's browser).
    Folder,
}

impl RepoTag {
    pub fn label(self) -> &'static str {
        match self {
            Self::Recent => "recent",
            Self::Configured => "",
            Self::Local => "local",
            Self::GitHub => "GitHub",
            Self::Typed => "new",
            Self::Folder => "folder",
        }
    }
    fn found(self) -> bool {
        matches!(self, Self::Local | Self::GitHub)
    }
}

/// Whether step `i` of `w` asks for the repository.
pub fn is_repo_step(w: &Wizard, i: usize) -> bool {
    w.steps.get(i).is_some_and(|s| s.ask == "repo")
}

/// Whether step `i` of `w` asks for a working directory.
pub fn is_dir_step(w: &Wizard, i: usize) -> bool {
    w.steps.get(i).is_some_and(|s| s.ask == "dir")
}

/// Rows shown at once in the directory browser.
pub const DIR_ROWS: usize = 50;

/// `~` and `~/…` spelled out; anything else as it is.
fn expand_home(p: &str) -> std::path::PathBuf {
    match (p.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(h)) if rest.is_empty() || rest.starts_with('/') => {
            std::path::PathBuf::from(h).join(rest.trim_start_matches('/'))
        }
        _ => std::path::PathBuf::from(p),
    }
}

/// The folders a typed path leads to: the sub-folders of the path when it ends in `/`,
/// else the sibling folders whose name starts with the last part. Rows keep the typed
/// spelling (`~/co` -> `~/code`). Hidden folders only when the last part starts with `.`.
/// Never fails: an unreadable or missing folder lists nothing.
pub fn browse(typed: &str) -> Vec<String> {
    let t = typed.trim();
    if t.is_empty() {
        return vec![];
    }
    let (dir_part, prefix) = match t.rfind('/') {
        Some(i) => (&t[..=i], &t[i + 1..]),
        None => ("", t),
    };
    // A bare `~` or `name` has no folder part: only `~` browses (to the home folder).
    let base = if dir_part.is_empty() {
        if t == "~" {
            return vec!["~/".into()];
        }
        return vec![];
    } else {
        expand_home(dir_part)
    };
    let Ok(rd) = std::fs::read_dir(&base) else {
        return vec![];
    };
    let mut names: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(prefix) && (prefix.starts_with('.') || !n.starts_with('.')))
        .collect();
    neil_core::sort::by_key(&mut names, |n| n.to_lowercase());
    names.truncate(DIR_ROWS);
    names
        .into_iter()
        .map(|n| format!("{dir_part}{n}"))
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepView {
    pub prompt: String,
    pub kind: String,
    pub choices: Vec<String>,
}

#[derive(Debug)]
pub enum WizardProgress {
    Next,
    Done(Box<SpawnRequest>),
}

fn choices_of(cfg: &Config, from: &str, profile: Option<&str>) -> Vec<String> {
    // An unknown profile allows nothing: the spawn path would refuse it anyway.
    let p = profile.map(|n| neil_core::config::profile(cfg, n));
    let repo_ok = |s: &str| match &p {
        None => true,
        Some(p) => p.as_ref().is_some_and(|p| p.allows_repo(s)),
    };
    let env_ok = |e: &str| match &p {
        None => true,
        Some(p) => p.as_ref().is_some_and(|p| p.allows_env(e)),
    };
    match from {
        "repos" => cfg
            .repos
            .iter()
            .map(|r| r.slug.to_string())
            .filter(|s| repo_ok(s))
            .collect(),
        "environments" => neil_core::config::environment_names(cfg)
            .into_iter()
            .filter(|e| env_ok(e))
            .collect(),
        "queues" => cfg.queue.iter().map(|q| q.name.clone()).collect(),
        // Where the session runs; the profile's default first.
        "locations" => {
            let d = p
                .as_ref()
                .and_then(|p| p.as_ref().map(|p| p.default_location()))
                .unwrap_or_default();
            let o = match d {
                neil_core::Location::Cloud => neil_core::Location::Local,
                neil_core::Location::Local => neil_core::Location::Cloud,
            };
            vec![d.to_string(), o.to_string()]
        }
        // Which coding agent; the profile's default first.
        "agents" => {
            let d = p
                .as_ref()
                .and_then(|p| p.as_ref().map(|p| p.default_agent()))
                .unwrap_or_default();
            // Another agent is offered only when its program is installed.
            let def = neil_core::config::Profile::default();
            let prof = match &p {
                Some(Some(p)) => &**p,
                _ => &def,
            };
            let ok = |a: &neil_core::Agent| {
                *a == neil_core::Agent::Claude
                    || neil_core::local::program_installed(prof.agent_bin(cfg, *a))
            };
            std::iter::once(d)
                .chain(neil_core::agents::all(cfg).into_iter().filter(|a| *a != d))
                .filter(ok)
                .map(|a| a.to_string())
                .collect()
        }
        _ => vec![],
    }
}

/// A spawn wizard that asks for a directory but not where: its sessions run locally.
pub fn is_local(w: &Wizard) -> bool {
    let asks = |k: &str| w.steps.iter().any(|s| s.ask == k);
    w.run == "spawn" && asks("dir") && !asks("where") && !asks("location")
}

/// The palette's entry for a wizard.
pub fn palette_label(w: &Wizard) -> String {
    match (w.run.as_str(), w.id.as_str()) {
        ("spawn", _) if is_local(w) => "Spawn local session (this machine)…".into(),
        ("spawn", "spawn") => "Spawn session…".into(),
        ("spawn", id) => format!("Spawn session ({id})…"),
        (_, id) => format!("New session ({id})…"),
    }
}

impl WizardRun {
    /// Whether the answer of step `i` may be left empty: the working directory of a wizard
    /// that also asks where the session runs (the repository's checkout, or the profile's
    /// first directory, is used instead).
    pub fn optional(&self, w: &Wizard, i: usize) -> bool {
        is_dir_step(w, i)
            && w.steps
                .iter()
                .any(|s| s.ask == "where" || s.ask == "location")
    }

    /// Answer the steps that are not asked (the agent when only claude can run, the
    /// directory of a cloud session) and move past them.
    pub fn skip_hidden(&mut self, w: &Wizard, cfg: &Config) {
        while let Some(s) = w.steps.get(self.step) {
            let cloud = ["where", "location"]
                .iter()
                .any(|k| self.answers.get(*k).is_some_and(|l| l == "cloud"));
            let hide_agent = s.ask == "agent"
                && s.kind == "choice"
                && (cloud
                    || s.from
                        .as_deref()
                        .map(|f| choices_of(cfg, f, self.profile.as_deref()))
                        .is_some_and(|c| c.len() < 2));
            // A cloud session has no working directory to ask for.
            let hide_dir = s.ask == "dir" && cloud && self.optional(w, self.step);
            if !hide_agent && !hide_dir {
                break;
            }
            let auto = if hide_dir { "" } else { "claude" };
            self.answers.insert(s.ask.clone(), auto.into());
            self.auto.push(s.ask.clone());
            self.step += 1;
        }
    }

    pub fn start(w: &Wizard) -> Self {
        Self {
            id: w.id.clone(),
            ..Default::default()
        }
    }

    pub fn current(&self, w: &Wizard, cfg: &Config) -> Option<StepView> {
        let s = w.steps.get(self.step)?;
        Some(StepView {
            prompt: s.ask.clone(),
            kind: s.kind.clone(),
            choices: s
                .from
                .as_deref()
                .map(|f| choices_of(cfg, f, self.profile.as_deref()))
                .unwrap_or_default(),
        })
    }

    /// Rows of the repository picker for `typed`: recent picks (at most [`RECENT_SHOWN`]),
    /// then configured repositories, fuzzy-filtered; then background search results for
    /// this text; then the typed text itself when it is a valid `owner/name` in no list.
    pub fn repo_rows(&self, w: &Wizard, cfg: &Config, typed: &str) -> Vec<(String, RepoTag)> {
        let configured = self.current(w, cfg).map(|v| v.choices).unwrap_or_default();
        let allowed = |s: &str| match self.profile.as_deref() {
            None => true,
            Some(p) => neil_core::config::profile(cfg, p).is_some_and(|p| p.allows_repo(s)),
        };
        let mut base: Vec<(String, RepoTag)> = self
            .recent
            .iter()
            .filter(|r| allowed(r))
            .take(RECENT_SHOWN)
            .map(|r| (r.clone(), RepoTag::Recent))
            .collect();
        for c in configured {
            if !base.iter().any(|(b, _)| *b == c) {
                base.push((c, RepoTag::Configured));
            }
        }
        let t = typed.trim();
        let mut rows: Vec<(String, RepoTag)> = if t.is_empty() {
            base
        } else {
            let order =
                neil_core::onboard::pick::fuzzy_filter(t, base.iter().map(|(s, _)| s.as_str()));
            order
                .into_iter()
                .filter_map(|s| base.iter().find(|(b, _)| b == s).cloned())
                .collect()
        };
        if !t.is_empty() && self.found_for == t {
            for (s, tag) in &self.found {
                if !rows.iter().any(|(r, _)| r == s) && allowed(s) {
                    rows.push((s.clone(), *tag));
                }
            }
        }
        if t.parse::<RepoSlug>().is_ok() && !rows.iter().any(|(r, _)| r == t) && allowed(t) {
            rows.push((t.to_string(), RepoTag::Typed));
        }
        rows
    }

    /// Rows of the directory step: recent directories while nothing is typed, then the
    /// folders [`browse`] finds for the typed path.
    pub fn dir_rows(&self, typed: &str) -> Vec<(String, RepoTag)> {
        let t = typed.trim();
        if t.is_empty() {
            return self
                .recent_dirs
                .iter()
                .take(RECENT_SHOWN + 3)
                .map(|d| (d.clone(), RepoTag::Recent))
                .collect();
        }
        browse(t)
            .into_iter()
            .map(|d| (d, RepoTag::Folder))
            .collect()
    }

    /// Choices of the current step matching what was typed (all of them for no input;
    /// empty for a free-text step).
    pub fn matches(&self, w: &Wizard, cfg: &Config, typed: &str) -> Vec<String> {
        if is_dir_step(w, self.step) {
            return self.dir_rows(typed).into_iter().map(|(s, _)| s).collect();
        }
        if is_repo_step(w, self.step) {
            return self
                .repo_rows(w, cfg, typed)
                .into_iter()
                .map(|(s, _)| s)
                .collect();
        }
        let needle = typed.trim().to_lowercase();
        self.current(w, cfg)
            .filter(|v| v.kind == "choice")
            .map(|v| v.choices)
            .unwrap_or_default()
            .into_iter()
            .filter(|c| c.to_lowercase().contains(&needle))
            .collect()
    }

    /// Step back: forget the previous step's answer and return it (`None` on the first step).
    pub fn back(&mut self, w: &Wizard) -> Option<String> {
        let mut prev = self.step.checked_sub(1)?;
        // Hidden (auto-answered) steps are not stops on the way back.
        while self.auto.contains(&w.steps.get(prev)?.ask) {
            let ask = w.steps[prev].ask.clone();
            self.answers.remove(&ask);
            self.auto.retain(|a| *a != ask);
            prev = prev.checked_sub(1)?;
        }
        self.step = prev;
        self.answers.remove(&w.steps.get(prev)?.ask)
    }

    pub fn submit(
        &mut self,
        w: &Wizard,
        cfg: &Config,
        input: &str,
    ) -> Result<WizardProgress, String> {
        let view = self.current(w, cfg).ok_or("wizard finished")?;
        let mut input = input.trim();
        if input.is_empty() && !self.optional(w, self.step) {
            return Err("empty input".into());
        }
        let repo_typed = is_repo_step(w, self.step) && input.parse::<RepoSlug>().is_ok();
        if view.kind == "choice" && !repo_typed && !view.choices.iter().any(|c| c == input) {
            // A fragment that identifies exactly one configured choice selects it.
            let mut hits = view.choices.iter().filter(|c| c.contains(input));
            match (hits.next(), hits.next()) {
                (Some(only), None) => input = only,
                _ => {
                    return Err(format!(
                        "{input:?} is not one of: {}",
                        view.choices.join(", ")
                    ));
                }
            }
        }
        self.answers.insert(view.prompt, input.into());
        self.step += 1;
        self.skip_hidden(w, cfg);
        if self.step < w.steps.len() {
            return Ok(WizardProgress::Next);
        }
        if w.run != "spawn" {
            return Err(format!("unknown wizard action {:?}", w.run));
        }
        // A blank optional answer (the directory) is no answer.
        let a = |k: &str| self.answers.get(k).filter(|v| !v.is_empty());
        let repo = a("repo")
            .map(|r| r.parse::<RepoSlug>().map_err(|e| e.to_string()))
            .transpose()?;
        let env = a("env")
            .or(a("environment"))
            .map(|e| e.parse::<EnvId>().map_err(|e| e.to_string()))
            .transpose()?;
        let location = a("where")
            .or(a("location"))
            .map(|l| l.parse::<neil_core::Location>())
            .transpose()?
            // A wizard that asks for a directory but not where is a local-spawn wizard.
            .or_else(|| a("dir").map(|_| neil_core::Location::Local));
        // Without a directory, a repository found on this machine runs in its own checkout,
        // cloud or local (`claude --cloud` infers the repository from its working directory).
        let dir = a("dir").map(|d| expand_home(d)).or_else(|| {
            repo.as_ref()
                .and_then(|r| self.checkouts.get(r.as_str()).cloned())
        });
        let agent = a("agent")
            .map(|x| x.parse::<neil_core::Agent>())
            .transpose()?;
        Ok(WizardProgress::Done(Box::new(SpawnRequest {
            agent,
            repo,
            env,
            location,
            dir,
            task: a("task").cloned().unwrap_or_default(),
            title: a("title").cloned(),
            parent: None,
            profile: self.profile.clone(),
            extra_root: None,
            allowed_tools: Vec::new(),
            model: None,
            add_dirs: Vec::new(),
            ..Default::default()
        })))
    }
}

/// Longest free-text answer the wizard takes (the prompt bar is one line; the spawn path
/// itself sets no limit and stays the authority on everything else).
pub const MAX_TEXT: usize = 2000;

/// What is wrong with the text typed into the current step, if anything. Advisory: Enter
/// refuses with the same words, and `submit` / the spawn path validate again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InputCheck {
    Ok,
    /// Nothing typed on a free-text step (quiet until Enter).
    Empty {
        step: String,
    },
    /// Only spaces typed.
    Blank {
        step: String,
    },
    TooLong {
        step: String,
        len: usize,
        max: usize,
    },
    /// The directory step: the typed path is not a folder on this machine.
    NoFolder {
        typed: String,
    },
    /// A choice step: nothing configured matches the fragment.
    NoMatch {
        step: String,
        typed: String,
    },
}

fn cut(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
    t.push('…');
    t
}

impl InputCheck {
    pub fn is_ok(&self) -> bool {
        matches!(self, Self::Ok)
    }

    /// The words Enter refuses with (`None` = valid).
    pub fn message(&self) -> Option<String> {
        match self {
            Self::Ok => None,
            Self::Empty { step } => Some(format!("{step} is empty — type it, then Enter")),
            Self::Blank { step } => Some(format!("{step} cannot be only spaces")),
            Self::TooLong { step, len, max } => {
                Some(format!("{step} is too long ({len} of {max} characters)"))
            }
            Self::NoFolder { typed } => Some(format!("'{}' is not a folder", cut(typed, 40))),
            // The typed text is the user's own, shown back clipped.
            Self::NoMatch { step, typed } => {
                Some(format!("no {step} matches '{}'", cut(typed, 40)))
            }
        }
    }

    /// The line under the input while typing: as [`message`](Self::message), but an
    /// untouched input says nothing.
    pub fn inline(&self) -> Option<String> {
        match self {
            Self::Empty { .. } => None,
            c => c.message(),
        }
    }
}

impl WizardRun {
    /// Check `typed` against the current step.
    pub fn check(&self, w: &Wizard, cfg: &Config, typed: &str) -> InputCheck {
        let Some(v) = self.current(w, cfg) else {
            return InputCheck::Ok;
        };
        let step = v.prompt;
        if is_repo_step(w, self.step) {
            // Empty input takes the highlighted row; with no rows at all Enter says why.
            return if typed.trim().is_empty() {
                if self.matches(w, cfg, typed).is_empty() {
                    InputCheck::Empty { step }
                } else {
                    InputCheck::Ok
                }
            } else if self.matches(w, cfg, typed).is_empty() && self.searching.is_none() {
                InputCheck::NoMatch {
                    step,
                    typed: typed.trim().to_string(),
                }
            } else {
                InputCheck::Ok
            };
        }
        if is_dir_step(w, self.step) {
            let t = typed.trim();
            return if t.is_empty() && !self.optional(w, self.step) {
                InputCheck::Empty { step }
            } else if !t.is_empty() && !expand_home(t).is_dir() {
                InputCheck::NoFolder {
                    typed: t.to_string(),
                }
            } else {
                InputCheck::Ok
            };
        }
        if v.kind == "choice" {
            // No input = the highlighted (first) choice; a step without choices is refused
            // by `submit` in its own words.
            return if !v.choices.is_empty() && self.matches(w, cfg, typed).is_empty() {
                InputCheck::NoMatch {
                    step,
                    typed: typed.trim().to_string(),
                }
            } else {
                InputCheck::Ok
            };
        }
        let len = typed.trim().chars().count();
        if typed.is_empty() {
            InputCheck::Empty { step }
        } else if len == 0 {
            InputCheck::Blank { step }
        } else if len > MAX_TEXT {
            InputCheck::TooLong {
                step,
                len,
                max: MAX_TEXT,
            }
        } else {
            InputCheck::Ok
        }
    }
}

/// Check of the wizard input as the state stands (`Ok` outside the wizard).
pub fn check_state(st: &crate::model::UiState, cfg: &Config) -> InputCheck {
    let Some(run) = st.wizard.as_ref() else {
        return InputCheck::Ok;
    };
    let Some(w) = cfg.wizard.iter().find(|w| w.id == run.id) else {
        return InputCheck::Ok;
    };
    // A follow-up's prefilled note alone says nothing to do: it counts as empty.
    let note = st.follow_note.trim();
    if st.follow_task != st.follow_note
        && !note.is_empty()
        && st.input.as_str().trim() == note
        && let Some(v) = run.current(w, cfg).filter(|v| v.kind != "choice")
    {
        return InputCheck::Empty { step: v.prompt };
    }
    run.check(w, cfg, st.input.as_str())
}

/// Inline message under the wizard input (`None` = nothing to say).
pub fn inline_problem(st: &crate::model::UiState, cfg: &Config) -> Option<String> {
    matches!(st.mode, crate::model::Mode::Wizard)
        .then(|| check_state(st, cfg).inline())
        .flatten()
}

/// The query the shell should search for now, if any: the wizard is on its repository
/// step, the text is long enough, and it was neither searched nor is being searched. The
/// shell calls this once the input has been still for [`SEARCH_DEBOUNCE_MS`].
pub fn wants_search(st: &crate::model::UiState, cfg: &Config) -> Option<String> {
    if !matches!(st.mode, crate::model::Mode::Wizard) {
        return None;
    }
    let run = st.wizard.as_ref()?;
    let w = cfg.wizard.iter().find(|w| w.id == run.id)?;
    if !is_repo_step(w, run.step) {
        return None;
    }
    let q = st.input.as_str().trim();
    (q.chars().count() >= SEARCH_MIN_CHARS
        && run.found_for != q
        && run.searching.as_deref() != Some(q))
    .then(|| q.to_string())
}

/// The search for `query` started.
pub fn search_started(st: &mut crate::model::UiState, query: &str) {
    if let Some(run) = st.wizard.as_mut() {
        run.searching = Some(query.to_string());
    }
}

/// Results of the search for `query`. Results for text no longer in the input are dropped;
/// the highlight does not move.
pub fn search_done(
    st: &mut crate::model::UiState,
    query: &str,
    hits: Vec<neil_core::onboard::pick::Found>,
) {
    let typed = st.input.as_str().trim().to_string();
    let Some(run) = st.wizard.as_mut() else {
        return;
    };
    if run.searching.as_deref() == Some(query) {
        run.searching = None;
    }
    if typed != query {
        return;
    }
    run.found_for = query.to_string();
    for f in &hits {
        if let Some(p) = &f.path {
            run.checkouts.insert(f.slug.to_string(), p.clone());
        }
    }
    run.found = hits
        .into_iter()
        .take(FOUND_MAX)
        .map(|f| {
            let tag = match f.source {
                neil_core::onboard::pick::Source::Local => RepoTag::Local,
                neil_core::onboard::pick::Source::GitHub => RepoTag::GitHub,
            };
            (f.slug.to_string(), tag)
        })
        .collect();
}

/// Prompt-bar extras for the repository step: tags, the "Found" divider, the quiet note
/// and the placeholder.
pub fn repo_prompt(st: &crate::model::UiState, cfg: &Config, v: &mut crate::view::PromptView) {
    let Some(run) = st.wizard.as_ref() else {
        return;
    };
    let Some(w) = cfg.wizard.iter().find(|w| w.id == run.id) else {
        return;
    };
    if !is_repo_step(w, run.step) {
        return;
    }
    let rows = run.repo_rows(w, cfg, st.input.as_str());
    let t = st.input.as_str().trim();
    v.list = true;
    v.placeholder = Some("Repository — type to search".into());
    v.found_at = rows.iter().position(|(_, tag)| tag.found());
    v.tags = rows
        .iter()
        .map(|(_, tag)| tag.label().to_string())
        .collect();
    // No scroll containers (blitz): show a window of rows that follows the highlight.
    if let Some(p) = v.picked
        && v.choices.len() > ROWS_SHOWN
    {
        let start = p.saturating_sub(ROWS_SHOWN - 1);
        let end = (start + ROWS_SHOWN).min(v.choices.len());
        v.choices = v.choices[start..end].to_vec();
        v.tags = v.tags[start..end].to_vec();
        v.picked = Some(p - start);
        v.found_at = v
            .found_at
            .filter(|f| (start..end).contains(f))
            .map(|f| f - start);
    }
    v.note = if run.searching.is_some() {
        Some("Searching…".into())
    } else if t.is_empty() && rows.is_empty() {
        Some("No repositories listed. Type owner/name, or let Neil find them.".into())
    } else if !t.is_empty() && run.found_for == t && v.found_at.is_none() {
        Some(if rows.is_empty() {
            "No match. Type owner/name.".into()
        } else {
            "Nothing else found.".into()
        })
    } else {
        None
    };
}

/// State of a field of the new-session form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    /// Answered (Backspace on an empty field goes back to it).
    Done,
    /// Answered without asking (the agent when only claude can run, a cloud session's directory).
    Auto,
    /// The field being filled in.
    Active,
    /// Not reached yet; shows the default it would take.
    Todo,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormRow {
    pub label: String,
    pub value: String,
    pub state: RowState,
}

/// The new-session dialog: every field of the wizard at once, the active one editable.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormView {
    pub title: String,
    /// The profile the session runs as, when more than one is configured.
    pub profile: Option<String>,
    pub rows: Vec<FormRow>,
    /// The active field: its text, choices and picker.
    pub active: crate::view::PromptView,
    /// Index of the active row in `rows`.
    pub at: usize,
    /// The active field takes several lines (Shift+Enter breaks one).
    pub multiline: bool,
    /// What is wrong with the active field (inline, under it).
    pub problem: Option<String>,
    /// The last field: Enter starts the session.
    pub last: bool,
    /// Key hints of the dialog's footer.
    pub hints: Vec<(String, String)>,
}

/// Human name of a field.
pub fn field_label(ask: &str) -> String {
    match ask {
        "repo" => "Repository".into(),
        "where" | "location" => "Where".into(),
        "agent" => "Agent".into(),
        "dir" => "Directory".into(),
        "task" => "Prompt".into(),
        "env" | "environment" => "Environment".into(),
        "title" => "Title".into(),
        other => {
            let mut c = other.chars();
            c.next()
                .map(|f| f.to_uppercase().chain(c).collect())
                .unwrap_or_default()
        }
    }
}

/// The active field of the new-session form: its label, text, choices and picker, with
/// the answered fields in `done`. (`None` outside the form.)
pub fn prompt(st: &crate::model::UiState, cfg: &Config) -> Option<crate::view::PromptView> {
    use crate::view::PromptView;
    if !matches!(st.mode, crate::model::Mode::Wizard) {
        return None;
    }
    let run = st.wizard.as_ref()?;
    let w = cfg.wizard.iter().find(|w| w.id == run.id)?;
    let v = run.current(w, cfg)?;
    let choices = run.matches(w, cfg, st.input.as_str());
    let mut pv = PromptView {
        label: v.prompt,
        // With several profiles the step tag says which one the session runs as.
        step: Some(match run.profile.as_deref() {
            Some(p) if crate::profiles::multi(st) => format!(
                "{}/{} · as {}",
                run.step + 1,
                w.steps.len(),
                crate::profiles::label_of(st, p)
            ),
            _ => format!("{}/{}", run.step + 1, w.steps.len()),
        }),
        buf: st.input.clone(),
        picked: (!choices.is_empty()).then(|| st.choice.min(choices.len() - 1)),
        choices,
        done: w.steps[..run.step.min(w.steps.len())]
            .iter()
            .filter_map(|s| Some((s.ask.clone(), run.answers.get(&s.ask)?.clone())))
            .collect(),
        ..Default::default()
    };
    repo_prompt(st, cfg, &mut pv);
    if is_dir_step(w, run.step) {
        let rows = run.dir_rows(st.input.as_str());
        pv.list = true;
        pv.tags = rows.iter().map(|(_, t)| t.label().to_string()).collect();
        pv.placeholder = Some("Empty: the repository's checkout — or type a path".into());
        pv.note = if st.input.as_str().trim().is_empty() && rows.is_empty() {
            Some("No recent folders. Type a path; → browses into a folder.".into())
        } else if !st.input.as_str().trim().is_empty() && rows.is_empty() {
            Some("No folder here.".into())
        } else {
            None
        };
    }
    Some(pv)
}

/// The form as the state stands (`None` outside the new-session form).
pub fn form_view(st: &crate::model::UiState, cfg: &Config) -> Option<FormView> {
    if !matches!(st.mode, crate::model::Mode::Wizard) {
        return None;
    }
    let run = st.wizard.as_ref()?;
    let w = cfg.wizard.iter().find(|w| w.id == run.id)?;
    let v = run.current(w, cfg)?;
    let is_dir = is_dir_step(w, run.step);
    let mut pv = prompt(st, cfg)?;
    let multiline = v.kind != "choice" && !is_dir && !is_repo_step(w, run.step);
    if multiline {
        pv.placeholder = Some("What should the session do?".into());
    }
    let rows: Vec<FormRow> = w
        .steps
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let answer = run.answers.get(&s.ask);
            let (value, state) = if i == run.step {
                (st.input.as_str().to_string(), RowState::Active)
            } else if let Some(a) = answer {
                let auto = run.auto.contains(&s.ask);
                let shown = if a.is_empty() {
                    "— not used".into()
                } else {
                    a.clone()
                };
                (shown, if auto { RowState::Auto } else { RowState::Done })
            } else {
                let d = s
                    .from
                    .as_deref()
                    .and_then(|f| {
                        choices_of(cfg, f, run.profile.as_deref())
                            .into_iter()
                            .next()
                    })
                    .unwrap_or_default();
                (d, RowState::Todo)
            };
            FormRow {
                label: field_label(&s.ask),
                value,
                state,
            }
        })
        .collect();
    let last = run.step + 1 >= w.steps.len();
    let mut hints: Vec<(String, String)> = vec![
        (
            "Enter".into(),
            if last { "start".into() } else { "next".into() },
        ),
        (
            crate::stage::keys::commit::words(),
            "start with defaults".into(),
        ),
    ];
    if multiline {
        hints.push(("Shift+Enter".into(), "new line".into()));
    }
    if is_dir {
        hints.push(("→".into(), "open folder".into()));
    }
    if run.step > 0 {
        hints.push(("Backspace".into(), "back".into()));
    }
    if crate::profiles::multi(st) {
        hints.push(("Alt+P".into(), "profile".into()));
    }
    hints.push(("Esc".into(), "cancel".into()));
    Some(FormView {
        title: "New session".into(),
        profile: run
            .profile
            .as_deref()
            .filter(|_| crate::profiles::multi(st))
            .map(|p| crate::profiles::label_of(st, p)),
        at: run.step.min(rows.len().saturating_sub(1)),
        rows,
        active: pv,
        multiline,
        problem: inline_problem(st, cfg),
        last,
        hints,
    })
}
