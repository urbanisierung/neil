use crate::wizard::WizardRun;
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{Light, RepoSlug, SessionId};
use neil_runner::PtyGuard;
use std::collections::BTreeSet;

#[derive(Clone, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    LineInput {
        buf: String,
        guard: PtyGuard,
    },
    Wizard,
    /// Typing a fleet filter (`UiState::query`); the board narrows as you type.
    Filter,
    /// Command palette: `UiState::input` is the query, `UiState::choice` the highlighted hit.
    Palette,
    /// Editing the personal note of a session.
    Note {
        buf: String,
        id: SessionId,
    },
    /// A yes / no question before something that cannot be undone from here.
    Confirm(Confirm),
    /// Typing a snooze duration (`90m`, `2h`, `3d`) for a session.
    Snooze {
        buf: String,
        id: SessionId,
    },
    /// Notification trace: what Neil told you and when; `UiState::choice` is the row.
    Notices,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmKind {
    Archive,
    Terminate,
    /// Archive every marked session that has ended (`Confirm::ids`).
    ArchiveMany,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub kind: ConfirmKind,
    pub id: SessionId,
    /// Bulk confirm: every session the answer applies to (empty for a single one).
    pub ids: Vec<SessionId>,
}

/// One notification Neil sent (OS / Slack), for the in-app trace. No free text from the
/// terminal: only which session, through which bridge, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub session: SessionId,
    pub at: i64,
    pub bridge: String,
    pub reason: String,
}

/// A pull-request address that may be handed to the system browser. It can only be built
/// from a valid `owner/name` slug and a number, so the URL is always
/// `https://github.com/<owner>/<name>/pull/<n>` — never free text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrLink {
    repo: RepoSlug,
    number: u64,
}

impl PrLink {
    pub fn new(repo: &str, number: u64) -> Option<Self> {
        Some(Self {
            repo: repo.parse().ok()?,
            number: (number > 0).then_some(number)?,
        })
    }
    pub fn url(&self) -> String {
        format!("https://github.com/{}/pull/{}", self.repo, self.number)
    }
    pub fn label(&self) -> String {
        format!("{}#{}", self.repo, self.number)
    }
}

#[derive(Debug, Default)]
pub struct UiState {
    /// The board as shown (narrowed by `query`).
    pub board: Board,
    /// The board before the text filter; counts in the top bar come from here.
    pub all: Board,
    /// Fleet text filter (title / repo / state), case-insensitive.
    pub query: String,
    /// Highlighted wizard choice (index into the choices matching the input).
    pub choice: usize,
    pub selected: Option<SessionId>,
    pub filter: BoardFilter,
    pub mode: Mode,
    pub wizard: Option<WizardRun>,
    /// Text buffer while `Mode::Wizard`.
    pub input: String,
    pub toast: Option<Toast>,
    /// Keyboard help overlay.
    pub help: bool,
    /// Collapsed fleet groups (by group key).
    pub collapsed: BTreeSet<String>,
    /// Fleet order: by name (rows never move when a light changes) instead of by urgency.
    pub stable: bool,
    /// Sessions whose row just moved because their light changed (marked briefly).
    pub moved: Vec<SessionId>,
    /// What the open palette lists (taken when it opened; see `palette::snapshot`).
    pub palette: Vec<crate::palette::PaletteItem>,
    /// The selection was just moved by the app, not by you (the selected session left
    /// the board): answers are held back for a moment so a key cannot land on a session
    /// you were not looking at.
    pub jumped: bool,
    /// Inspector shows the rule trace ("why is it in this state?").
    pub why: bool,
    /// Sessions whose child sessions are folded away in the rail.
    pub folded: BTreeSet<SessionId>,
    /// Sessions marked for a bulk action (`Space`).
    pub marked: BTreeSet<SessionId>,
    /// Sessions that are archived (they sit in the "Archived" drawer of the rail).
    pub archived: BTreeSet<SessionId>,
    /// Rail scrolled by the wheel: index of the first row shown. `None` = the page that
    /// holds the selection. Any selection change returns to `None`.
    pub fleet_top: Option<usize>,
    /// Terminal scrolled back by this many lines (0 = live tail).
    pub term_back: usize,
    /// Light theme instead of dark.
    pub light_theme: bool,
    /// Notification trace as listed while it is open (newest first).
    pub notices: Vec<Notice>,
    /// Timestamp of the newest notification the trace has shown (bell badge counts newer).
    pub notices_seen: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    /// Confirmation of something that happened.
    Ok,
    /// Nothing happened, by design (not live, no prompt, ...).
    Warn,
    /// A command was refused or failed.
    Error,
}

