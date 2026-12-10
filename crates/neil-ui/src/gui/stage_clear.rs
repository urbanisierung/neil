//! The stage without an item (stage-spec §17 rows 1 to 7): Clear, Filtered, Stale.
//! Mapping only: `ClearVm` has the words.
use super::stage::{chip_el, notice_el};
use crate::{
    KeyChord,
    stage::{
        NoticeVm,
        clear::{ClearBlock, ClearVm, IntroVm},
        line::FleetKind,
    },
};
use dioxus::prelude::*;

fn fleet_class(k: FleetKind) -> &'static str {
    match k {
        FleetKind::Moving => "stage-mark moving",
        FleetKind::Review => "stage-mark review",
        FleetKind::Quiet => "stage-mark quiet",
    }
}

#[component]
pub fn StageClear(
    vm: ClearVm,
    notice: Option<NoticeVm>,
    onchip: EventHandler<KeyChord>,
    onpage: EventHandler<neil_core::onboard::Page>,
) -> Element {
    let state = vm.state.word();
    rsx! {
        div { class: "stage-pane clear", role: "region", aria_label: "{state}",
            div { class: "stage-pbody clear",
                div { class: "stage-main",
                    div { class: "stage-qn", "{vm.text}" }
                    if let Some(c) = vm.card.as_ref() { div { class: "stage-dec warn", "{c}" } }
                    if vm.answer_keys_off { div { class: "stage-dim", "Answer keys are off." } }
                    if !vm.setup.is_empty() {
                        // Row 7: the setup checklist (first-run), the classic rail card's items.
                        div { class: "stage-setup", role: "list", aria_label: "setup",
                            div { class: "stage-dim", "Setup · click a step to open its page" }
                            for (i , r) in vm.setup.iter().enumerate() {
                                {
                                    let page = r.page;
                                    rsx! {
                                        div {
                                            key: "{i}",
                                            class: "stage-tr click",
                                            role: "listitem",
                                            onclick: move |_| onpage.call(page),
                                            b { "{i + 1}" }
                                            span { "{r.title}" }
                                            span { class: "setup-status setup-{r.tone.class()}", "{r.status}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    for (i , d) in vm.digest.iter().enumerate() {
                        div { key: "{i}", class: "stage-line-t", "{d}" }
                    }
                    if vm.blocks.is_empty() {
                        for (k , n) in vm.moving_rows.iter().copied() {
                            div { key: "{k.word()}", class: "stage-tr",
                                span { class: fleet_class(k) }
                                b { "{n}" }
                                span { "{k.word()}" }
                            }
                        }
                    }
                }
                // C6: the frame under the card: what moves, what was handled, what is next.
                if !vm.blocks.is_empty() {
                    div { class: "stage-clear-more",
                        for b in vm.blocks.iter() { {block_el(b, onchip)} }
                    }
                }
            }
            if let Some(n) = notice { {notice_el(n, onchip)} }
            div { class: "stage-acts", role: "toolbar", aria_label: "actions",
                {chips_el(&vm.start, onchip)}
            }
        }
    }
}

/// Chips as a fragment, one loop for the start chips and the keys of every block.
fn chips_el(chips: &[crate::stage::pane::Chip], onchip: EventHandler<KeyChord>) -> Element {
    rsx! {
        for c in chips.iter() { {chip_el(c, onchip)} }
    }
}

/// One block of the frame under the card (C6): a cap and its head, rows, keys at its foot.
fn block_el(b: &ClearBlock, onchip: EventHandler<KeyChord>) -> Element {
    let cap = b.kind.cap();
    rsx! {
        div { key: "{cap}", class: "stage-blk clear-blk", role: "group", aria_label: "{cap}",
            div { class: "stage-bh",
                span { class: "stage-cap", "{cap}" }
                span { class: "spacer" }
                if !b.head.is_empty() { span { class: "stage-age", "{b.head}" } }
            }
            if b.rows.is_empty() { div { class: "stage-dim pad", "{b.empty}" } }
            div { class: "clear-rows", role: "list",
                for (i , r) in b.rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-tr first" } else { "stage-tr" }, role: "listitem",
                        if let Some(k) = r.mark { span { class: fleet_class(k) } }
                        if !r.lead.is_empty() { b { class: "clear-lead", "{r.lead}" } }
                        span { class: "stage-path", "{r.title}" }
                        if !r.note.is_empty() { span { class: "stage-dim xs", "{r.note}" } }
                        if !r.age.is_empty() { span { class: "stage-age", "{r.age}" } }
                    }
                }
            }
            if !b.chips.is_empty() {
                div { class: "clear-keys", {chips_el(&b.chips, onchip)} }
            }
        }
    }
}

/// The first-run card (§9.7, `ui.stage_intro`): drawn over the stage while it is due. The
/// words are [`IntroVm`]'s; `Esc` or the button closes it ([`crate::stage::clear::dismiss_intro`]).
#[component]
pub fn IntroCard(vm: IntroVm, onclose: EventHandler<()>) -> Element {
    rsx! {
        div { class: "stage-intro-scrim",
            div { class: "stage-intro", role: "dialog", aria_label: "{vm.title}",
                h2 { "{vm.title}" }
                div { class: "stage-dim", "{vm.lead}" }
                div { class: "stage-intro-rows", role: "table",
                    div { class: "stage-intro-row head", role: "row",
                        span { "Old key" }
                        span { "It was" }
                        span { "Now" }
                    }
                    for (i , r) in vm.rows.iter().enumerate() {
                        div { key: "{i}", class: "stage-intro-row", role: "row",
                            b { "{r[0]}" }
                            span { "{r[1]}" }
                            span { "{r[2]}" }
                        }
                    }
                }
                p { class: "stage-intro-typed", "{vm.typed}" }
                div { class: "stage-intro-queue",
                    for (k , w) in vm.queue.iter() {
                        span { class: "stage-key", b { "{k}" } "{w}" }
                    }
                }
                div { class: "stage-intro-foot",
                    span { class: "stage-key click", role: "button", aria_label: "{vm.close}, close",
                        onclick: move |_| onclose.call(()),
                        b { "{vm.close}" }
                        "close"
                    }
                }
            }
        }
    }
}
