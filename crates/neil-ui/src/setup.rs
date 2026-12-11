//! Setup view model: one page per setup-status [`Page`] (docs/design/setup-status.md), on top
//! of the first-run plan. Spec: `docs/design/onboarding.md` §5 and `setup-status.md`.
//!
//! Pure: no I/O, no clock, no probes. The shell feeds [`SetupEvent`]s into [`reduce`] and
//! carries out the returned [`SetupCmd`]s.
//!
//! * **Status.** What is present, valid, missing or broken comes in as a [`Snapshot`]
//!   ([`snapshot`] builds one from the file text, the detection and a probe; the shell runs it
//!   off the UI thread after every write, every detection and every config change).
//! * **Drafts.** Each page edits a draft prefilled from the parsed config (even an invalid
//!   one). A page the user has not touched follows every new snapshot.
//! * **Saving.** `Enter` commits the page at once: only the keys that differ from the file are
//!   written ([`SetupUi::page_edits`]), through `write::render` (valid file), `render_repair`
//!   (file with problems) or a new file. `u` undoes the last write for [`UNDO_MS`].
//! * **Field checks** need the machine: typing emits [`SetupCmd::Check`]; the shell answers
//!   with [`SetupEvent::Checked`]. A result for text that is no longer in the box is ignored.
//! * **Time** arrives as [`SetupEvent::Tick`] (milliseconds on any monotonic clock).
//!
//! Text typed into a box arrives as [`SetupEvent::Input`] with the box's whole text; keys
//! arrive as [`SetupEvent::Key`] and never type.

use crate::{
    keymap::{self, KeyChord},
    view::{Hint, Tone},
};
use neil_core::sort::Gather;
use neil_core::{
    Agent, ConfigError, Located, Location,
    config::{Config, Profile, docs, valid_profile_name},
    onboard::{
        Detected, Field, FieldCheck, Probe, State, Step,
        answers::PRESELECT_MAX,
        detect::{Availability, Claude, Gh},
        status::{self, Checklist, Fix, Inputs, Item, ItemState, Need, Page},
        write::{self, Edits, Mode},
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

/// How long `u` undoes a write.
pub const UNDO_MS: u64 = 10_000;
/// How often a missing Claude is looked for again while the Agents page is open.
pub const RECHECK_MS: u64 = 5_000;
/// Most repositories the checklist shows.
pub const MAX_REPOS_SHOWN: usize = 50;
/// Repository rows drawn at once; the window follows the cursor (the overlay cannot scroll).
pub const REPO_ROWS_VISIBLE: usize = 8;

/// First row of a `visible`-row window over `len` rows that keeps `cursor` in view.
pub fn window_start(cursor: usize, len: usize, visible: usize) -> usize {
    cursor
        .saturating_sub(visible.saturating_sub(1))
        .min(len.saturating_sub(visible))
}
/// How Claude Code is installed (assumption A3): the one hint everywhere.
pub const INSTALL_COMMAND: &str = neil_core::integrations::CLAUDE_INSTALL;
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

// ---------------------------------------------------------------------------------------
// Status

/// A key binding that shadows a built-in one, and where it is in the file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BindRow {
    pub text: String,
    pub line: Option<usize>,
}

/// The config as setup sees it: the file, its parse (even when invalid), every problem and
/// the checklist evaluated from them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    /// The file (as shown to the user); `None`: no file yet.
    pub path: Option<PathBuf>,
    pub text: Option<String>,
    /// Parsed even when validation failed; `None` only when it does not parse.
    pub cfg: Option<Config>,
    pub problems: Vec<Located>,
    pub checklist: Checklist,
    /// Configured folders (work folders, repository paths) that do not exist.
    pub missing: BTreeSet<String>,
    pub binds: Vec<BindRow>,
    /// Slugs of the `[[repos]]` blocks setup wrote (the only ones it may remove).
    pub setup_repos: Vec<String>,
    pub home: Option<PathBuf>,
}

/// Build the [`Snapshot`] for `file` (shown path and text; `None`: no file). `extra` are
/// problems the app knows of in other files (another config layer): they are listed with an
/// "open the file" fix. Pure apart from `probe`.
pub fn snapshot(
    file: Option<(&Path, &str)>,
    extra: &[Located],
    validate: &Validator,
    det: &Detected,
    state: &State,
    probe: &dyn Probe,
    home: Option<&Path>,
) -> Snapshot {
    let v = |c: &Config| validate.check(c);
    let (cfg, mut problems) = match file {
        Some((p, t)) => status::load(p, t, &v),
        None => (Some(Config::default()), vec![]),
    };
    let own = file.map(|(p, _)| p);
    for e in extra {
        if e.file.is_some() && e.file.as_deref() != own && !problems.contains(e) {
            problems.push(e.clone());
        }
    }
    let conflicts = cfg
        .as_ref()
        .map(|c| keymap::conflicting(&c.bind))
        .unwrap_or_default();
    let text = file.map(|(_, t)| t);
    let binds: Vec<BindRow> = conflicts
        .iter()
        .map(|(i, s)| BindRow {
            text: s.clone(),
            line: text.and_then(|t| bind_line(t, *i)),
        })
        .collect();
    let key_conflicts: Vec<String> = conflicts.into_iter().map(|(_, s)| s).collect();
    let checklist = status::evaluate(&Inputs {
        file,
        problems: &problems,
        cfg: cfg.as_ref(),
        det,
        state,
        key_conflicts: &key_conflicts,
        probe,
        home,
    });
    let mut missing = BTreeSet::new();
    if let Some(c) = &cfg {
        let dirs = c
            .profiles
            .values()
            .flat_map(|p| p.work_dirs.iter())
            .chain(c.repos.iter().filter_map(|r| r.path.as_ref()));
        for d in dirs {
            if !probe.is_dir(&neil_core::config::expand_home(d, home)) {
                missing.insert(d.clone());
            }
        }
    }
    Snapshot {
        path: file.map(|(p, _)| p.to_path_buf()),
        text: text.map(String::from),
        cfg,
        problems,
        checklist,
        missing,
        binds,
        setup_repos: text.map(write::setup_repos).unwrap_or_default(),
        home: home.map(Path::to_path_buf),
    }
}

/// The 1-based line of the `n`-th `[[bind]]` table.
fn bind_line(text: &str, n: usize) -> Option<usize> {
    text.lines()
        .enumerate()
        .filter(|(_, l)| l.trim() == "[[bind]]")
        .nth(n)
        .map(|(i, _)| i + 1)
}

/// `~/…` when under home, so the file stays portable.
fn tilde(p: &Path, home: Option<&Path>) -> String {
    match home.and_then(|h| p.strip_prefix(h).ok()) {
        Some(rest) if !rest.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => p.display().to_string(),
    }
}

/// The config warnings (non-fatal: the file loads, the entries are ignored), one per line,
/// from the `config.warnings` item. `None` when there are none.
pub fn config_warnings(checklist: &Checklist) -> Option<&str> {
    checklist
        .items
        .iter()
        .find(|i| i.id == "config.warnings" && !i.detail.is_empty())
        .map(|i| i.detail.as_str())
}

/// The toast shown once at start when the config has warnings.
pub fn config_warnings_toast(checklist: &Checklist) -> Option<String> {
    let w = config_warnings(checklist)?;
    let n = w.lines().count();
    let first = w.lines().next().unwrap_or_default();
    Some(if n == 1 {
        format!("Config warning: {first} (Setup > Config)")
    } else {
        format!("{n} config warnings, first: {first} (Setup > Config)")
    })
}

/// Whether setup opens by itself: the first-run plan, or something needs attention (a
/// required item missing, anything broken). A dismissed reminder only keeps it closed while
/// the config itself is valid.
pub fn should_open(first_run: bool, checklist: &Checklist, dismissed: bool, safe: bool) -> bool {
    first_run || (checklist.needs_attention() && (!dismissed || safe))
}

/// The page that asks for what an onboarding step covered (`open_setup:<step>`).
pub fn page_of(s: Step) -> Page {
    match s {
        Step::Claude => Page::Agents,
        Step::Location => Page::WorkDirs,
        Step::Repos => Page::Repos,
        Step::Notify => Page::Notify,
        Step::Gh | Step::Narro => Page::Integrations,
        Step::Profile => Page::Profiles,
        Step::Web | Step::Backup => Page::Review,
    }
}

/// The onboarding step a page stands for in `onboarding.toml`.
fn step_of(p: Page) -> Option<Step> {
    match p {
        Page::Profiles => Some(Step::Profile),
        Page::WorkDirs => Some(Step::Location),
        Page::Repos => Some(Step::Repos),
        Page::Notify => Some(Step::Notify),
        Page::Integrations => Some(Step::Gh),
        _ => None,
    }
}

/// The setup checklist of an empty fleet, as a list of rail items (`None` once the badge is
/// gone: dismissed, hidden or nothing left). One computation for the classic rail card and
/// for the stage's first-run screen (stage-spec §17 row 7).
pub fn rail_checklist(info: &crate::model::SetupInfo) -> Option<Vec<RailItem>> {
    // B40: a first start (the plan never seen) lists it too, even with nothing missing.
    let first = !info.state.seen_plan && !info.hidden && !info.dismissed;
    if info.badge().is_none() && !first {
        return None;
    }
    let c = info.checklist.as_ref()?;
    Some(
        Page::ALL
            .into_iter()
            .filter(|p| *p != Page::Review)
            .filter(|p| {
                *p != Page::Config
                    || matches!(
                        c.page_state(*p),
                        neil_core::onboard::ItemState::Broken
                            | neil_core::onboard::ItemState::Missing
                    )
                    || config_warnings(c).is_some()
            })
            .map(|p| {
                let t = state_tag(c.page_state(p));
                RailItem {
                    page: p,
                    title: page_title(p).into(),
                    status: t.text,
                    tone: t.tone,
                    current: false,
                }
            })
            .collect(),
    )
}

pub fn page_title(p: Page) -> &'static str {
    match p {
        Page::Config => "Config file",
        Page::Profiles => "Profiles",
        Page::Agents => "Agents",
        Page::WorkDirs => "Work folders",
        Page::Repos => "Repositories",
        Page::Integrations => "Integrations",
        Page::Notify => "Notifications",
        Page::Keys => "Keys",
        Page::Review => "Summary",
    }
}

/// The tag of an item or page state.
pub fn state_tag(s: ItemState) -> Tag {
    let (t, tone) = match s {
        ItemState::Done => ("done", Tone::Good),
        ItemState::Missing => ("missing", Tone::Attention),
        ItemState::Broken => ("broken", Tone::Attention),
        ItemState::Optional => ("optional", Tone::Neutral),
        ItemState::Skipped => ("skipped", Tone::Neutral),
        ItemState::Blocked => ("blocked", Tone::Warn),
    };
    tag(t, tone)
}

// ---------------------------------------------------------------------------------------
// State

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// The first-run plan (S01).
    Plan,
    Page(Page),
    /// Setup left. Only the undo key still acts.
    Closed,
}

/// What a text box holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    /// The claude program (checked by the shell).
    Claude,
    /// A work folder (checked by the shell; completions).
    Folder,
    /// The name of a new profile (checked here).
    ProfileName,
    /// The label of the highlighted profile.
    Label,
    /// The Claude login folder of the profile just added (checked here: no two profiles
    /// share one).
    LoginFolder,
}

