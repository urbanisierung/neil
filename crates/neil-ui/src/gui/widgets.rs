use crate::{
    Action, ConfirmView, DecisionView, EmptyState, Hint, NoticesView, PaletteView, Pill,
    light_class,
};
use dioxus::prelude::*;
use neil_core::Light;

#[component]
pub fn Dot(light: Light) -> Element {
    rsx! { span { class: "dot dot-{light_class(light)}" } }
}

#[component]
pub fn Hints(hints: Vec<Hint>, show: Vec<bool>) -> Element {
    rsx! {
        for (h, labels) in hints.into_iter().zip(show) {
            span { class: "hint", key: "{h.keys}{h.label}",
                span { class: "kbd", "{h.keys}" }
                if labels { span { class: "hint-label", "{h.label}" } }
            }
        }
    }
}

#[component]
pub fn Empty(state: EmptyState) -> Element {
    rsx! {
        div { class: "empty",
            div { class: "empty-title", "{state.title}" }
            div { class: "empty-body", "{state.body}" }
            if !state.hints.is_empty() {
                div { class: "empty-hints",
                    for h in state.hints {
                        div { class: "empty-hint", key: "{h.keys}{h.label}",
                            span { class: "kbd", "{h.keys}" }
                            span { class: "hint-label", "{h.label}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn PillView(pill: Pill, chip: bool, onaction: EventHandler<Action>) -> Element {
    let kind = if chip { "chip" } else { "pill" };
    let on = if pill.active { " on" } else { "" };
    let click = if pill.action.is_some() { " click" } else { "" };
    let action = pill.action.clone();
    rsx! {
        span {
            class: "{kind}{on}{click}",
            title: crate::profiles::pill_tip(&pill),
            onclick: move |_| {
                if let Some(a) = action.clone() {
                    onaction.call(a);
                }
            },
            if let Some(l) = pill.light { Dot { light: l } }
            "{pill.label}"
        }
    }
}

#[component]
pub fn DecisionCard(d: DecisionView, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "decision",
            div { class: "decision-head",
                span { class: "decision-kicker", "Needs you" }
                span { class: "decision-q", "{d.question}" }
            }
            if !d.options.is_empty() {
                div { class: "decision-opts",
                    for o in d.options.into_iter() {
                        div {
                            class: "opt{cur(o.current)}{clickable(o.action.is_some())}",
                            key: "{o.label}",
                            onclick: move |_| {
                                if let Some(a) = o.action.clone() {
                                    onaction.call(a);
                                }
                            },
                            if let Some(k) = o.keys.clone() {
                                span { class: "kbd", "{k}" }
                            } else {
                                span { class: "opt-mark", if o.current { "›" } else { "" } }
                            }
                            span { class: "opt-label", "{strip_number(&o.label, o.keys.is_some())}" }
                            if o.current { span { class: "opt-cur", "selected" } }
                        }
                    }
                }
            }
            if let Some(n) = d.note.clone() { div { class: "decision-note", "{n}" } }
            if !d.choices.is_empty() {
                div { class: "decision-actions",
                    for c in d.choices.into_iter() {
                        span {
                            class: if c.primary { "btn primary" } else { "btn" },
                            key: "{c.keys}",
                            onclick: move |_| onaction.call(c.action.clone()),
                            span { class: "kbd", "{c.keys}" }
                            span { class: "btn-label", "{c.label}" }
                        }
                    }
                }
            }
        }
    }
}

/// The logical window width the shell last saw (a reasonable default before the first tick).
fn win_w() -> f32 {
    try_use_context::<Signal<crate::model::UiState>>()
        .map(|u| u.read().win_w)
        .filter(|w| *w > 100.0)
        .unwrap_or(1200.0)
}

fn cur(on: bool) -> &'static str {
    if on { " cur" } else { "" }
}

fn clickable(on: bool) -> &'static str {
    if on { " click" } else { "" }
}

/// `2. Always` → `Always` when the number is already shown as the key.
fn strip_number(label: &str, keyed: bool) -> &str {
    match label.split_once(". ") {
        Some((_, rest)) if keyed => rest,
        _ => label,
    }
}

#[component]
pub fn Palette(p: PaletteView, onaction: EventHandler<Action>) -> Element {
    let win_w = win_w();
    let shown = p.items.len();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette",
                div { class: "palette-input",
                    span { class: "prompt-label", "›" }
                    TextField {
                        edit: p.query.clone(),
                        placeholder: Some("Type a command or a session name".to_string()),
                        cols: crate::textfield::cols_px((win_w * 0.92).min(620.0) - 32.0 - 170.0),
                        click: true,
                    }
                    span { class: "palette-count", "{p.total} results" }
                }
                if p.items.is_empty() {
                    div { class: "palette-empty", "No command or session matches." }
                }
                div { class: "palette-list",
                    for (i, it) in p.items.into_iter().enumerate() {
                        div {
                            class: if i == p.picked { "pal on" } else { "pal" },
                            key: "{it.label}{it.detail}",
                            onclick: move |_| onaction.call(Action::PickHit(p.start + i)),
                            role: "option",
                            aria_label: "{it.label}, {it.detail}",
                            // Sessions carry their light; a command says which kind it is.
                            if let Some(l) = it.light {
                                span { class: "pal-kind", Dot { light: l } }
                                span { class: "pal-label", "{it.label}" }
                                span { class: "pal-detail", "{it.detail}" }
                            } else {
                                // A command's detail is its kind, then (after " · ") more:
                                // the kind fills the narrow tag column, the rest the detail.
                                {
                                    let (kind, more) = it.detail.split_once(" · ").unwrap_or((it.detail.as_str(), ""));
                                    rsx! {
                                        span { class: "pal-kind pal-kind-{kind}", "{kind}" }
                                        span { class: "pal-label", "{it.label}" }
                                        span { class: "pal-detail", "{more}" }
                                    }
                                }
                            }
                            if let Some(k) = it.keys { span { class: "kbd", "{k}" } }
                        }
                    }
                }
                if p.total > shown {
                    div { class: "palette-more", "{p.total - shown} more — keep typing to narrow" }
                }
            }
        }
    }
}

