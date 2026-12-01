use crate::wizard::WizardRun;
use neil_board::{Board, BoardFilter, SessionView};
use neil_core::{Light, SessionId};
use neil_runner::PtyGuard;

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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrInfo {
    pub repo: String,
    pub number: u64,
    pub stage: String,
    pub light: Light,
    pub problems: Vec<String>,
    pub updated_at: i64,
}

/// Terminal snapshot: styled HTML for the pane, plain text for prompt extraction.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TermSnap {
    pub html: String,
    pub text: String,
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
