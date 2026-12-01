use crate::PrCard;
use dioxus::prelude::*;

#[component]
pub fn InspectorPane(prs: Vec<PrCard>) -> Element {
    rsx! {
        for c in prs {
            div { class: "pr", key: "{c.number}",
                div { "#{c.number} · {c.stage}" }
                div { class: "meta", "{c.url}" }
            }
        }
    }
}
