#![forbid(unsafe_code)]
//! Feature-free UI core: view-model, keymap, wizard, reducer, HTML. GUI is behind `gui`.
pub mod actions;
pub mod decision;
pub mod duration;
#[cfg(feature = "gui")]
pub mod gui;
pub mod keymap;
pub mod model;
pub mod palette;
pub mod render;
pub mod view;
pub mod wizard;

pub use actions::{Cmd, ReduceCtx, backspace, reduce, set_board, type_text};
pub use keymap::{Action, KeyChord, Keymap};
pub use model::{
    Confirm, ConfirmKind, HeaderBar, Layout, Mode, Notice, PrInfo, PrLink, SessionDetail, TermSnap,
    Toast, ToastKind, UiState, Why, header,
};
pub use palette::PaletteItem;
pub use render::{fleet_html, light_class, light_glyph};
pub use view::{
    Choice, ConfirmView, DecisionView, EmptyState, FleetRow, FleetWindow, HelpSection, Hint,
    Indicator, NoticeRow, NoticesView, PaletteView, Pill, PrCard, PromptView, Step, TimelineItem,
    Tone, TopBar, WhyLine, WhyView,
};
pub use wizard::{StepView, WizardProgress, WizardRun};
