//! The blocks of a watched session's pane (stage-spec §7.1, §7.2, §7.4): one
//! `WatchedBlock` component matching on the `Block` enum. Mapping only: every word and
//! every age text comes from `stage::cloud_pane` (the view-models); nothing here reads the
//! clock, the session or the key registry. A cap is a chip the view-model made, so a key
//! that cannot act is not here.
use super::stage::chip_el;
use crate::{
    KeyChord,
    stage::{
        activity::CheckResult,
        cloud_pane::{ActivityBlock, AwayCard, NoLinkCard},
        pane::Block,
        reach::RowSource,
    },
};
use dioxus::prelude::*;

/// The head of a block: its name on the left, the ages of its sources on the right (§7.1).
pub(super) fn head_row(title: &str, right: &str) -> Element {
    rsx! {
        div { class: "stage-bh",
            span { class: "stage-cap", "{title}" }
            span { class: "spacer" }
            if !right.is_empty() { span { class: "stage-age", "{right}" } }
        }
    }
}

fn tag_class(s: RowSource) -> &'static str {
    match s {
        RowSource::Neil => "stage-atag neil",
        RowSource::Github => "stage-atag github",
        RowSource::Cloud => "stage-atag cloud",
    }
}

fn result_class(r: CheckResult) -> &'static str {
    match r {
        CheckResult::Passed => "stage-res ok",
        CheckResult::Failed => "stage-res bad",
        CheckResult::Running => "stage-res run",
        _ => "stage-res",
    }
}

fn activity(a: ActivityBlock, onchip: EventHandler<KeyChord>) -> Element {
    rsx! {
        div { class: if a.fills { "stage-blk w fill" } else { "stage-blk w" }, role: "group", aria_label: "activity",
            {head_row("Activity", &a.head)}
            if let Some(t) = a.archived.as_ref() { div { class: "stage-line-t", "{t}" } }
            if let Some(e) = a.empty.as_ref() { div { class: "stage-dim pad", "{e}" } }
            div { class: "stage-rows", role: "log", aria_label: "activity rows",
                for (i , r) in a.rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-ar first" } else { "stage-ar" },
                        span { class: "stage-at", "{r.time}" }
                        span { class: tag_class(r.source), "{r.source.tag()}" }
                        span { class: "stage-path", "{r.text}" }
                    }
                }
            }
            if !a.foot.is_empty() {
                div { class: "stage-foot",
                    span { "{a.foot}" }
                    span { class: "spacer" }
                    for c in a.keys.iter() { {chip_el(c, onchip)} }
                }
            }
        }
    }
}

fn away(c: AwayCard, onchip: EventHandler<KeyChord>) -> Element {
    let press = |chip: &crate::stage::pane::Chip| {
        let ch = chip.chords.first().cloned();
        move |_| {
            if let Some(ch) = ch.clone() {
                onchip.call(ch);
            }
        }
    };
    rsx! {
        div { class: "stage-dec away", role: "group", aria_label: "{c.head}",
            div { class: "stage-ah",
                span { class: "stage-mark asks" }
                span { class: "stage-cap red", "{c.head}" }
                span { class: "spacer" }
                if !c.wait.is_empty() { span { class: "stage-age", "{c.wait}" } }
            }
            div { class: "stage-aq", "{c.title}" }
            div { class: "stage-dim wrap", "{c.note}" }
            div { class: if c.one_row { "stage-abtns one" } else { "stage-abtns" },
                div {
                    class: "stage-abtn click",
                    role: "button",
                    aria_label: "{c.open.cap} {crate::stage::cloud_pane::OPEN_WORDS}",
                    onclick: press(&c.open),
                    b { "{c.open.cap}" }
                    span { "{crate::stage::cloud_pane::OPEN_WORDS}" }
                }
                if let Some(a) = c.attach.as_ref() {
                    div {
                        class: "stage-abtn2 click",
                        role: "button",
                        aria_label: "{a.cap} {crate::stage::cloud_pane::ATTACH_WORDS}",
                        onclick: press(a),
                        b { "{a.cap}" }
                        span { "{crate::stage::cloud_pane::ATTACH_WORDS}" }
                        if !c.one_row { span { class: "stage-cmd", "{crate::stage::cloud_pane::ATTACH_CMD}" } }
                    }
                }
            }
            if let Some(t) = c.attach_off { div { class: "stage-dim wrap", "{t}" } }
            div { class: "stage-dim wrap", "{c.foot}" }
        }
    }
}

fn no_link(c: NoLinkCard, onchip: EventHandler<KeyChord>) -> Element {
    let press = c.pr.as_ref().and_then(|p| p.chords.first().cloned());
    rsx! {
        div { class: "stage-dec nolink", role: "group", aria_label: "{c.head}",
            div { class: "stage-ah",
                span { class: "stage-mark quiet" }
                span { class: "stage-cap", "{c.head}" }
                span { class: "spacer" }
                if !c.wait.is_empty() { span { class: "stage-age", "{c.wait}" } }
            }
            div { class: "stage-aq", "{c.title}" }
            div { class: "stage-dim wrap", "{c.note}" }
            if let Some(p) = c.pr.as_ref() {
                div { class: "stage-abtns one",
                    div {
                        class: "stage-abtn2 click",
                        role: "button",
                        aria_label: "{p.cap} {crate::stage::cloud_pane::NO_LINK_PR_WORDS}",
                        onclick: move |_| {
                            if let Some(ch) = press.clone() {
                                onchip.call(ch);
                            }
                        },
                        b { "{p.cap}" }
                        span { "{crate::stage::cloud_pane::NO_LINK_PR_WORDS}" }
                    }
                }
            }
            div { class: "stage-dim wrap", "{c.foot}" }
        }
    }
}

