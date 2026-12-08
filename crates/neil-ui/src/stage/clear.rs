//! The stage without an item (stage-spec §17 rows 1 to 7, I17; PLAN task 6.5): the
//! view-model and the mode words `Clear`, `Filtered`, `Stale`.
//!
//! The all-clear (`Clear`) needs all three: the queue is empty, no filter hides an item,
//! and at least one source was checked. Everything else that leaves the stage without an
//! item says what hides or what could not be checked.
//!
//! Pure and feature-free: no I/O, no clock; `now` is the age clock (`UiState::stage_clock`).
//! Task 6.1 wrote the types and the tests (`no_false_all_clear`); [`clear_vm`] is task 6.5.
use crate::model::UiState;

/// The mode word of a stage without an item (§2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ClearState {
    /// Nothing needs the person, and Neil could check that.
    Clear,
    /// A filter hides what waits.
    Filtered,
    /// What is shown is old: the sources could not be checked.
    Stale,
}

impl ClearState {
    pub fn word(self) -> &'static str {
        match self {
            ClearState::Clear => "Clear",
            ClearState::Filtered => "Filtered",
            ClearState::Stale => "Stale",
        }
    }
}

/// Why the stage has no item: the row of §17.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClearWhy {
    /// Row 1: the queue is empty. "Nothing needs you."
    Empty,
    /// Row 7: no sessions at all. "No sessions yet."
    NoSessions,
    /// Row 2: the profile filter hides the whole queue; `hidden` items wait outside it.
    ProfileFilter { profile: String, hidden: usize },
    /// Row 3: the `here` filter is on and only away items wait; `away` of them.
    HereFilter { away: usize },
    /// Row 4: no source could be checked (all are down or stale, or none was checked
    /// yet). Answer keys are off.
    SourcesDown,
    /// Row 5: the cloud list is down and nothing else waits; `watched` cloud sessions
    /// were not checked.
    CloudDown { watched: usize },
}

/// The stage without an item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClearVm {
    pub state: ClearState,
    pub why: ClearWhy,
    /// The first line (§17 "Text"), with its counts. Never a reason text of a source: the
    /// warn card under it has that.
    pub text: String,
}

/// The state of the stage when the queue has no item for it; `None` while the queue has
/// one (row 6 too: cloud items that waited when last checked stay in the queue).
///
/// `Stale` wins over `Filtered`, `Filtered` over `Clear`. Reads `st.stage.queue`,
/// `st.stage.profile`, `st.stage.here_only`, `st.source_as_of` and `st.source_ages`.
pub fn clear_vm(_st: &UiState, _now: i64) -> Option<ClearVm> {
    None
}
