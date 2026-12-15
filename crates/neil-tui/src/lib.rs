//! Neil's terminal UI (docs/design/tui/03-plan.md).
//!
//! - [`rt`]: the loop Neil owns (wake channel, input, hit map, cursor, suspend, test driver).
//! - [`ui`]: the one door to cascivo-tui plus Neil's own components on ratatui.
//! - [`term`]: the terminal pane (phase 2).
//! - [`views`]: one module per screen area; [`app`] is the root model.
//!
//! This file is the module list only (plan sec. 5): lanes add code in their own modules.
#![forbid(unsafe_code)]

pub mod app;
pub mod msg;
pub mod rt;
pub mod term;
pub mod ui;
pub mod views;

pub use app::App;
pub use msg::Msg;
