//! The strip and the short pane of a visit (stage-spec §8.2, §8.3). Mapping only: every
//! word, the tone, the chips, the height and the lines come from the view-models
//! (`stage::strip`, `stage::visit`, `PaneVm::inset`).
//!
//! One `Strip` component for every state of the strip (PLAN.md rule 4); its props are the
//! `StripVm`, which is `PartialEq`, so dioxus skips it while the value is unchanged. It is
//! always there in a session pane in Focus, so the terminal grid never changes. It has no
//! field for a question, an option or a command (I10).
use super::stage::{Pane, chip_el, mark_class};
use crate::{
    KeyChord,
    stage::{
        NoticeVm,
        pane::PaneVm,
        watch_pane::{StripTone, StripVm},
    },
};
use dioxus::prelude::*;

fn tone_class(t: StripTone) -> &'static str {
    match t {
        StripTone::Plain => "stage-strip",
        StripTone::Ask => "stage-strip ask",
        StripTone::Stuck => "stage-strip stuck",
        StripTone::Stale => "stage-strip stale",
        StripTone::Neil => "stage-strip neil",
        StripTone::Sent => "stage-strip sent",
        StripTone::Warn => "stage-strip warn",
        StripTone::Accent => "stage-strip accent",
    }
}

/// The strip under the head of a session pane in Focus (§8.2): the boxed word with its
/// mark, the item, the words and the keys that act. Its `aria-label` changes with its state.
#[component]
pub fn Strip(s: StripVm, onchip: EventHandler<KeyChord>) -> Element {
    let (label, role) = (s.label(), s.role());
    rsx! {
        div { class: tone_class(s.tone), role, aria_label: "{label}",
            if let Some(w) = s.boxed {
                span { class: "stage-skind",
                    if let Some(m) = s.mark { span { class: mark_class(m) } }
                    "{w}"
                }
            }
            if !s.title.is_empty() { span { class: "stage-stitle", "{s.title}" } }
            span { class: "stage-stext", "{s.text}" }
            span { class: "spacer" }
            if !s.right.is_empty() { span { class: "stage-stext", "{s.right}" } }
            for c in s.chips.iter() { {chip_el(c, onchip)} }
        }
    }
}

/// The short pane of a visit (§8.3): the same `Pane` component, absolute over the top rows
/// of the pane under it, below that pane's head and strip. The pane under it keeps its
/// layout, so its grid never resizes (I14). Under 560 px the view-model has built the
/// stacked pane (three lines, five chips); the height is the view-model's too.
#[component]
pub fn Short(vm: PaneVm, notice: Option<NoticeVm>, onchip: EventHandler<KeyChord>) -> Element {
    let h = vm.visit.as_ref().map_or(0, |v| v.height_px);
    let class = if vm.short {
        "stage-short stacked"
    } else {
        "stage-short"
    };
    rsx! {
        div { class, role: "group", aria_label: "visit", style: "height: {h}px;",
            Pane { vm, notice, onchip }
        }
    }
}
