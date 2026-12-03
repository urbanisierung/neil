//! Body of the settings view: the shared panes until its stream draws its own.
use crate::Action;
use crate::views::Screen;
use dioxus::prelude::*;

#[component]
pub fn Body(screen: Screen, inspector: bool, onaction: EventHandler<Action>) -> Element {
    rsx! { super::ViewScreen { screen, inspector, onaction } }
}
