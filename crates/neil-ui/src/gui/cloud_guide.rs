//! "Try cloud discovery" over the window. No logic lives here: `crate::cloud_guide::reduce`
//! decides, this module routes keys, runs the commands it returns off the UI thread (the
//! hooks in [`super::CloudGuideHooks`]) and draws the view. Styled like the integrations hub.
use super::{CloudGuideHooks, handle};
use crate::{
    KeyChord, Toast, UiState,
    cloud_guide::{self as cg, GuideCmd, GuideEvent, GuideView, RootRow, StepView, Write},
};
use dioxus::prelude::*;
use std::sync::atomic::{AtomicU32, Ordering};

static SEQ: AtomicU32 = AtomicU32::new(1);

fn hooks() -> Option<&'static CloudGuideHooks> {
    handle().cloud_guide.as_ref()
}

/// Open the guide (`Cmd::OpenCloudGuide`, setup's Review page) and start its checks.
pub(crate) fn open(mut ui: Signal<UiState>) {
    if hooks().is_none() {
        ui.write().toast = Some(Toast::warn("The cloud guide is not available here"));
        return;
    }
    let (g, cmds) = cg::CloudGuide::open();
    ui.write().cloud_guide = Some(g);
    exec(ui, cmds);
}

/// A key while the guide is open (it is modal). Returns whether the key was its own.
pub(crate) fn key(ui: Signal<UiState>, c: &KeyChord, dispatch: &Callback<crate::Action>) -> bool {
    if ui.peek().cloud_guide.is_none() {
        return false;
    }
    let cmds = step(ui, GuideEvent::Key(c.clone()));
    // The new-session wizard is the app's: hand the prompt over and let the guide go.
    if let Some(GuideCmd::NewSession(t)) =
        cmds.iter().find(|c| matches!(c, GuideCmd::NewSession(_)))
    {
        let mut ui = ui;
        ui.write().cloud_guide = None;
        dispatch.call(crate::Action::SpawnWithPrompt(t.clone()));
    }
    exec(ui, cmds);
    true
}

/// One event into the reducer: the commands it asks for.
fn step(mut ui: Signal<UiState>, ev: GuideEvent) -> Vec<GuideCmd> {
    let mut w = ui.write();
    let Some(g) = w.cloud_guide.as_mut() else {
        return vec![];
    };
    let cmds = cg::reduce(g, ev);
    if g.closed {
        w.cloud_guide = None;
    }
    cmds
}

/// A result from a background task.
pub(crate) fn feed(ui: Signal<UiState>, ev: GuideEvent) {
    let cmds = step(ui, ev);
    exec(ui, cmds);
}

/// Run `f` on a blocking thread; its event comes back through [`feed`].
fn bg(ui: Signal<UiState>, f: impl FnOnce() -> Vec<GuideEvent> + Send + 'static) {
    let task = handle().rt.spawn_blocking(f);
    spawn(async move {
        if let Ok(evs) = tokio::task::unconstrained(task).await {
            for ev in evs {
                feed(ui, ev);
            }
        }
    });
}

fn rows() -> Vec<RootRow> {
    (handle().views)()
        .into_iter()
        .filter(|v| {
            v.location == neil_core::Location::Cloud
                && (v.facts.state == "discovered" || v.facts.state.starts_with("cloud_"))
        })
        .map(|v| RootRow {
            repo: v.facts.repo.unwrap_or_default(),
            state: v.facts.state,
        })
        .collect()
}

fn exec(ui: Signal<UiState>, cmds: Vec<GuideCmd>) {
    let Some(h) = hooks() else { return };
    for c in cmds {
        match c {
            GuideCmd::Close => {}
            GuideCmd::RunAuth => {
                let f = h.gh_user.clone();
                bg(ui, move || vec![GuideEvent::Auth(f())]);
            }
            GuideCmd::RunConfig => {
                let f = h.config.clone();
                bg(ui, move || vec![GuideEvent::Config(f())]);
            }
            GuideCmd::RunDoctor => {
                let f = h.doctor.clone();
                bg(ui, move || vec![GuideEvent::Doctor(f())]);
            }
            GuideCmd::RunEvents { login } => {
                let f = h.gh_events.clone();
                bg(ui, move || vec![GuideEvent::Events(f(&login))]);
            }
            GuideCmd::RunRefs { repos } => {
                let f = h.gh_refs.clone();
                bg(ui, move || {
                    vec![GuideEvent::Refs(
                        repos
                            .into_iter()
                            .take(10)
                            .map(|r| {
                                let res = f(&r);
                                (r, res)
                            })
                            .collect(),
                    )]
                });
            }
            GuideCmd::CheckRows => bg(ui, || vec![GuideEvent::Rows(rows())]),
            GuideCmd::AddSource => write(ui, Write::AddSource, h.add_source.clone()),
            GuideCmd::SetStatusRef(on) => {
                let f = h.set_status_ref.clone();
                write(ui, Write::StatusRef(on), std::sync::Arc::new(move || f(on)));
            }
            GuideCmd::Undo => {
                let f = h.undo.clone();
                bg(ui, move || vec![GuideEvent::Undone(f())]);
            }
            // The test prompt or the setup script: no secret in either.
            GuideCmd::Copy(text) => bg(ui, move || {
                vec![GuideEvent::Copied(crate::clip::copy(&text))]
            }),
            // Handled by `key` (it has the dispatcher).
            GuideCmd::NewSession(_) => {}
        }
    }
}

