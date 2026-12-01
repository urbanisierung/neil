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
}

#[derive(Debug, Default)]
pub struct UiState {
    pub board: Board,
    pub selected: Option<SessionId>,
    pub filter: BoardFilter,
    pub mode: Mode,
    pub wizard: Option<WizardRun>,
    /// Text buffer while `Mode::Wizard`.
    pub input: String,
    pub toast: Option<String>,
}

pub struct Layout;
impl Layout {
    pub const LEFT_PX: u32 = 240;
    pub const RIGHT_PX: u32 = 280;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderBar {
    pub title: String,
    pub light: Light,
    pub state: String,
    pub repo: Option<String>,
    pub context_pct: Option<u8>,
    pub age: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrCard {
    pub number: u64,
    pub url: String,
    pub stage: String,
    pub light: Light,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspector {
    pub prs: Vec<PrCard>,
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
    }
}

pub fn inspector(s: &SessionView) -> Inspector {
    Inspector {
        prs: s
            .prs
            .iter()
            .map(|p| PrCard {
                number: p.number,
                url: format!("https://github.com/{}/pull/{}", p.repo, p.number),
                stage: p.stage.clone(),
                light: p.light,
            })
            .collect(),
    }
}
