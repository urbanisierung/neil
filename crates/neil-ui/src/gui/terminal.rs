use dioxus::prelude::*;

/// `column-reverse` + a growing spacer: the snapshot sits at the top while it fits and is
/// pinned to its last rows (where the prompt is) as soon as it is taller than the pane.
/// `focused`: keys go straight to the session (terminal focus); a click asks for it.
#[component]
pub fn Terminal(html: String, focused: bool, onfocus: EventHandler<()>) -> Element {
    let class = if focused { "term term-focused" } else { "term" };
    rsx! {
        div { class: "{class}", onclick: move |_| onfocus.call(()),
            div { class: "term-fill" }
            div { class: "term-body", dangerous_inner_html: "{html}" }
        }
    }
}
