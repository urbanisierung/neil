//! First-run setup view model: the plan (S01), the four first-pass steps (S02, S03,
//! repositories, notifications) and the review (S04). Spec: `docs/design/onboarding.md` §5.
//!
//! Pure: no I/O, no clock, no probes. The shell feeds [`SetupEvent`]s into [`reduce`] and
//! carries out the returned [`SetupCmd`]s. Three choices keep it pure:
//!
//! * **Field checks** need the machine ([`Answers::check`] takes a `&dyn Probe`). Typing emits
//!   [`SetupCmd::Check`]; the shell runs the check and answers with [`SetupEvent::Checked`].
//!   A result for text that is no longer in the field is ignored.
//! * **The review text** is [`write::render`] output. Its validator is injected once with
//!   [`SetupUi::with_validator`] (core cannot see the rule compiler); rendering itself is pure.
//! * **Time** arrives as [`SetupEvent::Tick`] (milliseconds on any monotonic clock). The undo
//!   window and the 5 s automatic re-check of a missing Claude use it.
//!
//! Text typed into a text box arrives as [`SetupEvent::Input`] with the box's whole text (the
//! GUI's `oninput`); keys arrive as [`SetupEvent::Key`] and never type. So `s` always skips and
//! `r` always re-checks, whatever is in a box.
//!
//! Step progress: `Enter` on a step marks it done and `s` marks it skipped in the
//! [`State`] at once, so leaving with `Esc` and reopening resumes after the last answered
//! step (AC9). The state is handed to the shell to save with [`SetupCmd::SaveState`] whenever
//! setup closes or writes.

use crate::{keymap::KeyChord, view::Hint, view::Tone};
use neil_core::{
    ConfigError,
    config::{Config, docs},
    onboard::{
        Answers, Detected, Field, FieldCheck, State, Step, StepState,
        detect::{Availability, Claude, Gh, Login},
        write::{self, Mode},
    },
};
use std::{fmt, sync::Arc};

/// The first-pass steps, in order ("Setup · n of 4").
pub const STEPS: [Step; 4] = [Step::Claude, Step::Location, Step::Repos, Step::Notify];
/// How long `u` undoes a write.
pub const UNDO_MS: u64 = 10_000;
/// How often a missing Claude is looked for again while its step is open.
pub const RECHECK_MS: u64 = 5_000;
/// Most repositories the checklist shows.
pub const MAX_REPOS_SHOWN: usize = 50;
/// How Claude Code is installed (assumption A3; verify before release).
pub const INSTALL_COMMAND: &str = "npm install -g @anthropic-ai/claude-code";
/// Where the file goes when the shell names no other path.
pub const DEFAULT_TARGET: &str = "~/.config/neil/neil.toml";

/// Checks a rendered config; the shell passes the real validator (guard ceiling and rule
/// compiler). The default accepts anything that loads.
type ValidateFn = dyn Fn(&Config) -> Result<(), Vec<ConfigError>> + Send + Sync;

#[derive(Clone)]
pub struct Validator(Arc<ValidateFn>);

impl Validator {
    pub fn new(
        f: impl Fn(&Config) -> Result<(), Vec<ConfigError>> + Send + Sync + 'static,
    ) -> Self {
        Self(Arc::new(f))
    }
    pub fn check(&self, cfg: &Config) -> Result<(), Vec<ConfigError>> {
        (self.0)(cfg)
    }
}

impl Default for Validator {
    fn default() -> Self {
        Self::new(|_| Ok(()))
    }
}

impl fmt::Debug for Validator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Validator(..)")
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// S01.
    Plan,
    Step(Step),
    /// S04.
    Review,
    /// Setup left (closed, or written). Only the undo key still acts.
    Closed,
}

/// A text box under check.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldState {
    pub field: Field,
    pub text: String,
    /// The check result for `text` has arrived.
    pub checked: bool,
    /// What is wrong with `text`, shown under the box and repeated when `Enter` is refused.
    pub problem: Option<String>,
    /// A replacement that would pass, accepted with `Tab`.
    pub suggestion: Option<String>,
}

impl FieldState {
    fn new(field: Field) -> Self {
        Self {
            field,
            text: String::new(),
            checked: false,
            problem: None,
            suggestion: None,
        }
    }
    /// The text was checked and passed.
    pub fn is_ok(&self) -> bool {
        self.checked && self.problem.is_none() && !self.text.trim().is_empty()
    }
}

/// "Config written · u undo" and the like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupToast {
    pub text: String,
    /// `u` undoes the write while `now < until_ms`.
    pub undo: bool,
    pub until_ms: u64,
}

#[derive(Clone, Debug)]
pub enum SetupEvent {
    Key(KeyChord),
    /// The whole text of the focused box (path, folder, or the repository filter).
    Input(String),
    /// The result of a [`SetupCmd::Check`].
    Checked {
        field: Field,
        text: String,
        check: FieldCheck,
    },
    /// Detection finished (first run or after [`SetupCmd::Detect`]).
    Detected(Box<Detected>),
    /// The folder picker closed: the chosen folder, or `None` when cancelled.
    Picked(Option<String>),
    /// There is no folder picker on this machine.
    NoPicker,
    /// Folder completions for `text` (the answer to [`SetupCmd::Complete`]).
    Completed {
        text: String,
        items: Vec<String>,
    },
    /// The answer to [`SetupCmd::LoadGhRepos`]; `None` when `gh` failed.
    GhRepos(Option<Vec<String>>),
    /// The [`SetupCmd::Write`] succeeded.
    Written,
    WriteFailed(String),
    /// The [`SetupCmd::Undo`] finished.
    Undone,
    /// Monotonic time in milliseconds.
    Tick {
        now_ms: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum SetupCmd {
    /// Hide the setup overlay.
    Close,
    /// Save the setup state (`State::save`).
    SaveState(State),
    /// Write this exact text to the target (`write::write`), then send `Written` or
    /// `WriteFailed`.
    Write(String),
    /// Apply the undo of the last write, then send `Undone`.
    Undo,
    /// Run detection again, then send `Detected`.
    Detect,
    /// Run `Answers::check(field, text, probe)`, then send `Checked`.
    Check { field: Field, text: String },
    /// Put this text on the clipboard.
    Copy(String),
    /// Send a test desktop notification.
    TestNotify,
    /// Open the OS folder picker, then send `Picked` or `NoPicker`.
    PickFolder,
    /// List folders completing `text` (`pick::complete_dir`), then send `Completed`.
    Complete { text: String },
    /// List the user's GitHub repositories (`gh repo list`), then send `GhRepos`.
    LoadGhRepos,
    /// Show a short message.
    Notice(String),
}

/// GitHub repositories on the repositories step.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum GhList {
    /// Not asked yet.
    #[default]
    Idle,
    Loading,
    Loaded(Vec<String>),
    Failed,
    /// `gh` is missing or not logged in.
    Unavailable,
}

/// Which group of the folder checklist a row is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirGroup {
    Work,
    Recent,
    Added,
}

