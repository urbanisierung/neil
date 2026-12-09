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
        cloud_pane::{ActivityBlock, AwayCard, NoLinkCard, StuckCard},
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

fn spent_class(k: crate::stage::watch_pane::Spent) -> &'static str {
    use crate::stage::watch_pane::Spent;
    match k {
        Spent::Working => "stage-tpart working",
        Spent::Waiting => "stage-tpart waiting",
        Spent::Idle => "stage-tpart idle",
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
                        span { class: "stage-path",
                            "{r.text}"
                            if let Some(x) = r.times.as_ref() { span { class: "stage-xn", " {x}" } }
                        }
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
                    if !c.open.cap.is_empty() { b { "{c.open.cap}" } }
                    span { "{crate::stage::cloud_pane::OPEN_WORDS}" }
                }
                if let Some(a) = c.attach.as_ref() {
                    div {
                        class: "stage-abtn2 click",
                        role: "button",
                        aria_label: "{a.cap} {crate::stage::cloud_pane::ATTACH_WORDS}",
                        onclick: press(a),
                        if !a.cap.is_empty() { b { "{a.cap}" } }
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
                        if !p.cap.is_empty() { b { "{p.cap}" } }
                        span { "{crate::stage::cloud_pane::NO_LINK_PR_WORDS}" }
                    }
                }
            }
            div { class: "stage-dim wrap", "{c.foot}" }
        }
    }
}

