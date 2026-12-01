use dioxus::prelude::*;

#[component]
pub fn Terminal(html: String) -> Element {
    rsx! { div { class: "term", dangerous_inner_html: "{html}" } }
}