impl DirGroup {
    pub fn title(self) -> &'static str {
        match self {
            Self::Work => "Work folders",
            Self::Recent => "Recent repositories",
            Self::Added => "Added by you",
        }
    }
}

/// A row of the folder checklist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DirRow {
    pub path: String,
    pub detail: String,
    pub group: DirGroup,
}

#[derive(Clone, Debug)]
pub struct SetupUi {
    pub screen: Screen,
    pub answers: Answers,
    pub detected: Detected,
    pub state: State,
    /// The text box of the current screen, when it has one under check.
    pub field: Option<FieldState>,
    pub toast: Option<SetupToast>,
    /// Repository filter, typed on the repositories step.
    pub filter: String,
    /// Highlighted row of the current checklist (after filtering).
    pub cursor: usize,
    /// The file as it is now (`None`: no file, a new one is written).
    pub existing: Option<String>,
    /// Shown path of the file setup writes.
    pub target: String,
    pub validate: Validator,
    /// Rendered review text, or why it could not be rendered. Set when the review opens.
    pub review_text: Option<Result<String, String>>,
    /// A write is in flight.
    pub writing: bool,
    /// Why the last write failed.
    pub error: Option<String>,
    pub now_ms: u64,
    last_detect_ms: u64,
    /// Folder completions for the text in the folder box.
    pub completions: Vec<String>,
    /// Highlighted completion.
    pub completion_cursor: usize,
    /// GitHub repositories for the repositories step.
    pub gh: GhList,
}

impl SetupUi {
    /// Setup for `det` and `cfg`. With a draft in `state` the answers are restored and setup
    /// resumes at the first open step (AC9); otherwise it starts with the plan when that has
    /// not been seen, else at the first open step.
    pub fn new(det: Detected, cfg: &Config, state: State) -> Self {
        let answers = state
            .draft
            .clone()
            .unwrap_or_else(|| Answers::suggest(&det, cfg));
        let screen = if state.draft.is_none() && !state.seen_plan {
            Screen::Plan
        } else {
            first_open(&state, &det).map_or(Screen::Review, Screen::Step)
        };
        let mut ui = Self {
            screen,
            answers,
            detected: det,
            state,
            field: None,
            toast: None,
            filter: String::new(),
            cursor: 0,
            existing: None,
            target: DEFAULT_TARGET.into(),
            validate: Validator::default(),
            review_text: None,
            writing: false,
            error: None,
            now_ms: 0,
            last_detect_ms: 0,
            completions: vec![],
            completion_cursor: 0,
            gh: GhList::Idle,
        };
        ui.enter(screen);
        ui
    }

    /// The current file text; the review then shows an edit of it.
    pub fn with_existing(mut self, text: impl Into<String>) -> Self {
        self.existing = Some(text.into());
        self.refresh_review();
        self
    }

    pub fn with_target(mut self, path: impl Into<String>) -> Self {
        self.target = path.into();
        self
    }

    pub fn with_validator(mut self, v: Validator) -> Self {
        self.validate = v;
        self.refresh_review();
        self
    }

    /// Open a screen directly (palette entries such as `Setup: Repositories`).
    pub fn open(&mut self, screen: Screen) {
        self.toast = None;
        self.enter(screen);
    }

    /// How [`write::render`] treats the existing file.
    pub fn mode(&self) -> Mode {
        if self.existing.is_some() {
            Mode::Edit
        } else {
            Mode::New
        }
    }

    /// Exactly what [`write::render`] gives for the current answers.
    pub fn render(&self) -> Result<String, String> {
        let v = |c: &Config| self.validate.check(c);
        write::render(
            self.existing.as_deref(),
            &self.answers.edits(),
            self.mode(),
            &v,
        )
        .map_err(|e| e.to_string())
    }

    /// `u` would undo the last write now.
    pub fn undo_live(&self) -> bool {
        self.toast
            .as_ref()
            .is_some_and(|t| t.undo && self.now_ms < t.until_ms)
    }

    fn claude_found(&self) -> bool {
        matches!(self.detected.claude, Claude::Found { .. })
    }

    fn refresh_review(&mut self) {
        if self.screen == Screen::Review {
            self.review_text = Some(self.render());
        }
    }

    fn enter(&mut self, screen: Screen) {
        self.screen = screen;
        self.cursor = 0;
        self.filter.clear();
        self.error = None;
        self.completions.clear();
        self.completion_cursor = 0;
        self.field = match screen {
            Screen::Step(Step::Claude) if !self.claude_found() => {
                let mut f = FieldState::new(Field::ClaudePath);
                f.text = self.answers.claude_bin.clone().unwrap_or_default();
                Some(f)
            }
            _ => None,
        };
        self.review_text = (screen == Screen::Review).then(|| self.render());
    }

    fn step_index(&self, s: Step) -> Option<usize> {
        STEPS.iter().position(|x| *x == s)
    }

    fn next_after(&mut self, s: Step) {
        let next = self
            .step_index(s)
            .and_then(|i| STEPS.get(i + 1))
            .map_or(Screen::Review, |n| Screen::Step(*n));
        self.enter(next);
    }

    fn back(&mut self) {
        let to = match self.screen {
            Screen::Step(s) => match self.step_index(s) {
                Some(0) | None => Screen::Plan,
                Some(i) => Screen::Step(STEPS[i - 1]),
            },
            Screen::Review => Screen::Step(STEPS[STEPS.len() - 1]),
            other => other,
        };
        self.enter(to);
    }

    fn close(&mut self, keep_draft: bool) -> Vec<SetupCmd> {
        self.state.seen_plan = true;
        if keep_draft {
            self.state.draft = Some(self.answers.clone());
        }
        self.screen = Screen::Closed;
        self.field = None;
        vec![SetupCmd::SaveState(self.state.clone()), SetupCmd::Close]
    }

