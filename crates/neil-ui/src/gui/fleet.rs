use dioxus::prelude::*;

#[component]
pub fn Fleet(html: String) -> Element {
    rsx! { div { dangerous_inner_html: "{html}" } }
}
