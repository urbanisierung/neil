//! The scrollback and the history search of the terminal of the session in the pane
//! (stage-spec §8, §12.3, §12.5; B53).
//!
//! - `Shift+PgUp` `Shift+PgDn` page the terminal back and forward ([`crate::keymap::TERM_PAGE`]
//!   lines), `End` goes back to the live tail. Each shows the terminal in the pane (`t`).
//!   They are keys of a hosted session with the keys at Neil: in terminal focus every one
//!   of them is the PTY's (§12.2), and plain `PgUp` `PgDn` still page the evidence.
//! - `/` on such a session opens the find field over its terminal ([`Layer::Find`]). The
//!   text is the query (`UiState::search`, the one the classic search had); `Enter` goes to
//!   an older match, `Shift+Enter` to a newer one, the field stays open; `Down` leaves the
//!   field and keeps the search (`/` opens it again with the query); `Esc` clears it.
//!
//! The reducer reads no terminal. It only moves `UiState::term_back` (how far back the
//! terminal of the pane in focus is drawn) and edits the query; the window's loop reads
//! the snapshot at that offset and finds the matches off the UI thread, as it did for the
//! classic layout, and writes them to `UiState::search_matches` (newest first). The
//! current match is placed a third above the bottom of the drawn rows
//! ([`search::back_for`]), and the terminal marks the matches it shows ([`hits`]; the
//! current one stronger), as classic marked the match row.
//!
//! Readings:
//! - **The place stays** after `Esc` and `Down`: the person reads there; `End` is live.
//! - **Another session** in the pane in focus starts at its live tail with no search
//!   ([`settle`]; §8 "the focus brings it back to the bottom").
use super::{Layer, ObjectRef, Press, keys::StageAction, keys::act};
use crate::{ReduceCtx, Toast, UiState, keymap::TERM_PAGE, lineedit::LineEdit, search};
use neil_core::SessionId;

/// The furthest back a key asks for; the window clamps to what the terminal keeps.
const MAX_BACK: usize = 100_000;

/// The session of the pane that has the keys, when its terminal is here: a hosted
/// session, or one with a shell tab of Neil's.
fn session(st: &UiState, ctx: &ReduceCtx) -> Option<SessionId> {
    match &st.stage_vm.pane()?.object {
        ObjectRef::Session(id) if (ctx.guard)(id).is_some() || st.shells.has(id) => {
            Some(id.clone())
        }
        _ => None,
    }
}

/// A key on the pane: the scroll keys and `/`. Returns whether it was one of them; `/` on
/// a pane without a terminal here is not.
pub(super) fn key(st: &mut UiState, action: &StageAction, ctx: &ReduceCtx) -> bool {
    // 1 back, 2 forward, 3 live, 0 `/`: each action compared once.
    let what = if *action == act::TERM_BACK {
        1
    } else if *action == act::TERM_FORWARD {
        2
    } else if *action == act::TERM_LIVE {
        3
    } else if *action == act::FIND_IN_PANE {
        0
    } else {
        return false;
    };
    let scroll = what > 0;
    let Some(_) = session(st, ctx) else {
        if scroll {
            st.toast = Some(Toast::warn("This session has no terminal here"));
        }
        return scroll;
    };
    if let Some(p) = st.stage_vm.pane_mut() {
        p.term = true;
    }
    match what {
        1 => st.term_back = (st.term_back + TERM_PAGE as usize).min(MAX_BACK),
        2 => st.term_back = st.term_back.saturating_sub(TERM_PAGE as usize),
        3 => st.term_back = 0,
        _ => {
            st.search.max_chars = Some(search::MAX_QUERY);
            st.stage_vm.layer = Some(Layer::Find);
        }
    }
    true
}