impl BoxKind {
    fn field(self) -> Option<Field> {
        match self {
            Self::Claude => Some(Field::ClaudePath),
            Self::Folder => Some(Field::WorkDir),
            _ => None,
        }
    }
}

/// A text box.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldState {
    pub kind: BoxKind,
    pub text: String,
    /// The check result for `text` has arrived (always for boxes checked here).
    pub checked: bool,
    /// What is wrong with `text`, shown under the box.
    pub problem: Option<String>,
    /// A replacement that would pass, accepted with `Tab`.
    pub suggestion: Option<String>,
}

impl FieldState {
    fn new(kind: BoxKind) -> Self {
        Self {
            kind,
            text: String::new(),
            checked: kind.field().is_none(),
            problem: None,
            suggestion: None,
        }
    }
    /// The text was checked and passed (a label may be empty: it clears the label).
    pub fn is_ok(&self) -> bool {
        self.checked
            && self.problem.is_none()
            && (self.kind == BoxKind::Label || !self.text.trim().is_empty())
    }
}

/// "Saved · u undo" and the like.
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
    /// The whole text of the focused box (or the repository filter).
    Input(String),
    /// The result of a [`SetupCmd::LoginCheck`].
    LoginChecked {
        dir: String,
        present: bool,
    },
    /// The result of a [`SetupCmd::Check`].
    Checked {
        field: Field,
        text: String,
        check: FieldCheck,
    },
    /// Detection finished.
    Detected(Box<Detected>),
    /// The config status, after a [`SetupCmd::Refresh`] (or any change the shell saw).
    Status(Box<Snapshot>),
    /// A rail row was clicked.
    GoTo(Page),
    /// A row was clicked: highlight it and toggle / pick it (like `Space`).
    Click(usize),
    /// A row's own button was clicked (its fix, copy or open).
    RowAction(usize),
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
    /// A cloud session's repository has no checkout known: the Repositories page lists the
    /// slug (filter set, row added, checkout looked for) so a path can be given.
    PrefillRepo(String),
    /// The answer to [`SetupCmd::FindCheckout`].
    Checkout {
        slug: String,
        path: Option<String>,
    },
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
    SaveState(Box<State>),
    /// Write this exact text to the target (`write::write`), then send `Written` or
    /// `WriteFailed`.
    Write(String),
    /// Apply the undo of the last write, then send `Undone`.
    Undo,
    /// Run detection again (the shell then refreshes the status).
    Detect,
    /// Read the file and evaluate it again, then send `Status`.
    Refresh,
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
    /// Look for a local clone of `slug` (`pick::find_checkout`), then send `Checkout`.
    FindCheckout { slug: String },
    /// Open the config file in an editor, at the line when known.
    OpenFile {
        path: Option<PathBuf>,
        line: Option<usize>,
    },
    /// Open the integrations hub (setup has closed itself).
    OpenHub,
    /// Close setup and open "What can I do".
    OpenCapabilities,
    /// Close setup and open the "Try cloud discovery" guide.
    OpenCloudGuide,
    /// Look whether this login folder holds a login (the presence of two files, never
    /// their content), then send `LoginChecked`.
    LoginCheck { dir: String },
    /// Show a short message.
    Notice(String),
}

/// GitHub repositories on the Repositories page.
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
    Configured,
    Work,
    Recent,
    Added,
}

impl DirGroup {
    pub fn title(self) -> &'static str {
        match self {
            Self::Configured => "In your config",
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

/// A profile as the Profiles page edits it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDraft {
    pub name: String,
    pub label: String,
    pub location: Location,
    pub agent: Agent,
    /// `claude_config_dir`: this login's folder; `None` is claude's own `~/.claude`.
    pub config_dir: Option<String>,
    /// Added on this page; not in the file yet.
    pub new: bool,
}

/// The folder a profile's claude login lives in, as the file says it.
const DEFAULT_LOGIN_DIR: &str = "~/.claude";

impl ProfileDraft {
    /// The login folder in effect (the default one when none is set).
    pub fn login_dir(&self) -> &str {
        self.config_dir.as_deref().unwrap_or(DEFAULT_LOGIN_DIR)
    }
}

/// `~/.claude-work/` and `~/.claude-work` are the same folder.
fn norm_dir(t: &str) -> &str {
    let t = t.trim();
    if t.len() > 1 {
        t.trim_end_matches('/')
    } else {
        t
    }
}

/// The line to start claude with a profile's own login folder (typed by the person; Neil
/// never runs a login).
pub fn login_command(dir: &str) -> String {
    format!("CLAUDE_CONFIG_DIR={dir} claude")
}

#[derive(Clone, Debug)]
pub struct SetupUi {
    pub screen: Screen,
    pub snap: Snapshot,
    /// A snapshot has arrived.
    pub loaded: bool,
    pub detected: Detected,
    pub state: State,
    /// Shown path of the file setup writes.
    pub target: String,
    pub validate: Validator,
    /// Highlighted row of the current page.
    pub cursor: usize,
    /// The open text box.
    pub field: Option<FieldState>,
    pub toast: Option<SetupToast>,
    /// Repository filter, typed on the Repositories page.
    pub filter: String,
    pub completions: Vec<String>,
    /// Login folders found to hold a login (file presence only), by folder as written.
    pub signed_in: BTreeMap<String, bool>,
    pub completion_cursor: usize,
    pub gh: GhList,
    /// A write is in flight.
    pub writing: bool,
    /// Why the last write (or render) failed.
    pub error: Option<String>,
    pub now_ms: u64,
    last_detect_ms: u64,
    /// Opened without a page: jump to the first open one once the status arrives.
    auto_page: bool,
    /// The page to show once the write in flight is done.
    after_write: Option<Page>,
    /// The page the write in flight saves.
    writing_page: Option<Page>,
    /// Pages whose draft the user changed (they no longer follow new snapshots).
    touched: BTreeSet<Page>,
    // Drafts.
    pub profiles: Vec<ProfileDraft>,
    pub default_profile: Option<String>,
    /// The profile the Work folders page sets up.
    pub profile: String,
    pub work_dirs: Vec<String>,
    pub repos: Vec<String>,
    /// Local checkout per repository slug.
    pub repo_paths: BTreeMap<String, String>,
    /// Repositories whose checkout was looked for and not found.
    pub no_checkout: BTreeSet<String>,
    pub claude_bin: Option<String>,
    pub notify: bool,
}

impl SetupUi {
    /// Setup on `snap`. Opens the first-run plan when there is no file and the plan was never
    /// seen; otherwise the first page with something missing or broken (or the summary).
    pub fn new(det: Detected, state: State, snap: Snapshot, loaded: bool) -> Self {
        let mut ui = Self {
            screen: Screen::Page(Page::Review),
            snap,
            loaded,
            detected: det,
            state,
            target: DEFAULT_TARGET.into(),
            validate: Validator::default(),
            cursor: 0,
            field: None,
            toast: None,
            filter: String::new(),
            completions: vec![],
            signed_in: BTreeMap::new(),
            completion_cursor: 0,
            gh: GhList::Idle,
            writing: false,
            error: None,
            now_ms: 0,
            last_detect_ms: 0,
            auto_page: !loaded,
            after_write: None,
            writing_page: None,
            touched: BTreeSet::new(),
            profiles: vec![],
            default_profile: None,
            profile: neil_core::config::DEFAULT_PROFILE.into(),
            work_dirs: vec![],
            repos: vec![],
            repo_paths: BTreeMap::new(),
            no_checkout: BTreeSet::new(),
            claude_bin: None,
            notify: true,
        };
        ui.sync_drafts();
        let first = if ui.snap.text.is_none() && !ui.state.seen_plan {
            Screen::Plan
        } else {
            Screen::Page(ui.first_page())
        };
        ui.enter(first);
        ui
    }

    pub fn with_target(mut self, path: impl Into<String>) -> Self {
        self.target = path.into();
        self
    }

    pub fn with_validator(mut self, v: Validator) -> Self {
        self.validate = v;
        self
    }

    /// Open a page directly (palette, safe mode, the rail checklist).
    pub fn open(&mut self, page: Page) {
        self.toast = None;
        self.auto_page = false;
        self.state.seen_plan = true;
        self.enter(Screen::Page(page));
    }

    /// `u` would undo the last write now.
    pub fn undo_live(&self) -> bool {
        self.toast
            .as_ref()
            .is_some_and(|t| t.undo && self.now_ms < t.until_ms)
    }

    /// What a clock tick can change on screen: the toast, the undo window and a re-check.
    /// The UI repaints on a tick only when this differs (the clock itself is not shown).
    pub fn tick_key(&self) -> (Option<u64>, bool, u64) {
        (
            self.toast.as_ref().map(|t| t.until_ms),
            self.undo_live(),
            self.last_detect_ms,
        )
    }

    /// How long until a clock tick can change something (the toast or undo running out, a
    /// pending GitHub list, the Agents page re-check); `None`: no tick is needed.
    pub fn next_tick_in_ms(&self) -> Option<u64> {
        let mut d: Option<u64> = None;
        let mut at = |ms: u64| d = Some(d.map_or(ms, |x| x.min(ms)));
        if self.page() == Some(Page::Repos) && self.gh == GhList::Idle {
            at(0);
        }
        if let Some(t) = &self.toast {
            at(t.until_ms.saturating_sub(self.now_ms));
        }
        if self.page() == Some(Page::Agents) && !self.claude_found() {
            at(RECHECK_MS.saturating_sub(self.now_ms.saturating_sub(self.last_detect_ms)));
        }
        d
    }

    pub fn claude_found(&self) -> bool {
        matches!(self.detected.claude, Claude::Found { .. })
    }

    fn home(&self) -> Option<&Path> {
        self.snap.home.as_deref()
    }

    /// The pages the rail shows: the config page only while the file has problems.
    pub fn pages(&self) -> Vec<Page> {
        Page::ALL
            .into_iter()
            .filter(|p| {
                *p != Page::Config
                    || !self.snap.problems.is_empty()
                    || matches!(
                        self.snap.checklist.page_state(Page::Config),
                        ItemState::Broken | ItemState::Missing
                    )
            })
            .collect()
    }

    /// Where setup lands: the first page with something missing or broken, else the summary.
    pub fn first_page(&self) -> Page {
        self.snap
            .checklist
            .first_open()
            .filter(|p| self.pages().contains(p))
            .unwrap_or(Page::Review)
    }

    /// A page `s` skips: not the config page or the summary, nothing required open on it.
    pub fn skippable(&self, p: Page) -> bool {
        !matches!(p, Page::Config | Page::Review)
            && !self.snap.checklist.items.iter().any(|i| {
                i.page == p
                    && i.need == Need::Required
                    && matches!(i.state, ItemState::Missing | ItemState::Broken)
            })
    }

    fn page(&self) -> Option<Page> {
        match self.screen {
            Screen::Page(p) => Some(p),
            _ => None,
        }
    }

