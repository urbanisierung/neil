//! The stage without an item (stage-spec §17 rows 1 to 7): Clear, Filtered, Stale.
//! Mapping only: `ClearVm` has the words.
use super::stage::{chip_el, notice_el};
use crate::{
    KeyChord,
    stage::{NoticeVm, clear::ClearVm, line::FleetKind},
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
) -> Element {
    let state = vm.state.word();
    rsx! {
        div { class: "stage-pane clear", role: "region", aria_label: "{state}",
            div { class: "stage-pbody clear",
                div { class: "stage-main",
                    div { class: "stage-qn", "{vm.text}" }
                    if let Some(c) = vm.card.as_ref() { div { class: "stage-dec warn", "{c}" } }
                    if vm.answer_keys_off { div { class: "stage-dim", "Answer keys are off." } }
                    for (i , d) in vm.digest.iter().enumerate() {
                        div { key: "{i}", class: "stage-line-t", "{d}" }
                    }
                    for (k , n) in vm.moving_rows.iter().copied() {
                        div { key: "{k.word()}", class: "stage-tr",
                            span { class: fleet_class(k) }
                            b { "{n}" }
                            span { "{k.word()}" }
                        }
                    }
                }
            }
            if let Some(n) = notice { {notice_el(n, onchip)} }
            div { class: "stage-acts", role: "toolbar", aria_label: "actions",
                for c in vm.start.iter() { {chip_el(c, onchip)} }
            }
        }
    }
}
