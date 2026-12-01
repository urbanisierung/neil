#![forbid(unsafe_code)]
//! Feature-free UI core: view-model, keymap, wizard, reducer, HTML. GUI is behind `gui`.
pub mod actions;
#[cfg(feature = "gui")]
pub mod gui;
pub mod keymap;
pub mod model;
pub mod render;
pub mod view;
pub mod wizard;

pub use actions::{Cmd, ReduceCtx, backspace, reduce, type_text};
pub use keymap::{Action, KeyChord, Keymap};
pub use model::{HeaderBar, Inspector, Layout, Mode, PrCard, UiState, header, inspector};
pub use render::{fleet_html, light_class, light_glyph};
pub use view::{EmptyState, FleetRow, HelpSection, Hint, Pill, PromptView, TopBar};
pub use wizard::{StepView, WizardProgress, WizardRun};