/// A block of a watched pane: what it did, its last message, Activity, Checks, Commits,
/// Set aside and the away card.
#[component]
pub fn WatchedBlock(b: Block, onchip: EventHandler<KeyChord>) -> Element {
    match b {
        Block::Said(v) => rsx! {
            div { class: "stage-blk w", role: "group", aria_label: "{v.title}",
                {head_row(v.title, &v.head)}
                for (i , p) in v.paras.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-line-t" } else { "stage-line-t dim" }, "{p}" }
                }
            }
        },
        Block::Activity(a) => activity(a, onchip),
        Block::Checks(c) => rsx! {
            div { class: "stage-blk w", role: "group", aria_label: "checks",
                {head_row("Checks", &c.head)}
                for (i , r) in c.rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-tr tall first" } else { "stage-tr tall" },
                        span { class: result_class(r.result), "{r.result.word()}" }
                        span { class: "stage-path", "{r.name}" }
                        if !r.meta.is_empty() { span { class: "stage-mono dim", "{r.meta}" } }
                    }
                }
            }
        },
        Block::Commits(c) => rsx! {
            div { class: "stage-blk w", role: "group", aria_label: "commits",
                {head_row("Commits", &c.head)}
                for (i , r) in c.rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-tr tall first" } else { "stage-tr tall" },
                        span { class: "stage-sha", "{r.sha}" }
                        span { class: "stage-path", "{r.subject}" }
                        if !r.time.is_empty() { span { class: "stage-dim", "{r.time}" } }
                    }
                }
            }
        },
        Block::Aside(rows) => rsx! {
            div { class: "stage-blk w", role: "group", aria_label: "set aside",
                {head_row("Set aside", crate::stage::cloud_pane::ASIDE_HEAD)}
                for (i , r) in rows.iter().enumerate() {
                    div { key: "{i}", class: if i == 0 { "stage-tr aside first" } else { "stage-tr aside" },
                        span { class: "stage-aside-t", "{r.title}" }
                        span { class: if r.moving { "stage-aside-s ok" } else { "stage-aside-s" }, "{r.said}" }
                    }
                }
            }
        },
        Block::Away(c) => away(c, onchip),
        Block::NoLink(c) => no_link(c, onchip),
        Block::NoPr(t) => rsx! {
            div { class: "stage-dim pad", role: "note", "{t}" }
        },
        _ => rsx! {},
    }
}

#[cfg(test)]
mod tests {
    use super::super::stage::Pane;
    use crate::stage::{cloud_pane::fixture::World, pane::PaneVm};
    use dioxus::prelude::*;
    use dioxus_native::{DioxusDocument, DocumentConfig};

    thread_local! {
        static VM: std::cell::RefCell<Option<PaneVm>> = const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn Host() -> Element {
        let vm = VM.with_borrow(|v| v.clone()).expect("a view-model");
        rsx! { div { id: "host", Pane { vm, notice: None, onchip: |_| {} } } }
    }

    fn html(vm: PaneVm) -> String {
        VM.set(Some(vm));
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("host");
        d.get_node(id).unwrap().outer_html()
    }

    /// I19 with the real components: the rendered tree of a watched pane has no word of a
    /// terminal, no answer key and no key of a send route.
    #[test]
    fn the_rendered_watched_pane_has_no_terminal_word_and_no_forbidden_key() {
        let mut w = World::ask();
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let page = html(w.vm_at(width, h));
            let lower = page.to_lowercase();
            for bad in ["terminal", "tail", "live"] {
                assert!(!lower.contains(bad), "{bad} at {width}");
            }
            // The away card and its two buttons; heads with the age of their sources.
            assert!(page.contains("ANSWER ON CLAUDE.AI"), "{width}");
            assert!(page.contains("Open on claude.ai and answer there"));
            assert!(page.contains("Attach here…"));
            assert!(page.contains("cloud 12s ago · github 41s ago"));
            for no in [
                "Nothing selected",
                "Will send",
                "Alt+T",
                "Alt+X",
                "Alt+H",
                "Ctrl+Shift+T",
                "Shift+X",
                "terminate",
            ] {
                assert!(!page.contains(no), "{no} at {width}");
            }
            // Caps drawn in the action row: none of the forbidden keys.
            let row = (page.split("aria-label=\"actions\"").nth(1)).unwrap_or_default();
            for cap in [
                "<b>i</b>", "<b>t</b>", "<b>f</b>", "<b>b</b>", "<b>o</b>", "<b>y</b>", "<b>n</b>",
            ] {
                assert!(!row.contains(cap), "{cap} at {width}");
            }
        }
        // Without attach the card says why, once, and draws no Shift+D.
        w.st.attach_unavailable = vec!["default".to_string()].into_iter().collect();
        let page = html(w.vm_at(1440.0, 900.0));
        assert!(page.contains("Attach here is not available for this login."));
        assert!(!page.contains("<b>Shift+D</b>"));
    }

    /// Node budget: a watched pane is a screen of rows, not a document.
    #[test]
    fn a_watched_pane_stays_under_a_node_budget() {
        let page = html(World::ask().vm_at(1440.0, 900.0));
        let n = page.matches('<').count() - page.matches("</").count();
        assert!(n <= 600, "{n} nodes");
    }
}