    /// Rows of the folder checklist: detected work folders, recently changed repository
    /// folders, then folders only in the answers (added by the user).
    pub fn dir_rows(&self) -> Vec<DirRow> {
        let mut rows: Vec<DirRow> = self
            .detected
            .work_dirs
            .iter()
            .map(|d| DirRow {
                path: d.path.display().to_string(),
                detail: match d.repos {
                    1 => "1 git repository".into(),
                    n => format!("{n} git repositories"),
                },
                group: DirGroup::Work,
            })
            .collect();
        for d in &self.detected.recent_dirs {
            let path = d.display().to_string();
            if !rows.iter().any(|r| r.path == path) {
                rows.push(DirRow {
                    path,
                    detail: "git repository".into(),
                    group: DirGroup::Recent,
                });
            }
        }
        for w in &self.answers.work_dirs {
            if !rows.iter().any(|r| &r.path == w) {
                rows.push(DirRow {
                    path: w.clone(),
                    detail: "added".into(),
                    group: DirGroup::Added,
                });
            }
        }
        rows
    }

    /// Every repository offered, before filtering: local ones, GitHub ones, then
    /// configured ones found neither way.
    pub fn repo_rows(&self) -> Vec<String> {
        let mut rows: Vec<String> = self.detected.repos.iter().map(|r| r.to_string()).collect();
        if let GhList::Loaded(gh) = &self.gh {
            for r in gh {
                if !rows.contains(r) {
                    rows.push(r.clone());
                }
            }
        }
        for r in &self.answers.repos {
            if !rows.contains(r) {
                rows.push(r.clone());
            }
        }
        rows
    }

    /// Where a repository row came from ("local · ~/src/api", "GitHub" or "").
    pub fn repo_detail(&self, slug: &str) -> String {
        if let Some(l) = self
            .detected
            .local_repos
            .iter()
            .find(|l| l.slug.as_str() == slug)
        {
            return format!("local · {}", l.path.display());
        }
        if self.detected.repos.iter().any(|r| r.as_str() == slug) {
            return "local".into();
        }
        match &self.gh {
            GhList::Loaded(gh) if gh.iter().any(|g| g == slug) => "GitHub".into(),
            _ => String::new(),
        }
    }

    /// Repositories matching the filter (fuzzy, best first), and how many matched before
    /// the [`MAX_REPOS_SHOWN`] cap.
    pub fn filtered_repos_counted(&self) -> (Vec<String>, usize) {
        let mut hits = neil_core::onboard::pick::fuzzy_filter(&self.filter, self.repo_rows());
        let n = hits.len();
        hits.truncate(MAX_REPOS_SHOWN);
        (hits, n)
    }

    /// Repositories matching the filter, at most [`MAX_REPOS_SHOWN`].
    pub fn filtered_repos(&self) -> Vec<String> {
        self.filtered_repos_counted().0
    }

    /// Ask for the GitHub list when the repositories step shows and it was not asked yet.
    fn want_gh(&mut self) -> Option<SetupCmd> {
        if self.screen != Screen::Step(Step::Repos) || self.gh != GhList::Idle {
            return None;
        }
        if self.detected.gh == neil_core::onboard::Gh::Ready {
            self.gh = GhList::Loading;
            Some(SetupCmd::LoadGhRepos)
        } else {
            self.gh = GhList::Unavailable;
            None
        }
    }

    fn rows_len(&self) -> usize {
        match self.screen {
            Screen::Step(Step::Location) => self.dir_rows().len(),
            Screen::Step(Step::Repos) => self.filtered_repos().len(),
            _ => 0,
        }
    }
}

fn first_open(state: &State, det: &Detected) -> Option<Step> {
    STEPS
        .iter()
        .copied()
        .find(|s| state.status(*s, det) == StepState::Open)
}

fn toggle(list: &mut Vec<String>, item: &str) {
    if let Some(i) = list.iter().position(|x| x == item) {
        list.remove(i);
    } else {
        list.push(item.to_string());
    }
}

/// A key as setup reads it. Modifier chords other than `Shift+Tab` mean nothing here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum K {
    Enter,
    Esc,
    Tab,
    BackTab,
    Space,
    Up,
    Down,
    Char(char),
}

