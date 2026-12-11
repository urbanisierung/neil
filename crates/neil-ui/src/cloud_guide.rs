//! "Try cloud discovery": an in-app guide that checks, step by step, that Neil finds the cloud
//! sessions you start on the phone or the web (docs/VERIFY-CLOUD.md, docs/CLOUD_FOLLOW.md).
//!
//! Pure, like [`crate::integrations`]: no I/O, no clock. The shell feeds [`GuideEvent`]s into
//! [`reduce`] and carries out the returned [`GuideCmd`]s off the UI thread (the existing
//! read-only `gh` runner, the config writer); every result comes back as another event.
//!
//! * **No secrets.** The shell passes the raw reply of `gh api -i user`; it is reduced at once
//!   to the login and two booleans ([`neil_core::cloud_discovery::parse_gh_login`]) and never
//!   stored. State holds logins, repository names, ids of status branches and counts only.
//! * **Gating.** The events check needs the login of step 1; the "root row" check needs a
//!   found repository; the hook check needs a repository to look at. A gated step stays
//!   `pending` and says what it waits for.
//! * **One source of truth.** The pass/fail of steps 1, 3 and 5 comes from the app's live
//!   checker (`neil doctor cloud`, [`GuideEvent::Doctor`]); [`step_ids`] maps a step onto its
//!   check ids and [`verdict`] folds them (worst status wins). The raw `gh` reads stay only
//!   to supply facts the checker does not return as data (the login, the repositories found,
//!   the status branch count). Steps 2 and 4 are the guide's own (config file, session list).
use crate::{
    keymap::KeyChord,
    view::{Hint, Tone},
};
use neil_core::cloud_discovery::{self as cd, PushedRepo};

/// The test prompt of step 4 (copyable; also the prefill of the new-session wizard).
pub const PROMPT: &str = "Small test task, keep it short and cheap.\n1. Use an Explore subagent to list the repo, then a Plan subagent to plan: a Python CLI wordcount.py (counts words in a file) plus a pytest test.\n2. Implement it, commit, push to your branch.\n3. Start 2 child cloud sessions on this same repo and branch (create_session): child A: add a --lines flag with a test; commit; git pull --rebase; push. child B: add a README section on usage; commit; git pull --rebase; push.\n4. Wait until both children are done, then pull, run the tests, make a final commit \"final: all green\", push.";

/// Where the status hook's setup script goes.
pub const PASTE_WHERE: &str =
    "claude.ai \u{2192} Code \u{2192} your environment \u{2192} Setup script";

/// How long "undo" stays offered after a write (the shell times it).
pub const UNDO_SECS: u64 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepId {
    Prereqs,
    Enable,
    Events,
    TryIt,
    Hook,
    Trouble,
}

impl StepId {
    pub const ALL: [StepId; 6] = [
        StepId::Prereqs,
        StepId::Enable,
        StepId::Events,
        StepId::TryIt,
        StepId::Hook,
        StepId::Trouble,
    ];
    pub fn title(self) -> &'static str {
        match self {
            StepId::Prereqs => "gh is logged in with repo scope",
            StepId::Enable => "Turn discovery on",
            StepId::Events => "Neil can see your cloud pushes",
            StepId::TryIt => "Start a test session",
            StepId::Hook => "Live status hook (optional)",
            StepId::Trouble => "If something is missing",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chip {
    Pending,
    Checking,
    Pass,
    Fail,
    Skipped,
}

impl Chip {
    pub fn text(self) -> &'static str {
        match self {
            Chip::Pending => "pending",
            Chip::Checking => "checking",
            Chip::Pass => "pass",
            Chip::Fail => "fail",
            Chip::Skipped => "skipped",
        }
    }
    /// A shape next to the word, so colour is never alone.
    pub fn glyph(self) -> &'static str {
        match self {
            Chip::Pending => "\u{25CB}",
            Chip::Checking => "\u{2026}",
            Chip::Pass => "\u{25CF}",
            Chip::Fail => "\u{25B2}",
            Chip::Skipped => "\u{2013}",
        }
    }
    pub fn tone(self) -> Tone {
        match self {
            Chip::Pass => Tone::Good,
            Chip::Fail => Tone::Warn,
            Chip::Checking => Tone::Attention,
            Chip::Pending | Chip::Skipped => Tone::Neutral,
        }
    }
}

/// How one doctor check came out (the app maps `doctor::Status` onto it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Sev {
    Skip,
    Ok,
    Warn,
    Fail,
}

/// One line of the app's cloud check (`cloud_doctor`): never a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorLine {
    pub id: String,
    pub sev: Sev,
    pub detail: String,
    pub fix: Option<String>,
}

/// The doctor check ids that decide a step (`None` ids: the guide's own logic decides).
pub fn step_ids(s: StepId) -> &'static [&'static str] {
    match s {
        StepId::Prereqs => &["cloud.gh", "cloud.scopes"],
        StepId::Events => &[
            "cloud.sso",
            "cloud.events",
            "cloud.repos",
            "cloud.activity",
            "cloud.refs",
            "cloud.trailer",
        ],
        StepId::Hook => &["cloud.status_ref"],
        StepId::Enable | StepId::TryIt | StepId::Trouble => &[],
    }
}

/// What the doctor says about one step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub chip: Chip,
    pub worst: Sev,
    /// The step's lines, worst first (skipped ones left out).
    pub lines: Vec<DoctorLine>,
}

/// Fold the doctor's lines of a step: the worst status wins (fail and warn both show as a
/// failing chip, the tone tells them apart). `None` when the doctor did not check the step
/// (no ids, no line, or every line skipped): the guide's own result stands.
pub fn verdict(lines: &[DoctorLine], s: StepId) -> Option<Verdict> {
    let ids = step_ids(s);
    let mut mine: Vec<DoctorLine> = lines
        .iter()
        .filter(|l| ids.contains(&l.id.as_str()) && l.sev != Sev::Skip)
        .cloned()
        .collect();
    let worst = mine.iter().map(|l| l.sev).max()?;
    neil_core::sort::by_key(&mut *mine, |l| std::cmp::Reverse(l.sev));
    let chip = if worst >= Sev::Warn {
        Chip::Fail
    } else {
        Chip::Pass
    };
    Some(Verdict {
        chip,
        worst,
        lines: mine,
    })
}

/// What the config says about the source (the shell reads the loaded config).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigFacts {
    pub has_source: bool,
    pub status_ref: bool,
    /// `repos` of the source(s): watched always.
    pub repos: Vec<String>,
}

/// A cloud row in the session list: its repository and state (`discovered`, `cloud_active`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RootRow {
    pub repo: String,
    pub state: String,
}

/// A repository seen in the event feed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub repo: String,
    pub branches: usize,
    /// `Some(true)`: private. `None`: the feed did not say.
    pub private: Option<bool>,
}

