//! The strip of a session pane in Focus (stage-spec §8.2; PLAN phase 12).
//!
//! Task 12.1 wrote this interface and the tests that stand on it
//! (`tests/stage_safety.rs`: `strip_rename_holds_its_chords`,
//! `strip_rename_holds_look_too`, `the_strip_draws_no_chip_that_goes_to_the_pty` and its
//! `_hosted` part). The behaviour comes with the task named:
//!
//! - **12.3** the strip view-model: the states of §8.2 and their order, the chips by the
//!   focus the pane has, drop order, `+n more`, put off, `changed` with its hold, the
//!   commit-chord notice. The drawn strip stays `pane::PaneVm::strip` (today the watch
//!   pane's `watch_pane::StripVm`; a hosted pane has none yet). What the strip remembers
//!   between two events is [`StripState`] (`StageVm::strip`), brought up to the queue by
//!   [`sync`]; `Ctrl+Shift+N` (`not_now`) puts [`StripState::named`] into
//!   `UiState::stage.put_off` unless [`chords_held`].
//! - **12.5** visits: `Ctrl+Shift+L` (`look`) opens [`StripState::named`] as a visit
//!   (`StageVm::visit`), unless [`chords_held`].
//!
//! Rules the tests hold the two tasks to (§8.2, §11 "Hold on the strip's chords", R6):
//!
//! - The strip names one item: an ask, a stuck session or a Neil item that arrived while
//!   the pane was in Focus, the oldest first; never one that is put off or on the stage.
//! - From no item to an item is no rename: the chords did nothing before, so nothing is
//!   held. `Ctrl+Shift+N` moves the name to the next arrival by the person's own act: no
//!   rename either.
//! - A rename is the strip changing the item it names by itself (the named item left the
//!   queue, another one waits). Then both strip chords are dropped for [`HOLD_MS`] of the
//!   reducer's clock, in terminal focus and with the keys at Neil; a dropped chord is not
//!   queued and does not restart the hold (§11 restarts only the hold of a focus gain).
//!   [`StripState::changed`] stays until the next key-down, whatever the key is.
//! - In terminal focus the strip draws reserved chords only ([`TERMINAL_CHIPS`]).
use super::keys::{StageAction, act};
use super::queue::ItemKey;
use crate::UiState;

/// The hold on the strip's chords after a rename (§11): the one hold length.
pub const HOLD_MS: i64 = super::HOLD_MS;

/// What the strip remembers between two events. Written only on a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StripState {
    /// The item the strip names; `None`: the strip is idle (or names what is put off).
    pub named: Option<ItemKey>,
    /// The strip renamed its item by itself: the item it named before. The strip shows
    /// `changed` until the next key-down.
    pub changed: Option<ItemKey>,
    /// `Ctrl+Shift+L` and `Ctrl+Shift+N` are dropped until this time of the reducer's
    /// clock (`now_ms`). `None`: no hold runs.
    pub held_until: Option<i64>,
}

/// The actions whose chips a strip may draw while a terminal has the keyboard (§8.2,
/// column "Chips, terminal focus"): `look`, `not now`, the menu and `leave`. Each is one
/// of the reserved chords of §12.2 with an action, so none is written to the PTY.
pub const TERMINAL_CHIPS: [&StageAction; 4] =
    [&act::LOOK, &act::NOT_NOW, &act::MENU, &act::LEAVE_TERMINAL];

/// Whether the strip's two chords are held now (I6, R6).
pub fn chords_held(st: &UiState, now_ms: i64) -> bool {
    st.stage_vm.strip.held_until.is_some_and(|t| now_ms < t)
}

/// Brings [`StripState`] up to the queue of the last board read: the item named, a rename
/// with its hold, the end of a hold. The reducer calls it once per event, before the
/// event acts; it writes only on a change and builds no text.
///
/// Task 12.3 fills it. Until then the strip names nothing.
pub fn sync(_st: &mut UiState, _now_ms: i64) {}
