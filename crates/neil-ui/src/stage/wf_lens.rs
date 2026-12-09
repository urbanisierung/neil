//! The Workflows lens (stage-spec §9.5, §12.4; PLAN task 15.1): the keys of the lens
//! mapped to the reducer of `views::workflows`. Like the hub lenses ([`super::hub_lens`])
//! the lens has no rows of the stage's own: the body is `views::workflows::screen`, drawn
//! by the one `ViewScreen`, and the selection is the list of the level in focus.
//!
//! Keys: row keys and `PgUp` `PgDn` `Home` `End` move; `Enter` or `l` opens the row (the
//! runs of a workflow, the steps of a run); `Esc` or `h` goes back one level; `[` `]` page
//! the output of a step; `/` is the filter field of the lens (its text filters the
//! workflows, [`filtered`]); `r` asks the app to read the workflows again. No key writes,
//! runs or answers anything.
use super::{LensId, StageAction, act};
use crate::{
    Cmd, UiState,
    views::workflows::{Act, Out, reduce},
};

/// Whether the lens in focus is the Workflows lens.
pub fn in_focus(st: &UiState) -> bool {
    super::lens::lens_in_focus(st) == Some(LensId::Workflows)
}

/// The lens was opened (§9.1): the first workflow, the top level; the app reads the data.
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    if lens == LensId::Workflows {
        st.hub.workflows.opened();
    }
}

/// The filter of the lens changed: it narrows the workflows, the selection starts again.
pub(super) fn filtered(st: &mut UiState, lens: LensId) {
    if lens != LensId::Workflows {
        return;
    }
    let text = super::lens::state(st, lens).map_or_else(String::new, |s| s.filter.text.clone());
    st.hub.workflows.set_filter(&text);
}

/// `Esc` in the lens: one level up. Returns whether there was a level to leave.
pub(super) fn peel(st: &mut UiState) -> bool {
    if !in_focus(st) {
        return false;
    }
    let now = st.stage_clock;
    let d = st.hub.data.workflows.clone();
    reduce(&d, &mut st.hub.workflows, Act::Back, now) != Out::Bottom
}

/// A key of the Workflows lens (§12.4). `None`: not a key of the lens (a key of §12.1).
pub(super) fn key(st: &mut UiState, action: &'static StageAction) -> Option<Vec<Cmd>> {
    let is = |a: &StageAction| action == a;
    let a = if is(&act::ROW_DOWN) {
        Act::Down
    } else if is(&act::ROW_UP) {
        Act::Up
    } else if is(&act::ROW_HOME) {
        Act::Home
    } else if is(&act::ROW_END) {
        Act::End
    } else if is(&act::PAGE_DOWN) {
        Act::PageDown
    } else if is(&act::PAGE_UP) {
        Act::PageUp
    } else if is(&act::ROW_OPEN) || is(&act::UNFOLD) {
        Act::Open
    } else if is(&act::FOLD) {
        Act::Back
    } else if is(&act::GROUP_PREV) {
        Act::OutUp
    } else if is(&act::GROUP_NEXT) {
        Act::OutDown
    } else if is(&act::REFRESH) {
        Act::Reload
    } else if super::hub_lens::idle(action) || is(&act::LAYOUT) || is(&act::DISCARD) {
        return Some(vec![]);
    } else {
        return None;
    };
    let now = st.stage_clock;
    let d = st.hub.data.workflows.clone();
    if reduce(&d, &mut st.hub.workflows, a, now) == Out::Reload {
        st.hub.workflows.want_load = true;
    }
    Some(vec![])
}
