//! Visits (stage-spec §8.3, §12.2; PLAN tasks 12.4, 12.5): `Ctrl+Shift+L` opens the item
//! the strip names as a visit, and `Esc` goes back to the terminal.
//!
//! A visit is a stage pane: the same [`Pane`], the same reducer path and the same guard as
//! every other pane. [`look`] makes it and puts the stage before, with its terminal focus,
//! onto `back`. Where it is drawn is decided once, at the key ([`place`]):
//!
//! - **The short pane** (`StageVm::inset`): over the top rows of the terminal pane, when
//!   the pane in focus shows the terminal of its session, that terminal is on its main
//!   screen (not the alternate screen, DEC mode 1049) and its cursor row is below the rows
//!   the short pane covers. The panes of the stage stay as they are.
//! - **A full pane** otherwise: the pane in focus shows the item, with `Pane::visit` set.
//!
//! While the short pane is open it is the pane that has the keys (`StageVm::pane`), so
//! every key of the item, its confirm, its field, the lock and the answer path run as on
//! any pane (`Scope::Visit`). The terminal behind it keeps running; its grid is never
//! asked for by a visit (I14).
//!
//! After an act in a visit nothing advances ([`advance`]): the pane stays with `sent`,
//! `opened` or the notice. `Esc` ([`back`]) closes the visit: the stage of the snapshot is
//! the stage again and the terminal that had the keyboard gets it back (I11: `Esc` to a
//! snapshot). What the act left is written for the strip ([`Outcome`]).
//!
//! Readings where §8.3 is silent:
//!
//! - **With the keys at Neil** (no terminal focus) `Ctrl+Shift+L` opens the same visit;
//!   `Esc` then goes back to the stage before, and no terminal gets the keyboard.
//! - **What the engine says is read by the window**, once, when the chord comes
//!   (`StageVm::term_place`): the reducer reads no terminal. Unknown (no read, another
//!   session, an engine that cannot tell the screen) is a full pane.
//! - **A key that changes the panes of the stage** (a lens chord, `Down`, a split, a click
//!   on a row, a `Ctrl+Z` that puts another stage back) closes the short pane first: it is
//!   a layer of the stage it was opened on. The snapshot of the visit stays on `back`.
//! - **`Alt+Enter` in the short pane** makes it the full pane first: the short pane has no
//!   terminal of its own. **A click in the terminal behind it** is `Esc`.
//! - **A sent item stays sent while its visit is open**: its answer keys do not come back
//!   when the session asks the next question (§8.3 "A late `Enter` or `y` reaches
//!   nothing").
//! - **`Alt+T` in the short pane** makes it the full pane first too, for the same reason:
//!   the new shell gets the keyboard (§8.1) in the pane that shows it, never under the
//!   open short pane (I11). It is still the visit: `Esc` goes back as before.
//! - **After a snooze, a mute or an archive in a visit** the answer keys of the card are
//!   off (`PaneInput::put_away`) until `Ctrl+Z` takes the act back: the pane stays, and a
//!   late `Enter` or `y` reaches nothing. A pin keeps the item and its keys.
//! - **`Esc` on "Not sent"** closes the visit at once (the strip then says `not sent`, §17
//!   row 26); it does not first clear the card's note.
//! - **A send that is not reported yet when the visit closes** writes its outcome for the
//!   strip when the report comes ([`report`]).
use super::keys::{StageAction, act};
use super::queue::ItemKey;
use super::strip::Outcome;
use super::{ObjectRef, Pane, Press, StageKind, answer};
use crate::{ReduceCtx, UiState, shells::TermTab};
use neil_core::SessionId;

/// The height of the short pane (§4.2): 28 head + 6 lines + 36 action row, about 320.
pub const SHORT_PX: f32 = 320.0;
/// Stacked, under [`super::pane::SHORT_PANE_PX`] of width: about 340.
pub const SHORT_STACKED_PX: f32 = 340.0;
/// What the short pane spends besides its blocks: the head (28), the action row (36) and
/// the padding of the column and its gaps (16 and 8). The note of a renamed item (22) is
/// one more line. A conservative reading of the CSS (B18): too much here yields a block
/// early, too little would cut the card.
pub const SHORT_CHROME_PX: f32 = 28.0 + 36.0 + 16.0 + 8.0;
pub const SHORT_NOTE_PX: f32 = 22.0;
/// The terminal lines of the short pane (§8.3); three when stacked (§4.4).
pub const SHORT_LINES: usize = 6;
/// The Activity rows of a watched ask in the short pane (§8.3).
pub const SHORT_ACTIVITY_ROWS: usize = 4;
/// The note of a visit on an item the strip renamed to (§8.2, R6).
pub const RENAMED_NOTE: &str = "Not the item the strip named before";
/// Why nothing was delivered, for the strip (§8.2 "not sent"): fixed phrases of Neil.
pub const REASON_CHANGED: &str = "the question changed";
pub const REASON_ELSEWHERE: &str = "answered elsewhere";
pub const REASON_NOT_DELIVERED: &str = "not delivered";