fn key(c: &KeyChord) -> Option<K> {
    if c.ctrl || c.alt {
        return None;
    }
    let k = match (c.key.as_str(), c.shift) {
        ("tab", true) => K::BackTab,
        ("tab", false) => K::Tab,
        ("enter", _) => K::Enter,
        ("esc", _) => K::Esc,
        (" ", _) => K::Space,
        ("up", _) => K::Up,
        ("down", _) => K::Down,
        (s, false) => {
            let mut it = s.chars();
            match (it.next(), it.next()) {
                (Some(ch), None) => K::Char(ch),
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(k)
}

/// Apply one event. Pure: every effect is a returned command.
pub fn reduce(ui: &mut SetupUi, ev: SetupEvent) -> Vec<SetupCmd> {
    match ev {
        SetupEvent::Key(c) => {
            let before = ui.screen;
            let mut cmds = key(&c).map_or_else(Vec::new, |k| on_key(ui, k));
            if ui.screen != before {
                cmds.extend(ui.want_gh());
            }
            cmds
        }
        SetupEvent::Picked(None) => vec![],
        SetupEvent::Picked(Some(path)) => {
            let path = path.trim().to_string();
            if path.is_empty() || ui.screen != Screen::Step(Step::Location) {
                return vec![];
            }
            let known = ui.answers.work_dirs.contains(&path);
            if !known {
                ui.answers.work_dirs.push(path.clone());
            }
            if let Some(i) = ui.dir_rows().iter().position(|r| r.path == path) {
                ui.cursor = i;
            }
            if known {
                vec![SetupCmd::Notice("Already in the list.".into())]
            } else {
                vec![]
            }
        }
        SetupEvent::NoPicker => vec![SetupCmd::Notice(
            "No folder picker here — press a to type a path".into(),
        )],
        SetupEvent::Completed { text, items } => {
            if ui
                .field
                .as_ref()
                .is_some_and(|f| f.field == Field::WorkDir && f.text == text)
            {
                ui.completions = items;
                ui.completion_cursor = 0;
            }
            vec![]
        }
        SetupEvent::GhRepos(list) => {
            if ui.gh == GhList::Loading {
                ui.gh = list.map_or(GhList::Failed, GhList::Loaded);
            }
            vec![]
        }
        SetupEvent::Input(text) => on_input(ui, text),
        SetupEvent::Checked { field, text, check } => {
            if let Some(f) = ui
                .field
                .as_mut()
                .filter(|f| f.field == field && f.text == text)
            {
                f.checked = true;
                (f.problem, f.suggestion) = match check {
                    FieldCheck::Ok => (None, None),
                    FieldCheck::Bad {
                        message,
                        suggestion,
                    } => (Some(message), suggestion),
                };
            }
            vec![]
        }
        SetupEvent::Detected(det) => {
            ui.detected = *det;
            ui.last_detect_ms = ui.now_ms;
            if ui.answers.claude_bin.is_none()
                && let Claude::Found {
                    path,
                    on_path: false,
                    ..
                } = &ui.detected.claude
            {
                ui.answers.claude_bin = Some(path.display().to_string());
            }
            if ui.claude_found() && ui.screen == Screen::Step(Step::Claude) {
                ui.field = None;
            }
            ui.refresh_review();
            vec![]
        }
        SetupEvent::Written => {
            ui.writing = false;
            for s in STEPS {
                if !ui.answers.skipped.contains(&s) {
                    ui.state.mark_done(s);
                }
            }
            ui.state.draft = None;
            ui.toast = Some(SetupToast {
                text: "Config written · u undo".into(),
                undo: true,
                until_ms: ui.now_ms + UNDO_MS,
            });
            ui.close(false)
        }
        SetupEvent::WriteFailed(msg) => {
            ui.writing = false;
            ui.error = Some(msg);
            vec![]
        }
        SetupEvent::Undone => {
            ui.toast = Some(SetupToast {
                text: "Config change undone".into(),
                undo: false,
                until_ms: ui.now_ms + 2_500,
            });
            vec![]
        }
        SetupEvent::Tick { now_ms } => {
            ui.now_ms = now_ms;
            if let Some(c) = ui.want_gh() {
                return vec![c];
            }
            if ui.toast.as_ref().is_some_and(|t| now_ms >= t.until_ms) {
                ui.toast = None;
            }
            if ui.screen == Screen::Step(Step::Claude)
                && !ui.claude_found()
                && now_ms.saturating_sub(ui.last_detect_ms) >= RECHECK_MS
            {
                ui.last_detect_ms = now_ms;
                return vec![SetupCmd::Detect];
            }
            vec![]
        }
    }
}

fn on_input(ui: &mut SetupUi, text: String) -> Vec<SetupCmd> {
    if let Some(f) = ui.field.as_mut() {
        if f.text == text {
            return vec![];
        }
        *f = FieldState {
            text: text.clone(),
            ..FieldState::new(f.field)
        };
        let field = f.field;
        let mut cmds = vec![SetupCmd::Check {
            field,
            text: text.clone(),
        }];
        if field == Field::WorkDir {
            ui.completions.clear();
            ui.completion_cursor = 0;
            cmds.push(SetupCmd::Complete { text });
        }
        return cmds;
    }
    if ui.screen == Screen::Step(Step::Repos) {
        ui.filter = text;
        ui.cursor = 0;
    }
    vec![]
}

fn on_key(ui: &mut SetupUi, k: K) -> Vec<SetupCmd> {
    match ui.screen {
        Screen::Closed => {
            if k == K::Char('u') && ui.undo_live() {
                ui.toast = None;
                return vec![SetupCmd::Undo];
            }
            vec![]
        }
        Screen::Plan => match k {
            K::Enter => {
                ui.state.seen_plan = true;
                let to = if ui.claude_found() {
                    Screen::Review
                } else {
                    Screen::Step(Step::Claude)
                };
                ui.enter(to);
                vec![]
            }
            K::Char('c') => {
                ui.state.seen_plan = true;
                ui.enter(Screen::Step(STEPS[0]));
                vec![]
            }
            K::Char('r') => vec![SetupCmd::Detect],
            K::Esc => ui.close(false),
            _ => vec![],
        },
        Screen::Review => match k {
            K::Enter => match &ui.review_text {
                Some(Ok(t)) if !ui.writing => {
                    ui.writing = true;
                    ui.error = None;
                    vec![SetupCmd::Write(t.clone())]
                }
                _ => vec![],
            },
            K::Char('y') => match &ui.review_text {
                Some(Ok(t)) => vec![SetupCmd::Copy(t.clone())],
                _ => vec![],
            },
            K::BackTab if !ui.writing => {
                ui.back();
                vec![]
            }
            K::Esc if !ui.writing => ui.close(true),
            _ => vec![],
        },
        Screen::Step(s) => on_step_key(ui, s, k),
    }
}

/// Keys of the text box, when one is open. `None`: the key is not the box's.
fn on_field_key(ui: &mut SetupUi, s: Step, k: K) -> Option<Vec<SetupCmd>> {
    let completing = ui.field.as_ref()?.field == Field::WorkDir && !ui.completions.is_empty();
    match k {
        K::Up if completing => {
            ui.completion_cursor = ui.completion_cursor.saturating_sub(1);
            return Some(vec![]);
        }
        K::Down if completing => {
            ui.completion_cursor = (ui.completion_cursor + 1).min(ui.completions.len() - 1);
            return Some(vec![]);
        }
        K::Tab if completing => {
            let text = ui.completions[ui.completion_cursor.min(ui.completions.len() - 1)].clone();
            return Some(on_input(ui, text));
        }
        _ => {}
    }
    let f = ui.field.as_mut()?;
    match k {
        K::Tab => {
            let sug = f.suggestion.clone().or_else(|| match &ui.detected.claude {
                Claude::Missing {
                    did_you_mean: Some(p),
                    ..
                } if f.field == Field::ClaudePath && !f.checked => Some(p.display().to_string()),
                _ => None,
            })?;
            let field = f.field;
            *f = FieldState {
                text: sug.clone(),
                ..FieldState::new(field)
            };
            Some(vec![SetupCmd::Check { field, text: sug }])
        }
        K::Enter => {
            if !f.is_ok() {
                if f.text.trim().is_empty() && f.problem.is_none() {
                    f.problem = Some(match f.field {
                        Field::ClaudePath => "Enter the path of the claude program.".into(),
                        _ => "Enter a folder.".into(),
                    });
                }
                return Some(vec![]);
            }
            let text = f.text.trim().to_string();
            match f.field {
                Field::ClaudePath => {
                    ui.answers.claude_bin = Some(text);
                    ui.state.mark_done(s);
                    ui.next_after(s);
                }
                Field::WorkDir => {
                    // `~/src/` and `~/src` are the same folder.
                    let text = if text.len() > 1 {
                        text.trim_end_matches('/').to_string()
                    } else {
                        text
                    };
                    if !ui.answers.work_dirs.contains(&text) {
                        ui.answers.work_dirs.push(text.clone());
                    }
                    ui.field = None;
                    ui.completions.clear();
                    if let Some(i) = ui.dir_rows().iter().position(|r| r.path == text) {
                        ui.cursor = i;
                    }
                }
                Field::Repo | Field::Port => ui.field = None,
            }
            Some(vec![])
        }
        // Leaving the "add a folder" box; the Claude box has its own Esc.
        K::Esc if f.field == Field::WorkDir => {
            ui.field = None;
            ui.completions.clear();
            Some(vec![])
        }
        _ => None,
    }
}

fn on_step_key(ui: &mut SetupUi, s: Step, k: K) -> Vec<SetupCmd> {
    if let Some(cmds) = on_field_key(ui, s, k) {
        return cmds;
    }
    let adding = ui.field.as_ref().is_some_and(|f| f.field == Field::WorkDir);
    if adding {
        // While the folder box is open only its own keys act.
        return vec![];
    }
    let rows = ui.rows_len();
    match (s, k) {
        (_, K::BackTab) => {
            ui.back();
            vec![]
        }
        (Step::Claude, K::Esc) if !ui.claude_found() => {
            // "Continue without": setup goes on; the step stays open.
            ui.next_after(s);
            vec![]
        }
        (Step::Repos, K::Esc) if !ui.filter.is_empty() => {
            ui.filter.clear();
            ui.cursor = 0;
            vec![]
        }
        (_, K::Esc) => ui.close(true),
        (Step::Claude, K::Char('r')) => {
            ui.last_detect_ms = ui.now_ms;
            vec![SetupCmd::Detect]
        }
        (Step::Claude, K::Char('y')) if !ui.claude_found() => {
            vec![SetupCmd::Copy(INSTALL_COMMAND.into())]
        }
        (Step::Claude, K::Enter) if ui.claude_found() => {
            ui.state.mark_done(s);
            ui.next_after(s);
            vec![]
        }
        (Step::Claude, _) => vec![],
        (_, K::Enter) => {
            ui.answers.skipped.retain(|x| *x != s);
            ui.state.mark_done(s);
            ui.next_after(s);
            vec![]
        }
        (_, K::Char('s')) => {
            ui.answers.skip(s);
            ui.state.mark_skipped(s);
            ui.next_after(s);
            vec![]
        }
        (_, K::Up) if rows > 0 => {
            ui.cursor = ui.cursor.saturating_sub(1);
            vec![]
        }
        (_, K::Down) if rows > 0 => {
            ui.cursor = (ui.cursor + 1).min(rows - 1);
            vec![]
        }
        (Step::Location, K::Char('1')) => {
            ui.answers.location = Some(neil_core::Location::Cloud);
            vec![]
        }
        (Step::Location, K::Char('2')) => {
            ui.answers.location = Some(neil_core::Location::Local);
            vec![]
        }
        (Step::Location, K::Char('a')) => {
            ui.field = Some(FieldState::new(Field::WorkDir));
            vec![]
        }
        (Step::Location, K::Char('b')) => vec![SetupCmd::PickFolder],
        (Step::Location, K::Space) => {
            if let Some(r) = ui.dir_rows().get(ui.cursor) {
                let p = r.path.clone();
                toggle(&mut ui.answers.work_dirs, &p);
            }
            vec![]
        }
        (Step::Repos, K::Space) => {
            if let Some(r) = ui.filtered_repos().get(ui.cursor) {
                toggle(&mut ui.answers.repos, r);
            }
            vec![]
        }
        (Step::Notify, K::Space) => {
            ui.answers.notify = Some(!ui.answers.notify.unwrap_or(true));
            vec![]
        }
        (Step::Notify, K::Char('t')) => vec![SetupCmd::TestNotify],
        _ => vec![],
    }
}

// ---------------------------------------------------------------------------------------
// Views: plain data a shell renders without further logic.

/// A status tag such as "required · found".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub tone: Tone,
}

/// One line of the plan (S01).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanLine {
    pub title: String,
    /// What was found or will be used.
    pub value: String,
    /// One-line purpose.
    pub help: String,
    pub tag: Tag,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanView {
    pub title: String,
    pub subtitle: String,
    pub lines: Vec<PlanLine>,
    /// `Enter`: "Use these settings", or "Fix Claude" when it is missing.
    pub primary: Hint,
    /// The note under the card.
    pub note: String,
    pub hints: Vec<Hint>,
}

/// One entry of the setup rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailItem {
    pub title: String,
    /// "required", "optional", "done", "skipped" (empty for "Review and write").
    pub status: String,
    pub tone: Tone,
    pub current: bool,
}

/// Copy for one key the step sets (§7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDoc {
    pub key: String,
    pub summary: String,
    pub default: String,
}