    fn enter(&mut self, screen: Screen) {
        self.screen = screen;
        self.cursor = 0;
        self.filter.clear();
        self.error = None;
        self.completions.clear();
        self.completion_cursor = 0;
        self.field = None;
        if screen == Screen::Page(Page::Agents) && !self.claude_found() {
            let mut f = FieldState::new(BoxKind::Claude);
            f.text = self.claude_bin.clone().unwrap_or_default();
            self.field = Some(f);
        }
        if screen == Screen::Page(Page::Profiles) {
            self.cursor = self
                .profiles
                .iter()
                .position(|p| p.name == self.profile)
                .unwrap_or(0);
        }
    }

    fn neighbour(&self, p: Page, forward: bool) -> Option<Page> {
        let pages = self.pages();
        let i = pages.iter().position(|x| *x == p).or_else(|| {
            // A page that is no longer shown (the config page once valid): its place.
            pages
                .iter()
                .position(|x| *x > p)
                .map(|i| i.saturating_sub(1))
        })?;
        if forward {
            pages.get(i + 1).copied()
        } else {
            i.checked_sub(1).and_then(|j| pages.get(j).copied())
        }
    }

    fn close(&mut self) -> Vec<SetupCmd> {
        self.state.seen_plan = true;
        self.screen = Screen::Closed;
        self.field = None;
        vec![
            SetupCmd::SaveState(Box::new(self.state.clone())),
            SetupCmd::Close,
        ]
    }

    fn cfg(&self) -> Option<&Config> {
        self.snap.cfg.as_ref()
    }

    /// Every profile in the file (the implicit `default` one when there is none).
    fn cfg_profiles(&self) -> Vec<(String, Profile)> {
        let Some(cfg) = self.cfg() else {
            return vec![];
        };
        neil_core::config::profile_names(cfg)
            .into_iter()
            .filter_map(|n| {
                let p = neil_core::config::profile(cfg, &n)?.into_owned();
                Some((n, p))
            })
            .collect()
    }

    fn cfg_profile(&self, name: &str) -> Option<Profile> {
        self.cfg_profiles()
            .into_iter()
            .find(|(n, _)| n == name)
            .map(|(_, p)| p)
    }

    /// Prefill every untouched page's draft from the snapshot (and detection).
    fn sync_drafts(&mut self) {
        let home = self.snap.home.clone();
        let home = home.as_deref();
        if !self.touched.contains(&Page::Profiles) {
            let added: Vec<ProfileDraft> =
                self.profiles.iter().filter(|p| p.new).cloned().collect();
            self.profiles = self
                .cfg_profiles()
                .into_iter()
                .map(|(name, p)| ProfileDraft {
                    config_dir: p.claude_config_dir.clone(),
                    label: p.label.clone(),
                    location: p.default_location(),
                    agent: p.default_agent(),
                    new: false,
                    name,
                })
                .collect();
            for a in added {
                if !self.profiles.iter().any(|p| p.name == a.name) {
                    self.profiles.push(a);
                }
            }
            let dp = self.cfg().map(|c| c.global.default_profile.clone());
            self.default_profile = dp
                .filter(|d| self.profiles.iter().any(|p| &p.name == d))
                .or_else(|| (self.profiles.len() > 1).then(|| self.profiles[0].name.clone()));
            // The profile to set up: the first local one without folders, else the default.
            if !self.profiles.iter().any(|p| p.name == self.profile) {
                self.profile = self
                    .default_profile
                    .clone()
                    .or_else(|| self.profiles.first().map(|p| p.name.clone()))
                    .unwrap_or_else(|| neil_core::config::DEFAULT_PROFILE.into());
            }
            if let Some(p) = self
                .cfg_profiles()
                .into_iter()
                .find(|(_, p)| p.default_location() == Location::Local && p.work_dirs.is_empty())
            {
                self.profile = p.0;
            }
        }
        if !self.touched.contains(&Page::WorkDirs) {
            self.reset_work_dirs();
        }
        if !self.touched.contains(&Page::Repos) {
            let cfg_repos: Vec<(String, Option<String>)> = self
                .cfg()
                .map(|c| {
                    c.repos
                        .iter()
                        .map(|r| (r.slug.to_string(), r.path.clone()))
                        .collect()
                })
                .unwrap_or_default();
            self.repos = if !cfg_repos.is_empty() {
                cfg_repos.iter().map(|(s, _)| s.clone()).collect()
            } else if self.detected.repos.len() <= PRESELECT_MAX {
                self.detected.repos.iter().map(|r| r.to_string()).collect()
            } else {
                vec![]
            };
            let found: BTreeMap<String, String> = self
                .detected
                .local_repos
                .iter()
                .map(|l| (l.slug.to_string(), tilde(&l.path, home)))
                .gather();
            let mut paths = found.clone();
            for (slug, p) in &cfg_repos {
                match p {
                    Some(p) if !self.snap.missing.contains(p) || !found.contains_key(slug) => {
                        paths.insert(slug.clone(), p.clone());
                    }
                    _ => {}
                }
            }
            self.repo_paths = paths;
        }
        if !self.touched.contains(&Page::Agents) {
            self.claude_bin = None;
        }
        if !self.touched.contains(&Page::Notify) {
            self.notify = self.cfg().is_none_or(|c| c.notify.enabled);
        }
    }

    /// The Work folders draft from the file, or the best detected folder for a local profile
    /// without any.
    fn reset_work_dirs(&mut self) {
        let p = self.cfg_profile(&self.profile).unwrap_or_default();
        let local = self
            .profiles
            .iter()
            .find(|d| d.name == self.profile)
            .map_or(p.default_location(), |d| d.location)
            == Location::Local;
        self.work_dirs = if !p.work_dirs.is_empty() {
            p.work_dirs.clone()
        } else if local {
            let home = self.snap.home.clone();
            self.detected
                .work_dirs
                .first()
                .map(|d| vec![tilde(&d.path, home.as_deref())])
                .unwrap_or_default()
        } else {
            vec![]
        };
    }

    // ----- what a page writes

    /// Exactly the keys this page changes in the file (empty: nothing to write).
    pub fn page_edits(&self, p: Page) -> Edits {
        let mut e = Edits::default();
        let s = |v: &str| toml::Value::String(v.into());
        let strs = |v: &[String]| toml::Value::Array(v.iter().map(|x| s(x)).collect());
        let Some(cfg) = self.cfg() else {
            return e;
        };
        match p {
            Page::Profiles => {
                for d in &self.profiles {
                    let old = if d.new {
                        None
                    } else {
                        self.cfg_profile(&d.name)
                    };
                    let key = |k: &str| format!("profiles.{}.{k}", d.name);
                    if d.new
                        && let Some(dir) = &d.config_dir
                    {
                        e.sets.push((key("claude_config_dir"), s(dir)));
                    }
                    let label = d.label.trim();
                    if old.as_ref().map_or(!label.is_empty(), |o| o.label != label) {
                        e.sets.push((key("label"), s(label)));
                    }
                    if old
                        .as_ref()
                        .is_none_or(|o| o.default_location() != d.location)
                    {
                        e.sets
                            .push((key("default_location"), s(d.location.as_str())));
                    }
                    if old.as_ref().map_or(d.agent != Agent::default(), |o| {
                        o.default_agent() != d.agent
                    }) {
                        e.sets.push((key("default_agent"), s(d.agent.as_str())));
                    }
                }
                if self.profiles.len() > 1
                    && let Some(dp) = &self.default_profile
                    && *dp != cfg.global.default_profile
                {
                    e.sets.push(("global.default_profile".into(), s(dp)));
                }
            }
            Page::Agents => {
                if let Some(b) = self.claude_bin.as_deref().map(str::trim)
                    && !b.is_empty()
                    && b != cfg.global.claude_bin
                {
                    e.sets.push(("global.claude_bin".into(), s(b)));
                }
            }
            Page::WorkDirs => {
                let old = self.cfg_profile(&self.profile).unwrap_or_default();
                if old.work_dirs != self.work_dirs {
                    e.sets.push((
                        format!("profiles.{}.work_dirs", self.profile),
                        strs(&self.work_dirs),
                    ));
                }
            }
            Page::Repos => {
                let removed: Vec<String> = cfg
                    .repos
                    .iter()
                    .map(|r| r.slug.to_string())
                    .filter(|r| !self.repos.contains(r) && self.snap.setup_repos.contains(r))
                    .collect();
                let mut ix = 0;
                for r in &cfg.repos {
                    let slug = r.slug.to_string();
                    if removed.contains(&slug) {
                        continue;
                    }
                    if let Some(p) = self.repo_paths.get(&slug)
                        && r.path.as_ref() != Some(p)
                        && self.repos.contains(&slug)
                    {
                        e.sets.push((format!("repos[{ix}].path"), s(p)));
                    }
                    ix += 1;
                }
                for slug in &self.repos {
                    if cfg.repos.iter().any(|r| r.slug.as_str() == slug) {
                        continue;
                    }
                    e.add_repos.push(slug.clone());
                    if let Some(p) = self.repo_paths.get(slug) {
                        e.repo_paths.push((slug.clone(), p.clone()));
                    }
                }
                e.remove_repos = removed;
            }
            Page::Notify => {
                if self.notify != cfg.notify.enabled {
                    e.sets
                        .push(("notify.enabled".into(), toml::Value::Boolean(self.notify)));
                }
            }
            Page::Config | Page::Integrations | Page::Keys | Page::Review => {}
        }
        e
    }

    /// The new file text for `edits`: a new file, an edit of a valid file, or a repair of a
    /// file with problems (which may stay invalid, but gets no new problem).
    pub fn render(&self, edits: &Edits) -> Result<String, String> {
        let v = |c: &Config| self.validate.check(c);
        let own: Vec<&Located> = self
            .snap
            .problems
            .iter()
            .filter(|p| p.file.is_none() || p.file == self.snap.path)
            .collect();
        match self.snap.text.as_deref() {
            None => write::render(None, edits, Mode::New, &v),
            Some(t) if own.is_empty() => write::render(Some(t), edits, Mode::Edit, &v),
            Some(t) => write::render_repair(t, edits, &v),
        }
        .map_err(|e| e.to_string())
    }

    /// What `Enter` would write on this page, one line per change.
    pub fn preview(&self, p: Page) -> Vec<String> {
        let e = self.page_edits(p);
        let mut out: Vec<String> = e.remove.iter().map(|k| format!("remove {k}")).collect();
        out.extend(e.sets.iter().map(|(k, v)| format!("{k} = {v}")));
        for slug in &e.add_repos {
            match e.repo_paths.iter().find(|(s, _)| s == slug) {
                Some((_, p)) => out.push(format!("[[repos]] slug = \"{slug}\", path = \"{p}\"")),
                None => out.push(format!("[[repos]] slug = \"{slug}\"")),
            }
        }
        out.extend(
            e.remove_repos
                .iter()
                .map(|r| format!("remove [[repos]] {r}")),
        );
        out
    }

    fn is_empty(e: &Edits) -> bool {
        e.sets.is_empty()
            && e.add_repos.is_empty()
            && e.remove_repos.is_empty()
            && e.remove.is_empty()
    }

    /// Write `edits` and then show `then`; nothing to write shows `then` at once.
    fn save(&mut self, page: Page, edits: &Edits, then: Option<Page>) -> Vec<SetupCmd> {
        if self.writing {
            return vec![];
        }
        if Self::is_empty(edits) {
            return self.done_with(page, then);
        }
        match self.render(edits) {
            Ok(text) => {
                self.writing = true;
                self.error = None;
                self.after_write = then;
                self.writing_page = Some(page);
                vec![SetupCmd::Write(text)]
            }
            Err(e) => {
                self.error = Some(e);
                vec![]
            }
        }
    }

