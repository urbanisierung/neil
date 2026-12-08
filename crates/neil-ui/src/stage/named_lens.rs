//! The Artifacts and Notices lenses (stage-spec §9.5, §12.4; PLAN task 15.2): the keys of
//! the lens mapped to the reducer of `views::named`. Like the Workflows lens
//! ([`super::wf_lens`]) they have no rows of the stage's own: the body is
//! `views::named::screen`, drawn by the one `ViewScreen`. Both are reached by name (the
//! menu), have no chord, and change nothing classic.
//!
//! Keys: row keys and `PgUp` `PgDn` `Home` `End` move; `Enter` is the quick look of an
//! artifact (else its page in the browser) or the session of a notice; `Esc` closes the
//! quick look, then leaves the lens; `/` is the filter field of the lens ([`filtered`]);
//! `v` cycles the kind of the artifacts; `r` asks the app to read the artifacts again.
//! No key writes, runs or answers anything (I1).
use super::{LensId, ObjectRef, StageAction, act};
use crate::{
    Cmd, UiState,
    views::named::{Act, Out, Which, mark_seen, reduce},
};

/// The lens as one of the two, if it is.
pub fn which(lens: LensId) -> Option<Which> {
    match lens {
        LensId::Artifacts => Some(Which::Artifacts),
        LensId::Notices => Some(Which::Notices),
        _ => None,
    }
}

/// The one of the two lenses in focus.
pub fn in_focus(st: &UiState) -> Option<Which> {
    super::lens::lens_in_focus(st).and_then(which)
}

/// The lens was opened (§9.1): the first row; the app reads the artifacts; the notices
/// count as seen, as in the classic trace.
pub(super) fn opened(st: &mut UiState, lens: LensId) {
    let Some(w) = which(lens) else { return };
    st.hub.named.opened(w);
    st.artifacts.quick = None;
    if w == Which::Notices {
        mark_seen(st);
    }
}

/// The filter of the lens changed: it narrows the rows, the selection starts again.
pub(super) fn filtered(st: &mut UiState, lens: LensId) {
    let Some(w) = which(lens) else { return };
    let text = super::lens::state(st, lens).map_or_else(String::new, |s| s.filter.text.clone());
    st.hub.named.set_filter(w, &text);
}

/// `Esc` in the lens: the quick look closes first. Returns whether there was one.
pub(super) fn peel(st: &mut UiState) -> bool {
    if in_focus(st) != Some(Which::Artifacts) || st.artifacts.quick.is_none() {
        return false;
    }
    reduce(st, Which::Artifacts, Act::Back);
    true
}

/// A key of the lens (§12.4). `None`: not a key of the lens (a key of §12.1).
pub(super) fn key(st: &mut UiState, w: Which, action: &'static StageAction) -> Option<Vec<Cmd>> {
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
    } else if is(&act::ROW_OPEN) {
        Act::Open
    } else if is(&act::LAYOUT) {
        Act::Kind
    } else if is(&act::REFRESH) {
        Act::Reload
    } else if super::hub_lens::idle(action) || is(&act::DISCARD) {
        return Some(vec![]);
    } else {
        return None;
    };
    Some(match reduce(st, w, a) {
        Out::Page(id) => crate::views::named::page_cmd(st, &id).into_iter().collect(),
        Out::Session(id) => {
            super::open(st, ObjectRef::Session(id));
            vec![]
        }
        Out::Done | Out::Bottom => vec![],
    })
}
