//! Body of the settings view: the shared panes until its stream draws its own.
use crate::Action;
use crate::views::Screen;
use dioxus::prelude::*;

#[component]
pub fn Body(
    screen: Screen,
    inspector: bool,
    chart_w: f32,
    theme: crate::chart::Theme,
    onaction: EventHandler<Action>,
) -> Element {
    rsx! { super::ViewScreen { screen, inspector, chart_w, theme, onaction } }
}