    /// The page is answered: remembered, then the next page (or close).
    fn done_with(&mut self, page: Page, then: Option<Page>) -> Vec<SetupCmd> {
        self.state.unskip_page(page);
        if let Some(s) = step_of(page) {
            self.state.mark_done(s);
        }
        let mut cmds = vec![SetupCmd::SaveState(Box::new(self.state.clone()))];
        match then {
            Some(p) => self.enter(Screen::Page(p)),
            None if page == Page::Review => cmds.extend(self.close()),
            None => self.enter(Screen::Page(Page::Review)),
        }
        cmds
    }

    // ----- rows

    /// Rows of the folder checklist: configured folders, detected work folders, recently
    /// changed repository folders, then folders added here.
    pub fn dir_rows(&self) -> Vec<DirRow> {
        let mut rows: Vec<DirRow> = vec![];
        let home = self.home();
        let configured = self
            .cfg_profile(&self.profile)
            .unwrap_or_default()
            .work_dirs;
        for d in &configured {
            rows.push(DirRow {
                path: d.clone(),
                detail: if self.snap.missing.contains(d) {
                    "does not exist".into()
                } else {
                    "in your config".into()
                },
                group: DirGroup::Configured,
            });
        }
        for d in &self.detected.work_dirs {
            let path = tilde(&d.path, home);
            if !rows.iter().any(|r| r.path == path) {
                rows.push(DirRow {
                    path,
                    detail: match d.repos {
                        1 => "1 git repository".into(),
                        n => format!("{n} git repositories"),
                    },
                    group: DirGroup::Work,
                });
            }
        }
        for d in &self.detected.recent_dirs {
            let path = tilde(d, home);
            if !rows.iter().any(|r| r.path == path) {
                rows.push(DirRow {
                    path,
                    detail: "git repository".into(),
                    group: DirGroup::Recent,
                });
            }
        }
        for w in &self.work_dirs {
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

    /// Every repository offered, before filtering: configured ones, local ones, GitHub ones,
    /// then ones checked here.
    pub fn repo_rows(&self) -> Vec<String> {
        let mut rows: Vec<String> = self
            .cfg()
            .map(|c| c.repos.iter().map(|r| r.slug.to_string()).collect())
            .unwrap_or_default();
        let mut add = |r: String| {
            if !rows.contains(&r) {
                rows.push(r);
            }
        };
        self.detected.repos.iter().for_each(|r| add(r.to_string()));
        if let GhList::Loaded(gh) = &self.gh {
            gh.iter().cloned().for_each(&mut add);
        }
        self.repos.iter().cloned().for_each(add);
        rows
    }

    /// Where a repository row came from and where its checkout is.
    pub fn repo_detail(&self, slug: &str) -> String {
        let configured = self
            .cfg()
            .is_some_and(|c| c.repos.iter().any(|r| r.slug.as_str() == slug));
        let path = self.repo_paths.get(slug);
        let mut d = if configured {
            "in your config".to_string()
        } else if self.detected.repos.iter().any(|r| r.as_str() == slug) {
            "local".into()
        } else {
            match &self.gh {
                GhList::Loaded(gh) if gh.iter().any(|g| g == slug) => "GitHub".into(),
                _ => "added".into(),
            }
        };
        match path {
            Some(p) if self.snap.missing.contains(p) => {
                d.push_str(&format!(" · {p} does not exist"))
            }
            Some(p) => d.push_str(&format!(" · {p}")),
            None if self.no_checkout.contains(slug) => {
                d.push_str(" · no checkout found, b picks the folder");
            }
            None => {}
        }
        d
    }

    /// Repositories matching the filter (fuzzy, best first), and how many matched before
    /// the [`MAX_REPOS_SHOWN`] cap.
    pub fn filtered_repos_counted(&self) -> (Vec<String>, usize) {
        let mut hits = neil_core::onboard::pick::fuzzy_filter(&self.filter, self.repo_rows());
        let n = hits.len();
        hits.truncate(MAX_REPOS_SHOWN);
        (hits, n)
    }

    pub fn filtered_repos(&self) -> Vec<String> {
        self.filtered_repos_counted().0
    }

    /// Checklist items a page lists.
    pub fn page_items(&self, p: Page) -> Vec<&Item> {
        let items = &self.snap.checklist.items;
        match p {
            Page::Config => items
                .iter()
                .filter(|i| {
                    i.page == Page::Config
                        && matches!(i.state, ItemState::Broken | ItemState::Missing)
                })
                .collect(),
            Page::Agents => items
                .iter()
                .filter(|i| i.page == Page::Agents || i.id == "integrations.gh")
                .collect(),
            Page::Review => items
                .iter()
                .filter(|i| {
                    i.need != Need::Optional
                        && matches!(
                            i.state,
                            ItemState::Missing | ItemState::Broken | ItemState::Blocked
                        )
                })
                .collect(),
            p => items.iter().filter(|i| i.page == p).collect(),
        }
    }

    fn rows_len(&self) -> usize {
        match self.page() {
            Some(Page::Profiles) => self.profiles.len() + 1,
            Some(Page::WorkDirs) => self.dir_rows().len(),
            Some(Page::Repos) => self.filtered_repos().len(),
            Some(Page::Keys) => self.snap.binds.len(),
            Some(p) => self.page_items(p).len(),
            None => 0,
        }
    }

    /// Ask for the GitHub list when the Repositories page shows and it was not asked yet.
    fn want_gh(&mut self) -> Option<SetupCmd> {
        if self.page() != Some(Page::Repos) || self.gh != GhList::Idle {
            return None;
        }
        if self.detected.gh == Gh::Ready {
            self.gh = GhList::Loading;
            Some(SetupCmd::LoadGhRepos)
        } else {
            self.gh = GhList::Unavailable;
            None
        }
    }

    fn touch(&mut self) {
        if let Some(p) = self.page() {
            self.touched.insert(p);
        }
        self.error = None;
    }
}

fn toggle(list: &mut Vec<String>, item: &str) {
    if let Some(i) = list.iter().position(|x| x == item) {
        list.remove(i);
    } else {
        list.push(item.to_string());
    }
}

/// A key as setup reads it. Modifier chords other than `Shift+Tab` and `Ctrl+,` mean
/// nothing here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum K {
    Enter,
    Esc,
    Tab,
    BackTab,
    Space,
    Up,
    Down,
    Hub,
    Char(char),
}

fn key(c: &KeyChord) -> Option<K> {
    if c.ctrl && !c.alt && c.key == "," {
        return Some(K::Hub);
    }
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
    let before = ui.screen;
    let mut cmds = on_event(ui, ev);
    if ui.screen != before {
        cmds.extend(ui.want_gh());
    }
    cmds
}

fn on_event(ui: &mut SetupUi, ev: SetupEvent) -> Vec<SetupCmd> {
    match ev {
        SetupEvent::Key(c) => key(&c).map_or_else(Vec::new, |k| on_key(ui, k)),
        SetupEvent::GoTo(p) => {
            if ui.screen != Screen::Closed && !ui.writing {
                ui.state.seen_plan = true;
                ui.enter(Screen::Page(p));
            }
            vec![]
        }
        SetupEvent::Click(i) | SetupEvent::RowAction(i) if i >= ui.rows_len() => vec![],
        SetupEvent::Click(i) => {
            if ui.field.is_some() {
                return vec![];
            }
            ui.cursor = i;
            on_key(ui, K::Space)
        }
        SetupEvent::RowAction(i) => {
            if ui.field.is_some() {
                return vec![];
            }
            ui.cursor = i;
            row_action(ui)
        }
        SetupEvent::Picked(None) => vec![],
        SetupEvent::Picked(Some(path)) => {
            let path = path.trim().to_string();
            match ui.page() {
                _ if path.is_empty() => vec![],
                Some(Page::WorkDirs) => {
                    ui.touch();
                    let known = ui.work_dirs.contains(&path);
                    if !known {
                        ui.work_dirs.push(path.clone());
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
                Some(Page::Repos) => {
                    let Some(slug) = ui.filtered_repos().get(ui.cursor).cloned() else {
                        return vec![];
                    };
                    ui.touch();
                    if !ui.repos.contains(&slug) {
                        ui.repos.push(slug.clone());
                    }
                    ui.no_checkout.remove(&slug);
                    ui.repo_paths.insert(slug, path);
                    vec![]
                }
                _ => vec![],
            }
        }
        SetupEvent::NoPicker => vec![SetupCmd::Notice(
            "No folder picker here — press a to type a path".into(),
        )],
        SetupEvent::Completed { text, items } => {
            if ui
                .field
                .as_ref()
                .is_some_and(|f| f.kind == BoxKind::Folder && f.text == text)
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
        SetupEvent::PrefillRepo(slug) => {
            ui.filter = slug.clone();
            ui.cursor = 0;
            if !ui.repos.contains(&slug) {
                ui.touch();
                ui.repos.push(slug.clone());
            }
            if ui.repo_paths.contains_key(&slug) {
                vec![]
            } else {
                vec![SetupCmd::FindCheckout { slug }]
            }
        }
        SetupEvent::Checkout { slug, path } => {
            match path {
                Some(p) => {
                    ui.no_checkout.remove(&slug);
                    ui.repo_paths.entry(slug).or_insert(p);
                }
                None => {
                    ui.no_checkout.insert(slug);
                }
            }
            vec![]
        }
        SetupEvent::Input(text) => on_input(ui, text),
        SetupEvent::LoginChecked { dir, present } => {
            ui.signed_in.insert(dir, present);
            vec![]
        }
        SetupEvent::Checked { field, text, check } => {
            if let Some(f) = ui
                .field
                .as_mut()
                .filter(|f| f.kind.field() == Some(field) && f.text == text)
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
            if ui.claude_found()
                && ui
                    .field
                    .as_ref()
                    .is_some_and(|f| f.kind == BoxKind::Claude && f.text.is_empty())
            {
                ui.field = None;
            }
            ui.sync_drafts();
            vec![]
        }
        SetupEvent::Status(snap) => {
            ui.snap = *snap;
            ui.loaded = true;
            ui.sync_drafts();
            if ui.auto_page && matches!(ui.screen, Screen::Page(_)) {
                ui.auto_page = false;
                ui.enter(Screen::Page(ui.first_page()));
            } else if let Some(p) = ui.page()
                && !ui.pages().contains(&p)
            {
                // The config page goes once the file is valid.
                let to = ui.neighbour(p, true).unwrap_or(Page::Review);
                ui.enter(Screen::Page(to));
            }
            ui.cursor = ui.cursor.min(ui.rows_len().saturating_sub(1));
            vec![]
        }
        SetupEvent::Written => {
            ui.writing = false;
            let page = ui.writing_page.take();
            if let Some(p) = page {
                ui.touched.remove(&p);
            }
            ui.toast = Some(SetupToast {
                text: format!("Saved to {} · u undo", ui.target),
                undo: true,
                until_ms: ui.now_ms + UNDO_MS,
            });
            let then = ui.after_write.take();
            let mut cmds = match page {
                Some(Page::Config) => {
                    ui.cursor = 0;
                    vec![]
                }
                Some(p) => ui.done_with(p, then),
                None => vec![],
            };
            cmds.push(SetupCmd::Refresh);
            cmds
        }
        SetupEvent::WriteFailed(msg) => {
            ui.writing = false;
            ui.writing_page = None;
            ui.after_write = None;
            ui.error = Some(msg);
            vec![]
        }
        SetupEvent::Undone => {
            ui.toast = Some(SetupToast {
                text: "Change undone".into(),
                undo: false,
                until_ms: ui.now_ms + 2_500,
            });
            vec![SetupCmd::Refresh]
        }
        SetupEvent::Tick { now_ms } => {
            ui.now_ms = now_ms;
            if let Some(c) = ui.want_gh() {
                return vec![c];
            }
            if ui.toast.as_ref().is_some_and(|t| now_ms >= t.until_ms) {
                ui.toast = None;
            }
            if ui.page() == Some(Page::Agents)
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

/// A profile name must be valid and new.
fn check_profile_name(ui: &SetupUi, t: &str) -> Option<String> {
    let t = t.trim();
    if t.is_empty() {
        Some("Enter a name.".into())
    } else if !valid_profile_name(t) {
        Some("Use letters, digits, - and _.".into())
    } else if ui.profiles.iter().any(|p| p.name == t) {
        Some(format!("There is a profile {t} already."))
    } else {
        None
    }
}

/// A login folder is not another profile's (a profile with none uses `~/.claude`).
fn check_login_folder(ui: &SetupUi, text: &str) -> Option<String> {
    let t = norm_dir(text);
    if !(t.starts_with("~/") || t.starts_with('/')) || t == "~/" {
        return Some("Use a folder that starts with ~/ or /.".into());
    }
    (ui.profiles.iter().enumerate())
        .find(|(i, p)| *i != ui.cursor && norm_dir(p.login_dir()) == t)
        .map(|(_, p)| {
            format!(
                "Profile {} uses this folder; a login folder is for one profile.",
                p.name
            )
        })
}

fn on_input(ui: &mut SetupUi, text: String) -> Vec<SetupCmd> {
    if let Some(kind) = ui.field.as_ref().map(|f| f.kind) {
        if ui.field.as_ref().is_some_and(|f| f.text == text) {
            return vec![];
        }
        let mut f = FieldState::new(kind);
        f.text = text.clone();
        if kind == BoxKind::ProfileName && !text.is_empty() {
            f.problem = check_profile_name(ui, &text);
        }
        if kind == BoxKind::LoginFolder && !text.is_empty() {
            f.problem = check_login_folder(ui, &text);
        }
        ui.field = Some(f);
        let Some(field) = kind.field() else {
            return vec![];
        };
        let mut cmds = vec![SetupCmd::Check {
            field,
            text: text.clone(),
        }];
        if kind == BoxKind::Folder {
            ui.completions.clear();
            ui.completion_cursor = 0;
            cmds.push(SetupCmd::Complete { text });
        }
        return cmds;
    }
    if ui.page() == Some(Page::Repos) {
        ui.filter = text;
        ui.cursor = 0;
    }
    vec![]
}

fn on_key(ui: &mut SetupUi, k: K) -> Vec<SetupCmd> {
    if k == K::Char('u') && ui.undo_live() && ui.field.is_none() {
        ui.toast = None;
        return vec![SetupCmd::Undo];
    }
    match ui.screen {
        Screen::Closed => vec![],
        Screen::Plan => match k {
            K::Enter => {
                ui.state.seen_plan = true;
                let first = ui.pages()[0];
                ui.enter(Screen::Page(first));
                vec![SetupCmd::SaveState(Box::new(ui.state.clone()))]
            }
            K::Char('r') => vec![SetupCmd::Detect],
            K::Esc => ui.close(),
            _ => vec![],
        },
        Screen::Page(p) => {
            if let Some(cmds) = on_field_key(ui, p, k) {
                return cmds;
            }
            if ui.field.is_some() {
                // While a box is open only its own keys act.
                return vec![];
            }
            on_page_key(ui, p, k)
        }
    }
}

/// Keys of the open text box. `None`: the key is not the box's.
fn on_field_key(ui: &mut SetupUi, p: Page, k: K) -> Option<Vec<SetupCmd>> {
    let kind = ui.field.as_ref()?.kind;
    let completing = kind == BoxKind::Folder && !ui.completions.is_empty();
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
                } if kind == BoxKind::Claude && !f.checked => Some(p.display().to_string()),
                _ => None,
            })?;
            Some(on_input(ui, sug))
        }
        K::Enter => {
            // An empty Claude box: go on without it (the item stays missing).
            if kind == BoxKind::Claude && f.text.trim().is_empty() {
                let next = ui.neighbour(p, true);
                return Some(ui.done_with(p, next));
            }
            if !f.is_ok() {
                if f.text.trim().is_empty() && f.problem.is_none() {
                    f.problem = Some(match kind {
                        BoxKind::Claude => "Enter the path of the claude program.".into(),
                        BoxKind::ProfileName => "Enter a name.".into(),
                        _ => "Enter a folder.".into(),
                    });
                }
                return Some(vec![]);
            }
            let text = f.text.trim().to_string();
            ui.field = None;
            ui.touch();
            match kind {
                BoxKind::Claude => {
                    ui.claude_bin = Some(text);
                    let next = ui.neighbour(p, true);
                    let e = ui.page_edits(p);
                    return Some(ui.save(p, &e, next));
                }
                BoxKind::Folder => {
                    // `~/src/` and `~/src` are the same folder.
                    let text = if text.len() > 1 {
                        text.trim_end_matches('/').to_string()
                    } else {
                        text
                    };
                    if !ui.work_dirs.contains(&text) {
                        ui.work_dirs.push(text.clone());
                    }
                    ui.completions.clear();
                    if let Some(i) = ui.dir_rows().iter().position(|r| r.path == text) {
                        ui.cursor = i;
                    }
                }
                BoxKind::ProfileName => {
                    let dir = format!("~/.claude-{text}");
                    ui.profiles.push(ProfileDraft {
                        name: text.clone(),
                        label: String::new(),
                        location: Location::default(),
                        agent: Agent::default(),
                        config_dir: None,
                        new: true,
                    });
                    ui.cursor = ui.profiles.len() - 1;
                    ui.profile = text;
                    if ui.profiles.len() > 1 && ui.default_profile.is_none() {
                        ui.default_profile = Some(ui.profiles[0].name.clone());
                    }
                    // Next: where this profile's Claude login lives.
                    let mut f = FieldState::new(BoxKind::LoginFolder);
                    f.problem = check_login_folder(ui, &dir);
                    f.text = dir;
                    ui.field = Some(f);
                }
                BoxKind::LoginFolder => {
                    let dir = norm_dir(&text).to_string();
                    if let Some(d) = ui.profiles.get_mut(ui.cursor) {
                        d.config_dir = Some(dir.clone());
                    }
                    return Some(vec![SetupCmd::LoginCheck { dir }]);
                }
                BoxKind::Label => {
                    if let Some(d) = ui.profiles.get_mut(ui.cursor) {
                        d.label = text;
                    }
                }
            }
            Some(vec![])
        }
        // Leaving the login folder box takes the new profile back with it.
        K::Esc if kind == BoxKind::LoginFolder => {
            ui.field = None;
            if ui.profiles.get(ui.cursor).is_some_and(|d| d.new) {
                ui.profiles.remove(ui.cursor);
                ui.cursor = ui.profiles.len();
            }
            Some(vec![])
        }
        // Leaving an optional box; the Claude box goes with the page.
        K::Esc if kind != BoxKind::Claude => {
            ui.field = None;
            ui.completions.clear();
            Some(vec![])
        }
        _ => None,
    }
}

/// `Enter`, a row's button: the highlighted row's own action.
fn row_action(ui: &mut SetupUi) -> Vec<SetupCmd> {
    let Some(p) = ui.page() else { return vec![] };
    match p {
        Page::Config | Page::Agents | Page::Integrations | Page::Review => {
            let fix = ui
                .page_items(p)
                .get(ui.cursor)
                .map(|i| (i.fix.clone(), i.page));
            match fix {
                Some((_, page)) if p == Page::Review => {
                    ui.enter(Screen::Page(page));
                    vec![]
                }
                Some((Some(f), _)) => apply_fix(ui, f),
                _ => vec![],
            }
        }
        Page::Keys => match ui.snap.binds.get(ui.cursor) {
            Some(b) => vec![SetupCmd::OpenFile {
                path: ui.snap.path.clone(),
                line: b.line,
            }],
            None => vec![],
        },
        _ => on_key(ui, K::Space),
    }
}

fn apply_fix(ui: &mut SetupUi, f: Fix) -> Vec<SetupCmd> {
    match f {
        Fix::Edit { edits, .. } => {
            let page = ui.page().unwrap_or(Page::Config);
            let stay = Some(page);
            ui.save(page, &edits, stay)
        }
        Fix::Command(c) => vec![SetupCmd::Copy(c)],
        Fix::Page(p) => {
            ui.enter(Screen::Page(p));
            vec![]
        }
        Fix::Hub => open_hub(ui),
        Fix::OpenFile { path, line } => vec![SetupCmd::OpenFile {
            path: path.or_else(|| ui.snap.path.clone()),
            line,
        }],
    }
}

fn open_hub(ui: &mut SetupUi) -> Vec<SetupCmd> {
    let mut cmds = ui.close();
    cmds.push(SetupCmd::OpenHub);
    cmds
}

/// Every repair the config page can make, one after the other, as one write.
fn fix_all(ui: &mut SetupUi) -> Vec<SetupCmd> {
    let Some(mut text) = ui.snap.text.clone() else {
        return vec![];
    };
    let v = |c: &Config| ui.validate.check(c);
    let mut n = 0;
    for i in ui.page_items(Page::Config) {
        if let Some(Fix::Edit { edits, .. }) = &i.fix
            && let Ok(t) = write::render_repair(&text, edits, &v)
        {
            text = t;
            n += 1;
        }
    }
    if n == 0 || ui.writing {
        return vec![SetupCmd::Notice(
            "No fix applies here: open the file (e)".into(),
        )];
    }
    ui.writing = true;
    ui.writing_page = Some(Page::Config);
    ui.after_write = Some(Page::Config);
    vec![SetupCmd::Write(text)]
}

fn on_page_key(ui: &mut SetupUi, p: Page, k: K) -> Vec<SetupCmd> {
    let rows = ui.rows_len();
    let next = ui.neighbour(p, true);
    match (p, k) {
        (_, K::BackTab) => {
            if let Some(b) = ui.neighbour(p, false) {
                ui.enter(Screen::Page(b));
            }
            vec![]
        }
        (Page::Repos, K::Esc) if !ui.filter.is_empty() => {
            ui.filter.clear();
            ui.cursor = 0;
            vec![]
        }
        (_, K::Esc) => ui.close(),
        (_, K::Hub) => open_hub(ui),
        (_, K::Up) if rows > 0 => {
            ui.cursor = ui.cursor.saturating_sub(1);
            vec![]
        }
        (_, K::Down) if rows > 0 => {
            ui.cursor = (ui.cursor + 1).min(rows - 1);
            vec![]
        }
        (_, K::Char('r')) => {
            ui.last_detect_ms = ui.now_ms;
            vec![SetupCmd::Detect]
        }
        (_, K::Char('s')) if ui.skippable(p) => {
            ui.state.skip_page(p);
            if let Some(s) = step_of(p) {
                ui.state.mark_skipped(s);
            }
            ui.touched.remove(&p);
            match next {
                Some(n) => ui.enter(Screen::Page(n)),
                None => ui.enter(Screen::Page(Page::Review)),
            }
            vec![
                SetupCmd::SaveState(Box::new(ui.state.clone())),
                SetupCmd::Refresh,
            ]
        }
        // Config: Enter fixes the highlighted problem; `n` goes on without fixing.
        (Page::Config, K::Enter | K::Char('f')) if rows > 0 => row_action(ui),
        (Page::Config, K::Char('a')) => fix_all(ui),
        (Page::Config, K::Char('e')) => {
            let line = ui
                .page_items(p)
                .get(ui.cursor)
                .and_then(|i| match &i.fix {
                    Some(Fix::OpenFile { line, .. }) => *line,
                    _ => None,
                })
                .or_else(|| ui.snap.problems.get(ui.cursor).and_then(|l| l.line));
            vec![SetupCmd::OpenFile {
                path: ui.snap.path.clone(),
                line,
            }]
        }
        (Page::Config, K::Char('n')) => {
            ui.enter(Screen::Page(next.unwrap_or(Page::Review)));
            vec![]
        }
        (Page::Keys, K::Char('e')) => row_action(ui),
        (Page::Agents | Page::Integrations, K::Char('y')) => {
            let cmd = ui
                .page_items(p)
                .get(ui.cursor)
                .and_then(|i| match &i.fix {
                    Some(Fix::Command(c)) => Some(c.clone()),
                    _ => None,
                })
                .or_else(|| (!ui.claude_found()).then(|| INSTALL_COMMAND.to_string()));
            cmd.map(SetupCmd::Copy).into_iter().collect()
        }
        (Page::Integrations, K::Char('o')) => open_hub(ui),
        (Page::Review, K::Char('w')) => {
            let mut cmds = ui.close();
            cmds.push(SetupCmd::OpenCapabilities);
            cmds
        }
        (Page::Review, K::Char('g')) => {
            let mut cmds = ui.close();
            cmds.push(SetupCmd::OpenCloudGuide);
            cmds
        }
        (Page::Review, K::Space) => row_action(ui),
        (Page::Review, K::Enter) => ui.done_with(p, None),
        (_, K::Enter) => {
            if p == Page::Profiles && ui.cursor == ui.profiles.len() {
                ui.field = Some(FieldState::new(BoxKind::ProfileName));
                return vec![];
            }
            let e = ui.page_edits(p);
            ui.save(p, &e, next)
        }
        (Page::Profiles, _) => profile_key(ui, k),
        (Page::WorkDirs, K::Char('a')) => {
            ui.field = Some(FieldState::new(BoxKind::Folder));
            vec![]
        }
        (Page::WorkDirs, K::Char('b')) => vec![SetupCmd::PickFolder],
        (Page::WorkDirs, K::Char('p')) if ui.profiles.len() > 1 => {
            let i = ui
                .profiles
                .iter()
                .position(|d| d.name == ui.profile)
                .map_or(0, |i| (i + 1) % ui.profiles.len());
            ui.profile = ui.profiles[i].name.clone();
            ui.touched.remove(&Page::WorkDirs);
            ui.reset_work_dirs();
            ui.cursor = 0;
            vec![]
        }
        (Page::WorkDirs, K::Space) => {
            if let Some(r) = ui.dir_rows().get(ui.cursor) {
                let p = r.path.clone();
                ui.touch();
                toggle(&mut ui.work_dirs, &p);
            }
            vec![]
        }
        (Page::Repos, K::Space) => {
            let Some(r) = ui.filtered_repos().get(ui.cursor).cloned() else {
                return vec![];
            };
            if ui.repos.contains(&r) {
                let configured = ui
                    .cfg()
                    .is_some_and(|c| c.repos.iter().any(|x| x.slug.as_str() == r));
                if configured && !ui.snap.setup_repos.contains(&r) {
                    return vec![SetupCmd::Notice(format!(
                        "{r} was added by hand: setup keeps it. Remove it in the file."
                    ))];
                }
                ui.touch();
                toggle(&mut ui.repos, &r);
                return vec![];
            }
            ui.touch();
            toggle(&mut ui.repos, &r);
            if !ui.repo_paths.contains_key(&r) && !ui.no_checkout.contains(&r) {
                return vec![SetupCmd::FindCheckout { slug: r }];
            }
            vec![]
        }
        (Page::Repos, K::Char('b')) if rows > 0 => vec![SetupCmd::PickFolder],
        (Page::Notify, K::Space) => {
            ui.touch();
            ui.notify = !ui.notify;
            vec![]
        }
        (Page::Notify, K::Char('t')) => vec![SetupCmd::TestNotify],
        _ => vec![],
    }
}

/// Keys of the Profiles page (the highlighted profile).
fn profile_key(ui: &mut SetupUi, k: K) -> Vec<SetupCmd> {
    let opencode = ui.detected.opencode.is_some();
    let i = ui.cursor;
    if k == K::Char('a') {
        ui.field = Some(FieldState::new(BoxKind::ProfileName));
        return vec![];
    }
    let Some(d) = ui.profiles.get(i).cloned() else {
        return vec![];
    };
    let mut d2 = d.clone();
    let mut cmds = vec![];
    match k {
        K::Space => {}
        K::Char('1') if d.agent == Agent::Opencode => {
            cmds.push(SetupCmd::Notice("opencode runs local sessions only".into()));
        }
        K::Char('1') => d2.location = Location::Cloud,
        K::Char('2') => d2.location = Location::Local,
        K::Char('3') => d2.agent = Agent::Claude,
        K::Char('4') if opencode => {
            d2.agent = Agent::Opencode;
            d2.location = Location::Local;
        }
        K::Char('4') => cmds.push(SetupCmd::Notice(
            "opencode was not found on this computer".into(),
        )),
        K::Char('d') if ui.profiles.len() > 1 => {
            ui.touch();
            ui.default_profile = Some(d.name.clone());
        }
        K::Char('y') => match &d.config_dir {
            Some(dir) => cmds.push(SetupCmd::Copy(login_command(dir))),
            None => cmds.push(SetupCmd::Notice(
                "This profile uses claude's own login folder, ~/.claude".into(),
            )),
        },
        K::Char('l') => {
            let mut f = FieldState::new(BoxKind::Label);
            f.text = d.label.clone();
            ui.field = Some(f);
        }
        _ => {}
    }
    ui.profile = d.name.clone();
    if d2 != d {
        ui.touch();
        ui.profiles[i] = d2;
    }
    cmds
}

// ---------------------------------------------------------------------------------------
// Views: plain data a shell renders without further logic.

/// A status tag such as "done".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tag {
    pub text: String,
    pub tone: Tone,
}

fn tag(text: &str, tone: Tone) -> Tag {
    Tag {
        text: text.into(),
        tone,
    }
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
    pub primary: Hint,
    pub note: String,
    pub hints: Vec<SetupHint>,
}

/// One entry of the setup rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RailItem {
    pub page: Page,
    pub title: String,
    /// "done", "missing", "broken", "optional", "skipped" (empty for the summary).
    pub status: String,
    pub tone: Tone,
    pub current: bool,
}

/// Copy for one key the page sets (§7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyDoc {
    pub key: String,
    pub summary: String,
    pub default: String,
}