fn stuck(c: StuckCard, onchip: EventHandler<KeyChord>) -> Element {
    rsx! {
        div {
            class: if c.warn { "stage-dec away warn" } else { "stage-dec away calm" },
            role: "group",
            aria_label: "{c.head}",
            div { class: "stage-ah",
                span { class: if c.warn { "stage-mark stuck" } else { "stage-mark review" } }
                span { class: "stage-cap warn", "{c.head}" }
                span { class: "spacer" }
                if !c.wait.is_empty() { span { class: "stage-age", "{c.wait}" } }
            }
            div { class: "stage-aq", "{c.title}" }
            if !c.lead.is_empty() { div { class: "stage-dim wrap", "{c.lead}" } }
            if let Some(r) = c.reason.as_ref() { div { class: "stage-reason", "{r}" } }
            div { class: "stage-abtns",
                for (i , b) in c.buttons.iter().enumerate() {
                    {
                        let chord = b.chip.chords.first().cloned();
                        rsx! {
                            div {
                                key: "{b.chip.action}",
                                class: if i == 0 { "stage-abtn click" } else { "stage-abtn2 click" },
                                role: "button",
                                aria_label: "{b.chip.cap} {b.words}",
                                onclick: move |_| {
                                    if let Some(ch) = chord.clone() {
                                        onchip.call(ch);
                                    }
                                },
                                if !b.chip.cap.is_empty() { b { "{b.chip.cap}" } }
                                span { "{b.words}" }
                            }
                        }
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
                // The compact pane has one summary row in the place of the rows (§4.4).
                if c.rows.is_empty() && !c.summary.is_empty() {
                    div { class: "stage-tr tall first",
                        span { class: "stage-path", "{c.summary}" }
                    }
                }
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
        Block::Stuck(c) => stuck(c, onchip),
        Block::StateToday(t) => rsx! {
            div { class: "stage-blk w", role: "group", aria_label: "state today",
                // The side is 270 wide: the words of the record go under the name.
                span { class: "stage-cap", "State today" }
                div { class: "stage-dim xs", "{t.head}" }
                if let Some(e) = t.empty { div { class: "stage-dim pad", "{e}" } }
                if !t.bar.is_empty() {
                    div { class: "stage-tbar", role: "img", aria_label: "time in each state today",
                        for p in t.bar.iter() {
                            span {
                                key: "{p.kind.word()}",
                                class: spent_class(p.kind),
                                style: "flex-grow: {p.permille};",
                            }
                        }
                    }
                }
                for (i , r) in t.rows.iter().enumerate() {
                    div { key: "{r.word}", class: if i == 0 { "stage-kv first" } else { "stage-kv" },
                        span { class: "stage-path", "{r.word}" }
                        span { class: "stage-dim mono", "{r.time}" }
                    }
                }
            }
        },
        Block::TypeInto(t) => {
            let open = t.open.chords.first().cloned();
            let attach = t.attach.as_ref().and_then(|a| a.chords.first().cloned());
            rsx! {
                div { class: "stage-blk w typeinto", role: "group", aria_label: "to type into it",
                    span { class: "stage-cap", "{crate::stage::watch_pane::TYPE_INTO_HEAD}" }
                    div {
                        class: "stage-tirow click",
                        role: "button",
                        aria_label: "{t.open.cap} {t.open.label}",
                        onclick: move |_| {
                            if let Some(ch) = open.clone() {
                                onchip.call(ch);
                            }
                        },
                        if !t.open.cap.is_empty() { b { class: "stage-keycap", "{t.open.cap}" } }
                        span { "{t.open.label}" }
                    }
                    if let Some(a) = t.attach.as_ref() {
                        div {
                            class: "stage-tirow click",
                            role: "button",
                            aria_label: "{a.cap} {a.label}",
                            onclick: move |_| {
                                if let Some(ch) = attach.clone() {
                                    onchip.call(ch);
                                }
                            },
                            if !a.cap.is_empty() { b { class: "stage-keycap", "{a.cap}" } }
                            span { "{a.label}" }
                        }
                    }
                    if let Some(n) = t.note { div { class: "stage-dim wrap", "{n}" } }
                }
            }
        }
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

    use crate::stage::NoticeVm;

    thread_local! {
        static VM: std::cell::RefCell<Option<PaneVm>> = const { std::cell::RefCell::new(None) };
        static NOTICE: std::cell::RefCell<Option<NoticeVm>> = const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn Host() -> Element {
        let vm = VM.with_borrow(|v| v.clone()).expect("a view-model");
        let notice = NOTICE.with_borrow(|n| n.clone());
        rsx! { div { id: "host", Pane { vm, notice, onchip: |_| {} } } }
    }

    fn html(vm: PaneVm) -> String {
        NOTICE.set(None);
        render(vm)
    }

    fn render(vm: PaneVm) -> String {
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

    /// §7.6, mockup 49: the card of a failed session has the head, the reason in a box, the
    /// button that opens the page and the one that starts a session on its PR; no answer
    /// key and no word of a terminal.
    #[test]
    fn the_rendered_failed_card_has_its_reason_and_two_buttons() {
        let mut w = World::ask();
        w.views[0].facts.state = "cloud_failed".into();
        w.views[0].facts.light = neil_core::Light::Yellow;
        w.detail.events.push(crate::stage::cloud_pane::fixture::ev(
            9,
            "session.cloud_status",
            crate::stage::cloud_pane::fixture::NOW - 1000,
            serde_json::json!({"state": "cloud_failed", "detail": "git push rejected: fetch first."}),
        ));
        crate::stage::queue::refresh(&mut w.st, &w.views, crate::stage::cloud_pane::fixture::NOW);
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let page = html(w.vm_at(width, h));
            assert!(page.contains("FAILED ON CLAUDE.AI"), "{width}");
            assert!(page.contains("It stopped with an error."));
            assert!(page.contains("stage-reason"));
            assert!(page.contains("git push rejected: fetch first."));
            assert!(page.contains("Open on claude.ai"));
            assert!(
                page.contains("start a session on its PR…"),
                "the key `f` of the row"
            );
            assert!(page.contains("Neil cannot restart it."));
            assert!(!page.contains("ANSWER ON CLAUDE.AI"));
            let lower = page.to_lowercase();
            for bad in ["terminal", "tail", "live", "nothing selected", "will send"] {
                assert!(!lower.contains(bad), "{bad} at {width}");
            }
        }
    }

    /// §4.2, mockup 45: the notice is one box over the right of the pane head: the accent
    /// word, the words, and the boxed `Ctrl+Z` with its words; the head's own right side
    /// (the note and the reason it is here) is left out while the notice stays.
    #[test]
    fn the_rendered_notice_is_a_box_with_an_accent_word_and_a_cap() {
        let mut w = World::ask();
        let vm = w.vm_at(1440.0, 900.0);
        let plain = html(vm.clone());
        assert!(plain.contains("here because:"), "the head says why");
        assert!(!plain.contains("stage-notice"));
        let n = crate::stage::Notice::Opened {
            title: "Dark mode".into(),
        }
        .parts(&|t| t.to_string());
        NOTICE.set(Some(n));
        let page = render(vm);
        assert!(page.contains("stage-notice"));
        assert!(page.contains("stage-nlead"));
        assert!(page.contains(">opened<"));
        assert!(page.contains("stage-nsub"));
        assert!(page.contains(">Dark mode<"));
        assert!(page.contains("on claude.ai · set aside 10 min"));
        assert!(page.contains("<b>Ctrl+Z</b>"), "the cap is boxed");
        assert!(page.contains("put back"));
        assert!(!page.contains("here because:"), "the notice covers it");
        NOTICE.set(None);
    }

    /// §7.3 with the real components: the watch pane has the strip, the state block, the
    /// side blocks and the words of the spec at 1440, 1024 and 760; no word of a terminal,
    /// no key of a send route.
    #[test]
    fn the_rendered_watch_pane_has_its_parts_and_no_terminal_word() {
        let mut w = World::ask();
        w.detail.events.push(crate::stage::cloud_pane::fixture::ev(
            6,
            "session.cloud_status",
            crate::stage::cloud_pane::fixture::NOW - 2460,
            serde_json::json!({"state": "cloud_busy", "detail": ""}),
        ));
        w.views[0].facts.state = "cloud_busy".into();
        w.views[0].facts.light = neil_core::Light::Green;
        w.views[0].last_change = crate::stage::cloud_pane::fixture::NOW - 2460;
        crate::stage::queue::refresh(&mut w.st, &w.views, crate::stage::cloud_pane::fixture::NOW);
        w.focus();
        for (width, h) in [(1440.0, 900.0), (1024.0, 768.0), (760.0, 800.0)] {
            let page = html(w.vm_at(width, h));
            let lower = page.to_lowercase();
            for bad in ["terminal", "tail", "live", "nothing selected", "will send"] {
                assert!(!lower.contains(bad), "{bad} at {width}");
            }
            for want in [
                "cloud 12s ago · github 41s ago · checks every 60s",
                "check now",
                ">Working<",
                "runs on claude.ai",
                "aria-label=\"activity\"",
            ] {
                assert!(page.contains(want), "{want} at {width}");
            }
            for no in ["Alt+T", "Alt+X", "Shift+X", "Ctrl+Shift+T", "terminate"] {
                assert!(!page.contains(no), "{no} at {width}");
            }
            // §7.3 action row: `Shift+O` PR beside only when a PR exists (task 12.2).
            let has_pr = !w.views[0].prs.is_empty();
            // Narrower rows drop cells by priority, so only the widest is exact.
            if width >= 1440.0 {
                assert_eq!(page.contains("Shift+O"), has_pr, "Shift+O at {width}");
            } else if !has_pr {
                assert!(!page.contains("Shift+O"), "Shift+O at {width}");
            }
            if width >= 900.0 {
                for want in ["To type into it", "attach here…"] {
                    assert!(page.contains(want), "{want} at {width}");
                }
                // State today yields first when the height is short (§4.4).
                assert_eq!(page.contains("State today"), h >= 900.0, "{width}");
                assert_eq!(page.contains("stage-tbar"), h >= 900.0, "{width}");
            } else {
                // Compact: the Checks row is one summary.
                assert!(page.contains("5 passed"), "{width}");
                assert!(!page.contains("State today"));
            }
        }
        // A session that asks: the strip is red and has the two keys; the card is the side.
        let mut w = World::ask();
        w.focus();
        let page = html(w.vm_at(1440.0, 900.0));
        assert!(page.contains("stage-strip ask"));
        assert!(page.contains("answer on claude.ai"));
        assert!(page.contains("<b>Shift+Down</b>"));
        assert!(page.contains("ANSWER ON CLAUDE.AI"));
    }

    /// Node budget: a watched pane is a screen of rows, not a document.
    #[test]
    fn a_watched_pane_stays_under_a_node_budget() {
        let page = html(World::ask().vm_at(1440.0, 900.0));
        let n = page.matches('<').count() - page.matches("</").count();
        assert!(n <= 600, "{n} nodes");
    }
}