/// Where a visit is drawn (§8.3 "Where").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The short pane over the top rows of the terminal pane.
    Short,
    /// A full pane on the stage.
    Full,
}

/// The width of one pane of the stage, as far as the reducer knows the window.
pub fn pane_px(st: &UiState) -> f32 {
    let n = st.stage_vm.panes.len().max(1) as f32;
    if st.win_w > 0.0 { st.win_w / n } else { 0.0 }
}

/// The height of the short pane in a pane of this width.
pub fn short_px(pane_px: f32) -> f32 {
    if pane_px > 0.0 && pane_px < super::pane::SHORT_PANE_PX {
        SHORT_STACKED_PX
    } else {
        SHORT_PX
    }
}

/// The rows of the terminal the short pane covers.
pub fn short_rows(pane_px: f32) -> u16 {
    (short_px(pane_px) / crate::view::CELL_H).ceil() as u16
}

/// Where a visit opened now is drawn: the short pane only when the pane in focus shows the
/// terminal of its session, the window read that terminal on its main screen, and the
/// cursor row is below the rows the short pane covers. Everything else, and everything
/// unknown, is a full pane.
pub fn place(st: &UiState, term_focus: bool) -> Place {
    let vm = &st.stage_vm;
    let Some(p) = vm.stage_pane().filter(|_| vm.kind == StageKind::Focus) else {
        return Place::Full;
    };
    let ObjectRef::Session(id) = &p.object else {
        return Place::Full;
    };
    let shows = (p.term || term_focus) && st.shells.selected(id) != TermTab::History;
    let Some((of, at)) = vm.term_place.as_ref().filter(|_| shows) else {
        return Place::Full;
    };
    // The cursor row must be under the rows the short pane covers (and on the grid).
    let covered = short_rows(pane_px(st));
    let main_screen = at.alt_screen == Some(false);
    if of == id && main_screen && at.cursor_row >= covered && at.cursor_row < at.rows {
        Place::Short
    } else {
        Place::Full
    }
}

/// The pane of a visit on `object`: the card and the lines, not the terminal itself, and
/// no facts column.
fn pane_of(object: ObjectRef, renamed: bool) -> Pane {
    let mut p = Pane::new(object, StageKind::Focus);
    p.visit = true;
    p.term = false;
    p.facts = false;
    p.input.renamed = renamed;
    p
}

/// `Ctrl+Shift+L` on the item the strip names (or the put-off item it shows), with the
/// keyboard in a terminal or at Neil. Never called in the strip's hold or with no item.
///
/// The stage before goes onto `back` with its terminal focus; the visit gets the keys.
/// Nothing is sent, nothing is written to a PTY and no grid is asked for.
pub(super) fn look(st: &mut UiState, item: &ItemKey, _ctx: &ReduceCtx, _now_ms: i64) {
    let Some(object) = ObjectRef::of_item(item) else {
        return;
    };
    if st.stage_vm.panes.is_empty() || st.stage_vm.inset.is_some() {
        return;
    }
    // R6: the strip renamed its item and this key is the first one since.
    let renamed = st.stage_vm.strip.ended.is_some();
    let term_focus = super::leave_terminal(st);
    let at = place(st, term_focus);
    let vm = &mut st.stage_vm;
    // What the window read was for this key: it is never used for a later one.
    vm.term_place = None;
    let snap = vm.snapshot(term_focus);
    vm.push_back(snap);
    let pane = pane_of(object, renamed);
    match at {
        Place::Short => vm.inset = Some(pane),
        Place::Full => {
            vm.focus = vm.focus.min(vm.panes.len() - 1);
            let at = vm.focus;
            vm.panes[at] = pane;
        }
    }
}

