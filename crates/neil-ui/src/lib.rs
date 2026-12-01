#![forbid(unsafe_code)]
//! Feature-free UI core: view-model, keymap, wizard, reducer, HTML. GUI is behind `gui`.
pub mod actions;
pub mod decision;
#[cfg(feature = "gui")]
pub mod gui;
pub mod keymap;
pub mod model;
pub mod render;
pub mod view;
pub mod wizard;

pub use actions::{Cmd, ReduceCtx, backspace, reduce, type_text};
pub use keymap::{Action, KeyChord, Keymap};
pub use model::{
    HeaderBar, Layout, Mode, PrInfo, SessionDetail, TermSnap, Toast, ToastKind, UiState, header,
};
pub use render::{fleet_html, light_class, light_glyph};
pub use view::{
    Choice, DecisionView, EmptyState, FleetRow, HelpSection, Hint, Pill, PrCard, PromptView, Step,
    TimelineItem, Tone, TopBar,
};
pub use wizard::{StepView, WizardProgress, WizardRun};
