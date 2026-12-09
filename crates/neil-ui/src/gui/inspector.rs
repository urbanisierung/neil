use crate::Action;
use dioxus::prelude::*;

#[component]
pub fn LocalRequestCard(c: crate::view::LocalCard, onaction: EventHandler<Action>) -> Element {
    let how = if c.explicit {
        "asked explicitly"
    } else {
        "looks like a request (a guess)"
    };
    rsx! {
        div { class: "section-label", "Asks you to run locally" }
        div { class: "card local-req",
            if !c.question.is_empty() { div { class: "local-q", "{c.question}" } }
            pre { class: "cmd", "{c.command}" }
            div { class: "tags",
                span { class: "tag", "{how}" }
                if c.needs_person { span { class: "tag tag-red", "only you can type this (login / password)" } }
                if c.open { span { class: "tag ind ind-green", span { class: "ind-dot" } "local terminal open" } }
            }
            div { class: "acts",
                for a in c.actions {
                    span {
                        class: if a.primary { "act on" } else { "act" },
                        key: "{a.label}",
                        onclick: move |_| onaction.call(a.action.clone()),
                        if !a.keys.is_empty() { span { class: "kbd", "{a.keys}" } }
                        span { "{a.label}" }
                    }
                }
            }
            div { class: "muted local-note", "Neil never runs it: the command is put on the prompt line and you press Enter." }
        }
    }
}