/// The new-session dialog: a centered form over a dimmed backdrop. Every key goes to it
/// while it is open (the reducer's wizard mode), so focus cannot leave; Esc closes it.
#[component]
pub fn NewSession(f: crate::wizard::FormView, onaction: EventHandler<Action>) -> Element {
    use crate::wizard::RowState;
    let win_w = win_w();
    let p = f.active.clone();
    rsx! {
        div { class: "overlay",
            div { class: "modal newsession", role: "dialog", aria_modal: "true", aria_label: "{f.title}",
                div { class: "ns-head",
                    span { class: "modal-title", "{f.title}" }
                    if let Some(pr) = f.profile.clone() {
                        span { class: "tag", "as {pr}" }
                    }
                    span { class: "spacer" }
                    span { class: "btn", onclick: move |_| onaction.call(Action::Cancel),
                        span { class: "kbd", "Esc" }
                        span { class: "btn-label", "cancel" }
                    }
                }
                div { class: "ns-fields",
                    for (i, r) in f.rows.iter().cloned().enumerate() {
                        div {
                            class: match r.state {
                                RowState::Active => "ns-row on",
                                RowState::Todo => "ns-row todo",
                                RowState::Auto => "ns-row auto",
                                RowState::Done => "ns-row done",
                            },
                            key: "{i}{r.label}",
                            span { class: "ns-label", "{r.label}" }
                            if r.state == RowState::Active {
                                span { class: if f.multiline { "ns-value multi" } else { "ns-value" },
                                    TextField {
                                        edit: p.buf.clone(),
                                        placeholder: p.placeholder.clone(),
                                        cols: crate::textfield::cols_for(&crate::model::Mode::Wizard, win_w),
                                        click: true,
                                    }
                                }
                            } else {
                                span { class: "ns-value ns-static", "{r.value}" }
                            }
                        }
                        if r.state == RowState::Active {
                            if let Some(msg) = f.problem.clone() {
                                div { class: "prompt-problem ns-problem", role: "alert", "{msg}" }
                            }
                            if p.list {
                                div { class: "choice-list ns-choices",
                                    for (j, c) in p.choices.iter().cloned().enumerate() {
                                        div { class: "choice-item", key: "{c}",
                                            if p.found_at == Some(j) {
                                                div { class: "choice-divider", "Found" }
                                            }
                                            div {
                                                class: if p.picked == Some(j) { "choice-row on click" } else { "choice-row click" },
                                                onclick: {
                                                    let c = c.clone();
                                                    move |_| onaction.call(Action::PickChoice(c.clone()))
                                                },
                                                if p.tags.get(j).map(String::as_str) == Some("new") {
                                                    span { class: "choice-label", "Use {c}" }
                                                } else {
                                                    span { class: "choice-label", "{c}" }
                                                }
                                                if let Some(t) = p.tags.get(j).filter(|t| !t.is_empty() && t.as_str() != "new") {
                                                    span { class: "tag", "{t}" }
                                                }
                                            }
                                        }
                                    }
                                    if let Some(n) = p.note.clone() {
                                        div { class: "choice-note", "{n}" }
                                    }
                                }
                            } else if !p.choices.is_empty() {
                                div { class: "choices ns-choices",
                                    for (j, c) in p.choices.iter().cloned().enumerate() {
                                        span {
                                            class: if p.picked == Some(j) { "chip on click" } else { "chip click" },
                                            key: "{c}",
                                            onclick: {
                                                let c = c.clone();
                                                move |_| onaction.call(Action::PickChoice(c.clone()))
                                            },
                                            "{c}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "ns-foot",
                    for (k, l) in f.hints.iter().cloned() {
                        span { class: "ns-hint", key: "{k}",
                            span { class: "kbd", "{k}" }
                            span { class: "btn-label", "{l}" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ConfirmDialog(c: ConfirmView, onaction: EventHandler<Action>) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "modal confirm",
                div { class: "modal-title", "{c.title}" }
                div { class: "confirm-body", "{c.body}" }
                div { class: "decision-actions",
                    span {
                        class: if c.danger { "btn danger" } else { "btn primary" },
                        onclick: move |_| onaction.call(Action::Submit),
                        span { class: "kbd", "y" }
                        span { class: "btn-label", "{c.yes}" }
                    }
                    if let Some(alt) = c.alt.clone() {
                        span { class: "btn", onclick: move |_| onaction.call(Action::SubmitAlt),
                            span { class: "kbd", "t" }
                            span { class: "btn-label", "{alt}" }
                        }
                    }
                    span { class: "btn", onclick: move |_| onaction.call(Action::Cancel),
                        span { class: "kbd", "n" }
                        span { class: "btn-label", "keep it" }
                    }
                }
            }
        }
    }
}

/// Notification trace: what Neil told you, newest first.
#[component]
pub fn Notices(n: NoticesView, onaction: EventHandler<Action>) -> Element {
    let shown = n.rows.len();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette", role: "dialog", aria_label: "Notifications",
                div { class: "palette-input",
                    span { class: "modal-title", "Notifications" }
                    span { class: "spacer" }
                    span { class: "palette-count", "{n.total} sent" }
                }
                if n.rows.is_empty() {
                    div { class: "palette-empty",
                        "Nothing sent yet. When a session needs you, Neil notifies you through the channels of its attention rule — each one is listed here."
                    }
                }
                div { class: "palette-list",
                    for (i, r) in n.rows.into_iter().enumerate() {
                        div {
                            class: if i == n.picked { "pal pal-notice on" } else { "pal pal-notice" },
                            key: "{i}",
                            role: "option",
                            aria_label: "{r.title}, {r.reason}, {r.bridge}, {r.ago}",
                            onclick: move |_| onaction.call(Action::PickHit(n.start + i)),
                            span { class: "pal-kind",
                                if let Some(l) = r.light { Dot { light: l } }
                            }
                            span { class: "pal-label", "{r.title}" }
                            span { class: "tag", "{r.reason}" }
                            span { class: "pal-detail", "{r.bridge}" }
                            span { class: "palette-count", "{r.ago}" }
                        }
                    }
                }
                if n.total > shown {
                    div { class: "palette-more", "{n.total - shown} older" }
                }
            }
        }
    }
}

/// Live workflow log (newest last, already redacted by the engine).
#[component]
pub fn WfLog(lines: Vec<String>, onaction: EventHandler<Action>) -> Element {
    let start = lines.len().saturating_sub(200);
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette", role: "dialog", aria_label: "Workflow log",
                div { class: "palette-input",
                    span { class: "modal-title", "Workflow log" }
                    span { class: "spacer" }
                    span {
                        class: "palette-count",
                        onclick: move |_| onaction.call(Action::ToggleWfLog),
                        "Esc to close"
                    }
                }
                if lines.is_empty() {
                    div { class: "palette-empty",
                        "No workflow has run yet. Palette: Run workflow… (files in ~/.neil/workflows)."
                    }
                }
                div { class: "palette-list",
                    for (i, l) in lines[start..].iter().enumerate() {
                        div { class: "pal pal-notice", key: "{i}",
                            span { class: "pal-label", "{l}" }
                        }
                    }
                }
            }
        }
    }
}

/// anu compose box / preview. Lines are shown verbatim (the preview already carries the
/// redaction notes and the confirm code); keys do the rest (Enter / Esc).
#[component]
pub fn AnuCompose(v: crate::AnuView) -> Element {
    let win_w = win_w();
    rsx! {
        div { class: "overlay overlay-top",
            div { class: "palette", role: "dialog", aria_label: "{v.title}",
                div { class: "palette-input",
                    span { class: "modal-title", "{v.title}" }
                    span { class: "spacer" }
                    span { class: "palette-count", "{v.identity}" }
                }
                div { class: if v.preview { "anu-body anu-preview" } else { "anu-body" },
                    if let Some(e) = v.edit.clone() {
                        TextField {
                            edit: e,
                            cols: crate::textfield::cols_for(&crate::model::Mode::AnuCompose { buf: Default::default() }, win_w),
                            click: true,
                        }
                    } else {
                        for (i, l) in v.lines.iter().enumerate() {
                            div { class: "anu-line", key: "{i}",
                                span { class: "prompt-buf", "{l}" }
                            }
                        }
                    }
                }
                div { class: "palette-empty", "{v.hint}" }
            }
        }
    }
}

/// The tab strip shared by the help overlay and "What can I do" (`help::tabs`).
#[component]
pub fn HelpTabs(tabs: Vec<crate::help::TabView>, onaction: EventHandler<crate::Action>) -> Element {
    rsx! {
        div { class: "help-tabs",
            for t in tabs.into_iter() {
                {
                    let a = t.action.clone();
                    rsx! {
                        span {
                            class: if t.active { "chip on click" } else { "chip click" },
                            key: "{t.label}",
                            onclick: move |_| onaction.call(a.clone()),
                            "{t.label}"
                        }
                    }
                }
            }
        }
    }
}

/// Help overlay: maps `help::view` (sections, page, search) one to one.
#[component]
pub fn HelpOverlay(v: crate::help::HelpView, onaction: EventHandler<crate::Action>) -> Element {
    use crate::help::HelpLine;
    rsx! {
        div { class: "overlay",
            div { class: "modal help",
                div { class: "help-head",
                    span { class: "modal-title", "Keyboard shortcuts" }
                    HelpTabs { tabs: v.tabs.clone(), onaction }
                    if let Some(m) = v.marker.as_ref() {
                        span { class: "tag", "{m}" }
                    }
                }
                div { class: "help-search",
                    span { class: "prompt-label", "search ›" }
                    TextField { edit: v.edit.clone(), cols: 28, click: true }
                    if !v.query.is_empty() {
                        span { class: "help-count", "{v.matches} of {v.total}" }
                    }
                }
                if let Some(e) = v.empty.as_ref() {
                    div { class: "help-empty", "{e}" }
                } else {
                    div { class: "help-grid",
                        for (ci, col) in v.cols.iter().enumerate() {
                            div { class: "help-col", key: "{ci}",
                                for line in col.iter() {
                                    {match line {
                                        HelpLine::Title(t) => rsx! {
                                            div { class: "help-line help-title", "{t}" }
                                        },
                                        HelpLine::Key(hn) => rsx! {
                                            div { class: "help-line",
                                                span { class: "kbd", "{hn.keys}" }
                                                span { class: "hint-label", "{hn.label}" }
                                            }
                                        },
                                        HelpLine::Blank => rsx! {
                                            div { class: "help-line" }
                                        },
                                    }}
                                }
                            }
                        }
                    }
                }
                div { class: "help-foot",
                    for hn in v.hints.iter() {
                        span { class: "hint", key: "{hn.keys}",
                            span { class: "kbd", "{hn.keys}" }
                            span { class: "hint-label", "{hn.label}" }
                        }
                    }
                }
            }
        }
    }
}

/// The one text-field component: draws a [`LineEdit`](crate::lineedit::LineEdit)'s visible rows
/// (`.tf-line`, one div per visual line), the selection (`.tf-sel`) and the caret between
/// characters. `mask` draws `•` for every char (secrets) with the same caret and selection;
/// `cols` > 0 crops a one-line field to the part around the caret; `click` makes a click
/// place the caret (the field must be the focused one of the shared state).
#[component]
pub fn TextField(
    edit: crate::lineedit::LineEdit,
    #[props(default)] placeholder: Option<String>,
    #[props(default)] mask: bool,
    #[props(default)] cols: usize,
    #[props(default)] click: bool,
) -> Element {
    use crate::textfield::{Piece, crop_line, mask_line, pieces};
    let ui = try_use_context::<Signal<crate::model::UiState>>();
    let multi = edit.multiline;
    let lines: Vec<_> = edit
        .view()
        .into_iter()
        .map(|l| if mask { mask_line(&l) } else { l })
        .map(|l| if multi { l } else { crop_line(&l, cols) })
        .collect();
    let (up, down) = (edit.more_above(), edit.more_below());
    let empty = edit.is_empty();
    rsx! {
        div { class: if multi { "tf tf-multi" } else { "tf" },
            if up { div { class: "tf-more tf-up", "▲ more above" } }
            for (row, l) in lines.into_iter().enumerate() {
                div {
                    class: "tf-line",
                    key: "{row}",
                    onclick: move |ev| {
                        if click && let Some(mut ui) = ui {
                            let x = ev.element_coordinates().x.max(0.0);
                            let col = (x / (13.0 * 0.6)).floor() as usize;
                            let shift = ev.modifiers().shift();
                            crate::textfield::click(&mut ui.write(), row, col, shift);
                        }
                    },
                    for (k, p) in pieces(&l).into_iter().enumerate() {
                        match p {
                            Piece::Text(t) => rsx! { span { key: "{k}", class: "tf-t", "{t}" } },
                            Piece::Sel(t) => rsx! { span { key: "{k}", class: "tf-t tf-sel", "{t}" } },
                            Piece::Caret => rsx! { span { key: "{k}", class: "caret tf-caret" } },
                        }
                    }
                    if empty && row == 0 && let Some(ph) = placeholder.clone() {
                        span { class: "setup-ph tf-ph", "{ph}" }
                    }
                }
            }
            if down { div { class: "tf-more tf-down", "▼ more below" } }
        }
    }
}

/// The bottom prompt bar (line input, wizard step, topic / learning input), shared by the
/// Sessions center pane and the hub views.
#[component]
pub fn PromptBar(p: crate::view::PromptView, onaction: EventHandler<crate::Action>) -> Element {
    let win_w = win_w();
    // What the label, step tag and answered chips of the line take (7.8 px a char, 8 px gaps).
    let chars = p.label.chars().count()
        + p.step.as_ref().map_or(0, |s| s.chars().count() + 2)
        + p.done
            .iter()
            .map(|(k, v)| k.chars().count() + v.chars().count() + 1)
            .sum::<usize>();
    let reserved = chars as f32 * 7.8 + 8.0 * (2 + p.done.len()) as f32;
    rsx! {
        div { class: "prompt",
            div { class: "prompt-line",
                if let Some(s) = p.step { span { class: "tag", "{s}" } }
                for (k, v) in p.done.iter() {
                    span { class: "prompt-done", key: "{k}", "{k} {v}" }
                }
                span { class: "prompt-label", "{p.label}" }
                TextField {
                    edit: p.buf.clone(),
                    placeholder: p.placeholder.clone(),
                    cols: crate::textfield::cols_px(crate::textfield::pane_px(win_w) - 32.0 - reserved),
                    click: true,
                }
            }
            if p.list {
                div { class: "choice-list",
                    for (i, c) in p.choices.iter().cloned().enumerate() {
                      div { class: "choice-item", key: "{c}",
                        if p.found_at == Some(i) {
                            div { class: "choice-divider", "Found" }
                        }
                        div {
                            class: if p.picked == Some(i) { "choice-row on click" } else { "choice-row click" },
                            onclick: {
                                let c = c.clone();
                                move |_| onaction.call(Action::PickChoice(c.clone()))
                            },
                            if p.tags.get(i).map(String::as_str) == Some("new") {
                                span { class: "choice-label", "Use {c}" }
                            } else {
                                span { class: "choice-label", "{c}" }
                            }
                            if let Some(t) = p.tags.get(i).filter(|t| !t.is_empty() && t.as_str() != "new") {
                                span { class: "tag", "{t}" }
                            }
                        }
                      }
                    }
                    if let Some(n) = p.note.clone() {
                        div { class: "choice-note", "{n}" }
                    }
                }
            } else if !p.choices.is_empty() {
                div { class: "choices",
                    for (i, c) in p.choices.into_iter().enumerate() {
                        span {
                            class: if p.picked == Some(i) { "chip on click" } else { "chip click" },
                            key: "{c}",
                            onclick: {
                                let c = c.clone();
                                move |_| onaction.call(Action::PickChoice(c.clone()))
                            },
                            "{c}"
                        }
                    }
                }
            }
        }
    }
}