/// A row of a checklist or of a set of exclusive choices.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckLine {
    pub label: String,
    pub detail: String,
    /// Key that picks it (`1`, `2`), when it has one.
    pub key: Option<String>,
    pub on: bool,
    /// The highlighted row (`Space` toggles it).
    pub cursor: bool,
    /// Heading of the group the row starts or belongs to ("" = none).
    pub group: String,
}

/// The text box of a step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputView {
    pub label: String,
    pub text: String,
    pub placeholder: String,
    pub problem: Option<String>,
    pub suggestion: Option<String>,
    pub ok: bool,
    /// Folder completions under the box; `completion` is the highlighted one.
    pub completions: Vec<String>,
    pub completion: usize,
}

/// What the Claude step knows (S02).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeView {
    Found {
        path: String,
        version: Option<String>,
        logged_in: bool,
    },
    Missing {
        install: String,
        searched: Vec<String>,
    },
    Checking,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StepView {
    pub step: Step,
    /// 1-based position among [`STEPS`].
    pub index: usize,
    pub total: usize,
    /// "Setup · 2 of 4".
    pub badge: String,
    pub title: String,
    pub intro: String,
    pub required: bool,
    pub rail: Vec<RailItem>,
    pub keys: Vec<KeyDoc>,
    pub claude: Option<ClaudeView>,
    /// Exclusive choices (where sessions run; notifications on/off).
    pub choices: Vec<CheckLine>,
    pub checklist_title: String,
    pub checklist: Vec<CheckLine>,
    /// Shown when the checklist is empty.
    pub empty: Option<String>,
    /// The repository filter, on the repositories step.
    pub filter: Option<String>,
    pub input: Option<InputView>,
    pub hints: Vec<Hint>,
    /// The profile the answers are for ("Profile: work").
    pub profile: String,
    /// Quiet status lines under the checklist (loading, counts).
    pub notes: Vec<String>,
    /// The step offers the OS folder picker (`b`).
    pub browse: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewView {
    pub path: String,
    pub new_file: bool,
    /// Exactly the text that `Enter` writes.
    pub text: Option<String>,
    /// Why the text could not be made, or the last write failed.
    pub error: Option<String>,
    /// Keys left at their default and so not written.
    pub defaults_left: usize,
    pub rail: Vec<RailItem>,
    pub writing: bool,
    pub hints: Vec<Hint>,
}

/// A footer hint with the chords it stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupHint {
    pub keys: Vec<KeyChord>,
    pub label: String,
}