/// A key while the find field is open over the terminal. Returns whether the key was the
/// field's; the field is the terminal's only on a session whose terminal is here.
pub(super) fn find_key(
    st: &mut UiState,
    action: Option<&'static StageAction>,
    k: &Press,
    ctx: &ReduceCtx,
) -> bool {
    if session(st, ctx).is_none() {
        return false;
    }
    if action.is_some_and(|a| k.repeat && !a.repeats()) {
        return true;
    }
    match action {
        None => {
            let was = st.search.text.clone();
            super::commit::edit(&mut st.search, k);
            if st.search.text != was {
                edited(st);
            }
        }
        Some(a) if *a == act::FIELD_UNDO => {
            st.search.handle(k.chord);
            edited(st);
        }
        Some(a) if *a == act::FILTER_ACCEPT => step(st, 1),
        Some(a) if *a == act::FIND_PREV => step(st, -1),
        Some(a) if *a == act::FILTER_TO_LIST => st.stage_vm.layer = None,
        Some(a) if *a == act::BACK => {
            clear(st);
            st.stage_vm.layer = None;
        }
        Some(_) => return false,
    }
    true
}

/// The query changed: the window finds again and jumps to the newest match.
fn edited(st: &mut UiState) {
    st.search_hit = 0;
    st.search_jump = !st.search.is_empty();
    if st.search.is_empty() {
        st.search_matches.clear();
    }
}

/// `Enter` (`dir` 1, older) and `Shift+Enter` (-1, newer): the next match, wrapping.
fn step(st: &mut UiState, dir: i32) {
    if st.search_matches.is_empty() {
        let m = if st.search.is_empty() {
            "No search yet: type what to find"
        } else {
            "No match to go to"
        };
        st.toast = Some(Toast::warn(m));
        return;
    }
    st.search_hit = search::step(st.search_hit, st.search_matches.len(), dir);
    st.term_back = search::back_for(st.search_matches[st.search_hit], st.term_rows);
}

fn clear(st: &mut UiState) {
    let max = st.search.max_chars;
    st.search = LineEdit::default();
    st.search.max_chars = max;
    st.search_matches.clear();
    st.search_hit = 0;
    st.search_jump = false;
}

/// After every event: a terminal of another session in the pane in focus starts at its
/// live tail with no search, and a find field that was its terminal's closes.
pub(super) fn settle(st: &mut UiState) {
    let shown = match st.stage_vm.stage_pane().map(|p| &p.object) {
        Some(ObjectRef::Session(id)) => Some(id),
        _ => None,
    };
    if st.stage_vm.term_of.as_ref() == shown {
        return;
    }
    let had = st.stage_vm.term_of.is_some();
    st.stage_vm.term_of = shown.cloned();
    if had {
        st.term_back = 0;
        clear(st);
        if st.stage_vm.layer == Some(Layer::Find) {
            st.stage_vm.layer = None;
        }
    }
}

/// The search to mark on the terminal of the pane in focus: its query has matches.
/// `None` when the pane in focus is no session or nothing is found.
pub fn hits(st: &UiState) -> Option<search::Hits> {
    if !matches!(st.stage_vm.pane()?.object, ObjectRef::Session(_))
        || st.search.is_empty()
        || st.search_matches.is_empty()
    {
        return None;
    }
    Some(search::Hits {
        query: st.search.as_str().to_string(),
        matches: st.search_matches.clone(),
        hit: st.search_hit,
    })
}

/// The find line over the terminal: `/ err · match 2/7 · Enter older · Shift+Enter
/// newer`. `None` when the pane in focus is no session or no search is open or kept.
pub fn words(st: &UiState) -> Option<String> {
    if !matches!(st.stage_vm.pane()?.object, ObjectRef::Session(_)) {
        return None;
    }
    let q = st.search.as_str();
    if q.is_empty() && st.stage_vm.layer != Some(Layer::Find) {
        return None;
    }
    let n = st.search_matches.len();
    let label = search::label(q, st.search_hit, n, None)
        .unwrap_or_else(|| "type to find in the history".into());
    let keys = if n > 0 {
        " · Enter older · Shift+Enter newer"
    } else {
        ""
    };
    Some(format!("/ {q} · {label}{keys}"))
}
