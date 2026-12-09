//! The third column of the wide Triage (stage-spec §6.4): up next and the fleet table.
//! Mapping only: every word and count comes from `WideVm`. Read only, so no key and no
//! click handler; rows are titles, kinds and counts, never a question (I10).
use super::stage::mark_class;
use crate::stage::wide::WideVm;
use dioxus::prelude::*;

#[component]
pub fn WideColumn(w: WideVm) -> Element {
    rsx! {
        div { class: "stage-wide", role: "complementary", aria_label: "up next and fleet",
            div { class: "stage-blk", role: "group", aria_label: "up next",
                div { class: "stage-cap", "up next" }
                if w.up_next.is_empty() { div { class: "stage-dim", "Nothing else waits." } }
                for (i , r) in w.up_next.iter().enumerate() {
                    div { key: "{i}", class: "stage-tr",
                        span { class: "stage-kind",
                            if let Some(m) = r.mark { span { class: mark_class(m) } }
                            "{r.tag}"
                        }
                        span { class: "stage-path", "{r.title}" }
                        span { class: "stage-dim", "{r.wait}" }
                    }
                }
            }
            div { class: "stage-blk", role: "table", aria_label: "fleet by repository",
                div { class: "stage-fr head",
                    span { class: "stage-cap stage-frn", "fleet" }
                    for word in w.words.iter() { span { key: "{word}", class: "stage-cap stage-fc", "{word}" } }
                }
                for r in w.fleet.iter() {
                    div { key: "{r.repo}", class: "stage-fr", role: "row",
                        span { class: "stage-frn", "{r.repo}" }
                        for (i , n) in r.counts.iter().enumerate() {
                            span {
                                key: "{i}",
                                class: if *n == 0 { "stage-fc zero" } else if i < 2 { "stage-fc hot" } else { "stage-fc" },
                                if *n == 0 { "·" } else { "{n}" }
                            }
                        }
                    }
                }
                if w.more > 0 { div { class: "stage-dim", "+{w.more} repositories" } }
            }
        }
    }
}
