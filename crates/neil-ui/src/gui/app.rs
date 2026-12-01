use super::{
    CSS,
    fleet::Fleet,
    handle,
    inspector::InspectorPane,
    terminal::Terminal,
    widgets::{DecisionCard, Dot, Empty, Hints, PillView},
};
use crate::{
    Action, Cmd, KeyChord, Keymap, Mode, ReduceCtx, SessionDetail, TermSnap, UiState, backspace,
    header, reduce, type_text, view,
};
use dioxus::prelude::*;
use dioxus_native::winit::{event::WindowEvent, keyboard::Key};
use neil_board::{SessionView, Surface};
use neil_core::SessionId;
use neil_orchestrator::{OrchError, Orchestrator};
use std::{collections::HashMap, sync::Arc, time::Duration};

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
    let mut term = use_signal(|| None::<TermSnap>);
    let mut detail = use_signal(SessionDetail::default);
    let mut fit = use_signal(|| view::fit(crate::Layout::WINDOW.0 as f32));
    let win = dioxus_native::use_window();

    // Terminal at ≤25 fps, board (DB read) at 4 Hz; signals only change on real diffs.
    use_future(move || {
        let win = win.clone();
        async move {
            let mut tick = 0u32;
            let mut shown: Option<SessionId> = None;
            let (mut toast_seen, mut toast_left) = (None::<crate::Toast>, 0u32);
            let mut sized = HashMap::<SessionId, (u16, u16)>::new();
            loop {
                // Toasts auto-dismiss; the countdown lives here so it costs no re-render.
                let cur = ui.peek().toast.clone();
                if cur != toast_seen {
                    toast_left = cur.as_ref().map_or(0, |t| t.ttl_ms);
                    toast_seen = cur;
                } else if toast_seen.is_some() {
                    toast_left = toast_left.saturating_sub(40);
                    if toast_left == 0 {
                        ui.write().toast = None;
                        toast_seen = None;
                    }
                }
                if tick.is_multiple_of(6) {
                    let v = (h.views)();
                    let b = (h.build)(&v, ui.peek().filter);
                    let changed = {
                        let st = ui.peek();
                        view::fleet_rows(&b, None) != view::fleet_rows(&st.all, None)
                            || b.needs_me != st.all.needs_me
                    };
                    if changed {
                        let mut st = ui.write();
                        st.board = view::filter_board(&b, &st.query);
                        st.all = b;
                        view::ensure_selection(&mut st);
                    }
                    if changed || tick.is_multiple_of(24) {
                        views.set(v);
                    }
                }
                let (sz, sf) = (win.surface_size(), win.scale_factor() as f32);
                let (win_w, win_h) = (sz.width as f32 / sf, sz.height as f32 / sf);
                if *fit.peek() != view::fit(win_w) {
                    fit.set(view::fit(win_w));
                }
                let sel = ui.peek().selected.clone();
                let t = sel.as_ref().and_then(|id| (h.term)(id));
                if *term.peek() != t {
                    term.set(t);
                }
                // Detail (events, PRs, live flag): at once on selection change, else 4 Hz.
                if sel != shown || tick.is_multiple_of(6) {
                    let d = sel.as_ref().map(|id| (h.detail)(id)).unwrap_or_default();
                    // Keep the PTY grid equal to the pane so the snapshot is never clipped sideways.
                    if let (Some(id), true) = (sel.as_ref(), d.live) {
                        let grid = view::term_grid(win_w, win_h);
                        if sized.get(id) != Some(&grid) {
                            sized.insert(id.clone(), grid);
                            let (o, id) = (h.orch.clone(), id.clone());
                            h.rt.spawn(async move {
                                let _ = o.resize(&id, grid.0, grid.1).await;
                            });
                        }
                    }
                    if *detail.peek() != d {
                        detail.set(d);
                    }
                    shown = sel;
                }
                tick = tick.wrapping_add(1);
                // `unconstrained`: the winit loop runs inside one never-yielding `block_on` poll, so
                // tokio's coop budget is never refilled; a budgeted timer would self-wake forever
                // (UI thread spins, input dies) after ~128 ticks.
                tokio::task::unconstrained(tokio::time::sleep(Duration::from_millis(40))).await;
            }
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
            let label = view::cmd_label(&cmd, &ui.peek().board);
            let task = h.rt.spawn(exec(h.orch.clone(), cmd));
            spawn(async move {
                let res = match tokio::task::unconstrained(task).await {
                    Ok(r) => r.map_err(|e| e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                // Every command reports back: "sent ✓" or why nothing was sent.
                if let Some(l) = label {
                    ui.write().toast = Some(view::cmd_feedback(&l, res));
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
    let det = detail.read().clone();
    let live = view.is_some() && det.live;
    let hdr = view.as_ref().map(header);
    let bar = view::top_bar(&st.all, &st.filter, &st.query);
    let mut rows = view::fleet_rows(&st.board, sel.as_ref());
    view::annotate_rows(&mut rows, &views.read());
    let hints = view::footer_hints(&st, &keymap, &h.cfg, view.as_ref(), live);
    let prompt = view::prompt_view(&st, &h.cfg);
    let help = st.help.then(|| view::help_sections(&keymap, &h.cfg));
    let snap = term();
    let decision = view.as_ref().and_then(|v| {
        view::decision_view(v, snap.as_ref().map(|t| t.text.as_str()), live, &keymap)
    });
    let toast = st.toast.clone();
    let fit = fit();
    rsx! {
        style { {CSS} }
        div {
            class: if fit.compact { "app compact" } else { "app" },
            div { class: "topbar",
                span { class: "brand", "Neil" }
                for p in bar.pills {
                    PillView { key: "{p.label}", pill: p, chip: false, onaction: move |a| dispatch.call(a) }
                }
                span { class: "spacer" }
                for p in bar.filters {
                    PillView { key: "{p.label}", pill: p, chip: true, onaction: move |a| dispatch.call(a) }
                }
            }
            div { class: "body",
                div { class: "left",
                    div { class: "section-label", "Fleet" }
                    Fleet {
                        rows,
                        empty: view::empty_fleet(&st.filter, &st.query, &keymap, &h.cfg),
                        onselect: move |id| dispatch.call(Action::Select(id)),
                    }
                }
                div { class: "center",
                    if let Some(hd) = hdr {
                        div { class: "header",
                            Dot { light: hd.light }
                            span { class: "header-title", "{hd.title}" }
                            span { class: if hd.needs_me { "tag tag-red" } else { "tag" }, "{view::state_label(&hd.state)}" }
                            if !live && hd.status == "running" { span { class: "tag", "not attached" } }
                            span { class: "spacer" }
                            if !fit.compact {
                                if let Some(r) = hd.repo { span { class: "meta", "{r}" } }
                                if let Some(p) = hd.context_pct { span { class: "meta", "ctx {p}%" } }
                                span { class: "meta", "{hd.status}" }
                                span { class: "meta", "{hd.age}" }
                            }
                        }
                    }
                    if let Some(d) = decision {
                        DecisionCard { d, onaction: move |a| dispatch.call(a) }
                    }
                    if let Some(t) = snap {
                        Terminal { html: t.html }
                    } else if let Some(v) = view.as_ref() {
                        Empty { state: view::empty_terminal(v, &det, &keymap, &h.cfg) }
                    } else {
                        Empty { state: view::empty_center(&st, &keymap, &h.cfg) }
                    }
                    if let Some(p) = prompt {
                        div { class: "prompt",
                            div { class: "prompt-line",
                                if let Some(s) = p.step { span { class: "tag", "{s}" } }
                                for (k, v) in p.done.iter() {
                                    span { class: "prompt-done", key: "{k}", "{k} {v}" }
                                }
                                span { class: "prompt-label", "{p.label}" }
                                span { class: "prompt-buf", "{p.buf}" }
                                span { class: "caret" }
                            }
                            if !p.choices.is_empty() {
                                div { class: "choices",
                                    for (i, c) in p.choices.into_iter().enumerate() {
                                        span {
                                            class: if p.picked == Some(i) { "chip on click" } else { "chip click" },
                                            key: "{c}",
                                            onclick: {
                                                let c = c.clone();
                                                move |_| dispatch.call(Action::PickChoice(c.clone()))
                                            },
                                            "{c}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if fit.inspector {
                  div { class: "right",
                    InspectorPane {
                        selected: view.is_some(),
                        details: view.as_ref().map(|v| view::session_details(v, live)).unwrap_or_default(),
                        attention: view.as_ref().map(|v| v.attention.iter().map(|a| a.name.replace('_', " ")).collect()).unwrap_or_default(),
                        prs: view::pr_cards(&det.prs, &h.cfg, det.now),
                        timeline: view::timeline(&det.events, det.now, 14),
                    }
                  }
                }
            }
            div { class: "footer",
                span { class: "mode", "{view::mode_label(&st)}" }
                Hints { hints, labels: !fit.compact }
            }
            if let Some(t) = toast {
                div { class: "toast toast-{t.class()}",
                    span { class: "toast-dot" }
                    span { "{t.text}" }
                }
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
