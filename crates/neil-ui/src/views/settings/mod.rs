//! Settings view (plan 3 §3.7). Placeholder of the view shell (S4): until S5 lands the
//! forms, the list reaches what exists already — the setup checklist, the integrations hub
//! (D19: both stay overlays, `enter` opens them) and the config file. S5 replaces `rows`,
//! the panes and `Data`, and adds its `Act` / `SPECS`.
use super::list::{self, Row};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::UiState;
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};

pub const VIEW: ViewId = ViewId::Settings;

/// This view's actions (D15), carried by `Action::Settings`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Placeholder so the enum is not empty; does nothing.
    Noop,
}

/// This view's action specs; the registry appends them to its table.
pub const SPECS: &[ActionSpec] = &[crate::action_spec!(
    Action::Settings(Act::Noop),
    "",
    "",
    &[],
    Scope::View(VIEW),
    false,
    None,
    None,
    Some("placeholder: the view has no actions of its own yet")
)];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
}

/// What the app loads for this view (`hub::settings::load`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {}

pub const MODES: usize = 1;

const SETUP: &str = "setup";
const INTEGRATIONS: &str = "integrations";
const CONFIG: &str = "config";

pub fn rows(ui: &UiState) -> Vec<Row> {
    let setup = match ui.setup.as_ref().map(crate::model::SetupInfo::left) {
        Some(0) => "complete".to_string(),
        Some(n) => format!("{n} open"),
        None => "the first-run checklist".into(),
    };
    let hub = match ui.integrations.as_ref().map(|h| h.need_you) {
        Some(0) | None => "GitHub, notifications, tools".to_string(),
        Some(n) => format!("{n} need you"),
    };
    vec![
        Row {
            detail: setup,
            ..Row::new(SETUP, "Get started")
        },
        Row {
            detail: hub,
            ..Row::new(INTEGRATIONS, "Integrations")
        },
        Row {
            detail: "open neil.toml in the editor".into(),
            ..Row::new(CONFIG, "Config file")
        },
    ]
}

pub fn reduce(ui: &mut UiState, a: &Action, _ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    if let Action::Settings(Act::Noop) = a {
        return Some(vec![]);
    }
    if matches!(a, Action::AnswerEnter | Action::Submit) {
        let rows = rows(ui);
        if let Some(r) = list::selected(&rows, &ui.hub.settings.list) {
            return Some(match r.key.as_str() {
                SETUP => vec![Cmd::OpenSetup(None)],
                INTEGRATIONS => vec![Cmd::OpenIntegrations(None)],
                _ => vec![Cmd::OpenConfigFile(None)],
            });
        }
    }
    super::list_reduce(ui, VIEW, &rows(ui), a, MODES)
}

pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.settings.list, c, typed)
}

pub fn title(_ui: &UiState) -> String {
    "Settings".into()
}

pub fn detail(ui: &UiState) -> Vec<String> {
    let mut v = vec![];
    if let Some(sm) = &ui.safe_mode {
        v.push(format!("Safe mode: {}", sm.first_line()));
    }
    v.push("Enter opens the selected entry.".into());
    v
}

pub fn inspector(_ui: &UiState) -> Vec<(String, String)> {
    vec![]
}

pub fn error(_ui: &UiState) -> Option<String> {
    None
}

pub fn empty(_ui: &UiState, _km: &Keymap) -> EmptyState {
    EmptyState {
        title: "Settings".into(),
        body: "Nothing to show.".into(),
        hints: vec![],
    }
}

pub fn footer(_ui: &UiState, km: &Keymap) -> Vec<Hint> {
    super::footer_with(km, super::list_hints(km, "open"))
}

/// `!`: something needs a look (safe mode, setup incomplete, an integration needs you).
/// S5 adds `●` for an unsaved draft and the pending restart.
pub fn badge(ui: &UiState) -> Option<String> {
    let setup = ui
        .setup
        .as_ref()
        .and_then(crate::model::SetupInfo::badge)
        .is_some();
    let hub = ui
        .integrations
        .as_ref()
        .and_then(crate::integrations::HubInfo::pill)
        .is_some();
    (ui.safe_mode.is_some() || setup || hub).then(|| "!".into())
}

pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    vec![]
}
