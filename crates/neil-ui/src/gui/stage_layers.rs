//! The Stage layers that have no panel of their own component (B38): help, the profile
//! list, the dialogs, and the group picker and title field of the Sessions lens (B49).
//! Mapping only: [`crate::stage::layers::LayerVm`] is made by the stage module and the
//! keys go through the stage reducer; nothing here handles a key.
//!
//! Help reuses the classic overlay ([`super::widgets::HelpOverlay`]); the profile list and
//! the dialogs reuse the palette frame (`.palette`, as the menu does) and the one text
//! field component.
use super::widgets::{HelpOverlay, TextField};
use crate::stage::layers::{DialogVm, GroupNameVm, GroupPickVm, LayerVm, ProfileVm};
use crate::view::Hint;
use dioxus::prelude::*;

/// The open layer.
#[component]
pub fn StageLayer(vm: LayerVm, onaction: EventHandler<crate::Action>) -> Element {
    match vm {
        LayerVm::Help(v) => rsx! { HelpOverlay { v, onaction } },
        LayerVm::Profile(p) => rsx! { ProfileList { p } },
        LayerVm::Dialog(d) => rsx! { StageDialog { d } },
        LayerVm::GroupPick(g) => rsx! { GroupPick { g } },
        LayerVm::GroupName(g) | LayerVm::Text(g) => rsx! { TextLayer { g } },
    }
}

fn foot(hints: &[Hint]) -> Element {
    rsx! {
        div { class: "help-foot layer-foot",
            for (i, h) in hints.iter().enumerate() {
                span { class: "hint", key: "{i}",
                    span { class: "kbd", "{h.keys}" }
                    span { class: "hint-label", "{h.label}" }
                }
            }
        }
    }
}

/// Profile… (`Shift+P`): the rows, the one in force marked, the chosen one lit.
#[component]
fn ProfileList(p: ProfileVm) -> Element {
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette layer-panel", role: "dialog", aria_label: "Profile",
                div { class: "modal-title layer-title", "Profile" }
                div { class: "palette-list", role: "listbox",
                    for (i, r) in p.rows.iter().enumerate() {
                        div {
                            key: "{i}",
                            class: if r.chosen { "pal on" } else { "pal" },
                            role: "option",
                            aria_selected: r.chosen,
                            span { class: "pal-label", "{r.label}" }
                            if r.current { span { class: "tag", "now" } }
                            span { class: "pal-detail", "{r.items}" }
                        }
                    }
                }
                {foot(&p.hints)}
            }
        }
    }
}

/// The group picker of the Sessions lens (B49): the own groups, then "new group…".
#[component]
fn GroupPick(g: GroupPickVm) -> Element {
    let title = g.title.clone();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette layer-panel", role: "dialog", aria_label: "{title}",
                div { class: "modal-title layer-title", "{title}" }
                div { class: "palette-list", role: "listbox",
                    for (i, r) in g.rows.iter().enumerate() {
                        div {
                            key: "{i}",
                            class: if r.chosen { "pal on" } else { "pal" },
                            role: "option",
                            aria_selected: r.chosen,
                            span { class: "pal-label", "{r.label}" }
                            if r.current { span { class: "tag", "now" } }
                        }
                    }
                }
                {foot(&g.hints)}
            }
        }
    }
}

/// A field of Neil's own text (B49, B53): the title of an own group, a Settings value, a
/// diary prompt, a note.
#[component]
fn TextLayer(g: GroupNameVm) -> Element {
    let title = g.title.clone();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette layer-panel", role: "dialog", aria_label: "{title}",
                div { class: "modal-title layer-title", "{title}" }
                div { class: "palette-input",
                    TextField { edit: g.edit.clone(), placeholder: g.placeholder.to_string(), cols: 56 }
                }
                if let Some(e) = g.error.as_ref() {
                    div { class: "layer-missing", role: "alert", "{e}" }
                }
                {foot(&g.hints)}
            }
        }
    }
}

