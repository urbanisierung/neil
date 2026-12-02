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
    Done(SpawnRequest),
}

fn choices(cfg: &Config, from: &str, profile: Option<&str>) -> Vec<String> {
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
        "environments" => cfg
            .environments
            .iter()
            .map(|e| e.id.clone())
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
                .map(|f| choices(cfg, f, self.profile.as_deref()))
                .unwrap_or_default(),
        })
    }

    /// Choices of the current step matching what was typed (all of them for no input;
    /// empty for a free-text step).
    pub fn matches(&self, w: &Wizard, cfg: &Config, typed: &str) -> Vec<String> {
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
        let prev = self.step.checked_sub(1)?;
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
        if input.is_empty() {
            return Err("empty input".into());
        }
        if view.kind == "choice" && !view.choices.iter().any(|c| c == input) {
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
        if self.step < w.steps.len() {
            return Ok(WizardProgress::Next);
        }
        if w.run != "spawn" {
            return Err(format!("unknown wizard action {:?}", w.run));
        }
        let a = |k: &str| self.answers.get(k);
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
        // A working directory only means something for a local session.
        let dir = a("dir")
            .filter(|_| location == Some(neil_core::Location::Local))
            .map(std::path::PathBuf::from);
        Ok(WizardProgress::Done(SpawnRequest {
            repo,
            env,
            location,
            dir,
            task: a("task").cloned().unwrap_or_default(),
            title: a("title").cloned(),
            parent: None,
            profile: self.profile.clone(),
        }))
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
    if !note.is_empty()
        && st.input.trim() == note
        && let Some(v) = run.current(w, cfg).filter(|v| v.kind != "choice")
    {
        return InputCheck::Empty { step: v.prompt };
    }
    run.check(w, cfg, &st.input)
}

/// Inline message under the wizard input (`None` = nothing to say).
pub fn inline_problem(st: &crate::model::UiState, cfg: &Config) -> Option<String> {
    matches!(st.mode, crate::model::Mode::Wizard)
        .then(|| check_state(st, cfg).inline())
        .flatten()
}