impl SetupHint {
    fn new(keys: &[&str], label: &str) -> Self {
        Self {
            keys: keys
                .iter()
                .map(|k| match *k {
                    "BackTab" => KeyChord {
                        shift: true,
                        ..KeyChord::plain("tab")
                    },
                    k => KeyChord::plain(k),
                })
                .collect(),
            label: label.into(),
        }
    }

    /// As the footer shows it.
    pub fn hint(&self) -> Hint {
        Hint {
            keys: self.keys.iter().map(key_text).collect::<Vec<_>>().join(" "),
            label: self.label.clone(),
        }
    }
}

/// `Enter`, `Esc`, `Shift+Tab`, `Space`, `↑`, `c`.
pub fn key_text(c: &KeyChord) -> String {
    match (c.key.as_str(), c.shift) {
        ("tab", true) => "Shift+Tab".into(),
        ("tab", false) => "Tab".into(),
        ("enter", _) => "Enter".into(),
        ("esc", _) => "Esc".into(),
        (" ", _) => "Space".into(),
        ("up", _) => "↑".into(),
        ("down", _) => "↓".into(),
        (k, _) => k.into(),
    }
}

fn plain(c: &str) -> String {
    c.into()
}

fn tag(text: &str, tone: Tone) -> Tag {
    Tag {
        text: text.into(),
        tone,
    }
}

fn first_dir(det: &Detected, a: &Answers) -> Option<String> {
    a.work_dirs
        .first()
        .cloned()
        .or_else(|| det.work_dirs.first().map(|d| d.path.display().to_string()))
}

/// The five lines of S01.
pub fn plan(det: &Detected, a: &Answers) -> Vec<PlanLine> {
    let skipped = |s: Step| a.skipped.contains(&s);
    let claude = match &det.claude {
        Claude::Found { path, version, .. } => {
            let mut help = plain("The program Neil starts for every session.");
            let mut facts = vec![];
            if let Some(v) = version {
                facts.push(format!("Version {v}"));
            }
            facts.push(match det.login {
                Login::Present => "logged in".into(),
                Login::Unknown => "login is checked when the first session starts".into(),
            });
            help.push(' ');
            help.push_str(&facts.join(", "));
            help.push('.');
            let shown = a
                .claude_bin
                .clone()
                .unwrap_or_else(|| path.display().to_string());
            PlanLine {
                title: "Claude".into(),
                value: shown,
                help,
                tag: tag("required · found", Tone::Good),
                required: true,
            }
        }
        Claude::Missing { .. } => PlanLine {
            title: "Claude".into(),
            value: "Not found".into(),
            help: format!(
                "No session can start without it. Install it with {INSTALL_COMMAND}, or point Neil at it."
            ),
            tag: tag("required · missing", Tone::Attention),
            required: true,
        },
        Claude::Unknown => PlanLine {
            title: "Claude".into(),
            value: "Checking…".into(),
            help: "The program Neil starts for every session.".into(),
            tag: tag("required · checking", Tone::Neutral),
            required: true,
        },
    };
    let dir = first_dir(det, a);
    let location = {
        let local = a.location == Some(neil_core::Location::Local);
        let value = match (skipped(Step::Location), local, a.work_dirs.as_slice()) {
            (true, ..) => "Built-in default: cloud, local anywhere in your home folder".into(),
            (_, false, []) => "Cloud; local sessions may use your home folder".into(),
            (_, true, []) => "Local, anywhere in your home folder".into(),
            (_, false, w) => format!("Cloud, with local allowed in {}", w.join(", ")),
            (_, true, w) => format!("Local, in {}", w.join(", ")),
        };
        let t = if skipped(Step::Location) {
            "optional · skipped"
        } else if a.work_dirs.is_empty() {
            "optional · default"
        } else {
            "optional · detected"
        };
        PlanLine {
            title: "Where sessions run".into(),
            value,
            help: "Local sessions may only work inside these folders.".into(),
            tag: tag(t, Tone::Neutral),
            required: false,
        }
    };
    let repos = {
        let n = det.repos.len();
        let under = dir
            .as_deref()
            .map(|d| format!(" under {d}"))
            .unwrap_or_default();
        let value = if skipped(Step::Repos) {
            "None listed".into()
        } else if n == 0 && a.repos.is_empty() {
            "None found".into()
        } else if n == 0 || a.repos.len() == n {
            format!("{} found{under}", a.repos.len().max(n))
        } else {
            format!("{n} found{under}, {} selected", a.repos.len())
        };
        let t = if skipped(Step::Repos) {
            "optional · skipped"
        } else if a.repos.is_empty() {
            "optional · none"
        } else {
            "optional · detected"
        };
        PlanLine {
            title: "Repositories".into(),
            value,
            help: "Listed in the new-session picker so you choose instead of type.".into(),
            tag: tag(t, Tone::Neutral),
            required: false,
        }
    };
    let notify = {
        let on = a.notify.unwrap_or(true);
        let value = if det.notify == Availability::Unavailable {
            "Not available in this build".into()
        } else if on {
            "Desktop notifications when a session needs you".into()
        } else {
            "Off".into()
        };
        let t = if skipped(Step::Notify) {
            "optional · skipped"
        } else if on {
            "optional · default"
        } else {
            "optional · off"
        };
        PlanLine {
            title: "Notifications".into(),
            value,
            help: "Only while Neil is not focused. Change per kind later.".into(),
            tag: tag(t, Tone::Neutral),
            required: false,
        }
    };
    let gh = {
        let (value, help, t, tone) = match det.gh {
            Gh::Ready => (
                "gh is ready",
                "Shows CI and review state on a session.".to_string(),
                "optional · ready",
                Tone::Good,
            ),
            Gh::NotLoggedIn => (
                "gh is installed but not logged in",
                "Shows CI and review state on a session. Run gh auth login, then re-check."
                    .to_string(),
                "optional · off",
                Tone::Neutral,
            ),
            Gh::Missing => (
                "gh is not installed",
                "Shows CI and review state on a session. Install gh, then re-check.".to_string(),
                "optional · off",
                Tone::Neutral,
            ),
            Gh::Unknown => (
                "Checking…",
                "Shows CI and review state on a session.".to_string(),
                "optional · checking",
                Tone::Neutral,
            ),
        };
        PlanLine {
            title: "Pull requests".into(),
            value: value.into(),
            help,
            tag: tag(t, tone),
            required: false,
        }
    };
    vec![claude, location, repos, notify, gh]
}

