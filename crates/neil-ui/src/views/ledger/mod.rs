//! Ledger view (plan 3 §3.5). Placeholder of the view shell (S4): S6 fills `Data`
//! (from `apps/neil-desktop/src/hub/ledger.rs`), `rows`, the panes and its own `Act` /
//! `SPECS`. Nothing outside this directory and `gui/views/ledger.rs` needs to change.
use super::list::{self, Row};
use crate::actions::{Cmd, ReduceCtx};
use crate::keymap::{Action, KeyChord, Keymap};
use crate::model::UiState;
use crate::registry::{ActionSpec, Scope, ViewId};
use crate::view::{EmptyState, Hint};

pub const VIEW: ViewId = ViewId::Ledger;

/// This view's actions (D15), carried by `Action::Ledger`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    /// Placeholder so the enum is not empty; does nothing.
    Noop,
}

/// This view's action specs; the registry appends them to its table. A chord here is in
/// `Scope::View(VIEW)` and may not shadow a global one.
pub const SPECS: &[ActionSpec] = &[crate::action_spec!(
    Action::Ledger(Act::Noop),
    "",
    "",
    &[],
    Scope::View(VIEW),
    false,
    None,
    None,
    Some("placeholder: the view has no actions of its own yet")
)];

/// What this view keeps for the life of the process.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct State {
    pub list: list::ListState,
}

/// What the app loads for this view (`hub::ledger::load`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Data {}

/// How many list modes `v` cycles through.
pub const MODES: usize = 1;

pub fn rows(_ui: &UiState) -> Vec<Row> {
    vec![]
}

/// `None`: not this view's action (the shell goes on with it).
pub fn reduce(ui: &mut UiState, a: &Action, _ctx: &ReduceCtx) -> Option<Vec<Cmd>> {
    match a {
        Action::Ledger(Act::Noop) => Some(vec![]),
        _ => super::list_reduce(ui, VIEW, &rows(ui), a, MODES),
    }
}

/// A key while a field of this view is in edit; `true` when the edit ended.
pub fn edit_key(ui: &mut UiState, c: &KeyChord, typed: Option<&str>) -> bool {
    list::edit_key(&mut ui.hub.ledger.list, c, typed)
}

pub fn title(_ui: &UiState) -> String {
    "Ledger".into()
}

pub fn detail(_ui: &UiState) -> Vec<String> {
    vec![]
}

pub fn inspector(_ui: &UiState) -> Vec<(String, String)> {
    vec![]
}

pub fn error(_ui: &UiState) -> Option<String> {
    None
}

pub fn empty(_ui: &UiState, km: &Keymap) -> EmptyState {
    EmptyState {
        title: "No usage".into(),
        body: "No usage recorded yet. Usage is read from local Claude transcripts after a session's first turn.".into(),
        hints: km
            .key_for(&Action::Refresh)
            .map(|keys| Hint {
                keys,
                label: "refresh".into(),
            })
            .into_iter()
            .collect(),
    }
}

pub fn footer(_ui: &UiState, km: &Keymap) -> Vec<Hint> {
    super::footer_with(km, super::list_hints(km, "open"))
}

pub fn badge(_ui: &UiState) -> Option<String> {
    None
}

/// Extra palette entries of this view (listed in every view).
pub fn palette(_ui: &UiState) -> Vec<(String, Action)> {
    vec![]
}
