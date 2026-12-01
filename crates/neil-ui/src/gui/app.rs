use super::{
    CSS,
    fleet::Fleet,
    handle,
    inspector::InspectorPane,
    terminal::Terminal,
    widgets::{Dot, Empty, Hints, PillView},
};
use crate::{
    Action, Cmd, KeyChord, Keymap, Mode, ReduceCtx, UiState, backspace, header, reduce, type_text,
    view,
};
use dioxus::prelude::*;
use dioxus_native::winit::{event::WindowEvent, keyboard::Key};
use neil_board::{SessionView, Surface};
use neil_orchestrator::{OrchError, Orchestrator};
use neil_runner::Redactor;
use std::{sync::Arc, time::Duration};

async fn exec(o: Arc<Orchestrator>, c: Cmd) -> Result<(), OrchError> {
    match c {
        Cmd::Answer { guard, a } => o.answer(guard, a, Surface::Local).await,
        Cmd::SendLine { guard, line } => o.send_line(guard, &line, Surface::Local).await,
        Cmd::Compact { guard } => o.compact(guard).await,
        Cmd::Spawn(r) => o.spawn(r).await.map(|_| ()),
        Cmd::Refresh => Ok(()),
    }
}

#[component]
pub fn App() -> Element {
    let h = handle();
    let keymap = use_hook(|| {
        Arc::new(
            Keymap::defaults()
                .with_config(&h.cfg.bind, &h.cfg.wizard)
                .unwrap_or_else(|_| Keymap::defaults()),
        )
    });
    let mut ui = use_signal(UiState::default);
    let mut views = use_signal(Vec::<SessionView>::new);
    let mut term = use_signal(|| None::<String>);

    // Terminal at ≤25 fps, board (DB read) at 4 Hz; signals only change on real diffs.
    use_future(move || async move {
        let mut tick = 0u32;
        loop {
            if tick.is_multiple_of(6) {
                let v = (h.views)();
                let b = (h.build)(&v, ui.peek().filter);
                let changed = {
                    let st = ui.peek();
                    view::fleet_rows(&b, None) != view::fleet_rows(&st.board, None)
                        || b.needs_me != st.board.needs_me
                };
                if changed {
                    let mut st = ui.write();
                    st.board = b;
                    view::ensure_selection(&mut st);
                }
                if changed || tick.is_multiple_of(24) {
                    views.set(v);
                }
            }
            let sel = ui.peek().selected.clone();
            let t = sel.as_ref().and_then(|id| (h.term)(id));
            if *term.peek() != t {
                term.set(t);
            }
            tick = tick.wrapping_add(1);
            // `unconstrained`: the winit loop runs inside one never-yielding `block_on` poll, so
            // tokio's coop budget is never refilled; a budgeted timer would self-wake forever
            // (UI thread spins, input dies) after ~128 ticks.
            tokio::task::unconstrained(tokio::time::sleep(Duration::from_millis(40))).await;
        }
    });

    let dispatch = use_callback(move |a: Action| {
        let cmds = {
            let mut st = ui.write();
            let ctx = ReduceCtx {
                cfg: &h.cfg,
                guard: &|id| h.orch.issue_guard(id),
                has_decision: &|id| {
                    views
                        .peek()
                        .iter()
                        .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
                },
            };
            reduce(&mut st, a, &ctx)
        };
        for cmd in cmds {
            let task = h.rt.spawn(exec(h.orch.clone(), cmd));
            spawn(async move {
                if let Ok(Err(e)) = tokio::task::unconstrained(task).await {
                    ui.write().toast = Some(Redactor::default().redact(&e.to_string()));
                }
            });
        }
    });

    // Keys come from the window, not the DOM: blitz only delivers `keydown` to the focused
    // node and loses that focus after pointer clicks, which would leave the keyboard dead.
    let km = keymap.clone();
    let mut mods = use_signal(|| (false, false, false));
    dioxus_native::use_window_event(move |e, _| match e {
        WindowEvent::ModifiersChanged(m) => {
            let s = m.state();
            mods.set((s.control_key(), s.shift_key(), s.alt_key()));
        }
        WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
            let name = match &event.logical_key {
                Key::Named(n) => format!("{n:?}"),
                Key::Character(c) => c.to_string(),
                _ => return,
            };
            let (ctrl, shift, alt) = *mods.peek();
            let c = KeyChord::from_key_name(&name, ctrl, shift, alt);
            let action = km.resolve(&c, &ui.peek().mode);
            match action {
                Some(a) => dispatch.call(a),
                None if c.key == "backspace" => backspace(&mut ui.write()),
                None if !ctrl && !alt && !matches!(ui.peek().mode, Mode::Normal) => {
                    let text = event.text.as_deref().unwrap_or_default();
                    if !text.is_empty() && !text.chars().any(char::is_control) {
                        type_text(&mut ui.write(), text);
                    }
                }
                None => {}
            }
        }
        _ => {}
    });

    let st = ui.read();
    let sel = st.selected.clone();
    let view = sel
        .as_ref()
        .and_then(|id| views.read().iter().find(|v| &v.facts.id == id).cloned());
    let hdr = view.as_ref().map(header);
    let bar = view::top_bar(&st.board, &st.filter);
    let rows = view::fleet_rows(&st.board, sel.as_ref());
    let hints = view::footer_hints(&st, &keymap, &h.cfg, view.as_ref());
    let prompt = view::prompt_view(&st, &h.cfg);
    let help = st.help.then(|| view::help_sections(&keymap, &h.cfg));
    let term_html = term();
    rsx! {
        style { {CSS} }
        div {
            class: "app",
            div { class: "topbar",
                span { class: "brand", "Neil" }
                for p in bar.pills {
                    PillView { key: "{p.label}", pill: p, chip: false }
                }
                span { class: "spacer" }
                for p in bar.filters {
                    PillView { key: "{p.label}", pill: p, chip: true }
                }
            }
            div { class: "body",
                div { class: "left",
                    div { class: "section-label", "Fleet" }
                    Fleet {
                        rows,
                        empty: view::empty_fleet(&st.filter, &keymap, &h.cfg),
                        onselect: move |id| dispatch.call(Action::Select(id)),
                    }
                }
                div { class: "center",
                    if let Some(hd) = hdr {
                        div { class: "header",
                            Dot { light: hd.light }
                            span { class: "header-title", "{hd.title}" }
                            span { class: if hd.needs_me { "tag tag-red" } else { "tag" }, "{view::state_label(&hd.state)}" }
                            span { class: "spacer" }
                            if let Some(r) = hd.repo { span { class: "meta", "{r}" } }
                            if let Some(p) = hd.context_pct { span { class: "meta", "ctx {p}%" } }
                            span { class: "meta", "{hd.status}" }
                            span { class: "meta", "{hd.age}" }
                        }
                    }
                    if let Some(html) = term_html {
                        Terminal { html }
                    } else if let Some(v) = view.as_ref() {
                        Empty { state: view::empty_terminal(v) }
                    } else {
                        Empty { state: view::empty_center(&st, &keymap, &h.cfg) }
                    }
                    if let Some(p) = prompt {
                        div { class: "prompt",
                            div { class: "prompt-line",
                                if let Some(s) = p.step { span { class: "tag", "{s}" } }
                                span { class: "prompt-label", "{p.label}" }
                                span { class: "prompt-buf", "{p.buf}" }
                                span { class: "caret" }
                            }
                            if !p.choices.is_empty() {
                                div { class: "choices",
                                    for c in p.choices { span { class: "chip", key: "{c}", "{c}" } }
                                }
                            }
                        }
                    }
                }
                div { class: "right",
                    InspectorPane {
                        selected: view.is_some(),
                        details: view.as_ref().map(view::session_details).unwrap_or_default(),
                        prs: view.as_ref().map(|v| crate::inspector(v).prs).unwrap_or_default(),
                    }
                }
            }
            div { class: "footer",
                span { class: "mode", "{view::mode_label(&st)}" }
                Hints { hints }
                span { class: "spacer" }
                if let Some(t) = st.toast.clone() { span { class: "toast", "{t}" } }
            }
            if let Some(sections) = help {
                div { class: "overlay",
                    div { class: "modal",
                        div { class: "modal-title", "Keyboard shortcuts" }
                        div { class: "help-grid",
                            for s in sections {
                                div { class: "help-sec", key: "{s.title}",
                                    div { class: "section-label", "{s.title}" }
                                    for hn in s.hints {
                                        div { class: "help-row", key: "{hn.keys}{hn.label}",
                                            span { class: "kbd", "{hn.keys}" }
                                            span { class: "hint-label", "{hn.label}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