/// S01, ready to draw.
pub fn plan_view(ui: &SetupUi) -> PlanView {
    let found = ui.claude_found();
    PlanView {
        title: "Neil is ready. Here is what it found.".into(),
        subtitle: "Nothing is written until you confirm. Every line can be changed now or later."
            .into(),
        lines: plan(&ui.detected, &ui.answers),
        primary: Hint {
            keys: "Enter".into(),
            label: if found {
                "Use these settings".into()
            } else {
                "Fix Claude".into()
            },
        },
        note: format!(
            "Writes {}. Skip keeps the defaults in memory and writes nothing.",
            ui.target
        ),
        hints: hints(ui).iter().map(SetupHint::hint).collect(),
    }
}

fn step_title(s: Step) -> &'static str {
    match s {
        Step::Claude => "Claude",
        Step::Location => "Where sessions run",
        Step::Repos => "Repositories",
        Step::Notify => "Notifications",
        Step::Gh => "Pull requests",
        Step::Slack => "Slack",
        Step::Narro => "Browser checks",
        Step::Web => "Web page",
        Step::Backup => "Backups",
        Step::Profile => "Profiles",
    }
}

/// The setup rail: the four steps and "Review and write".
pub fn rail(ui: &SetupUi) -> Vec<RailItem> {
    let mut out: Vec<RailItem> = STEPS
        .iter()
        .map(|s| {
            let st = ui.state.status(*s, &ui.detected);
            let required = neil_core::onboard::state::step_required(*s);
            let (status, tone) = match st {
                StepState::Done => ("done", Tone::Good),
                StepState::Skipped => ("skipped", Tone::Neutral),
                StepState::Open if required => ("required", Tone::Attention),
                StepState::Open => ("optional", Tone::Neutral),
            };
            RailItem {
                title: step_title(*s).into(),
                status: status.into(),
                tone,
                current: ui.screen == Screen::Step(*s),
            }
        })
        .collect();
    out.push(RailItem {
        title: "Review and write".into(),
        status: String::new(),
        tone: Tone::Neutral,
        current: ui.screen == Screen::Review,
    });
    out
}

fn key_docs(s: Step) -> Vec<KeyDoc> {
    docs::for_step(s)
        .map(|d| KeyDoc {
            key: d.path.into(),
            summary: d.summary.into(),
            default: d.default.into(),
        })
        .collect()
}

fn input_view(f: &FieldState, label: &str, placeholder: &str) -> InputView {
    InputView {
        label: label.into(),
        text: f.text.clone(),
        placeholder: placeholder.into(),
        problem: f.problem.clone(),
        suggestion: f.suggestion.clone(),
        ok: f.is_ok(),
        completions: vec![],
        completion: 0,
    }
}

/// The current step, ready to draw (`None` off the step screens).
pub fn step_view(ui: &SetupUi) -> Option<StepView> {
    let Screen::Step(s) = ui.screen else {
        return None;
    };
    let index = STEPS.iter().position(|x| *x == s).map_or(0, |i| i + 1);
    let mut v = StepView {
        step: s,
        index,
        total: STEPS.len(),
        badge: format!("Setup · {index} of {}", STEPS.len()),
        title: String::new(),
        intro: String::new(),
        required: neil_core::onboard::state::step_required(s),
        rail: rail(ui),
        keys: key_docs(s),
        claude: None,
        choices: vec![],
        checklist_title: String::new(),
        checklist: vec![],
        empty: None,
        filter: None,
        input: None,
        hints: hints(ui).iter().map(SetupHint::hint).collect(),
        profile: format!("Profile: {}", ui.answers.profile),
        notes: vec![],
        browse: false,
    };
    match s {
        Step::Claude => {
            let (title, intro, cv) = match &ui.detected.claude {
                Claude::Found { path, version, .. } => (
                    "Claude Code is ready",
                    "Neil starts this program for every session.",
                    ClaudeView::Found {
                        path: ui
                            .answers
                            .claude_bin
                            .clone()
                            .unwrap_or_else(|| path.display().to_string()),
                        version: version.clone(),
                        logged_in: ui.detected.login == Login::Present,
                    },
                ),
                Claude::Missing { searched, .. } => (
                    "Neil could not find Claude Code",
                    "Neil starts the claude program for every session. Without it you can look \
                     around, but no session can start.",
                    ClaudeView::Missing {
                        install: INSTALL_COMMAND.into(),
                        searched: std::iter::once("PATH".to_string())
                            .chain(searched.iter().map(|p| p.display().to_string()))
                            .collect(),
                    },
                ),
                Claude::Unknown => (
                    "Looking for Claude Code",
                    "Neil starts the claude program for every session.",
                    ClaudeView::Checking,
                ),
            };
            v.title = title.into();
            v.intro = intro.into();
            v.claude = Some(cv);
            v.input = ui
                .field
                .as_ref()
                .map(|f| input_view(f, "Point Neil at it", "/path/to/claude"));
        }
        Step::Location => {
            v.title = "Where should sessions run?".into();
            v.intro = "Cloud sessions run on Anthropic's machines. Local sessions run on this \
                       computer and can use your own tools."
                .into();
            let loc = ui.answers.location.unwrap_or_default();
            v.choices = [
                (neil_core::Location::Cloud, "Cloud", "1"),
                (neil_core::Location::Local, "Local", "2"),
            ]
            .iter()
            .map(|(l, label, k)| CheckLine {
                label: (*label).into(),
                detail: String::new(),
                key: Some((*k).into()),
                on: *l == loc,
                cursor: false,
                group: String::new(),
            })
            .collect();
            v.checklist_title = "Folders local sessions may work in".into();
            v.browse = true;
            v.checklist = ui
                .dir_rows()
                .into_iter()
                .enumerate()
                .map(|(i, r)| CheckLine {
                    on: ui.answers.work_dirs.contains(&r.path),
                    label: r.path,
                    detail: r.detail,
                    key: None,
                    cursor: i == ui.cursor,
                    group: r.group.title().into(),
                })
                .collect();
            if v.checklist.is_empty() {
                v.empty =
                    Some("No project folders found. Press b to browse or a to type a path.".into());
            } else if ui.answers.work_dirs.is_empty() {
                v.notes.push(
                    "No folder checked: local sessions may run anywhere in your home folder."
                        .into(),
                );
            }
            v.input = ui.field.as_ref().map(|f| {
                let mut i = input_view(f, "Folder", "~/src");
                i.completions.clone_from(&ui.completions);
                i.completion = ui.completion_cursor;
                // Half a folder name is not a mistake while completions are offered.
                if !i.completions.is_empty() {
                    i.problem = None;
                }
                i
            });
        }
        Step::Repos => {
            v.title = "Which repositories do you work on?".into();
            v.intro =
                "Listed in the new-session picker so you choose instead of type. Type to filter."
                    .into();
            v.checklist_title = "Repositories".into();
            v.filter = Some(ui.filter.clone());
            let (rows, matched) = ui.filtered_repos_counted();
            v.checklist = rows
                .into_iter()
                .enumerate()
                .map(|(i, r)| CheckLine {
                    on: ui.answers.repos.contains(&r),
                    detail: ui.repo_detail(&r),
                    label: r,
                    key: None,
                    cursor: i == ui.cursor,
                    group: String::new(),
                })
                .collect();
            if v.checklist.is_empty() {
                v.empty = Some(if ui.filter.is_empty() {
                    "No repositories found. Go back and add a folder, or type owner/name when \
                     you start a session."
                        .into()
                } else {
                    format!("No repository matches \"{}\".", ui.filter)
                });
            }
            if matched > MAX_REPOS_SHOWN {
                v.notes.push(format!(
                    "Showing {MAX_REPOS_SHOWN} of {matched}. Type to narrow."
                ));
            }
            match &ui.gh {
                GhList::Loading => v.notes.push("Loading GitHub repositories…".into()),
                GhList::Failed => v
                    .notes
                    .push("Could not load GitHub repositories. Local ones are listed.".into()),
                GhList::Unavailable => v
                    .notes
                    .push("Sign in with gh auth login to list GitHub repositories".into()),
                GhList::Idle | GhList::Loaded(_) => {}
            }
        }
        Step::Notify => {
            v.title = "Should Neil notify you?".into();
            v.intro = "A desktop notification when a session needs you, only while Neil is not \
                       focused. Slack: set up later."
                .into();
            let on = ui.answers.notify.unwrap_or(true);
            v.choices = vec![CheckLine {
                label: "Desktop notifications".into(),
                detail: if ui.detected.notify == Availability::Unavailable {
                    "Not available in this build".into()
                } else {
                    String::new()
                },
                key: Some("Space".into()),
                on,
                cursor: true,
                group: String::new(),
            }];
        }
        _ => {
            v.title = step_title(s).into();
        }
    }
    Some(v)
}

