//! The pending question of a terminal screen (lives in `neil-vt`; re-exported for the views).
//! Display only: the answer still travels reducer → guard → orchestrator.
pub use neil_vt::decision::*;
