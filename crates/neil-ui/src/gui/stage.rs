//! Stage layout components (docs/design/redesign/stage-spec.md §5, §15). Mapping only: the
//! Line's content, drop order and wording come from `crate::stage::line`.
//!
//! One `Line` component for the whole row (PLAN.md rule 4); its props are the fitted
//! `LineVm`, which is `PartialEq`, so dioxus skips the row while the value is unchanged.
use crate::{
    Action,
    registry::ViewId,
    stage::{
        line::{FleetKind, LineTarget, LineVm, Tone, aria_label, kind_tag},
        queue::ItemKind,
    },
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

/// The nearest existing action of a click target. The Queue lens, the Handled list and the
/// filter field do not exist as actions yet: the Queue lens and Handled go to the Sessions
/// view, the filter opens the fleet filter. Items other than sessions have no screen yet
/// (pull requests go to the PRs view).
fn action_of(t: &LineTarget) -> Option<Action> {
    Some(match t {
        LineTarget::Menu => Action::SlashPicker,
        LineTarget::Queue | LineTarget::Handled | LineTarget::Sessions => {
            Action::GoView(ViewId::Sessions)
        }
        LineTarget::Profiles => Action::ProfilePicker,
        LineTarget::Filter => Action::Filter,
        LineTarget::Ledger => Action::GoView(ViewId::Ledger),
        LineTarget::Item(k) => match k.kind {
            ItemKind::Ask | ItemKind::Stuck => Action::Select(k.id.parse().ok()?),
            ItemKind::Pr => Action::GoView(ViewId::Prs),
            ItemKind::Neil | ItemKind::Run | ItemKind::Config => return None,
        },
    })
}

fn kind_mark(k: ItemKind) -> &'static str {
    match k {
        ItemKind::Ask => "stage-mark asks",
        _ => "stage-mark stuck",
    }
}

fn fleet_mark(k: FleetKind) -> &'static str {
    match k {
        FleetKind::Moving => "stage-mark moving",
        FleetKind::Review => "stage-mark review",
        FleetKind::Quiet => "stage-mark quiet",
    }
}

/// The Line: menu button, mode word, total, kinds, opened, fleet, profiles, source age,
/// chips, next, usage.
#[component]
pub fn Line(vm: LineVm, onaction: EventHandler<Action>) -> Element {
    let label = aria_label(&vm);
    let go = move |t: LineTarget| {
        if let Some(a) = action_of(&t) {
            onaction.call(a);
        }
    };
    let total = vm.total_text();
    let (menu, total_t, opened_t, profiles_t, usage_t) = (
        vm.menu_target(),
        vm.total_target(),
        vm.opened_target(),
        vm.profiles_target(),
        vm.usage_target(),
    );
    rsx! {
        div { class: "stage-line", role: "status", aria_label: "{label}",
            span {
                class: "stage-menu click",
                onclick: move |_| go(menu.clone()),
                "Neil ▾"
            }
            span { class: "stage-mode", "{vm.mode}" }
            span { class: "stage-total click", onclick: move |_| go(total_t.clone()), "{total}" }
            for k in vm.kinds.iter() {
                span {
                    key: "{kind_tag(k.kind)}",
                    class: if k.dim { "stage-count click dim" } else { "stage-count click" },
                    onclick: {
                        let t = k.target();
                        move |_| go(t.clone())
                    },
                    if k.marked() { span { class: kind_mark(k.kind) } }
                    if !k.marked() { span { class: "stage-kind", "{kind_tag(k.kind)}" } }
                    b { "{k.number()}" }
                    if vm.words && k.marked() { span { "{k.word()}" } }
                    if k.here.is_some() { span { class: "stage-here", "{k.here_text(vm.words)}" } }
                }
            }
            if let Some(m) = vm.more_kinds {
                span {
                    class: "stage-count click",
                    onclick: {
                        let t = m.target();
                        move |_| go(t.clone())
                    },
                    "{m.text()}"
                }
            }
            if vm.opened > 0 {
                span { class: "stage-count click", onclick: move |_| go(opened_t.clone()),
                    span { class: "stage-kind", "opened" }
                    b { "{vm.opened}" }
                }
            }
            for f in vm.fleet.iter().copied() {
                span {
                    key: "{f.kind.word()}",
                    class: if f.dim { "stage-count click dim" } else { "stage-count click" },
                    onclick: {
                        let t = f.target();
                        move |_| go(t.clone())
                    },
                    span { class: fleet_mark(f.kind) }
                    b { "{f.number()}" }
                    if vm.words { span { "{f.kind.word()}" } }
                }
            }
            if !vm.profiles.is_empty() {
                span { class: "stage-profiles click", onclick: move |_| go(profiles_t.clone()),
                    for p in vm.profiles.iter() {
                        span {
                            key: "{p.name}",
                            class: if p.active { "stage-profile on" } else { "stage-profile" },
                            span { "{p.label}" }
                            b { "{p.n}" }
                        }
                    }
                }
            }
            if let Some(s) = vm.source.as_ref() {
                span { class: "stage-source", "{s}" }
            }
            for c in vm.chips.iter() {
                span {
                    key: "{c.text}",
                    class: if c.target.is_some() { "stage-chip click{tone_class(c.tone)}" } else { "stage-chip{tone_class(c.tone)}" },
                    onclick: {
                        let t = c.target.clone();
                        move |_| {
                            if let Some(t) = t.clone() {
                                go(t)
                            }
                        }
                    },
                    "{c.text}"
                }
            }
            if !vm.next.is_empty() {
                span { class: "stage-next",
                    span { class: "stage-cap", "next" }
                    for n in vm.next.iter() {
                        span {
                            key: "{n.key.id}",
                            class: "stage-next-item click",
                            onclick: {
                                let t = n.target();
                                move |_| go(t.clone())
                            },
                            span { class: "stage-kind", "{n.tag()}" }
                            "{n.text()}"
                        }
                    }
                    if vm.next_more > 0 { span { class: "stage-more", "+{vm.next_more}" } }
                }
            }
            span { class: "spacer" }
            if !vm.usage.is_empty() {
                span { class: "stage-usage click", onclick: move |_| go(usage_t.clone()),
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
