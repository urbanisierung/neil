use dioxus::prelude::*;

/// `column-reverse` + a growing spacer: the snapshot sits at the top while it fits and is
/// pinned to its last rows (where the prompt is) as soon as it is taller than the pane.
#[component]
pub fn Terminal(html: String) -> Element {
    rsx! {
        div { class: "term",
            div { class: "term-fill" }
            div { class: "term-body", dangerous_inner_html: "{html}" }
        }
    }
}