/// Which config write a result belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Write {
    AddSource,
    StatusRef(bool),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuideEvent {
    Key(KeyChord),
    /// Raw reply of `gh api -i user`, or why `gh` did not answer.
    Auth(Result<String, String>),
    Config(Result<ConfigFacts, String>),
    /// The live cloud check, line by line (or why it could not run).
    Doctor(Result<Vec<DoctorLine>, String>),
    /// The config write finished; `seq` numbers the write (undo expiry is per write).
    Written {
        what: Write,
        res: Result<String, String>,
        seq: u32,
    },
    Undone(Result<String, String>),
    UndoExpired(u32),
    /// Body of `users/<login>/events`.
    Events(Result<String, String>),
    /// Per repository: body of its `matching-refs/heads/claude/` reply.
    Refs(Vec<(String, Result<String, String>)>),
    Rows(Vec<RootRow>),
    /// The shell copied (or could not copy) text.
    Copied(Result<(), String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuideCmd {
    RunAuth,
    RunConfig,
    RunDoctor,
    RunEvents {
        login: String,
    },
    RunRefs {
        repos: Vec<String>,
    },
    CheckRows,
    AddSource,
    SetStatusRef(bool),
    Undo,
    Copy(String),
    /// Open the new-session wizard with this prompt waiting in its task step.
    NewSession(String),
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CloudGuide {
    pub cursor: usize,
    pub closed: bool,
    pub auth: Chip,
    pub login: Option<String>,
    pub repo_scope: Option<bool>,
    pub auth_err: Option<String>,
    pub cfg_chip: Chip,
    pub cfg: ConfigFacts,
    pub cfg_err: Option<String>,
    /// A write changed the file: Neil must restart to read it.
    pub restart_needed: bool,
    pub can_undo: bool,
    pub undo_gen: u32,
    pub events: Chip,
    pub found: Vec<Found>,
    pub events_err: Option<String>,
    pub roots: Chip,
    pub roots_seen: usize,
    pub hook: Chip,
    pub hook_skipped: bool,
    pub hook_ids: usize,
    pub hook_err: Option<String>,
    pub notice: Option<String>,
    /// The doctor's last answer; `None` while it runs or before it ran.
    pub doctor: Option<Vec<DoctorLine>>,
    pub doctor_err: Option<String>,
}

/// First line of an error, clipped: what the shell reports about a failed call.
fn short(e: &str) -> String {
    let l = e.lines().next().unwrap_or_default().trim();
    let mut s: String = l.chars().take(140).collect();
    if l.chars().count() > 140 {
        s.push('\u{2026}');
    }
    s
}

impl CloudGuide {
    /// A fresh guide and the commands that start its checks.
    pub fn open() -> (Self, Vec<GuideCmd>) {
        let g = Self {
            cursor: 0,
            closed: false,
            auth: Chip::Checking,
            login: None,
            repo_scope: None,
            auth_err: None,
            cfg_chip: Chip::Checking,
            cfg: ConfigFacts::default(),
            cfg_err: None,
            restart_needed: false,
            can_undo: false,
            undo_gen: 0,
            events: Chip::Pending,
            found: vec![],
            events_err: None,
            roots: Chip::Pending,
            roots_seen: 0,
            hook: Chip::Pending,
            hook_skipped: false,
            hook_ids: 0,
            hook_err: None,
            notice: None,
            doctor: None,
            doctor_err: None,
        };
        (
            g,
            vec![GuideCmd::RunAuth, GuideCmd::RunConfig, GuideCmd::RunDoctor],
        )
    }

    pub fn step(&self) -> StepId {
        StepId::ALL[self.cursor.min(StepId::ALL.len() - 1)]
    }

    /// What the doctor says about a step, once it has answered.
    pub fn verdict(&self, s: StepId) -> Option<Verdict> {
        verdict(self.doctor.as_deref()?, s)
    }

    /// The chip of a step (`None`: the step is plain text). The doctor's verdict wins over
    /// the guide's own read where it has one.
    pub fn chip(&self, s: StepId) -> Option<Chip> {
        if s == StepId::Hook && self.hook_skipped {
            return Some(Chip::Skipped);
        }
        if let Some(v) = self.verdict(s) {
            return Some(v.chip);
        }
        match s {
            StepId::Prereqs => Some(self.auth),
            StepId::Enable => Some(self.cfg_chip),
            StepId::Events => Some(self.events),
            StepId::TryIt => Some(self.roots),
            StepId::Hook => Some(self.hook),
            StepId::Trouble => None,
        }
    }

    /// Repositories to look at: found ones first, then the configured ones.
    pub fn repos(&self) -> Vec<String> {
        let mut v: Vec<String> = self.found.iter().map(|f| f.repo.clone()).collect();
        for r in &self.cfg.repos {
            if !v.iter().any(|x| x.eq_ignore_ascii_case(r)) {
                v.push(r.clone());
            }
        }
        v
    }

    fn start_events(&mut self) -> Vec<GuideCmd> {
        match &self.login {
            Some(l) if self.auth != Chip::Checking => {
                self.events = Chip::Checking;
                vec![GuideCmd::RunEvents { login: l.clone() }]
            }
            _ => {
                self.events = Chip::Pending;
                vec![]
            }
        }
    }

    fn start_hook(&mut self) -> Vec<GuideCmd> {
        let repos = self.repos();
        if repos.is_empty() {
            self.hook = Chip::Pending;
            return vec![];
        }
        self.hook = Chip::Checking;
        vec![GuideCmd::RunRefs { repos }]
    }

    fn start_roots(&mut self) -> Vec<GuideCmd> {
        self.roots = Chip::Checking;
        vec![GuideCmd::CheckRows]
    }

    /// Recheck one step (and what depends on it).
    fn recheck(&mut self, s: StepId) -> Vec<GuideCmd> {
        match s {
            StepId::Prereqs => {
                self.auth = Chip::Checking;
                self.doctor = None;
                vec![GuideCmd::RunAuth, GuideCmd::RunDoctor]
            }
            StepId::Enable => {
                self.cfg_chip = Chip::Checking;
                vec![GuideCmd::RunConfig]
            }
            StepId::Events => {
                self.doctor = None;
                let mut c = self.start_events();
                c.push(GuideCmd::RunDoctor);
                c
            }
            StepId::TryIt => self.start_roots(),
            StepId::Hook => {
                self.doctor = None;
                let mut c = self.start_hook();
                c.push(GuideCmd::RunDoctor);
                c
            }
            StepId::Trouble => vec![],
        }
    }

    /// Which troubleshooting line matches the results so far (index into [`TROUBLE`]).
    pub fn highlight(&self) -> Option<usize> {
        let c = |s| self.chip(s);
        if c(StepId::Prereqs) == Some(Chip::Fail) {
            return Some(0);
        }
        if self.cfg_chip == Chip::Fail || self.restart_needed {
            return Some(1);
        }
        if c(StepId::Events) == Some(Chip::Fail) {
            return Some(2);
        }
        if self.roots == Chip::Fail {
            return Some(3);
        }
        if self.roots == Chip::Pass && !self.hook_skipped && c(StepId::Hook) == Some(Chip::Fail) {
            return Some(4);
        }
        None
    }
}

/// The troubleshooting lines, in the order [`CloudGuide::highlight`] numbers them.
pub const TROUBLE: [&str; 5] = [
    "gh is not ready: log in with `gh auth login -s repo` (step 1).",
    "No row appears and discovery is off, or Neil was not restarted since you turned it on (step 2).",
    "No row appears and step 3 lists no repository: no cloud session has pushed yet (run step 4), or the token lacks repo scope (private repositories are hidden): list them under `repos` in the source.",
    "Step 3 finds your repository but there is no root row: wait one poll (60 s), then recheck. Still none: the session is older than `adopt_max_age_days`, or the repository is not readable with this gh login.",
    "A root row, but no busy/idle and no subagents: the hook is not loaded. Check the setup script and start a new session (docs/VERIFY-CLOUD.md (b)).",
];

pub fn reduce(g: &mut CloudGuide, ev: GuideEvent) -> Vec<GuideCmd> {
    match ev {
        GuideEvent::Key(c) => key(g, &c),
        GuideEvent::Auth(r) => {
            g.auth_err = None;
            match r {
                Err(e) => {
                    g.auth = Chip::Fail;
                    g.login = None;
                    g.repo_scope = None;
                    g.auth_err = Some(short(&e));
                    g.events = Chip::Pending;
                    vec![]
                }
                Ok(raw) => {
                    // Reduced here; the raw reply is dropped when this scope ends.
                    let l = cd::parse_gh_login(&raw);
                    g.login = l.login;
                    g.repo_scope = l.repo_scope;
                    if g.login.is_none() {
                        g.auth = Chip::Fail;
                        g.auth_err = Some("gh answered, but not with a login".into());
                        g.events = Chip::Pending;
                        vec![]
                    } else if g.repo_scope == Some(false) {
                        g.auth = Chip::Fail;
                        g.auth_err = Some("the token has no repo scope".into());
                        // The feed still works for public repositories: look anyway.
                        g.start_events()
                    } else {
                        g.auth = Chip::Pass;
                        g.start_events()
                    }
                }
            }
        }
        GuideEvent::Config(r) => {
            match r {
                Ok(f) => {
                    g.cfg = f;
                    g.cfg_err = None;
                    g.cfg_chip = if g.cfg.has_source && !g.restart_needed {
                        Chip::Pass
                    } else {
                        Chip::Fail
                    };
                }
                Err(e) => {
                    g.cfg_chip = Chip::Fail;
                    g.cfg_err = Some(short(&e));
                }
            }
            vec![]
        }
        GuideEvent::Doctor(r) => {
            match r {
                Ok(lines) => {
                    g.doctor = Some(lines);
                    g.doctor_err = None;
                }
                Err(e) => {
                    g.doctor = None;
                    g.doctor_err = Some(short(&e));
                }
            }
            vec![]
        }
        GuideEvent::Written { what, res, seq } => {
            match res {
                Ok(_) => {
                    g.restart_needed = true;
                    g.can_undo = true;
                    g.undo_gen = seq;
                    g.notice = Some(match what {
                        Write::AddSource => "Added the source. Restart Neil to start it.".into(),
                        Write::StatusRef(true) => {
                            "status_ref is on. Restart Neil to apply it.".into()
                        }
                        Write::StatusRef(false) => {
                            "status_ref is off. Restart Neil to apply it.".into()
                        }
                    });
                    g.cfg_err = None;
                    // Show the new file state; the pass waits for the restart.
                    match what {
                        Write::AddSource => g.cfg.has_source = true,
                        Write::StatusRef(on) => g.cfg.status_ref = on,
                    }
                    g.cfg_chip = Chip::Fail;
                }
                Err(e) => g.notice = Some(format!("Not written: {}", short(&e))),
            }
            vec![]
        }
        GuideEvent::Undone(r) => {
            g.can_undo = false;
            match r {
                Ok(_) => {
                    g.notice = Some("Undone.".into());
                    g.restart_needed = false;
                    g.cfg_chip = Chip::Checking;
                    vec![GuideCmd::RunConfig]
                }
                Err(e) => {
                    g.notice = Some(format!("Not undone: {}", short(&e)));
                    vec![]
                }
            }
        }
        GuideEvent::UndoExpired(seq) => {
            if seq == g.undo_gen {
                g.can_undo = false;
            }
            vec![]
        }
        GuideEvent::Events(r) => {
            g.events_err = None;
            match r {
                Err(e) => {
                    g.events = Chip::Fail;
                    g.events_err = Some(short(&e));
                    g.found.clear();
                }
                Ok(body) => {
                    g.found = group(&cd::parse_user_events_vis(&body));
                    g.events = if g.found.is_empty() {
                        Chip::Fail
                    } else {
                        Chip::Pass
                    };
                }
            }
            let mut cmds = g.start_roots();
            if g.hook != Chip::Checking && !g.hook_skipped {
                cmds.extend(g.start_hook());
            }
            cmds
        }
        GuideEvent::Refs(per_repo) => {
            let mut ids = 0;
            let mut err = None;
            let mut ok = false;
            for (_, r) in per_repo {
                match r {
                    Ok(body) => {
                        ok = true;
                        ids += cd::status_ids(&body).len();
                    }
                    Err(e) => err = Some(short(&e)),
                }
            }
            g.hook_ids = ids;
            g.hook_err = if ok { None } else { err };
            g.hook = if ids > 0 { Chip::Pass } else { Chip::Fail };
            vec![]
        }
        GuideEvent::Rows(rows) => {
            let mine = |r: &&RootRow| {
                g.found.is_empty() || g.found.iter().any(|f| f.repo.eq_ignore_ascii_case(&r.repo))
            };
            let n = rows.iter().filter(mine).count();
            g.roots_seen = n;
            g.roots = if n > 0 { Chip::Pass } else { Chip::Fail };
            vec![]
        }
        GuideEvent::Copied(r) => {
            g.notice = Some(match r {
                Ok(()) => "Copied.".into(),
                Err(e) => format!("Not copied: {}", short(&e)),
            });
            vec![]
        }
    }
}

fn group(v: &[PushedRepo]) -> Vec<Found> {
    let mut out: Vec<Found> = vec![];
    for p in v {
        match out.iter_mut().find(|f| f.repo == p.repo) {
            Some(f) => {
                f.branches += 1;
                f.private = match (f.private, p.public) {
                    (Some(true), _) | (_, Some(false)) => Some(true),
                    (a, None) => a,
                    (_, Some(true)) => Some(false),
                };
            }
            None => out.push(Found {
                repo: p.repo.clone(),
                branches: 1,
                private: p.public.map(|b| !b),
            }),
        }
    }
    out
}

fn key(g: &mut CloudGuide, c: &KeyChord) -> Vec<GuideCmd> {
    g.notice = None;
    let n = StepId::ALL.len();
    let Some(k) = (!c.ctrl && !c.alt).then(|| c.key.clone()) else {
        return vec![];
    };
    let step = g.step();
    match k.as_str() {
        "esc" | "q" => {
            g.closed = true;
            vec![GuideCmd::Close]
        }
        "down" | "j" => {
            g.cursor = (g.cursor + 1).min(n - 1);
            vec![]
        }
        "up" | "k" => {
            g.cursor = g.cursor.saturating_sub(1);
            vec![]
        }
        "r" => g.recheck(step),
        "u" if g.can_undo => vec![GuideCmd::Undo],
        "a" if step == StepId::Enable => add_source(g),
        "t" if step == StepId::Hook => toggle_status_ref(g),
        "s" if step == StepId::Hook => {
            g.hook_skipped = !g.hook_skipped;
            vec![]
        }
        "n" if step == StepId::TryIt => vec![GuideCmd::NewSession(PROMPT.to_string())],
        "c" => copy(g, step),
        "enter" => match step {
            StepId::Enable if !g.cfg.has_source => add_source(g),
            StepId::TryIt => vec![GuideCmd::NewSession(PROMPT.to_string())],
            StepId::Hook if !g.cfg.status_ref && g.hook != Chip::Pass => toggle_status_ref(g),
            StepId::Trouble => vec![],
            s => g.recheck(s),
        },
        _ => vec![],
    }
}

fn add_source(g: &mut CloudGuide) -> Vec<GuideCmd> {
    if g.cfg.has_source {
        g.notice = Some("The source is already in your config.".into());
        return vec![];
    }
    vec![GuideCmd::AddSource]
}

fn toggle_status_ref(g: &mut CloudGuide) -> Vec<GuideCmd> {
    if !g.cfg.has_source {
        g.notice = Some("Add the cloud_discovery source first (step 2).".into());
        return vec![];
    }
    vec![GuideCmd::SetStatusRef(!g.cfg.status_ref)]
}

fn copy(g: &mut CloudGuide, s: StepId) -> Vec<GuideCmd> {
    match s {
        StepId::TryIt => vec![GuideCmd::Copy(PROMPT.to_string())],
        StepId::Hook => vec![GuideCmd::Copy(neil_core::cloud_hook::setup_script())],
        StepId::Prereqs => vec![GuideCmd::Copy(login_command(g).to_string())],
        _ => {
            g.notice = Some("Nothing to copy in this step.".into());
            vec![]
        }
    }
}

fn login_command(g: &CloudGuide) -> &'static str {
    if g.login.is_some() && g.repo_scope == Some(false) {
        "gh auth refresh -s repo"
    } else {
        "gh auth login -s repo"
    }
}

// ---- view ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub struct LineView {
    pub text: String,
    pub tone: Tone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StepView {
    pub id: StepId,
    pub n: usize,
    pub title: &'static str,
    pub chip: Option<(Chip, &'static str)>,
    /// The one-line summary shown while the step is closed.
    pub summary: String,
    pub selected: bool,
    /// Detail lines (only for the selected step).
    pub lines: Vec<LineView>,
    /// Keys of this step as buttons: `(key, label)`.
    pub keys: Vec<(&'static str, String)>,
    /// A table (step 4): rows of cells.
    pub table: Vec<[String; 3]>,
    /// The troubleshooting lines, with the matching one marked.
    pub trouble: Vec<(String, bool)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GuideView {
    pub steps: Vec<StepView>,
    pub hints: Vec<Hint>,
    pub notice: Option<String>,
    pub restart_note: bool,
}

fn line(text: impl Into<String>, tone: Tone) -> LineView {
    LineView {
        text: text.into(),
        tone,
    }
}

pub fn view(g: &CloudGuide) -> GuideView {
    let steps = StepId::ALL
        .iter()
        .enumerate()
        .map(|(i, &id)| step_view(g, i, id))
        .collect();
    let mut hints = vec![
        Hint {
            keys: "j k".into(),
            label: "move".into(),
        },
        Hint {
            keys: "Enter".into(),
            label: "act".into(),
        },
        Hint {
            keys: "r".into(),
            label: "recheck".into(),
        },
        Hint {
            keys: "c".into(),
            label: "copy".into(),
        },
    ];
    if g.can_undo {
        hints.push(Hint {
            keys: "u".into(),
            label: format!("undo ({UNDO_SECS} s)"),
        });
    }
    hints.push(Hint {
        keys: "Esc".into(),
        label: "close".into(),
    });
    GuideView {
        steps,
        hints,
        notice: g.notice.clone(),
        restart_note: g.restart_needed,
    }
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

fn step_view(g: &CloudGuide, i: usize, id: StepId) -> StepView {
    let chip = g.chip(id).map(|c| (c, c.text()));
    let mut lines = vec![];
    let mut keys: Vec<(&'static str, String)> = vec![];
    let mut table = vec![];
    let mut trouble = vec![];
    let summary;
    match id {
        StepId::Prereqs => {
            summary = match (&g.login, g.auth) {
                (Some(l), Chip::Pass) => format!("signed in as {l}, repo scope ok"),
                (Some(l), _) => format!("signed in as {l}, no repo scope"),
                _ if g.auth == Chip::Checking => "asking gh".into(),
                _ => "gh is not ready".into(),
            };
            match g.auth {
                Chip::Pass => {
                    lines.push(line(
                        format!("Login: {}", g.login.clone().unwrap_or_default()),
                        Tone::Good,
                    ));
                    lines.push(line(
                        match g.repo_scope {
                            Some(_) => "Scope repo: yes".to_string(),
                            None => "Scope repo: not shown by gh (fine-grained token?); assumed ok"
                                .to_string(),
                        },
                        Tone::Good,
                    ));
                }
                Chip::Fail => {
                    if let Some(l) = &g.login {
                        lines.push(line(format!("Login: {l}"), Tone::Neutral));
                        lines.push(line(
                            format!("Scope repo: {}", yes_no(g.repo_scope == Some(true))),
                            Tone::Warn,
                        ));
                        lines.push(line(
                            "Private repositories stay hidden without it. Run: gh auth refresh -s repo",
                            Tone::Warn,
                        ));
                    } else {
                        lines.push(line(
                            g.auth_err
                                .clone()
                                .unwrap_or_else(|| "gh did not answer".into()),
                            Tone::Warn,
                        ));
                        lines.push(line("Log in with: gh auth login -s repo", Tone::Warn));
                    }
                }
                _ => lines.push(line("Asking gh \u{2026}", Tone::Neutral)),
            }
            keys.push(("r", "recheck".into()));
            keys.push(("c", format!("copy: {}", login_command(g))));
        }
        StepId::Enable => {
            summary = match (g.cfg.has_source, g.restart_needed) {
                (true, true) => "added; restart Neil".into(),
                (true, false) => format!(
                    "on, status_ref {}",
                    if g.cfg.status_ref { "on" } else { "off" }
                ),
                (false, _) => "not in your config".into(),
            };
            if let Some(e) = &g.cfg_err {
                lines.push(line(format!("Config: {e}"), Tone::Warn));
            }
            if g.cfg.has_source {
                lines.push(line(
                    "[[source]] kind = \"cloud_discovery\" is in your config.",
                    Tone::Good,
                ));
                lines.push(line(
                    format!(
                        "status_ref: {}",
                        if g.cfg.status_ref { "on" } else { "off" }
                    ),
                    Tone::Neutral,
                ));
            } else {
                lines.push(line(
                    "No cloud_discovery source yet. This is optional: without it Neil only follows sessions it started.",
                    Tone::Attention,
                ));
                lines.push(line(
                    "Add it writes: id = \"cloud\", kind = \"cloud_discovery\", every_secs = 60.",
                    Tone::Neutral,
                ));
                keys.push(("a", "Add it".into()));
            }
            if g.restart_needed {
                lines.push(line(
                    "Restart needed: quit and start Neil again (there is no restart button yet).",
                    Tone::Attention,
                ));
            }
            if g.can_undo {
                keys.push(("u", format!("undo ({UNDO_SECS} s)")));
            }
            keys.push(("r", "recheck".into()));
        }
        StepId::Events => {
            summary = match g.events {
                Chip::Pass => format!("{} repositories with claude/* pushes", g.found.len()),
                Chip::Fail => "no claude/* pushes found".into(),
                Chip::Checking => "reading your event feed".into(),
                _ => "waits for step 1".into(),
            };
            match g.events {
                Chip::Pending => lines.push(line("Waits for a gh login (step 1).", Tone::Neutral)),
                Chip::Checking => {
                    lines.push(line("Reading your last 100 events \u{2026}", Tone::Neutral))
                }
                Chip::Pass => {
                    for f in &g.found {
                        let tag = match f.private {
                            Some(true) => "  private",
                            Some(false) => "  public",
                            None => "  visibility unknown",
                        };
                        lines.push(line(
                            format!(
                                "{}  ({} branch{}){tag}",
                                f.repo,
                                f.branches,
                                if f.branches == 1 { "" } else { "es" }
                            ),
                            Tone::Good,
                        ));
                    }
                    if g.repo_scope == Some(false) {
                        lines.push(line(
                            "Without repo scope private repositories are hidden: list them under `repos` in the source.",
                            Tone::Attention,
                        ));
                    }
                }
                _ => {
                    if let Some(e) = &g.events_err {
                        lines.push(line(e.clone(), Tone::Warn));
                    }
                    lines.push(line(
                        "No claude/* push in your last 100 events. Either no cloud session has pushed yet (run step 4), or the token lacks repo scope and private repositories are hidden: list them manually under `repos` in the source.",
                        Tone::Warn,
                    ));
                }
            }
            keys.push(("r", "recheck".into()));
        }
        StepId::TryIt => {
            summary = match g.roots {
                Chip::Pass => format!("{} cloud row(s) in the list", g.roots_seen),
                Chip::Fail => "no cloud row yet".into(),
                _ => "start a session and watch the list".into(),
            };
            lines.push(line(
                "Test prompt (cheap, two children, two subagents):",
                Tone::Neutral,
            ));
            for l in PROMPT.lines() {
                lines.push(line(l.to_string(), Tone::Neutral));
            }
            lines.push(line(
                match g.roots {
                    Chip::Pass => "Root row appeared: yes".to_string(),
                    Chip::Fail => {
                        "Root row appeared: not yet (checked every few seconds)".to_string()
                    }
                    _ => "Root row appeared: waiting".to_string(),
                },
                if g.roots == Chip::Pass {
                    Tone::Good
                } else {
                    Tone::Neutral
                },
            ));
            table = vec![
                ["".into(), "without the hook".into(), "with the hook".into()],
                [
                    "root row".into(),
                    "after the first push of the branch; cloud_active / quiet / stale".into(),
                    "same, plus busy / idle / done".into(),
                ],
                [
                    "children".into(),
                    "same branch (inferred)".into(),
                    "true children".into(),
                ],
                [
                    "subagents".into(),
                    "not shown".into(),
                    "Explore / Plan".into(),
                ],
            ];
            keys.push(("n", "Open new session".into()));
            keys.push(("c", "copy prompt".into()));
            keys.push(("r", "recheck".into()));
        }
        StepId::Hook => {
            summary = if g.hook_skipped {
                "skipped".into()
            } else {
                match g.hook {
                    Chip::Pass => format!("{} status branch(es) found", g.hook_ids),
                    Chip::Fail => "no status branch found".into(),
                    Chip::Checking => "listing claude/neil-status/*".into(),
                    _ => format!("status_ref {}", if g.cfg.status_ref { "on" } else { "off" }),
                }
            };
            lines.push(line(
                format!(
                    "status_ref in your config: {}",
                    if g.cfg.status_ref { "on" } else { "off" }
                ),
                Tone::Neutral,
            ));
            lines.push(line(
                format!("Paste the setup script at: {PASTE_WHERE}"),
                Tone::Neutral,
            ));
            lines.push(line(
                "Then start a new cloud session. The hook writes claude/neil-status/<id>; Neil reads it and removes it when the session is done.",
                Tone::Neutral,
            ));
            if g.hook_skipped {
                lines.push(line("Skipped. Press s to bring it back.", Tone::Neutral));
            } else {
                match g.hook {
                    Chip::Pass => lines.push(line(
                        "A status branch exists: the hook ran in a cloud session.",
                        Tone::Good,
                    )),
                    Chip::Fail => lines.push(line(
                        match &g.hook_err {
                            Some(e) => format!("Could not list the branches: {e}"),
                            None => "No claude/neil-status/* branch yet: the hook is not installed, or no session started since. Neil removes the branch when a session ends, so none can also mean all are done.".into(),
                        },
                        Tone::Warn,
                    )),
                    Chip::Pending => lines.push(line("Waits for a repository from step 3.", Tone::Neutral)),
                    _ => {}
                }
            }
            keys.push((
                "t",
                format!("status_ref {}", if g.cfg.status_ref { "off" } else { "on" }),
            ));
            keys.push(("c", "copy setup script".into()));
            keys.push(("r", "check".into()));
            keys.push((
                "s",
                if g.hook_skipped {
                    "unskip".into()
                } else {
                    "skip".into()
                },
            ));
            if g.can_undo {
                keys.push(("u", format!("undo ({UNDO_SECS} s)")));
            }
        }
        StepId::Trouble => {
            summary = match g.highlight() {
                Some(_) => "one line below matches your results".into(),
                None => "nothing to fix so far".into(),
            };
            let hl = g.highlight();
            trouble = TROUBLE
                .iter()
                .enumerate()
                .map(|(j, t)| ((*t).to_string(), hl == Some(j)))
                .collect();
        }
    }
    let mut summary = summary;
    if let Some(v) = g.verdict(id) {
        if v.chip == Chip::Fail
            && !g.hook_skipped
            && let Some(l) = v.lines.first()
        {
            summary = short(&l.detail);
        }
        let mut shown: Vec<LineView> = vec![];
        let (bad, ok): (Vec<_>, Vec<_>) = v.lines.iter().partition(|l| l.sev >= Sev::Warn);
        // Failing lines with their fix; when all is well, a few lines of what was checked.
        let take: Vec<&DoctorLine> = if bad.is_empty() {
            ok.into_iter().take(3).collect()
        } else {
            bad
        };
        for l in take {
            let tone = match l.sev {
                Sev::Fail => Tone::Warn,
                Sev::Warn => Tone::Attention,
                _ => Tone::Good,
            };
            shown.push(line(l.detail.clone(), tone));
            if let Some(f) = &l.fix {
                shown.push(line(format!("fix: {f}"), tone));
            }
        }
        shown.append(&mut lines);
        lines = shown;
    }
    StepView {
        id,
        n: i + 1,
        title: id.title(),
        chip,
        summary,
        selected: i == g.cursor,
        lines,
        keys,
        table,
        trouble,
    }
}

/// Fixture for the demo and the screenshots: some steps pass, one fails.
pub fn demo_state(kind: DemoKind) -> CloudGuide {
    let (mut g, _) = CloudGuide::open();
    g.auth = Chip::Pass;
    g.login = Some("octo-demo".into());
    g.repo_scope = Some(true);
    g.cfg = ConfigFacts {
        has_source: true,
        status_ref: false,
        repos: vec![],
    };
    g.cfg_chip = Chip::Pass;
    g.found = vec![
        Found {
            repo: "octo-demo/neil".into(),
            branches: 2,
            private: Some(false),
        },
        Found {
            repo: "octo-demo/payments".into(),
            branches: 1,
            private: Some(true),
        },
    ];
    g.events = Chip::Pass;
    g.roots = Chip::Pass;
    g.roots_seen = 1;
    match kind {
        DemoKind::Top => g.doctor = Some(demo_doctor(None)),
        DemoKind::Failing => {
            g.doctor = Some(demo_doctor(Some((
                "cloud.activity",
                "acme/api: no own claude/* push in the last month",
                "start a cloud session on this repository (step 4), then recheck",
            ))));
            g.cursor = 2;
            g.found.clear();
            g.events = Chip::Fail;
            g.roots = Chip::Fail;
            g.roots_seen = 0;
        }
        DemoKind::Hook => {
            g.cursor = 4;
            g.hook = Chip::Fail;
            g.doctor = Some(demo_doctor(Some((
                "cloud.status_ref",
                "octo-demo/neil: no status ref although there are recent own branches",
                "the hook is not installed in the cloud environment: `neil sessions cloud-hook --setup-script`",
            ))));
        }
    }
    g
}

/// Doctor lines for the fixtures: all fine, except `bad` (id, detail, fix) as a failure.
fn demo_doctor(bad: Option<(&str, &str, &str)>) -> Vec<DoctorLine> {
    let ok = |id: &str, d: &str| DoctorLine {
        id: id.into(),
        sev: Sev::Ok,
        detail: d.into(),
        fix: None,
    };
    let mut v = vec![
        ok("cloud.gh", "gh is logged in as octo-demo"),
        ok("cloud.scopes", "token scopes: gist, read:org, repo"),
        ok(
            "cloud.events",
            "octo-demo/neil: 2 claude/* pushes in your feed",
        ),
        ok("cloud.activity", "octo-demo/neil: 2 own claude/* branches"),
    ];
    if let Some((id, d, f)) = bad {
        v.retain(|l| l.id != id);
        v.push(DoctorLine {
            id: id.into(),
            sev: Sev::Warn,
            detail: d.into(),
            fix: Some(f.into()),
        });
    }
    v
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DemoKind {
    Top,
    Failing,
    Hook,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &str) -> GuideEvent {
        GuideEvent::Key(KeyChord::plain(s))
    }

    fn raw(scopes: Option<&str>) -> String {
        match scopes {
            Some(s) => {
                format!("HTTP/2.0 200 OK\r\nX-OAuth-Scopes: {s}\r\n\r\n{{\"login\":\"octo\"}}")
            }
            None => "HTTP/2.0 200 OK\r\n\r\n{\"login\":\"octo\"}".into(),
        }
    }

    fn passing() -> CloudGuide {
        let (mut g, _) = CloudGuide::open();
        reduce(&mut g, GuideEvent::Auth(Ok(raw(Some("gist, repo")))));
        reduce(
            &mut g,
            GuideEvent::Config(Ok(ConfigFacts {
                has_source: true,
                ..ConfigFacts::default()
            })),
        );
        g
    }

    const EVENTS: &str = r#"[
      {"type":"PushEvent","public":false,"repo":{"name":"me/priv"},"payload":{"ref":"refs/heads/claude/a"}},
      {"type":"PushEvent","public":false,"repo":{"name":"me/priv"},"payload":{"ref":"refs/heads/claude/b"}},
      {"type":"CreateEvent","public":true,"repo":{"name":"me/pub"},"payload":{"ref":"claude/c","ref_type":"branch"}},
      {"type":"PushEvent","repo":{"name":"me/main"},"payload":{"ref":"refs/heads/main"}}]"#;

    #[test]
    fn open_starts_auth_and_config_and_gates_the_rest() {
        let (g, cmds) = CloudGuide::open();
        assert_eq!(
            cmds,
            [GuideCmd::RunAuth, GuideCmd::RunConfig, GuideCmd::RunDoctor]
        );
        assert_eq!(g.events, Chip::Pending);
        assert_eq!(g.roots, Chip::Pending);
        assert_eq!(g.hook, Chip::Pending);
        assert_eq!(g.step(), StepId::Prereqs);
        assert_eq!(StepId::ALL.len(), 6);
    }

    #[test]
    fn auth_pass_starts_the_events_check() {
        let (mut g, _) = CloudGuide::open();
        let cmds = reduce(&mut g, GuideEvent::Auth(Ok(raw(Some("repo")))));
        assert_eq!(g.auth, Chip::Pass);
        assert_eq!(
            cmds,
            [GuideCmd::RunEvents {
                login: "octo".into()
            }]
        );
        assert_eq!(g.events, Chip::Checking);
    }

    #[test]
    fn auth_without_repo_scope_fails_but_still_looks_at_the_feed() {
        let (mut g, _) = CloudGuide::open();
        let cmds = reduce(&mut g, GuideEvent::Auth(Ok(raw(Some("gist")))));
        assert_eq!(g.auth, Chip::Fail);
        assert_eq!(g.repo_scope, Some(false));
        assert_eq!(cmds.len(), 1);
        let v = view(&g);
        let s = &v.steps[0];
        assert!(
            s.lines
                .iter()
                .any(|l| l.text.contains("gh auth refresh -s repo"))
        );
        assert_eq!(login_command(&g), "gh auth refresh -s repo");
    }

    #[test]
    fn auth_unknown_scope_passes_with_a_note() {
        let (mut g, _) = CloudGuide::open();
        reduce(&mut g, GuideEvent::Auth(Ok(raw(None))));
        assert_eq!(g.auth, Chip::Pass);
        assert_eq!(g.repo_scope, None);
        let v = view(&g);
        assert!(
            v.steps[0]
                .lines
                .iter()
                .any(|l| l.text.contains("not shown"))
        );
    }

    #[test]
    fn auth_failure_blocks_the_events_step() {
        let (mut g, _) = CloudGuide::open();
        let cmds = reduce(
            &mut g,
            GuideEvent::Auth(Err("gh: not logged in\nmore".into())),
        );
        assert!(cmds.is_empty());
        assert_eq!((g.auth, g.events), (Chip::Fail, Chip::Pending));
        assert_eq!(g.auth_err.as_deref(), Some("gh: not logged in"));
        let v = view(&g);
        assert!(
            v.steps[0]
                .lines
                .iter()
                .any(|l| l.text.contains("gh auth login -s repo"))
        );
        // and recheck of the gated step does nothing
        g.cursor = 2;
        assert_eq!(reduce(&mut g, k("r")), [GuideCmd::RunDoctor]);
    }

    #[test]
    fn no_secret_in_state() {
        let (mut g, _) = CloudGuide::open();
        let secret = "ghp_TOPSECRET123";
        let r = format!(
            "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: repo\r\nAuthorization: token {secret}\r\n\r\n{{\"login\":\"octo\",\"token\":\"{secret}\"}}"
        );
        reduce(&mut g, GuideEvent::Auth(Ok(r)));
        reduce(
            &mut g,
            GuideEvent::Events(Ok(EVENTS.replace("me/main", secret))),
        );
        let dump = format!("{g:?} {:?}", view(&g));
        assert!(!dump.contains(secret));
        assert_eq!(g.login.as_deref(), Some("octo"));
    }

    #[test]
    fn events_map_to_repos_with_private_marks() {
        let mut g = passing();
        let cmds = reduce(&mut g, GuideEvent::Events(Ok(EVENTS.into())));
        assert_eq!(g.events, Chip::Pass);
        assert_eq!(
            g.found,
            [
                Found {
                    repo: "me/priv".into(),
                    branches: 2,
                    private: Some(true)
                },
                Found {
                    repo: "me/pub".into(),
                    branches: 1,
                    private: Some(false)
                },
            ]
        );
        assert!(cmds.contains(&GuideCmd::CheckRows));
        assert!(cmds.contains(&GuideCmd::RunRefs {
            repos: vec!["me/priv".into(), "me/pub".into()]
        }));
        let v = view(&g);
        let t: Vec<_> = v.steps[2].lines.iter().map(|l| l.text.clone()).collect();
        assert!(t[0].contains("me/priv") && t[0].contains("private"));
        assert!(t[1].contains("public"));
    }

    #[test]
    fn events_empty_fails_with_an_explanation() {
        let mut g = passing();
        reduce(&mut g, GuideEvent::Events(Ok("[]".into())));
        assert_eq!(g.events, Chip::Fail);
        let v = view(&g);
        assert!(
            v.steps[2]
                .lines
                .iter()
                .any(|l| l.text.contains("run step 4") && l.text.contains("`repos`"))
        );
        assert_eq!(g.highlight(), Some(2));
    }

    #[test]
    fn unknown_visibility_is_shown_as_unknown() {
        let mut g = passing();
        let j = r#"[{"type":"PushEvent","repo":{"name":"me/x"},"payload":{"ref":"refs/heads/claude/a"}}]"#;
        reduce(&mut g, GuideEvent::Events(Ok(j.into())));
        assert_eq!(g.found[0].private, None);
        assert!(
            view(&g).steps[2].lines[0]
                .text
                .contains("visibility unknown")
        );
    }

    #[test]
    fn config_maps_to_pass_or_fail() {
        let (mut g, _) = CloudGuide::open();
        reduce(&mut g, GuideEvent::Config(Ok(ConfigFacts::default())));
        assert_eq!(g.cfg_chip, Chip::Fail);
        reduce(
            &mut g,
            GuideEvent::Config(Ok(ConfigFacts {
                has_source: true,
                status_ref: true,
                repos: vec![],
            })),
        );
        assert_eq!(g.cfg_chip, Chip::Pass);
        assert!(
            view(&g).steps[1]
                .lines
                .iter()
                .any(|l| l.text == "status_ref: on")
        );
    }

    #[test]
    fn add_it_is_offered_only_without_the_source_and_writes_a_valid_block() {
        let (mut g, _) = CloudGuide::open();
        reduce(&mut g, GuideEvent::Config(Ok(ConfigFacts::default())));
        g.cursor = 1;
        assert!(view(&g).steps[1].keys.iter().any(|(k, _)| *k == "a"));
        assert_eq!(reduce(&mut g, k("a")), [GuideCmd::AddSource]);
        // the block the shell writes loads and validates
        let text = neil_core::onboard::cloud_source::add(None)
            .unwrap()
            .unwrap();
        let cfg = neil_core::config::load_str(&text).unwrap();
        assert!(
            cfg.source
                .iter()
                .any(|s| s.kind == "cloud_discovery" && s.id == "cloud" && s.every_secs == 60)
        );
        // idempotent: a second add is a no-op in the writer and in the guide
        assert_eq!(
            neil_core::onboard::cloud_source::add(Some(&text)).unwrap(),
            None
        );
        reduce(
            &mut g,
            GuideEvent::Written {
                what: Write::AddSource,
                res: Ok("ok".into()),
                seq: 1,
            },
        );
        assert!(g.restart_needed && g.can_undo);
        assert!(reduce(&mut g, k("a")).is_empty());
        assert!(g.notice.as_deref().unwrap().contains("already"));
        assert!(view(&g).restart_note);
    }

    #[test]
    fn undo_is_offered_for_one_write_and_expires() {
        let mut g = passing();
        reduce(
            &mut g,
            GuideEvent::Written {
                what: Write::AddSource,
                res: Ok(String::new()),
                seq: 1,
            },
        );
        assert_eq!(reduce(&mut g, k("u")), [GuideCmd::Undo]);
        reduce(
            &mut g,
            GuideEvent::Written {
                what: Write::StatusRef(true),
                res: Ok(String::new()),
                seq: 2,
            },
        );
        // the first write's timer fires: the second write keeps its undo
        reduce(&mut g, GuideEvent::UndoExpired(1));
        assert!(g.can_undo);
        reduce(&mut g, GuideEvent::UndoExpired(2));
        assert!(!g.can_undo);
        assert!(reduce(&mut g, k("u")).is_empty());
        let mut h = passing();
        h.can_undo = true;
        let cmds = reduce(&mut h, GuideEvent::Undone(Ok("undone".into())));
        assert_eq!(cmds, [GuideCmd::RunConfig]);
        assert!(!h.restart_needed && !h.can_undo);
    }

    #[test]
    fn failed_write_says_why_and_changes_nothing() {
        let mut g = passing();
        reduce(
            &mut g,
            GuideEvent::Written {
                what: Write::AddSource,
                res: Err("file changed".into()),
                seq: 1,
            },
        );
        assert!(!g.restart_needed && !g.can_undo);
        assert!(g.notice.as_deref().unwrap().contains("file changed"));
    }

    #[test]
    fn status_ref_toggle_needs_the_source_then_flips() {
        let (mut g, _) = CloudGuide::open();
        g.cursor = 4;
        assert!(reduce(&mut g, k("t")).is_empty());
        assert!(g.notice.as_deref().unwrap().contains("step 2"));
        g.cfg.has_source = true;
        assert_eq!(reduce(&mut g, k("t")), [GuideCmd::SetStatusRef(true)]);
        g.cfg.status_ref = true;
        assert_eq!(reduce(&mut g, k("t")), [GuideCmd::SetStatusRef(false)]);
        // the writer side toggles the same way
        let t = neil_core::onboard::cloud_source::add(None)
            .unwrap()
            .unwrap();
        let on = neil_core::onboard::cloud_source::set_status_ref(&t, true)
            .unwrap()
            .unwrap();
        assert!(neil_core::config::load_str(&on).unwrap().source[0].status_ref);
    }

    #[test]
    fn hook_check_maps_status_branches() {
        let mut g = passing();
        g.found = vec![Found {
            repo: "me/a".into(),
            branches: 1,
            private: None,
        }];
        let with = r#"[{"ref":"refs/heads/claude/neil-status/cse_1","object":{"sha":"a"}},{"ref":"refs/heads/claude/x","object":{"sha":"b"}}]"#;
        reduce(
            &mut g,
            GuideEvent::Refs(vec![("me/a".into(), Ok(with.into()))]),
        );
        assert_eq!((g.hook, g.hook_ids), (Chip::Pass, 1));
        reduce(
            &mut g,
            GuideEvent::Refs(vec![("me/a".into(), Ok("[]".into()))]),
        );
        assert_eq!(g.hook, Chip::Fail);
        reduce(
            &mut g,
            GuideEvent::Refs(vec![("me/a".into(), Err("HTTP 404".into()))]),
        );
        assert_eq!(g.hook, Chip::Fail);
        assert_eq!(g.hook_err.as_deref(), Some("HTTP 404"));
    }

    #[test]
    fn hook_step_is_skippable_and_gated_on_a_repository() {
        let (mut g, _) = CloudGuide::open();
        g.cursor = 4;
        assert_eq!(reduce(&mut g, k("r")), [GuideCmd::RunDoctor]);
        assert_eq!(g.hook, Chip::Pending);
        reduce(&mut g, k("s"));
        assert_eq!(g.chip(StepId::Hook), Some(Chip::Skipped));
        reduce(&mut g, k("s"));
        assert_eq!(g.chip(StepId::Hook), Some(Chip::Pending));
        g.cfg.repos = vec!["me/cfg".into()];
        assert_eq!(
            reduce(&mut g, k("r")),
            [
                GuideCmd::RunRefs {
                    repos: vec!["me/cfg".into()]
                },
                GuideCmd::RunDoctor
            ]
        );
    }

    #[test]
    fn root_row_check_matches_found_repos() {
        let mut g = passing();
        reduce(&mut g, GuideEvent::Events(Ok(EVENTS.into())));
        let row = |r: &str| RootRow {
            repo: r.into(),
            state: "discovered".into(),
        };
        reduce(&mut g, GuideEvent::Rows(vec![row("other/repo")]));
        assert_eq!(g.roots, Chip::Fail);
        reduce(&mut g, GuideEvent::Rows(vec![row("ME/PRIV")]));
        assert_eq!(g.roots, Chip::Pass);
    }

    #[test]
    fn prompt_is_copied_and_prefilled_exactly() {
        let mut g = passing();
        g.cursor = 3;
        assert_eq!(reduce(&mut g, k("c")), [GuideCmd::Copy(PROMPT.to_string())]);
        assert_eq!(
            reduce(&mut g, k("n")),
            [GuideCmd::NewSession(PROMPT.to_string())]
        );
        assert_eq!(
            reduce(&mut g, k("enter")),
            [GuideCmd::NewSession(PROMPT.to_string())]
        );
        assert!(
            PROMPT.starts_with(
                "Small test task, keep it short and cheap.\n1. Use an Explore subagent"
            )
        );
        assert!(PROMPT.ends_with("make a final commit \"final: all green\", push."));
        assert_eq!(PROMPT.lines().count(), 5);
    }

    #[test]
    fn hook_step_copies_the_setup_script() {
        let mut g = passing();
        g.cursor = 4;
        assert_eq!(
            reduce(&mut g, k("c")),
            [GuideCmd::Copy(neil_core::cloud_hook::setup_script())]
        );
        assert!(
            view(&g).steps[4]
                .lines
                .iter()
                .any(|l| l.text.contains(PASTE_WHERE))
        );
    }

    #[test]
    fn keys_move_close_and_recheck() {
        let (mut g, _) = CloudGuide::open();
        reduce(&mut g, k("down"));
        reduce(&mut g, k("j"));
        assert_eq!(g.step(), StepId::Events);
        reduce(&mut g, k("up"));
        reduce(&mut g, k("k"));
        reduce(&mut g, k("k"));
        assert_eq!(g.cursor, 0);
        for _ in 0..20 {
            reduce(&mut g, k("j"));
        }
        assert_eq!(g.step(), StepId::Trouble);
        g.cursor = 0;
        assert_eq!(
            reduce(&mut g, k("r")),
            [GuideCmd::RunAuth, GuideCmd::RunDoctor]
        );
        assert_eq!(
            reduce(&mut g, k("enter")),
            [GuideCmd::RunAuth, GuideCmd::RunDoctor]
        );
        let mut ctrl = KeyChord::plain("r");
        ctrl.ctrl = true;
        assert!(reduce(&mut g, GuideEvent::Key(ctrl)).is_empty());
        assert_eq!(reduce(&mut g, k("esc")), [GuideCmd::Close]);
        assert!(g.closed);
    }

    #[test]
    fn step_one_copies_the_login_command() {
        let (mut g, _) = CloudGuide::open();
        assert_eq!(
            reduce(&mut g, k("c")),
            [GuideCmd::Copy("gh auth login -s repo".into())]
        );
        g.cursor = 1;
        assert!(reduce(&mut g, k("c")).is_empty());
    }

    #[test]
    fn troubleshooting_highlights_the_matching_line() {
        let (mut g, _) = CloudGuide::open();
        assert_eq!(g.highlight(), None);
        g.auth = Chip::Fail;
        assert_eq!(g.highlight(), Some(0));
        g.auth = Chip::Pass;
        g.cfg_chip = Chip::Fail;
        assert_eq!(g.highlight(), Some(1));
        g.cfg_chip = Chip::Pass;
        g.events = Chip::Fail;
        assert_eq!(g.highlight(), Some(2));
        g.events = Chip::Pass;
        g.roots = Chip::Fail;
        assert_eq!(g.highlight(), Some(3));
        g.roots = Chip::Pass;
        g.hook = Chip::Fail;
        assert_eq!(g.highlight(), Some(4));
        g.hook_skipped = true;
        assert_eq!(g.highlight(), None);
        g.hook_skipped = false;
        g.cursor = 5;
        let v = view(&g);
        let marked: Vec<_> = v.steps[5].trouble.iter().map(|t| t.1).collect();
        assert_eq!(marked, [false, false, false, false, true]);
    }

    #[test]
    fn view_marks_the_cursor_and_lists_keys_as_buttons() {
        let mut g = passing();
        g.cursor = 3;
        let v = view(&g);
        assert_eq!(v.steps.iter().filter(|s| s.selected).count(), 1);
        assert!(v.steps[3].selected);
        let keys: Vec<_> = v.steps[3].keys.iter().map(|(k, _)| *k).collect();
        assert_eq!(keys, ["n", "c", "r"]);
        assert_eq!(v.steps[3].table.len(), 4);
        assert!(v.hints.iter().any(|h| h.keys == "Esc"));
        assert!(v.steps[5].chip.is_none());
    }

    #[test]
    fn demo_states_have_a_failing_step() {
        let top = demo_state(DemoKind::Top);
        assert_eq!(top.auth, Chip::Pass);
        let f = demo_state(DemoKind::Failing);
        assert_eq!(f.events, Chip::Fail);
        assert_eq!(f.step(), StepId::Events);
        assert_eq!(demo_state(DemoKind::Hook).step(), StepId::Hook);
    }

    fn dl(id: &str, sev: Sev, fix: Option<&str>) -> DoctorLine {
        DoctorLine {
            id: id.into(),
            sev,
            detail: format!("{id} detail"),
            fix: fix.map(Into::into),
        }
    }

    #[test]
    fn verdict_worst_status_wins_per_step() {
        let ls = vec![
            dl("cloud.gh", Sev::Ok, None),
            dl("cloud.scopes", Sev::Fail, Some("gh auth refresh -s repo")),
            dl("cloud.activity", Sev::Ok, None),
            dl("cloud.refs", Sev::Warn, Some("wait")),
            dl("cloud.status_ref", Sev::Skip, None),
        ];
        let p = verdict(&ls, StepId::Prereqs).unwrap();
        assert_eq!((p.chip, p.worst), (Chip::Fail, Sev::Fail));
        assert_eq!(p.lines[0].id, "cloud.scopes");
        let e = verdict(&ls, StepId::Events).unwrap();
        assert_eq!((e.chip, e.worst), (Chip::Fail, Sev::Warn));
        // Only skipped lines, or none: the guide's own logic decides.
        assert!(verdict(&ls, StepId::Hook).is_none());
        assert!(verdict(&ls, StepId::Enable).is_none());
        assert!(verdict(&ls, StepId::TryIt).is_none());
        let ok = [
            dl("cloud.gh", Sev::Ok, None),
            dl("cloud.scopes", Sev::Skip, None),
        ];
        assert_eq!(verdict(&ok, StepId::Prereqs).unwrap().chip, Chip::Pass);
    }

    #[test]
    fn doctor_decides_chip_detail_and_fix() {
        let (mut g, cmds) = CloudGuide::open();
        assert!(cmds.contains(&GuideCmd::RunDoctor));
        g.auth = Chip::Pass;
        reduce(
            &mut g,
            GuideEvent::Doctor(Ok(vec![
                dl("cloud.gh", Sev::Ok, None),
                dl("cloud.scopes", Sev::Fail, Some("gh auth refresh -s repo")),
            ])),
        );
        assert_eq!(g.chip(StepId::Prereqs), Some(Chip::Fail));
        g.cursor = 0;
        let v = view(&g);
        let t: Vec<String> = v.steps[0].lines.iter().map(|l| l.text.clone()).collect();
        assert_eq!(t[0], "cloud.scopes detail");
        assert_eq!(t[1], "fix: gh auth refresh -s repo");
        assert_eq!(g.highlight(), Some(0));
        // A recheck drops the old answer and asks again.
        let cmds = g.recheck(StepId::Prereqs);
        assert!(cmds.contains(&GuideCmd::RunDoctor) && g.doctor.is_none());
        // The doctor failing to run leaves the guide's own result.
        reduce(&mut g, GuideEvent::Doctor(Err("boom".into())));
        assert_eq!(g.chip(StepId::Prereqs), Some(Chip::Checking));
        assert_eq!(g.doctor_err.as_deref(), Some("boom"));
    }
}
