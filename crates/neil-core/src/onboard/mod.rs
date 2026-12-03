//! First-run onboarding: read-only environment detection (spec §6).

pub mod answers;
pub mod detect;
pub mod pick;
pub mod probe;
pub mod state;
pub mod status;
pub mod write;

pub use answers::{Answers, Field, FieldCheck};
pub use detect::{
    Availability, BuildFeatures, Claude, Detected, DirHit, Gh, LayerHit, Limits, LocalRepo, Login,
    detect, detect_claude,
};
pub use probe::{Probe, SystemProbe};
pub use state::{State, Step, StepState, should_show_plan};
pub use status::{Checklist, Feature, Fix, Inputs, Item, ItemState, Need, Page, evaluate};
