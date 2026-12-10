//! `dioxus_native::{Widget, CustomWidgetAttr}` as neil-ui sees them (dioxus-native re-exports
//! both); the harness links dioxus-native-dom only.
pub use blitz_dom::Widget;
pub use dioxus_native_dom::CustomWidgetAttr;
