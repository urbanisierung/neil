//! Visits (stage-spec §8.3, §12.2): the reducer entry of `Ctrl+Shift+L`.
//!
//! PLAN task 12.4 wires the chord: in terminal focus the window does not write it to the
//! PTY (`termkeys::stage_route`), the reducer resolves it to `act::LOOK`, the strip says
//! which item it is for and whether its hold drops it (`strip::look`), and [`look`] gets
//! the item. Task 12.5 opens the visit here (`Stage.inset`, the same `Pane` and reducer
//! path); until then [`look`] changes nothing.
use super::queue::ItemKey;
use crate::{ReduceCtx, UiState};

/// `Ctrl+Shift+L` on the item the strip names (or the put-off item it shows), with the
/// keyboard in a terminal or at Neil. Never called in the strip's hold or with no item.
///
/// A stub until task 12.5: no state changes and nothing is sent.
pub(super) fn look(_st: &mut UiState, _item: &ItemKey, _ctx: &ReduceCtx, _now_ms: i64) {}
