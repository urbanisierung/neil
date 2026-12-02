//! First-run onboarding: read-only environment detection (spec §6).

pub mod detect;
pub mod probe;
pub mod write;

pub use detect::{
    Availability, BuildFeatures, Claude, Detected, DirHit, Gh, LayerHit, Limits, Login, detect,
    detect_claude,
};
pub use probe::{Probe, SystemProbe};
