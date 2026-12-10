//! Stage layout components (docs/design/redesign/stage-spec.md §5, §15). Mapping only: the
//! Line's content, drop order and wording come from `crate::stage::line`.
//!
//! One `Line` component for the whole row (PLAN.md rule 4); its props are the fitted
//! `LineVm`, which is `PartialEq`, so dioxus skips the row while the value is unchanged.
use crate::{
    Action,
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

/// What a click on a Line target does. The stage has its own reducer: a target that is a
/// stage act presses that act's chord (as a chip does), so the menu, the lenses and the
/// filter open on the stage itself. The classic `Action`s (`SlashPicker`, `GoView`, `Select`)
/// changed only the classic state the stage does not draw: the menu said "needs a live Claude
/// session" for every session, and the counts did nothing.
#[derive(Clone, Debug, PartialEq)]
enum Go {
    Chord(&'static str),
    Row(neil_core::SessionId),
    Act(Action),
}

fn go_of(t: &LineTarget) -> Option<Go> {
    Some(match t {
        LineTarget::Menu => Go::Chord("ctrl+p"),
        LineTarget::Queue | LineTarget::Handled => Go::Chord("alt+g"),
        LineTarget::Sessions => Go::Chord("alt+s"),
        LineTarget::Profiles => Go::Chord("shift+p"),
        LineTarget::Filter => Go::Chord("/"),
        LineTarget::Ledger => Go::Chord("alt+l"),
        LineTarget::Settings => Go::Chord("ctrl+,"),
        LineTarget::Setup => Go::Act(Action::OpenSetup(None)),
        LineTarget::Integrations => Go::Act(Action::OpenIntegrations(None)),
        LineTarget::Item(k) => match k.kind {
            ItemKind::Ask | ItemKind::Stuck => Go::Row(k.id.parse().ok()?),
            ItemKind::Pr => Go::Chord("alt+r"),
            // No screen for these yet: not clickable (no pointer cursor either).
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
    let stage = try_consume_context::<super::app::StageHandlers>();
    let go = move |t: LineTarget| match go_of(&t) {
        Some(Go::Act(a)) => onaction.call(a),
        Some(Go::Chord(c)) => {
            if let (Some(h), Ok(chord)) = (stage.as_ref(), c.parse::<KeyChord>()) {
                h.chip.call(chord);
            }
        }
        Some(Go::Row(id)) => {
            if let Some(h) = stage.as_ref() {
                h.click.call(crate::stage::Click::Row(id));
            }
        }
        None => {}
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
                            class: if go_of(&n.target()).is_some() { "stage-next-item click" } else { "stage-next-item" },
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

// ---------------------------------------------------------------------------------------
// The pane (stage-spec §4.3, §4.4, §6.1, §9.7). Mapping only: `PaneVm` has the words.
// ---------------------------------------------------------------------------------------

use super::stage_hosted::HostedBlock;
use crate::{
    KeyChord,
    rail::Mark,
    stage::{
        NoticeVm,
        pane::Block,
        pane::{ActionRow as RowVm, Chip, ChipRole, Col, HeadTone, PaneVm, Placed},
        watch_pane::{StateBlockVm, StateTone},
    },
};

/// One chip as an element: the cap and its words. A click presses the chip's first chord;
/// an inert chip is dim and does nothing.
pub(super) fn chip_el(c: &Chip, onchip: EventHandler<KeyChord>) -> Element {
    let chord = c.chords.first().cloned();
    let inert = c.inert;
    let class = match (inert, c.primary) {
        (true, _) => "stage-key dim",
        (false, true) => "stage-key click primary",
        (false, false) => "stage-key click",
    };
    let label = c.aria();
    rsx! {
        span {
            key: "{c.action}{c.cap}",
            class,
            role: "button",
            aria_label: "{label}",
            aria_disabled: "{inert}",
            onclick: move |_| {
                if let (false, Some(ch)) = (inert, chord.clone()) {
                    onchip.call(ch);
                }
            },
            if !c.cap.is_empty() { b { "{c.cap}" } }
            span { "{c.label}" }
        }
    }
}

/// The notice (§4.2): right 12, top 4 under the Line, 36 high. Reading: 500 wide (mockup 45
/// draws it so; its longest sentence does not fit 400); the accent word, the words
/// and, when the notice names the way back, its key as a boxed cap (mockup round8 45). A
/// click on the cap presses the key.
pub(super) fn notice_el(n: NoticeVm, onchip: EventHandler<KeyChord>) -> Element {
    let chord = n.cap.and_then(|(c, _)| c.parse::<KeyChord>().ok());
    let label = match n.cap {
        Some((c, w)) => format!("{} {} {} {c} {w}", n.lead, n.subject, n.text),
        None => format!("{} {} {}", n.lead, n.subject, n.text),
    };
    rsx! {
        div { class: "stage-notice", role: "status", aria_label: "{label}",
            if !n.lead.is_empty() { span { class: "stage-nlead", "{n.lead}" } }
            if !n.subject.is_empty() { span { class: "stage-nsub", "{n.subject}" } }
            if !n.text.is_empty() { span { class: "stage-ntext", "{n.text}" } }
            span { class: "spacer" }
            if let Some((cap, words)) = n.cap {
                span {
                    class: "stage-key click",
                    role: "button",
                    aria_label: "{cap}, {words}",
                    onclick: move |_| {
                        if let Some(ch) = chord.clone() {
                            onchip.call(ch);
                        }
                    },
                    b { "{cap}" }
                    span { "{words}" }
                }
            }
        }
    }
}

/// The action row: chips, left to right. `.` and `,` keep their place at the end.
#[component]
pub fn ActionRow(row: RowVm, onchip: EventHandler<KeyChord>) -> Element {
    rsx! {
        div { class: "stage-acts", role: "toolbar", aria_label: "actions",
            if let Some(q) = row.quiet {
                span { class: "stage-dim", "{q}" }
            }
            for c in row.chips.iter().filter(|c| c.role == ChipRole::Act) {
                {chip_el(c, onchip)}
            }
            span { class: "spacer" }
            for c in row.chips.iter().filter(|c| c.role != ChipRole::Act) {
                {chip_el(c, onchip)}
            }
        }
    }
}

pub(super) fn mark_class(m: Mark) -> &'static str {
    match m {
        Mark::Blocked => "stage-mark asks",
        Mark::Stuck => "stage-mark stuck",
        Mark::Ready => "stage-mark review",
        Mark::Flowing => "stage-mark moving",
        Mark::Rest => "stage-mark quiet",
    }
}

/// The head: the watch pane's own look (`focus`), and 28 px high in a Focus stage (`fh`).
fn head_class(t: HeadTone, watch: bool, focus_head: bool) -> &'static str {
    match (t, watch, focus_head) {
        (HeadTone::Session, true, _) => "stage-phead focus",
        (HeadTone::Session, false, false) => "stage-phead",
        (HeadTone::Session, false, true) => "stage-phead fh",
        (HeadTone::Neutral, _, false) => "stage-phead kind",
        (HeadTone::Neutral, _, true) => "stage-phead kind fh",
        (HeadTone::Warn, _, false) => "stage-phead warnh",
        (HeadTone::Warn, _, true) => "stage-phead warnh fh",
        (HeadTone::Green, _, false) => "stage-phead done",
        (HeadTone::Green, _, true) => "stage-phead done fh",
    }
}

fn block_tag(b: &Block) -> &'static str {
    match b {
        Block::Decision(_) => "decision",
        Block::Reason(_) => "reason",
        Block::Handled(_) => "handled",
        Block::Recap(_) => "recap",
        Block::Changed { .. } => "changed",
        Block::Terminal(_) => "terminal",
        Block::Live(_) => "live",
        Block::Snapshot(_) => "snapshot",
        Block::Facts { .. } => "facts",
        Block::UpNext(_) => "upnext",
        Block::Activity(_) => "activity",
        Block::Checks(_) => "checks",
        Block::Commits(_) => "commits",
        Block::Said(s) => s.title,
        Block::Away(_) => "away",
        Block::Aside(_) => "aside",
        Block::NoLink(_) => "nolink",
        Block::Stuck(_) => "stuck",
        Block::NoPr(_) => "nopr",
        Block::StateToday(_) => "statetoday",
        Block::TypeInto(_) => "typeinto",
    }
}

/// One column of blocks. In the main column a Changed block that sits beside the recap
/// shares a row with it (§6.1).
fn column(blocks: &[&Placed], onchip: EventHandler<KeyChord>) -> Element {
    let mut out: Vec<Element> = Vec::new();
    let mut i = 0;
    while i < blocks.len() {
        let b = &blocks[i].block;
        let beside = matches!(
            blocks.get(i + 1).map(|p| &p.block),
            Some(Block::Changed {
                beside_recap: true,
                ..
            })
        );
        if matches!(b, Block::Recap(_)) && beside {
            let (r, c) = (b.clone(), blocks[i + 1].block.clone());
            out.push(rsx! {
                div { key: "pair{i}", class: "stage-pair",
                    HostedBlock { key: "r{i}", b: r, onchip }
                    HostedBlock { key: "c{i}", b: c, onchip }
                }
            });
            i += 2;
        } else {
            let b = b.clone();
            // The away card has the foot of its column, at the place of the decision card.
            if i > 0 && matches!(b, Block::Away(_) | Block::NoLink(_) | Block::Stuck(_)) {
                out.push(rsx! { div { key: "gap{i}", class: "stage-gap" } });
            }
            out.push(rsx! { HostedBlock { key: "{block_tag(&b)}", b, onchip } });
            i += 1;
        }
    }
    rsx! { for e in out { {e} } }
}

/// The state block of the watch pane (§7.3): mark, the state word in 20 px, its detail.
pub(super) fn state_el(b: &StateBlockVm) -> Element {
    let class = match b.tone {
        StateTone::Moving => "stage-state moving",
        StateTone::Asks => "stage-state asks",
        StateTone::Warn => "stage-state warn",
        StateTone::Plain => "stage-state",
    };
    rsx! {
        div { class: "stage-stblock", role: "group", aria_label: "state: {b.word}",
            if let Some(m) = b.mark { span { class: mark_class(m) } }
            span { class, "{b.word}" }
            if !b.info.is_empty() { span { class: "stage-stinfo", "{b.info}" } }
        }
    }
}

/// One pane: head, body (main | right), the lock bar, the notice and the action row; the
/// field, why view, dot list and confirm draw over the body. One component for every
/// kind of object: the enum inside decides (PLAN rule 4).
#[component]
pub fn Pane(vm: PaneVm, notice: Option<NoticeVm>, onchip: EventHandler<KeyChord>) -> Element {
    let h = &vm.head;
    let main: Vec<&Placed> = vm
        .blocks
        .iter()
        .filter(|p| vm.compact || p.col == Col::Main)
        .collect();
    let main2: Vec<&Placed> = vm
        .blocks
        .iter()
        .filter(|p| !vm.compact && p.col == Col::Main2)
        .collect();
    let right: Vec<&Placed> = vm
        .blocks
        .iter()
        .filter(|p| !vm.compact && p.col == Col::Right)
        .collect();
    // §16: the region is labelled by its title.
    let label = h.title.clone();
    // The watch pane (§7.3): the only pane with a state block.
    let watch = vm.state.is_some();
    rsx! {
        div { class: "stage-pane", role: "region", aria_label: "{label}",
            div { class: head_class(h.tone, watch, vm.focus_head),
                // The watch pane's head has the number of the pane first (§7.3; mockup 42).
                if watch { span { class: "stage-pos", "{h.position}" } }
                if let Some(m) = h.mark { span { class: mark_class(m) } }
                if let Some(w) = h.boxed { span { class: "stage-kword", "{w}" } }
                if !watch { span { class: "stage-pos", "{h.position}" } }
                span { class: "stage-ttl", "{h.title}" }
                if h.cloud { span { class: "stage-kword cloud", if h.github_only { "GITHUB ONLY" } else { "CLOUD" } } }
                if !h.repo.is_empty() { span { class: "stage-dim", "{h.repo}" } }
                if !h.profile.is_empty() { span { class: "stage-dim", "{h.profile}" } }
                if !h.runs_on.is_empty() { span { class: "stage-dim", "{h.runs_on}" } }
                if let Some(n) = h.pr { span { class: "stage-dim", "PR #{n}" } }
                span { class: "spacer" }
                // The notice is drawn over the right of the head (§4.2): what it would cover
                // is left out while it stays.
                if notice.is_none() {
                    for n in h.notes.iter() { span { key: "{n}", class: "stage-note", "{n}" } }
                    if !h.because.is_empty() { span { class: "stage-because", "{h.because}" } }
                }
            }
            // The strip of a session pane in Focus (§8.2): the view-model's, one component.
            if let Some(sv) = vm.strip.clone() { super::strip::Strip { s: sv, onchip } }
            // A visit's note (§8.2 R6): drawn once, under the head of the pane it is on.
            if let Some(n) = vm.visit.as_ref().and_then(|v| v.note) {
                div { class: "stage-vnote", role: "status", "{n}" }
            }
            if let Some(sb) = vm.state.as_ref() { {state_el(sb)} }
            if let Some(pr) = vm.pr.clone() {
                super::stage_pr::PrBody { vm: pr, compact: vm.compact, right_px: vm.right_px }
            } else if let Some(o) = vm.other.clone() {
                super::stage_other::OtherBody { vm: o, compact: vm.compact, right_px: vm.right_px }
            } else {
            div { class: "stage-pbody",
                div { class: if vm.compact || vm.short { "stage-main" } else { "stage-main tall" },
                    if main2.is_empty() {
                        {column(&main, onchip)}
                    } else {
                        div { class: "stage-mcols",
                            div { class: "stage-mcol", {column(&main, onchip)} }
                            div { class: "stage-mcol two", {column(&main2, onchip)} }
                        }
                    }
                }
                if let Some(w) = vm.wide.as_ref() { super::stage_wide::WideColumn { w: w.clone() } }
                if !right.is_empty() {
                    div {
                        class: if watch { "stage-side w watch" } else if h.cloud { "stage-side w" } else { "stage-side" },
                        style: if vm.right_px > 0 { format!("width: {}px;", vm.right_px) } else { String::new() },
                        {column(&right, onchip)}
                    }
                }
            }
            }
            if let Some(f) = vm.field.as_ref() {
                div { class: "stage-over field", role: "dialog", aria_label: "{f.title}",
                    div { class: "stage-cap", "{f.title}" }
                    div { class: "stage-fld", "{f.text}" }
                    div { class: "stage-hints",
                        for c in f.hint.iter() { {chip_el(c, onchip)} }
                    }
                }
            }
            if let Some(w) = vm.why.as_ref() {
                div { class: "stage-over", role: "dialog", aria_label: "why it is here",
                    div { class: "stage-cap", "{w.head}" }
                    for (i, l) in w.lines.iter().enumerate() { div { key: "{i}", "{l}" } }
                }
            }
            if let Some(d) = vm.dot.as_ref() {
                div { class: "stage-over", role: "menu", aria_label: "all actions",
                    for r in d.rows.iter() {
                        div {
                            key: "{r.chip.action}",
                            class: if r.chosen { "stage-dotrow on" } else { "stage-dotrow" },
                            role: "menuitem",
                            {chip_el(&r.chip, onchip)}
                        }
                    }
                    if let Some(n) = d.note.as_ref() { div { class: "stage-dim", "{n}" } }
                }
            }
            if let Some(c) = vm.confirm.as_ref() {
                div { class: "stage-confirm", role: "dialog", aria_label: "confirm",
                    "{c}"
                }
            }
            if let Some(l) = vm.lock.as_ref().filter(|l| !l.in_card) {
                div { class: "stage-lock", role: "status", "{l.text}" }
            }
            if let Some(b) = crate::stage::pane::behind_text(&vm.behind) {
                div { class: "stage-behind", "{b}" }
            }
            if let Some(n) = notice { {notice_el(n, onchip)} }
            ActionRow { row: vm.actions.clone(), onchip }
            // The short pane of a visit (§8.3): the same component, over the top rows of
            // this pane. It is absolute: nothing under it moves (I14).
            if let Some(i) = vm.inset.clone() { super::strip::Short { vm: *i, notice: None, onchip } }
        }
    }
}

#[cfg(test)]
mod go_tests {
    use super::*;
    use crate::stage::keys::{Scope, act};

    /// Every chord a Line target presses is bound to the act it means on the stage's
    /// Normal scope, so a click never silently resolves to nothing.
    #[test]
    fn line_chords_are_the_stage_acts() {
        for (t, want) in [
            (LineTarget::Menu, &act::MENU),
            (LineTarget::Queue, &act::LENS_QUEUE),
            (LineTarget::Handled, &act::LENS_QUEUE),
            (LineTarget::Sessions, &act::LENS_SESSIONS),
            (LineTarget::Profiles, &act::PROFILE),
            (LineTarget::Ledger, &act::LENS_LEDGER),
            (LineTarget::Settings, &act::SETTINGS),
        ] {
            let Some(Go::Chord(c)) = go_of(&t) else {
                panic!("{t:?}")
            };
            let chord: KeyChord = c.parse().unwrap();
            assert_eq!(
                Scope::Normal.resolve(&chord).map(|a| a.name),
                Some(want.name),
                "{t:?} presses {c}"
            );
        }
        assert!(matches!(go_of(&LineTarget::Setup), Some(Go::Act(_))));
    }
}