/// A config write, then the undo timer of that write.
fn write(
    ui: Signal<UiState>,
    what: Write,
    f: std::sync::Arc<dyn Fn() -> super::GuideRes + Send + Sync>,
) {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    bg(ui, move || {
        let res = f();
        vec![GuideEvent::Written { what, res, seq }]
    });
    let timer = handle().rt.spawn_blocking(neil_core::task::blocking(|| {
        std::thread::sleep(std::time::Duration::from_secs(cg::UNDO_SECS));
    }));
    spawn(async move {
        let _ = tokio::task::unconstrained(timer).await;
        feed(ui, GuideEvent::UndoExpired(seq));
    });
}

pub(crate) fn screen_view(st: &UiState) -> Option<GuideView> {
    st.cloud_guide.as_ref().map(cg::view)
}

#[component]
pub(crate) fn GuideOverlay(v: GuideView, onkey: EventHandler<&'static str>) -> Element {
    rsx! {
        div { class: "overlay",
            div { class: "setup-card hub-card cap-card",
                div { class: "setup-head",
                    div { class: "setup-head-line",
                        span { class: "setup-kicker", "Try cloud discovery" }
                        if v.restart_note { span { class: "setup-note", "restart Neil to apply" } }
                    }
                    div { class: "setup-title", "See your cloud sessions in Neil" }
                    div { class: "setup-sub", "Six short steps. Each one checks itself." }
                }
                div { class: "hub-rows",
                    for s in v.steps.into_iter() {
                        Step { key: "{s.n}", s, onkey }
                    }
                }
                if let Some(n) = v.notice.clone() { div { class: "setup-note hub-empty", "{n}" } }
                div { class: "setup-foot",
                    super::widgets::Hints { hints: v.hints.clone(), show: vec![true; v.hints.len()] }
                }
            }
        }
    }
}

#[component]
fn Step(s: StepView, onkey: EventHandler<&'static str>) -> Element {
    let chip = s.chip;
    rsx! {
        div { class: if s.selected { "hub-row cur" } else { "hub-row" }, style: "align-items: flex-start;",
            div { class: "hub-row-text",
                div { class: "hub-row-head",
                    span { class: "hub-name guide-name", "{s.n}. {s.title}" }
                    if !s.selected { span { class: "hub-summary", "{s.summary}" } }
                }
                if s.selected {
                    for (i, l) in s.lines.iter().enumerate() {
                        div { class: "hub-purpose guide-line setup-{l.tone.class()}", key: "{i}", "{l.text}" }
                    }
                    if !s.table.is_empty() {
                        table { class: "cap-meta",
                            for (i, r) in s.table.iter().enumerate() {
                                tr { key: "{i}",
                                    td { "{r[0]}" }
                                    td { "{r[1]}" }
                                    td { "{r[2]}" }
                                }
                            }
                        }
                    }
                    for (i, (t, hl)) in s.trouble.iter().enumerate() {
                        div { class: if *hl { "hub-purpose guide-line setup-attention" } else { "hub-purpose guide-line" }, key: "t{i}",
                            if *hl { "\u{25B8} " } else { "  " }
                            "{t}"
                        }
                    }
                    div { class: "hub-actions",
                        for (k, label) in s.keys.iter() {
                            {
                                let k: &'static str = k;
                                rsx! {
                                    span { class: "chip click", key: "{k}", onclick: move |_| onkey.call(k),
                                        span { class: "kbd", "{k}" }
                                        " {label}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((c, word)) = chip {
                span { class: "tag hub-tag cap-status guide-tag setup-{c.tone().class()}",
                    span { class: "cap-light", "{c.glyph()}" }
                    "{word}"
                }
            }
        }
    }
}

/// What the window starts with: the demo's fixture (no checks run, nothing is read).
pub(crate) fn initial(st: &mut UiState) {
    if let Some(k) = hooks().and_then(|h| h.start) {
        st.cloud_guide = Some(cg::demo_state(k));
    }
}