/// A row of a page: a checklist entry, a choice, a problem, a status line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub detail: String,
    /// `Some`: a checkbox (or radio) in this state.
    pub check: Option<bool>,
    pub tag: Option<Tag>,
    /// The highlighted row.
    pub cursor: bool,
    /// Heading of the group the row belongs to ("" = none).
    pub group: String,
    /// A command shown in mono (copied with `y`).
    pub command: Option<String>,
    /// The row's own button ("Remove global.bogus", "Open in editor").
    pub action: Option<String>,
}

impl Row {
    fn new(label: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            check: None,
            tag: None,
            cursor: false,
            group: String::new(),
            command: None,
            action: None,
        }
    }
}

/// A radio choice of a page (`1` cloud, `2` local, ...).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub on: bool,
    pub enabled: bool,
}

/// The text box of a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputView {
    pub label: String,
    pub text: String,
    pub placeholder: String,
    pub problem: Option<String>,
    pub suggestion: Option<String>,
    pub ok: bool,
    /// Note shown when the text passed ("Folder found · Enter adds it").
    pub ok_note: String,
    pub completions: Vec<String>,
    pub completion: usize,
}

/// What the Agents page knows about Claude (S02).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaudeView {
    Missing {
        install: String,
        searched: Vec<String>,
    },
    Checking,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageView {
    pub page: Page,
    /// "Setup · Work folders".
    pub kicker: String,
    pub title: String,
    pub intro: String,
    pub tag: Tag,
    pub rail: Vec<RailItem>,
    /// "Profile: work" on pages that set up one profile.
    pub profile: String,
    pub claude: Option<ClaudeView>,
    /// Radio groups: (heading, choices).
    pub choices: Vec<(String, Vec<Choice>)>,
    pub rows_title: String,
    pub rows: Vec<Row>,
    /// Index of `rows[0]` among all the page's rows (a windowed list); clicks add it.
    pub rows_offset: usize,
    /// Shown when there are no rows.
    pub empty: Option<String>,
    pub filter: Option<String>,
    pub input: Option<InputView>,
    pub notes: Vec<String>,
    /// What `Enter` writes on this page.
    pub pending: Vec<String>,
    pub error: Option<String>,
    pub keys: Vec<KeyDoc>,
    /// Buttons above the footer (Back, Skip, the primary action).
    pub buttons: Vec<SetupHint>,
    pub hints: Vec<SetupHint>,
    pub writing: bool,
}

