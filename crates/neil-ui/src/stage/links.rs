//! C1: the "linked to" line of a session row (track C).

use crate::UiState;
use neil_core::SessionId;

/// Line 2 of a session row: its link, if any. `None` until track C lands.
pub fn line(_st: &UiState, _id: &SessionId) -> Option<String> {
    None
}