/// Transient feedback line. Auto-dismisses; errors stay longest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub kind: ToastKind,
    pub text: String,
    pub ttl_ms: u32,
}

impl Toast {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Ok,
            text: text.into(),
            ttl_ms: 2500,
        }
    }
    pub fn warn(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Warn,
            text: text.into(),
            ttl_ms: 4000,
        }
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self {
            kind: ToastKind::Error,
            text: text.into(),
            ttl_ms: 8000,
        }
    }
    pub fn class(&self) -> &'static str {
        match self.kind {
            ToastKind::Ok => "ok",
            ToastKind::Warn => "warn",
            ToastKind::Error => "error",
        }
    }
}

/// Raw per-session data for the center pane and inspector (read-only DB / orchestrator reads).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SessionDetail {
    /// This process hosts the session's terminal (answers and lines are possible).
    pub live: bool,
    /// Oldest first.
    pub events: Vec<neil_core::Event>,
    pub prs: Vec<PrInfo>,
    pub now: i64,
    /// Why the session is in its state (rule engine explanation, newest transition last).
    pub why: Why,
}

/// The rule engine's explanation of a session, as plain data.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Why {
    /// `(from, to, rule, expr)` for every state change.
    pub trace: Vec<(String, String, String, String)>,
    /// `(rule, expr, outcome)` evaluated for the last event.
    pub considered: Vec<(String, String, Result<bool, String>)>,
    pub queues: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrInfo {
    pub repo: String,
    pub number: u64,
    pub stage: String,
    pub light: Light,
    pub problems: Vec<String>,
    pub updated_at: i64,
    /// From the last PR snapshot; `None` = not known.
    pub checks: Option<String>,
    pub approved: Option<bool>,
    pub review_requested: Option<bool>,
    pub auto_merge: Option<bool>,
    pub mergeable: Option<String>,
    pub draft: Option<bool>,
}

impl Default for PrInfo {
    fn default() -> Self {
        Self {
            repo: String::new(),
            number: 0,
            stage: String::new(),
            light: Light::Unknown,
            problems: vec![],
            updated_at: 0,
            checks: None,
            approved: None,
            review_requested: None,
            auto_merge: None,
            mergeable: None,
            draft: None,
        }
    }
}

/// Terminal snapshot: styled HTML for the pane, plain text for prompt extraction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TermSnap {
    pub html: String,
    /// Always the live screen (bottom), also while `html` shows scrollback.
    pub text: String,
    /// Lines the view is scrolled back, and how far it can go.
    pub back: usize,
    pub max_back: usize,
}

pub struct Layout;
impl Layout {
    pub const LEFT_PX: u32 = 280;
    pub const RIGHT_PX: u32 = 300;
    /// Default logical window size.
    pub const WINDOW: (u32, u32) = (1400, 900);
    /// Below this width the inspector is hidden (see `neil.css` media queries).
    pub const HIDE_RIGHT_BELOW_PX: u32 = 1100;
    /// Below this width only the fleet rail and terminal stack remain.
    pub const NARROW_BELOW_PX: u32 = 760;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderBar {
    pub title: String,
    pub light: Light,
    pub state: String,
    pub repo: Option<String>,
    pub context_pct: Option<u8>,
    pub age: String,
    pub status: String,
    pub needs_me: bool,
}

pub fn fmt_age(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs}s"),
        60..3600 => format!("{}m", secs / 60),
        3600..86400 => format!("{}h", secs / 3600),
        _ => format!("{}d", secs / 86400),
    }
}

pub fn header(s: &SessionView) -> HeaderBar {
    HeaderBar {
        title: s.title.clone(),
        light: s.facts.light,
        state: s.facts.state.clone(),
        repo: s.facts.repo.clone(),
        context_pct: s.facts.context_pct,
        age: fmt_age(s.facts.age_secs),
        status: s.facts.status.clone(),
        needs_me: s.facts.state == "needs_me",
    }
}