/// A footer hint or button with the chords it stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupHint {
    pub keys: Vec<KeyChord>,
    pub label: String,
    pub primary: bool,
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
                    "Hub" => KeyChord {
                        ctrl: true,
                        ..KeyChord::plain(",")
                    },
                    k => KeyChord::plain(k),
                })
                .collect(),
            label: label.into(),
            primary: false,
        }
    }

    fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    /// As the footer shows it.
    pub fn hint(&self) -> Hint {
        Hint {
            keys: self.keys.iter().map(key_text).collect::<Vec<_>>().join(" "),
            label: self.label.clone(),
        }
    }
}

/// `Enter`, `Esc`, `Shift+Tab`, `Space`, `↑`, `Ctrl+,`, `c`.
pub fn key_text(c: &KeyChord) -> String {
    match (c.key.as_str(), c.shift, c.ctrl) {
        (",", _, true) => "Ctrl+,".into(),
        ("tab", true, _) => "Shift+Tab".into(),
        ("tab", false, _) => "Tab".into(),
        ("enter", ..) => "Enter".into(),
        ("esc", ..) => "Esc".into(),
        (" ", ..) => "Space".into(),
        ("up", ..) => "↑".into(),
        ("down", ..) => "↓".into(),
        (k, ..) => k.into(),
    }
}