/// S04, ready to draw (`None` off the review screen).
pub fn review(ui: &SetupUi) -> Option<ReviewView> {
    if ui.screen != Screen::Review {
        return None;
    }
    let (text, err) = match &ui.review_text {
        Some(Ok(t)) => (Some(t.clone()), None),
        Some(Err(e)) => (None, Some(e.clone())),
        None => (None, None),
    };
    let edits = ui.answers.edits();
    let written = edits.sets.len() + usize::from(!edits.add_repos.is_empty());
    Some(ReviewView {
        path: ui.target.clone(),
        new_file: ui.existing.is_none(),
        text,
        error: ui.error.clone().or(err),
        defaults_left: docs::FIELDS.len().saturating_sub(written),
        rail: rail(ui),
        writing: ui.writing,
        hints: hints(ui).iter().map(SetupHint::hint).collect(),
    })
}

/// The keys that act on the current screen, for the footer. Every key listed does
/// something; no key left out does.
pub fn hints(ui: &SetupUi) -> Vec<SetupHint> {
    let h = SetupHint::new;
    let mut out = vec![];
    match ui.screen {
        Screen::Plan => {
            out.push(if ui.claude_found() {
                h(&["enter"], "accept all")
            } else {
                h(&["enter"], "fix Claude")
            });
            out.push(h(&["c"], "go through the steps"));
            out.push(h(&["r"], "re-check"));
            out.push(h(&["esc"], "skip, open Neil"));
        }
        Screen::Review => {
            let ok = matches!(ui.review_text, Some(Ok(_)));
            if ok && !ui.writing {
                out.push(h(&["enter"], "write"));
            }
            if ok {
                out.push(h(&["y"], "copy"));
            }
            if !ui.writing {
                out.push(h(&["BackTab"], "back"));
                out.push(h(&["esc"], "keep defaults, write nothing"));
            }
        }
        Screen::Closed => {
            if ui.undo_live() {
                out.push(h(&["u"], "undo"));
            }
        }
        Screen::Step(s) => {
            if let Some(f) = &ui.field {
                let has_sug = f.suggestion.is_some()
                    || (f.field == Field::ClaudePath
                        && !f.checked
                        && matches!(
                            ui.detected.claude,
                            Claude::Missing {
                                did_you_mean: Some(_),
                                ..
                            }
                        ));
                // Enter acts when the text passed, or once on an empty box to say why not.
                let enter = f.is_ok() || (f.text.trim().is_empty() && f.problem.is_none());
                if f.field == Field::WorkDir {
                    if !ui.completions.is_empty() {
                        out.push(h(&["up", "down"], "move"));
                        out.push(h(&["tab"], "complete"));
                    } else if has_sug {
                        out.push(h(&["tab"], "accept suggestion"));
                    }
                    if enter {
                        out.push(h(&["enter"], "add folder"));
                    }
                    out.push(h(&["esc"], "cancel"));
                    return out;
                }
                if enter {
                    out.push(h(&["enter"], "use this path"));
                }
                if has_sug {
                    out.push(h(&["tab"], "accept suggestion"));
                }
            }
            let rows = ui.rows_len();
            match s {
                Step::Claude => {
                    out.push(h(&["r"], "re-check"));
                    if ui.claude_found() {
                        out.push(h(&["enter"], "next"));
                    } else {
                        out.push(h(&["y"], "copy command"));
                    }
                }
                Step::Location => {
                    out.push(h(&["1", "2"], "choose"));
                    if rows > 0 {
                        out.push(h(&["up", "down"], "move"));
                        out.push(h(&[" "], "toggle folder"));
                    }
                    out.push(h(&["b"], "browse"));
                    out.push(h(&["a"], "type a path"));
                }
                Step::Repos => {
                    if rows > 0 {
                        out.push(h(&["up", "down"], "move"));
                        out.push(h(&[" "], "toggle"));
                    }
                }
                Step::Notify => {
                    out.push(h(&[" "], "on/off"));
                    out.push(h(&["t"], "send a test"));
                }
                _ => {}
            }
            if s != Step::Claude {
                out.push(h(&["enter"], "next"));
                out.push(h(&["s"], "skip step"));
            }
            out.push(h(&["BackTab"], "back"));
            out.push(if s == Step::Claude && !ui.claude_found() {
                h(&["esc"], "continue without")
            } else {
                h(&["esc"], "leave setup, keep answers")
            });
        }
    }
    out
}