/// The keys of a visit itself ([`super::act_on`]): `Ctrl+Shift+L` the same item as a full
/// pane, `Esc` back. `false`: the action is none of them.
pub(super) fn key(st: &mut UiState, action: &StageAction, k: &Press, ctx: &ReduceCtx) -> bool {
    if *action == act::VISIT_FULL_PANE {
        if !k.repeat {
            fill(st);
        }
    } else if *action == act::VISIT_BACK {
        // `Esc` clears a selection first (§6.2); the key ended it already (R1).
        if k.sel.is_none() && !k.repeat {
            back(st, ctx);
        }
    } else {
        return false;
    }
    true
}

/// The short pane becomes the full pane, still a visit (§8.3 "Keys"): the pane in focus
/// shows the item, with the input state it had. No step is added to `back`: `Esc` still
/// goes to the terminal. Returns whether there was a short pane.
pub(super) fn fill(st: &mut UiState) -> bool {
    let vm = &mut st.stage_vm;
    let Some(p) = vm.inset.take() else {
        return false;
    };
    if vm.panes.is_empty() {
        vm.panes.push(p);
        vm.focus = 0;
    } else {
        vm.focus = vm.focus.min(vm.panes.len() - 1);
        let at = vm.focus;
        vm.panes[at] = p;
    }
    true
}

/// `Esc` in a visit: back to the terminal, with terminal focus when the terminal had it
/// (§8.3). The why view closes first, like on every pane. What the act of the visit left
/// is written for the strip. The grid of the terminal behind is not asked for: nothing of
/// it changed (I14).
pub(super) fn back(st: &mut UiState, ctx: &ReduceCtx) {
    let Some(p) = st.stage_vm.pane_mut().filter(|p| p.visit) else {
        return;
    };
    if std::mem::take(&mut p.input.why) {
        return;
    }
    let outcome = outcome(st);
    let acted = acted(st);
    let grid = st.stage_vm.grid_ask.clone();
    st.stage_vm.inset = None;
    if !super::back(st, ctx) {
        // The snapshot is gone (more than eight steps since): the visit still closes.
        let vm = &mut st.stage_vm;
        if let Some(p) = vm.panes.get_mut(vm.focus).filter(|p| p.visit) {
            p.visit = false;
        }
    }
    if st.stage_vm.grid_ask != grid {
        st.stage_vm.grid_ask = grid;
    }
    if let Some(key) = acted {
        super::strip::pass(st, &key);
    }
    match outcome {
        Left::Said(o) => st.stage_vm.strip.outcome = Some(o),
        Left::Pending(key) => st.stage_vm.strip.pending = Some(key),
        Left::Nothing => {}
    }
}

/// A click in the terminal behind the short pane: `Esc` ([`back`]). Returns whether a
/// short pane was open.
pub(super) fn click_terminal(st: &mut UiState, ctx: &ReduceCtx) -> bool {
    let Some(p) = st.stage_vm.inset.as_mut() else {
        return false;
    };
    p.input.why = false;
    back(st, ctx);
    true
}

/// The item of the visit, when the person acted on it there: an answer or a hand-off
/// (`StageVm::sent`, `StageData::opened`), or a housekeeping act `Ctrl+Z` still has.
fn acted(st: &UiState) -> Option<ItemKey> {
    let vm = &st.stage_vm;
    let p = vm.pane().filter(|p| p.visit)?;
    let key = match &p.object {
        ObjectRef::Session(id) => answer::ask_key(id),
        o => super::recover::key_of(st, o)?,
    };
    let same = |k: &ItemKey| {
        (k.kind == key.kind || (k.kind.session() && key.kind.session())) && k.id == key.id
    };
    let opened = || st.stage.opened.keys().any(|id| id.as_str() == key.id);
    (vm.sent.keys().any(same) || vm.undo.iter().any(|a| same(&a.key)) || opened()).then_some(key)
}

/// What a visit that closes leaves for the strip.
enum Left {
    Nothing,
    Said(Outcome),
    /// Sent, and the backend has not reported yet.
    Pending(ItemKey),
}