fn item(ui: &SetupUi, id: &str) -> Option<Item> {
    ui.snap.checklist.items.iter().find(|i| i.id == id).cloned()
}

/// The lines of the first-run plan: what detection and the defaults give.
pub fn plan(ui: &SetupUi) -> Vec<PlanLine> {
    let line = |id: &str, title: &str, help: &str| {
        let it = item(ui, id)?;
        Some(PlanLine {
            title: title.into(),
            value: if it.detail.is_empty() {
                it.title.clone()
            } else {
                it.detail.lines().next().unwrap_or_default().to_string()
            },
            help: help.into(),
            tag: state_tag(it.state),
            required: it.need == Need::Required,
        })
    };
    let mut out: Vec<PlanLine> = [
        (
            "agent.claude",
            "Claude",
            "The program Neil starts for every session.",
        ),
        (
            "profiles.location",
            "Where sessions run",
            "Cloud sessions run on Anthropic's machines, local ones on this computer.",
        ),
        (
            "workdirs.set",
            "Work folders",
            "Local sessions may only work inside these folders.",
        ),
        (
            "repos.any",
            "Repositories",
            "Listed in the new-session picker so you choose instead of type.",
        ),
        (
            "notify.os",
            "Notifications",
            "Only while Neil is not focused.",
        ),
        (
            "integrations.gh",
            "Pull requests",
            "Shows CI and review state on a session.",
        ),
    ]
    .iter()
    .filter_map(|(id, t, h)| line(id, t, h))
    .collect();
    if out.is_empty() {
        out.push(PlanLine {
            title: "Checking…".into(),
            value: String::new(),
            help: "Neil is looking at this computer.".into(),
            tag: tag("checking", Tone::Neutral),
            required: false,
        });
    }
    out
}

/// S01, ready to draw.
pub fn plan_view(ui: &SetupUi) -> PlanView {
    PlanView {
        title: "Neil is ready. Here is what it found.".into(),
        subtitle: "Setup asks only for what is missing. Each page saves when you press Enter."
            .into(),
        lines: plan(ui),
        primary: Hint {
            keys: "Enter".into(),
            label: "Start setup".into(),
        },
        note: format!(
            "Writes {}. Esc keeps the built-in defaults and writes nothing.",
            ui.target
        ),
        hints: hints(ui),
    }
}

/// The setup rail: every page shown, with its state.
pub fn rail(ui: &SetupUi) -> Vec<RailItem> {
    ui.pages()
        .into_iter()
        .map(|p| {
            let (status, tone) = if p == Page::Review {
                let n = ui.snap.checklist.incomplete();
                match n {
                    0 => (String::new(), Tone::Neutral),
                    n => (format!("{n} open"), Tone::Attention),
                }
            } else if !ui.loaded {
                (String::new(), Tone::Neutral)
            } else {
                let t = state_tag(ui.snap.checklist.page_state(p));
                (t.text, t.tone)
            };
            RailItem {
                page: p,
                title: page_title(p).into(),
                status,
                tone,
                current: ui.screen == Screen::Page(p),
            }
        })
        .collect()
}

fn key_docs(paths: &[&str]) -> Vec<KeyDoc> {
    paths
        .iter()
        .filter_map(|p| docs::get(p))
        .map(|d| KeyDoc {
            key: d.path.into(),
            summary: d.summary.into(),
            default: d.default.into(),
        })
        .collect()
}

fn input_view(f: &FieldState, label: &str, placeholder: &str, ok_note: &str) -> InputView {
    InputView {
        label: label.into(),
        text: f.text.clone(),
        placeholder: placeholder.into(),
        problem: f.problem.clone(),
        suggestion: f.suggestion.clone(),
        ok: f.is_ok() && f.kind.field().is_some(),
        ok_note: ok_note.into(),
        completions: vec![],
        completion: 0,
    }
}

fn item_row(i: &Item) -> Row {
    let mut r = Row::new(i.title.clone(), i.detail.clone());
    r.tag = Some(state_tag(i.state));
    match &i.fix {
        Some(Fix::Command(c)) if !matches!(i.state, ItemState::Done) => {
            r.command = Some(c.clone());
            r.action = Some("Copy".into());
        }
        Some(Fix::Edit { label, .. }) => r.action = Some(label.clone()),
        Some(Fix::OpenFile { .. }) => r.action = Some("Open in editor".into()),
        Some(Fix::Page(p)) => r.action = Some(format!("Go to {}", page_title(*p))),
        Some(Fix::Hub) => r.action = Some("Open integrations".into()),
        _ => {}
    }
    r
}

/// The current page, ready to draw (`None` off the pages).
pub fn page_view(ui: &SetupUi) -> Option<PageView> {
    let Screen::Page(p) = ui.screen else {
        return None;
    };
    let state = ui.snap.checklist.page_state(p);
    let mut v = PageView {
        page: p,
        kicker: format!("Setup · {}", page_title(p)),
        title: page_title(p).into(),
        intro: String::new(),
        tag: if ui.loaded {
            state_tag(state)
        } else {
            tag("checking", Tone::Neutral)
        },
        rail: rail(ui),
        profile: String::new(),
        claude: None,
        choices: vec![],
        rows_title: String::new(),
        rows: vec![],
        rows_offset: 0,
        empty: None,
        filter: None,
        input: None,
        notes: vec![],
        pending: ui.preview(p),
        error: ui.error.clone(),
        keys: vec![],
        buttons: buttons(ui),
        hints: hints(ui),
        writing: ui.writing,
    };
    if !ui.loaded {
        v.notes.push("Reading the config…".into());
    }
    let blocked = ui.snap.cfg.is_none() && !matches!(p, Page::Config | Page::Review);
    if blocked {
        v.notes
            .push("The config file does not parse: fix it on the Config file page first.".into());
    }
    let items_rows = |ui: &SetupUi| -> Vec<Row> {
        ui.page_items(p)
            .into_iter()
            .enumerate()
            .map(|(n, i)| {
                let mut r = item_row(i);
                r.cursor = n == ui.cursor;
                r
            })
            .collect()
    };
    match p {
        Page::Config => {
            v.title = "Repair the config file".into();
            v.intro = format!(
                "{} has problems. Each fix changes only the line it names; the old file is kept as .bak.",
                ui.snap
                    .path
                    .as_deref()
                    .map_or_else(|| ui.target.clone(), |p| p.display().to_string())
            );
            v.rows_title = "Problems".into();
            v.rows = items_rows(ui);
            if v.rows.is_empty() {
                v.empty = Some("No problems left.".into());
            }
        }
        Page::Profiles => {
            v.title = "Who are your sessions for?".into();
            v.intro =
                "A profile is one Claude login with its own defaults. Most people need one.".into();
            v.rows_title = "Profiles".into();
            let dp = ui.default_profile.as_deref();
            v.rows = ui
                .profiles
                .iter()
                .enumerate()
                .map(|(n, d)| {
                    let mut detail = vec![d.location.as_str().to_string(), d.agent.as_str().into()];
                    if !d.label.is_empty() {
                        detail.insert(0, d.label.clone());
                    }
                    if ui.profiles.len() > 1 && dp == Some(d.name.as_str()) {
                        detail.push("default".into());
                    }
                    if d.new {
                        detail.push("new".into());
                    }
                    if n == ui.cursor {
                        detail.push(format!("login {}", d.login_dir()));
                    }
                    let mut r = Row::new(d.name.clone(), detail.join(" · "));
                    r.check = Some(n == ui.cursor);
                    r.cursor = n == ui.cursor;
                    r
                })
                .collect();
            let mut add = Row::new("Add a profile", "a");
            add.cursor = ui.cursor == ui.profiles.len();
            v.rows.push(add);
            if let Some(d) = ui.profiles.get(ui.cursor) {
                v.profile = format!("Profile: {}", d.name);
                let opencode = ui.detected.opencode.is_some();
                v.choices.push((
                    "Where sessions run".into(),
                    vec![
                        Choice {
                            key: "1".into(),
                            label: "Cloud".into(),
                            on: d.location == Location::Cloud,
                            enabled: d.agent.supports_cloud(),
                        },
                        Choice {
                            key: "2".into(),
                            label: "Local".into(),
                            on: d.location == Location::Local,
                            enabled: true,
                        },
                    ],
                ));
                let mut agents = vec![Choice {
                    key: "3".into(),
                    label: "Claude Code".into(),
                    on: d.agent == Agent::Claude,
                    enabled: true,
                }];
                if opencode || d.agent == Agent::Opencode {
                    agents.push(Choice {
                        key: "4".into(),
                        label: "opencode (local only)".into(),
                        on: d.agent == Agent::Opencode,
                        enabled: opencode,
                    });
                }
                v.choices.push(("Agent".into(), agents));
            }
            if let Some(d) = ui.profiles.get(ui.cursor)
                && let Some(dir) = &d.config_dir
            {
                v.notes.push(format!(
                    "Sign in once: {} then /login (y copies). Neil never runs it.",
                    login_command(dir)
                ));
                if ui.signed_in.get(dir) == Some(&true) {
                    v.notes.push("Already signed in here.".into());
                }
            }
            if ui.profiles.len() > 1 {
                v.notes.push(format!(
                    "New sessions use {} unless you pick another (d makes the highlighted one the default).",
                    dp.unwrap_or("the first profile")
                ));
            }
            v.keys = key_docs(&[
                "profiles.x.label",
                "profiles.x.claude_config_dir",
                "profiles.x.default_location",
                "profiles.x.default_agent",
                "global.default_profile",
            ]);
            v.input = ui.field.as_ref().map(|f| match f.kind {
                BoxKind::Label => input_view(f, "Label", "Work", ""),
                BoxKind::LoginFolder => input_view(f, "Claude login folder", "~/.claude-work", ""),
                _ => input_view(f, "Name of the new profile", "work", ""),
            });
        }
        Page::Agents => {
            v.title = if ui.claude_found() {
                "Claude Code is ready".into()
            } else {
                "Neil could not find Claude Code".into()
            };
            v.intro = "Neil starts these programs for your sessions. r checks again.".into();
            v.rows_title = "Programs".into();
            v.rows = items_rows(ui);
            v.claude = match &ui.detected.claude {
                Claude::Found { .. } => None,
                Claude::Missing { searched, .. } => Some(ClaudeView::Missing {
                    install: INSTALL_COMMAND.into(),
                    searched: std::iter::once("PATH".to_string())
                        .chain(searched.iter().map(|p| p.display().to_string()))
                        .collect(),
                }),
                Claude::Unknown => Some(ClaudeView::Checking),
            };
            v.input = ui
                .field
                .as_ref()
                .map(|f| input_view(f, "Or point Neil at it", "/path/to/claude", "found"));
            v.keys = key_docs(&["global.claude_bin"]);
        }
        Page::WorkDirs => {
            v.title = "Where may local sessions work?".into();
            v.intro = "Local sessions run on this computer, only inside these folders.".into();
            v.profile = format!("Profile: {}", ui.profile);
            let local = ui
                .profiles
                .iter()
                .find(|d| d.name == ui.profile)
                .is_some_and(|d| d.location == Location::Local);
            if !local {
                v.notes.push(format!(
                    "{} starts cloud sessions; these folders matter for local ones.",
                    ui.profile
                ));
            }
            v.rows_title = "Folders".into();
            v.rows = ui
                .dir_rows()
                .into_iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut row = Row::new(r.path.clone(), r.detail.clone());
                    row.check = Some(ui.work_dirs.contains(&r.path));
                    row.cursor = i == ui.cursor;
                    row.group = r.group.title().into();
                    if ui.snap.missing.contains(&r.path) {
                        row.tag = Some(tag("missing", Tone::Attention));
                    }
                    row
                })
                .collect();
            if v.rows.is_empty() {
                v.empty =
                    Some("No project folders found. Press b to browse or a to type a path.".into());
            }
            v.input = ui.field.as_ref().map(|f| {
                let mut i = input_view(f, "Folder", "~/src", "Folder found · Enter adds it");
                i.completions.clone_from(&ui.completions);
                i.completion = ui.completion_cursor;
                // Half a folder name is not a mistake while completions are offered.
                if !i.completions.is_empty() {
                    i.problem = None;
                }
                i
            });
            v.keys = key_docs(&["profiles.x.work_dirs"]);
        }
        Page::Repos => {
            v.title = "Which repositories do you work on?".into();
            v.intro =
                "Listed in the new-session picker so you choose instead of type. Type to filter."
                    .into();
            v.rows_title = "Repositories".into();
            v.filter = Some(ui.filter.clone());
            let (rows, matched) = ui.filtered_repos_counted();
            let total = rows.len();
            let start = window_start(ui.cursor, total, REPO_ROWS_VISIBLE);
            v.rows_offset = start;
            v.rows = rows
                .into_iter()
                .enumerate()
                .skip(start)
                .take(REPO_ROWS_VISIBLE)
                .map(|(i, r)| {
                    let mut row = Row::new(r.clone(), ui.repo_detail(&r));
                    row.check = Some(ui.repos.contains(&r));
                    row.cursor = i == ui.cursor;
                    row
                })
                .collect();
            if v.rows.is_empty() {
                v.empty = Some(if ui.filter.is_empty() {
                    "No repositories found. Add a work folder, or type owner/name when you start a session."
                        .into()
                } else {
                    format!("No repository matches \"{}\".", ui.filter)
                });
            }
            if total > REPO_ROWS_VISIBLE {
                v.notes.push(format!(
                    "Rows {}–{} of {total} · ↑↓ to move, type to filter.",
                    start + 1,
                    start + v.rows.len()
                ));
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
            v.keys = key_docs(&["repos.slug", "repos.path"]);
        }
        Page::Integrations => {
            v.title = "Integrations".into();
            v.intro = "Pull request state (gh) and browser checks (Narro). Their settings and \
                       secrets live in the integrations hub."
                .into();
            v.rows = items_rows(ui);
        }
        Page::Notify => {
            v.title = "Should Neil notify you?".into();
            v.intro = "A desktop notification when a session needs you, only while Neil is not \
                       focused."
                .into();
            let mut r = Row::new(
                "Desktop notifications",
                if ui.detected.notify == Availability::Unavailable {
                    "Not available in this build"
                } else {
                    ""
                },
            );
            r.check = Some(ui.notify);
            r.cursor = true;
            v.rows = vec![r];
            v.keys = key_docs(&["notify.enabled"]);
        }
        Page::Keys => {
            v.title = "Key bindings".into();
            v.intro =
                "A [[bind]] that takes a built-in key replaces it. Keep it, or change it in the file."
                    .into();
            v.rows = ui
                .snap
                .binds
                .iter()
                .enumerate()
                .map(|(i, b)| {
                    let mut r = Row::new(
                        b.text.clone(),
                        match b.line {
                            Some(l) => format!("line {l}"),
                            None => String::new(),
                        },
                    );
                    r.cursor = i == ui.cursor;
                    r.action = Some("Open in editor".into());
                    r
                })
                .collect();
            if v.rows.is_empty() {
                v.empty = Some("No binding replaces a built-in key.".into());
            }
        }
        Page::Review => {
            let open = ui.snap.checklist.incomplete();
            v.title = if open == 0 {
                "Setup is complete".into()
            } else {
                format!(
                    "{open} thing{} still open",
                    if open == 1 { "" } else { "s" }
                )
            };
            v.intro = match ui.snap.path.as_deref() {
                Some(p) => format!("Your settings are in {}.", p.display()),
                None => format!(
                    "No file yet: built-in defaults are in effect. Pages write {}.",
                    ui.target
                ),
            };
            v.rows = ui
                .page_items(p)
                .into_iter()
                .enumerate()
                .map(|(n, i)| {
                    let mut r = item_row(i);
                    r.group = "Still open".into();
                    r.action = Some(format!("Go to {}", page_title(i.page)));
                    r.command = None;
                    r.cursor = n == ui.cursor;
                    r
                })
                .collect();
            for i in ui
                .snap
                .checklist
                .items
                .iter()
                .filter(|i| i.state == ItemState::Done && i.page != Page::Config)
            {
                let mut r = Row::new(i.title.clone(), i.detail.lines().next().unwrap_or(""));
                r.tag = Some(state_tag(i.state));
                r.group = "Done".into();
                v.rows.push(r);
            }
            v.tag = if open == 0 {
                tag("complete", Tone::Good)
            } else {
                tag(&format!("{open} open"), Tone::Attention)
            };
        }
    }
    if blocked {
        v.rows.clear();
        v.choices.clear();
        v.empty = None;
    }
    // While a box is open the page needs the room for its completions.
    if ui.field.as_ref().is_some_and(|f| f.kind != BoxKind::Claude) {
        v.keys.clear();
    }
    Some(v)
}

