//! Setup progress, remembered between runs (decision D5): which steps are done or skipped,
//! whether the first-start plan was shown, and the answers given so far (AC9).
//!
//! The file is `onboarding.toml` in the data dir. Loading never fails: a missing, oversized
//! or corrupt file means a fresh state. Unknown keys are ignored (forward compatible).

use super::{
    answers::Answers,
    detect::{Claude, Detected},
    probe::Probe,
    status::Page,
};
use crate::config::Source;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::Write,
    path::{Path, PathBuf},
};

pub use crate::config::docs::Step;

pub const FILE: &str = "onboarding.toml";
/// A real file is well under 8 KiB; anything larger is not ours.
pub const MAX_BYTES: u64 = 64 * 1024;

/// Every step in the order setup shows them.
pub const ALL_STEPS: [Step; 9] = [
    Step::Claude,
    Step::Location,
    Step::Repos,
    Step::Notify,
    Step::Gh,
    Step::Narro,
    Step::Web,
    Step::Backup,
    Step::Profile,
];

/// The stable name of a step, used in files, `--step` and the web status.
pub fn step_name(s: Step) -> &'static str {
    match s {
        Step::Claude => "claude",
        Step::Location => "location",
        Step::Repos => "repos",
        Step::Notify => "notify",
        Step::Gh => "gh",
        Step::Narro => "narro",
        Step::Web => "web",
        Step::Backup => "backup",
        Step::Profile => "profile",
    }
}

/// Only Claude is required to start a session.
pub fn step_required(s: Step) -> bool {
    s == Step::Claude
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    #[default]
    Open,
    Done,
    Skipped,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// Step name -> state. Missing means open; unknown names are dropped on load.
    steps: BTreeMap<String, StepState>,
    /// The first-start plan (S01) has been shown.
    pub seen_plan: bool,
    /// The first-run repository scope wizard was skipped ("for now"): it does not open by
    /// itself again (Ctrl+K "Setup: repositories..." still reaches it).
    pub scope_skipped: bool,
    /// Config sync was offered once after the first-run wizard (09-config-sync): it is not
    /// offered by itself again (Settings and Ctrl+K still reach it).
    pub sync_offered: bool,
    /// Answers given so far, restored when setup is reopened.
    pub draft: Option<Answers>,
    /// Setup pages the user skipped (`Page::name`); unknown names are dropped on load.
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    skipped_pages: BTreeSet<String>,
}

impl State {
    pub fn step(&self, s: Step) -> StepState {
        self.steps.get(step_name(s)).copied().unwrap_or_default()
    }

    /// The state to show: the required Claude step follows detection, not the file.
    pub fn status(&self, s: Step, det: &Detected) -> StepState {
        if step_required(s) {
            return if matches!(det.claude, Claude::Found { .. }) {
                StepState::Done
            } else {
                StepState::Open
            };
        }
        self.step(s)
    }

    /// `Open | Skipped -> Done`.
    pub fn mark_done(&mut self, s: Step) {
        self.steps.insert(step_name(s).into(), StepState::Done);
    }

    /// `Open -> Skipped`; a `Done` step stays done.
    pub fn mark_skipped(&mut self, s: Step) {
        if self.step(s) != StepState::Done {
            self.steps.insert(step_name(s).into(), StepState::Skipped);
        }
    }

    /// Skip a setup page; its optional items show as skipped.
    pub fn skip_page(&mut self, p: Page) {
        self.skipped_pages.insert(p.name().into());
    }

    pub fn unskip_page(&mut self, p: Page) {
        self.skipped_pages.remove(p.name());
    }

    pub fn page_skipped(&self, p: Page) -> bool {
        self.skipped_pages.contains(p.name())
    }

    /// Optional steps still open.
    pub fn remaining(&self) -> usize {
        ALL_STEPS
            .iter()
            .filter(|s| !step_required(**s) && self.step(**s) == StepState::Open)
            .count()
    }

    /// Reads `dir/onboarding.toml`; anything wrong yields a fresh state.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let Ok(meta) = std::fs::metadata(&path) else {
            return Self::default();
        };
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Self::default();
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let mut st: State = toml::from_str(&text).unwrap_or_default();
        st.steps
            .retain(|k, _| ALL_STEPS.iter().any(|s| step_name(*s) == k));
        st.skipped_pages
            .retain(|k| Page::ALL.iter().any(|p| p.name() == k));
        st
    }

    /// Writes atomically: a temp file next to the target, then a rename.
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        let text = toml::to_string(self).map_err(std::io::Error::other)?;
        std::fs::create_dir_all(dir)?;
        let target: PathBuf = dir.join(FILE);
        let tmp = dir.join(format!("{FILE}.{}.tmp", std::process::id()));
        let res = (|| {
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, &target)
        })();
        if res.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        res
    }
}

/// Whether the first-start plan (S01) opens by itself: never with `NEIL_NO_SETUP=1`, never
/// twice, never when a config file is already in use.
pub fn should_show_plan(state: &State, source: Source, env: &dyn Probe) -> bool {
    env.env("NEIL_NO_SETUP").as_deref() != Some("1")
        && !state.seen_plan
        && source == Source::Defaults
}