/// A dialog (§9.7): title, how to fill it, the field, what `Ctrl+Enter` would do, the
/// choices the draft narrows.
#[component]
fn StageDialog(d: DialogVm) -> Element {
    let title = d.title;
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette layer-panel", role: "dialog", aria_label: "{title}",
                div { class: "modal-title layer-title", "{title}" }
                for (i, g) in d.guide.iter().enumerate() {
                    div { class: "layer-guide", key: "{i}", "{g}" }
                }
                div { class: "palette-input",
                    TextField { edit: d.edit.clone(), placeholder: d.placeholder.to_string(), cols: 56 }
                }
                if let Some(p) = d.preview.as_ref() {
                    pre { class: "layer-guide", role: "region", aria_label: "preview", "{p}" }
                }
                if let Some(r) = d.ready.as_ref() {
                    div { class: "layer-ready", role: "status", "Ctrl+Enter {r}" }
                } else if let Some(m) = d.missing.as_ref() {
                    div { class: "layer-missing", role: "status", "{m}" }
                }
                if !d.choices.is_empty() {
                    div { class: "palette-list",
                        for (i, c) in d.choices.iter().enumerate() {
                            div { key: "{i}", class: "pal",
                                span { class: "pal-label", "{c}" }
                            }
                        }
                    }
                }
                {foot(&d.hints)}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::{Dialog, layers::ProfileRowVm};
    use dioxus_native::{DioxusDocument, DocumentConfig};

    thread_local! {
        static VM: std::cell::RefCell<Option<LayerVm>> = const { std::cell::RefCell::new(None) };
    }

    #[component]
    fn Host() -> Element {
        let vm = VM.with_borrow(Clone::clone).expect("a layer");
        rsx! { div { id: "host", StageLayer { vm, onaction: |_| {} } } }
    }

    fn html(vm: LayerVm) -> String {
        VM.set(Some(vm));
        let mut doc = DioxusDocument::new(VirtualDom::new(Host), DocumentConfig::default());
        doc.initial_build();
        let d = doc.inner.borrow();
        let id = d.query_selector("#host").unwrap().expect("host");
        d.get_node(id).unwrap().outer_html()
    }

    fn hint(k: &str, l: &str) -> Hint {
        Hint {
            keys: k.into(),
            label: l.into(),
        }
    }

    /// B38: help draws the Stage map and its notes, without the classic search field.
    #[test]
    fn help_is_drawn() {
        let mut v = crate::help::view_sections(crate::help::stage_first_page(), 0, 900.0);
        v.notes = vec!["To move a chord, add a [[bind]] entry.".into()];
        v.hints = vec![hint("Esc", "close")];
        let page = html(LayerVm::Help(v));
        for w in ["Keyboard shortcuts", "GO", "Alt+G", "[[bind]]", "close"] {
            assert!(page.contains(w), "{w:?} not in help");
        }
        assert!(!page.contains("search ›"));
    }

    /// B38: the profile list draws its rows, the one in force and the chosen one.
    #[test]
    fn profile_list_is_drawn() {
        let row = |label: &str, current, chosen| ProfileRowVm {
            label: label.into(),
            items: "3 items".into(),
            current,
            chosen,
        };
        let page = html(LayerVm::Profile(ProfileVm {
            rows: vec![row("All profiles", true, false), row("Work", false, true)],
            hints: vec![hint("Enter", "filter the queue")],
        }));
        for w in [
            "Profile",
            "All profiles",
            "Work",
            "now",
            "pal on",
            "filter the queue",
        ] {
            assert!(page.contains(w), "{w:?} not in the list");
        }
    }

    /// B49: the group picker draws its rows, the chosen one and the current group; the
    /// title field its title, the draft and its keys.
    #[test]
    fn group_layers_are_drawn() {
        use crate::stage::layers::GroupRowVm;
        let row = |label: &str, current, chosen| GroupRowVm {
            label: label.into(),
            current,
            chosen,
        };
        let page = html(LayerVm::GroupPick(GroupPickVm {
            title: "Move 2 sessions to".into(),
            rows: vec![row("Epic", true, false), row("new group…", false, true)],
            hints: vec![hint("Enter", "move")],
        }));
        for w in [
            "Move 2 sessions to",
            "Epic",
            "new group…",
            "now",
            "pal on",
            "move",
        ] {
            assert!(page.contains(w), "{w:?} not in the picker");
        }
        let page = html(LayerVm::GroupName(GroupNameVm {
            title: "Rename group".into(),
            edit: crate::lineedit::LineEdit::from("Epic"),
            placeholder: "group name",
            error: None,
            hints: vec![hint("Enter", "save"), hint("Esc", "cancel")],
        }));
        for w in ["Rename group", "Epic", "save", "cancel"] {
            assert!(page.contains(w), "{w:?} not in the field");
        }
        // B53: the same field for a value of Settings, with the refusal under it.
        let page = html(LayerVm::Text(GroupNameVm {
            title: "Settings · ui · send_delay_s".into(),
            edit: crate::lineedit::LineEdit::from("x"),
            placeholder: "the value",
            error: Some("not a number".into()),
            hints: vec![hint("Enter", "save")],
        }));
        for w in ["Settings · ui · send_delay_s", "not a number", "alert"] {
            assert!(page.contains(w), "{w:?} not in the field");
        }
    }

    /// B38: a dialog draws its title, the guide, the field, what is missing and the
    /// choices; with a ready draft it says what `Ctrl+Enter` does.
    #[test]
    fn dialog_is_drawn() {
        let d = DialogVm {
            dialog: Dialog::NewSession,
            title: "New session",
            guide: vec!["Next lines: the task.".into()],
            edit: crate::lineedit::LineEdit::from("acme/api"),
            placeholder: "acme/api cloud",
            choices: vec!["acme/api".into(), "acme/web".into()],
            ready: None,
            missing: Some("Press Enter, then type the task.".into()),
            preview: None,
            hints: vec![hint("Ctrl+Enter", "start")],
        };
        let page = html(LayerVm::Dialog(d.clone()));
        for w in [
            "New session",
            "Next lines: the task.",
            "acme/web",
            "Press Enter, then type the task.",
            "Ctrl+Enter",
        ] {
            assert!(page.contains(w), "{w:?} not in the dialog");
        }
        let page = html(LayerVm::Dialog(DialogVm {
            ready: Some("starts a session in acme/api".into()),
            missing: None,
            ..d.clone()
        }));
        assert!(page.contains("Ctrl+Enter starts a session in acme/api"));
        // B53: the anu composer draws the preview it will post.
        let page = html(LayerVm::Dialog(DialogVm {
            dialog: Dialog::AnuPost,
            title: "Post to anu",
            ready: Some("posts it as me".into()),
            missing: None,
            preview: Some("│ Hiring · code K7Q2".into()),
            ..d
        }));
        assert!(page.contains("code K7Q2") && page.contains("Ctrl+Enter posts it as me"));
    }
}