/// The buttons above the footer: Back, Skip, the primary action.
pub fn buttons(ui: &SetupUi) -> Vec<SetupHint> {
    let h = SetupHint::new;
    let Some(p) = ui.page() else { return vec![] };
    if ui.writing || ui.field.as_ref().is_some_and(|f| f.kind != BoxKind::Claude) {
        return vec![];
    }
    let mut out = vec![];
    if ui.neighbour(p, false).is_some() {
        out.push(h(&["BackTab"], "Back"));
    }
    if ui.skippable(p) {
        out.push(h(&["s"], "Skip"));
    }
    let saves = !ui.preview(p).is_empty();
    let primary = match p {
        Page::Review => "Done",
        Page::Config if ui.rows_len() > 0 => {
            out.push(h(&["n"], "Next page"));
            "Fix"
        }
        Page::Profiles if ui.cursor == ui.profiles.len() => "Add a profile",
        _ if saves => "Save and continue",
        _ => "Next",
    };
    out.push(h(&["enter"], primary).primary());
    out
}

/// The keys that act on the current screen, for the footer. Every key listed does
/// something; no key left out does.
pub fn hints(ui: &SetupUi) -> Vec<SetupHint> {
    let h = SetupHint::new;
    let mut out = vec![];
    if ui.undo_live() && ui.field.is_none() {
        out.push(h(&["u"], "undo"));
    }
    let p = match ui.screen {
        Screen::Plan => {
            out.push(h(&["enter"], "start setup"));
            out.push(h(&["r"], "re-check"));
            out.push(h(&["esc"], "skip, open Neil"));
            return out;
        }
        Screen::Closed => return out,
        Screen::Page(p) => p,
    };
    if let Some(f) = &ui.field {
        let has_sug = f.suggestion.is_some()
            || (f.kind == BoxKind::Claude
                && !f.checked
                && matches!(
                    ui.detected.claude,
                    Claude::Missing {
                        did_you_mean: Some(_),
                        ..
                    }
                ));
        let enter = f.is_ok() || (f.text.trim().is_empty() && f.problem.is_none());
        match f.kind {
            BoxKind::Folder => {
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
            BoxKind::ProfileName | BoxKind::Label | BoxKind::LoginFolder => {
                if f.is_ok() {
                    out.push(h(&["enter"], "ok"));
                }
                out.push(h(&["esc"], "cancel"));
                return out;
            }
            BoxKind::Claude => {
                if f.text.trim().is_empty() {
                    out.push(h(&["enter"], "continue without"));
                } else if f.is_ok() {
                    out.push(h(&["enter"], "use this path"));
                }
                if has_sug {
                    out.push(h(&["tab"], "accept suggestion"));
                }
                if f.text.is_empty() {
                    out.push(h(&["r"], "re-check"));
                    out.push(h(&["y"], "copy install command"));
                }
                out.push(h(&["BackTab"], "back"));
                out.push(h(&["esc"], "leave setup"));
                return out;
            }
        }
    }
    let rows = ui.rows_len();
    if rows > 1 {
        out.push(h(&["up", "down"], "move"));
    }
    match p {
        Page::Config => {
            if rows > 0 {
                out.push(h(&["enter"], "fix"));
                out.push(h(&["a"], "fix all"));
                out.push(h(&["n"], "next page"));
            } else {
                out.push(h(&["enter"], "next"));
            }
            out.push(h(&["e"], "open the file"));
        }
        Page::Profiles => {
            if ui.cursor < ui.profiles.len() {
                out.push(h(&["1", "2"], "cloud / local"));
                out.push(if ui.detected.opencode.is_some() {
                    h(&["3", "4"], "Claude / opencode")
                } else {
                    h(&["3"], "Claude")
                });
                out.push(h(&["l"], "label"));
                if ui.profiles[ui.cursor].config_dir.is_some() {
                    out.push(h(&["y"], "copy sign-in"));
                }
                if ui.profiles.len() > 1 {
                    out.push(h(&["d"], "make default"));
                }
            }
            out.push(h(&["a"], "add a profile"));
        }
        Page::Agents => {
            out.push(h(&["y"], "copy command"));
        }
        Page::WorkDirs => {
            if rows > 0 {
                out.push(h(&[" "], "toggle folder"));
            }
            out.push(h(&["b"], "browse"));
            out.push(h(&["a"], "type a path"));
            if ui.profiles.len() > 1 {
                out.push(h(&["p"], "next profile"));
            }
        }
        Page::Repos => {
            if rows > 0 {
                out.push(h(&[" "], "toggle"));
                out.push(h(&["b"], "pick its folder"));
            }
        }
        Page::Integrations => {
            out.push(h(&["o"], "open integrations"));
            out.push(h(&["y"], "copy command"));
        }
        Page::Notify => {
            out.push(h(&[" "], "on/off"));
            out.push(h(&["t"], "send a test"));
        }
        Page::Keys => {
            if rows > 0 {
                out.push(h(&["e"], "open in editor"));
            }
        }
        Page::Review => {
            if rows > 0 {
                out.push(h(&[" "], "go to page"));
            }
            out.push(h(&["w"], "See everything Neil can do"));
            out.push(h(&["g"], "Try cloud discovery (optional)"));
        }
    }
    if p != Page::Config {
        out.push(h(
            &["enter"],
            match p {
                Page::Review => "done",
                _ if !ui.preview(p).is_empty() => "save, next",
                _ => "next",
            },
        ));
    }
    if ui.skippable(p) {
        out.push(h(&["s"], "skip page"));
    }
    out.push(h(&["r"], "re-check"));
    if ui.neighbour(p, false).is_some() {
        out.push(h(&["BackTab"], "back"));
    }
    out.push(h(&["esc"], "leave setup"));
    out
}
