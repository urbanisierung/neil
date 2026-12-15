//! Profile… (`Shift+P`, stage-spec §9.7, §12.1; PLAN task 9.5): a list of the profiles;
//! `Up` `Down` · `Enter` choose · `Esc`. View-model and keys; nothing here has an outside
//! effect, so the dialog is on the view-only list of §14.1.
//!
//! The list is [`Layer::Profile`]. It opens with no row chosen. `Up` and `Down` choose
//! ([`move_row`]); `Enter` acts only on a chosen row and only when the event before was
//! `Up` or `Down` (`Press::dot_armed`, the rule of the `.` list and the menu): then the
//! profile filter of the queue is set ([`choose`]) and the list closes. `Esc` closes it
//! and changes nothing. The keys are those of `Scope::DotList`; the row state is the `.`
//! list's (`StageVm::dot_row`, `StageVm::dot_armed`), as only one of the two is open.
//!
//! `Ctrl+Shift+P` ([`filters_off`]) puts every filter of the queue off: the profile
//! filter and `here`. It works in a field too (the § mark of §12.1). The lens filters
//! (§9.4) are phase 10 and clear with it when they exist.
//!
//! Readings:
//! - **Rows**: the first row is "All profiles" (no profile filter); then every configured
//!   profile in config order (`UiState::profiles`), then a profile that has queue items but
//!   is no longer configured. The row of the filter now in force is `current`.
//! - **Choosing is a view change**: the only command is `Cmd::Refresh`, the same as the
//!   `here` filter, because the board must be ranked again over the new population (I7).
//! - **No false all-clear** (I17): a filter that hides items never reads as "all clear":
//!   `clear::clear_vm` reads `st.stage.profile` and `here_only`, which this module sets.
//! - **Classic** does not use this: its profile picker is `profiles.rs`.
use super::Layer;
use crate::{Cmd, UiState};

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileRow {
    /// The profile name; `None` is the row "All profiles" (no filter).
    pub name: Option<String>,
    /// What the row says.
    pub label: String,
    /// Queue items of the profile, without a filter (`None` for "All profiles": the total).
    pub items: usize,
    /// This row is the filter in force.
    pub current: bool,
}

/// The rows of the list, from the state as it is now.
pub fn rows(st: &UiState) -> Vec<ProfileRow> {
    let q = &st.stage.queue;
    let count = |p: &str| (q.by_profile.iter().find(|(n, _)| n == p)).map_or(0, |(_, n)| *n);
    let mut out = vec![ProfileRow {
        name: None,
        label: "All profiles".into(),
        items: q.by_profile.iter().map(|(_, n)| n).sum(),
        current: st.stage.profile.is_none(),
    }];
    let mut names: Vec<(String, String)> = (st.profiles.iter())
        .map(|p| (p.name.clone(), p.label.clone()))
        .collect();
    for (n, _) in &q.by_profile {
        if !names.iter().any(|(m, _)| m == n) {
            names.push((n.clone(), n.clone()));
        }
    }
    out.extend(names.into_iter().map(|(name, label)| ProfileRow {
        items: count(&name),
        current: st.stage.profile.as_deref() == Some(name.as_str()),
        name: Some(name),
        label,
    }));
    out
}

/// `Shift+P` and the menu's "profile…": opens the list with no row chosen.
pub(super) fn open(st: &mut UiState) {
    let vm = &mut st.stage_vm;
    vm.layer = Some(Layer::Profile);
    vm.dot_row = None;
    vm.dot_armed = false;
}

/// `Up` (`-1`) and `Down` (`1`): the first move chooses the first row (`Down`) or the
/// last (`Up`); a move at an end stays there. `Enter` may act next.
pub(super) fn move_row(st: &mut UiState, by: isize) {
    let n = rows(st).len();
    let vm = &mut st.stage_vm;
    let at = match vm.dot_row {
        None if by < 0 => n - 1,
        None => 0,
        Some(i) => i.saturating_add_signed(by).min(n - 1),
    };
    vm.dot_row = Some(at);
    vm.dot_armed = true;
}

/// `Enter`: with a row chosen and `armed` the profile filter is set and the list closes.
/// Else the key is dropped.
pub(super) fn choose(st: &mut UiState, armed: bool) -> Vec<Cmd> {
    let row = st
        .stage_vm
        .dot_row
        .and_then(|i| rows(st).into_iter().nth(i));
    let (true, Some(row)) = (armed, row) else {
        return vec![];
    };
    st.stage_vm.layer = None;
    st.stage_vm.dot_row = None;
    if st.stage.profile == row.name {
        return vec![];
    }
    st.stage.profile = row.name;
    vec![Cmd::Refresh]
}

/// `Ctrl+Shift+P`: every filter off. Returns the command that ranks the board again, or
/// none when no filter was on.
pub(super) fn filters_off(st: &mut UiState) -> Vec<Cmd> {
    let on = st.stage.profile.is_some() || st.stage.here_only;
    // The filter of every lens is off too (§5: the filter chips of the Line); it narrows
    // the rows only, so it needs no new board read.
    super::lens::filters_off(st);
    st.stage.filters_off();
    if on { vec![Cmd::Refresh] } else { vec![] }
}
