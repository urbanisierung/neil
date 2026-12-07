//! Stage layout components (docs/design/redesign/round3.md §2). Mapping only: the Line's
//! content, drop order and wording come from `crate::stage::line`.
//!
//! One `Line` component for the whole row (PLAN.md rule 4); its props are the fitted
//! `LineVm`, which is `PartialEq`, so dioxus skips the row while the value is unchanged.
use crate::{
    Action,
    registry::ViewId,
    stage::line::{CountKind, LineVm, Tone, aria_label},
};
use dioxus::prelude::*;

fn tone_class(t: Tone) -> &'static str {
    match t {
        Tone::Plain => "",
        Tone::Dim => " dim",
        Tone::Warn => " warn",
        Tone::Hot => " hot",
    }
}

fn mark_class(k: CountKind) -> &'static str {
    match k {
        CountKind::Needs => "stage-mark needs",
        CountKind::Stuck => "stage-mark stuck",
        CountKind::Moving => "stage-mark moving",
        CountKind::Quiet => "stage-mark quiet",
    }
}

/// The Line: mode badge, counts, profiles, next, usage, chips.
#[component]
pub fn Line(vm: LineVm, onaction: EventHandler<Action>) -> Element {
    let label = aria_label(&vm);
    rsx! {
        div { class: "stage-line", role: "status", aria_label: "{label}",
            span { class: "stage-badge", "{vm.mode}" }
            for c in vm.counts.iter().copied() {
                span {
                    key: "{c.kind.word()}",
                    class: if c.dim { "stage-count dim" } else { "stage-count" },
                    span { class: mark_class(c.kind) }
                    b { "{c.number()}" }
                    if vm.count_words { span { "{c.kind.word()}" } }
                }
            }
            for p in vm.profiles.iter() {
                span {
                    key: "{p.name}",
                    class: if p.active { "stage-profile on" } else { "stage-profile" },
                    span { "{p.label}" }
                    if p.waiting > 0 { b { "{p.waiting}" } }
                }
            }
            if !vm.next.is_empty() {
                span { class: "stage-next",
                    span { class: "stage-cap", "next" }
                    for n in vm.next.iter() {
                        span {
                            key: "{n.id}",
                            class: "stage-next-item click",
                            onclick: {
                                let id = n.id.clone();
                                move |_| onaction.call(Action::Select(id.clone()))
                            },
                            "{n.text()}"
                        }
                    }
                    if vm.next_more > 0 { span { class: "stage-more", "+{vm.next_more}" } }
                }
            }
            span { class: "spacer" }
            for c in vm.chips.iter() {
                span { key: "{c.text}", class: "stage-chip{tone_class(c.tone)}", "{c.text}" }
            }
            if !vm.usage.is_empty() {
                span {
                    class: "stage-usage click",
                    onclick: move |_| onaction.call(Action::GoView(ViewId::Ledger)),
                    for u in vm.usage.iter() {
                        span { key: "{u.label}", class: "stage-use{tone_class(u.tone)}",
                            span { "{u.label}" }
                            b { "{u.pct}%" }
                        }
                    }
                }
            }
        }
    }
}
