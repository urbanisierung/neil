//! First-run onboarding: read-only environment detection (spec §6).

pub mod answers;
pub mod claude_env;
pub mod cloud_source;
pub mod detect;
pub mod pick;
pub mod probe;
pub mod snapshot;
pub mod state;
pub mod status;
pub mod write;

pub use answers::{Answers, Field, FieldCheck};
pub use claude_env::{ClaudeRun, claude_run};
pub use detect::{
    AUTH_TIMEOUT, Availability, BuildFeatures, Claude, Detected, DirHit, Gh, LayerHit, Limits,
    LocalRepo, Login, claude_login, detect, detect_claude, detect_profile, parse_auth_status,
};
pub use probe::{Probe, SystemProbe};
pub use state::{State, Step, StepState, should_show_plan};
pub use status::{Checklist, Feature, Fix, Inputs, Item, ItemState, Need, Page, evaluate};