fn outcome(st: &UiState) -> Left {
    let Some(p) = st.stage_vm.pane().filter(|p| p.visit) else {
        return Left::Nothing;
    };
    let ObjectRef::Session(id) = &p.object else {
        return Left::Nothing;
    };
    let key = answer::ask_key(id);
    let not_sent = |reason| {
        Left::Said(Outcome::NotSent {
            key: key.clone(),
            reason,
        })
    };
    match p.input.note {
        Some(answer::CardNote::NotSent) => return not_sent(REASON_CHANGED),
        Some(answer::CardNote::AnsweredElsewhere) => return not_sent(REASON_ELSEWHERE),
        // The person ended the cancel window (§11): nothing was sent, nothing to say.
        Some(answer::CardNote::Cancelled) => return Left::Nothing,
        // A pull request's refusals are no answer to an ask.
        Some(answer::CardNote::ApproveRefused | answer::CardNote::AutoMergeRefused) | None => {}
    }
    match st.stage_vm.sent.get(&key) {
        // An away card has no delivery (`ask == 0`): the notice and the strip say `opened`.
        Some(s) if s.ask != 0 && s.delivered => Left::Said(Outcome::Sent { key, answer: s.key }),
        Some(s) if s.ask != 0 => Left::Pending(key),
        _ => Left::Nothing,
    }
}

/// The backend reported on the answer to `id` (delivered, or not): a visit that closed
/// before the report gets its outcome on the strip now.
pub(super) fn report(
    st: &mut UiState,
    id: &SessionId,
    delivered: bool,
    sent: Option<answer::Sent>,
) {
    let key = answer::ask_key(id);
    if st.stage_vm.strip.pending.as_ref() != Some(&key) {
        return;
    }
    st.stage_vm.strip.pending = None;
    st.stage_vm.strip.outcome = Some(if delivered {
        Outcome::Sent {
            key,
            answer: sent.and_then(|s| s.key),
        }
    } else {
        Outcome::NotSent {
            key,
            reason: REASON_NOT_DELIVERED,
        }
    });
}

/// The advance after an act (§6.5 rule 1): the next queue item comes into the pane in
/// focus, but never in a visit (§8.3 "Nothing advances"). Returns whether the stage
/// changed.
pub(super) fn advance(st: &mut UiState) -> bool {
    if st.stage_vm.pane().is_some_and(|p| p.visit) {
        return false;
    }
    super::next(st)
}

/// The advance after a housekeeping act that takes the item out of the queue (snooze,
/// mute, archive, keep, discard; §6.5 rule 1). In a visit nothing advances (§8.3): the
/// pane stays with the notice, and the answer keys of its card are off from here on
/// (`PaneInput::put_away`): "A late `Enter` or `y` reaches nothing." Returns whether
/// the stage changed.
pub(super) fn put_away(st: &mut UiState) -> bool {
    if let Some(p) = st.stage_vm.pane_mut().filter(|p| p.visit) {
        p.input.put_away = true;
        return false;
    }
    super::next(st)
}

/// `Ctrl+Z` took a housekeeping act on `key` back: a visit on that item has the keys of
/// its card again.
pub(super) fn took_back(st: &mut UiState, key: &ItemKey) {
    let Some(p) = st.stage_vm.pane().filter(|p| p.visit && p.input.put_away) else {
        return;
    };
    let of = match &p.object {
        ObjectRef::Session(id) => Some(answer::ask_key(id)),
        o => super::recover::key_of(st, o),
    };
    let same = of.is_some_and(|k| {
        (k.kind == key.kind || (k.kind.session() && key.kind.session())) && k.id == key.id
    });
    if same && let Some(p) = st.stage_vm.pane_mut() {
        p.input.put_away = false;
    }
}

/// What the window draws of a visit beside its pane (§8.3; the drawing is phase 13.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisitVm {
    pub place: Place,
    /// The height of the short pane in px; 0 for a full pane.
    pub height_px: u32,
    /// The rows of the terminal the short pane covers; 0 for a full pane.
    pub rows: u16,
    /// [`RENAMED_NOTE`], when the strip had renamed its item (R6).
    pub note: Option<&'static str>,
}

/// The visit part of the view-model of pane `p`. `None`: the pane is no visit.
pub(super) fn vm(st: &UiState, p: &Pane, width_px: f32) -> Option<VisitVm> {
    if !p.visit {
        return None;
    }
    let short = st
        .stage_vm
        .inset
        .as_ref()
        .is_some_and(|i| std::ptr::eq(i, p));
    Some(VisitVm {
        place: if short { Place::Short } else { Place::Full },
        height_px: if short { short_px(width_px) as u32 } else { 0 },
        rows: if short { short_rows(width_px) } else { 0 },
        note: p.input.renamed.then_some(RENAMED_NOTE),
    })
}

/// Whether a visit has the keys: the mode word is then `Answer` (§2).
pub fn has_keys(st: &UiState) -> bool {
    st.stage_vm.pane().is_some_and(|p| p.visit)
}
