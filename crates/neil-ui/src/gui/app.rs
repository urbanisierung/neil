use super::{
    CSS,
    fleet::Fleet,
    handle,
    inspector::InspectorPane,
    terminal::Terminal,
    widgets::{ConfirmDialog, DecisionCard, Dot, Empty, Hints, Notices, Palette, PillView},
};
use crate::{
    Action, Cmd, KeyChord, Keymap, Mode, ReduceCtx, SessionDetail, TermSnap, UiState, backspace,
    header, reduce, set_board, type_text, view,
};
use dioxus::prelude::*;
use dioxus_native::winit::{
    event::{MouseScrollDelta, WindowEvent},
    keyboard::Key,
};
use neil_board::{SessionView, Surface};
use neil_core::SessionId;
use neil_orchestrator::Orchestrator;
use std::{collections::HashMap, sync::Arc, time::Duration};

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Every command goes to the orchestrator, which gates and guards it; nothing is done here.
async fn exec(o: Arc<Orchestrator>, open: Arc<super::OpenFn>, c: Cmd) -> Result<(), String> {
    let r = match c {
        Cmd::Answer { guard, a } => o.answer(guard, a, Surface::Local).await,
        Cmd::SendLine { guard, line } => o.send_line(guard, &line, Surface::Local).await,
        Cmd::Compact { guard } => o.compact(guard).await,
        Cmd::Spawn(r) => o.spawn(r).await.map(|_| ()),
        Cmd::Archive(id) => o.archive_by(&id, Surface::Local).await,
        Cmd::Unarchive(id) => o.unarchive_by(&id, Surface::Local).await,
        Cmd::Terminate(id) => o.terminate(&id).await,
        Cmd::Overlay { id, edit } => o.set_overlay(&id, edit, Surface::Local).await,
        Cmd::OpenPr(l) => return open(&l),
        Cmd::Refresh => Ok(()),
    };
    r.map_err(|e| e.to_string())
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
    let mut fleet_px = use_signal(|| view::fleet_px(crate::Layout::WINDOW.1 as f32));
    // Bumped by the UI when the board should be re-read at once (filter toggles).
    let mut kick = use_signal(|| 0u32);
    let win = dioxus_native::use_window();

    // Terminal at ≤25 fps. The board is re-read when the event bus reports something (or the
    // UI asks), with a 1 Hz fallback for changes that come without an event (PR trackers,
    // ages); signals only change on real diffs.
    use_future(move || {
        let win = win.clone();
        async move {
            let mut tick = 0u32;
            let mut shown: Option<SessionId> = None;
            let (mut toast_seen, mut toast_left) = (None::<crate::Toast>, 0u32);
            let mut sized = HashMap::<SessionId, (u16, u16)>::new();
            let mut events = h.bus.subscribe();
            let (mut kicked, mut shown_why) = (0u32, false);
            let (mut moved_seen, mut moved_left) = (Vec::<SessionId>::new(), 0u32);
            let mut jumped_left = 0u32;
            loop {
                // Anything on the bus (or a lagged receiver) means the board may have changed.
                let mut dirty = tick == 0;
                loop {
                    use tokio::sync::broadcast::error::TryRecvError::*;
                    match events.try_recv() {
                        Ok(_) | Err(Lagged(_)) => dirty = true,
                        Err(Empty) | Err(Closed) => break,
                    }
                }
                if *kick.peek() != kicked {
                    kicked = *kick.peek();
                    dirty = true;
                }
                // After the app moved the selection, answers are held back for 0.8 s.
                if ui.peek().jumped {
                    jumped_left = if jumped_left == 0 {
                        800
                    } else {
                        jumped_left - 40
                    };
                    if jumped_left == 0 {
                        ui.write().jumped = false;
                    }
                }
                // A moved row stays marked for 3 s.
                let mv = ui.peek().moved.clone();
                if mv != moved_seen {
                    moved_left = if mv.is_empty() { 0 } else { 3000 };
                    moved_seen = mv;
                } else if moved_left > 0 {
                    moved_left = moved_left.saturating_sub(40);
                    if moved_left == 0 {
                        ui.write().moved.clear();
                        moved_seen.clear();
                    }
                }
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
                if dirty || tick.is_multiple_of(25) {
                    let v = (h.views)();
                    let archived: std::collections::BTreeSet<SessionId> = v
                        .iter()
                        .filter(|s| s.archived)
                        .map(|s| s.facts.id.clone())
                        .collect();
                    // Archived sessions (only listed while the drawer is open) get a
                    // group of their own at the end of the rail.
                    let b = view::archive_drawer((h.build)(&v, ui.peek().filter), &archived);
                    if ui.peek().archived != archived {
                        ui.write().archived = archived;
                    }
                    let n = (h.notices)();
                    if ui.peek().notices != n && !matches!(ui.peek().mode, Mode::Notices) {
                        ui.write().notices = n;
                    }
                    let changed = {
                        let st = ui.peek();
                        view::fleet_rows(&b, None) != view::fleet_rows(&st.all, None)
                            || b.needs_me != st.all.needs_me
                    };
                    if changed {
                        set_board(&mut ui.write(), b);
                    }
                    // Views carry ages, overlay flags and PRs: refresh with every read.
                    views.set(v);
                }
                let (sz, sf) = (win.surface_size(), win.scale_factor() as f32);
                let (win_w, win_h) = (sz.width as f32 / sf, sz.height as f32 / sf);
                if *fit.peek() != view::fit(win_w) {
                    fit.set(view::fit(win_w));
                }
                if *fleet_px.peek() != view::fleet_px(win_h) {
                    fleet_px.set(view::fleet_px(win_h));
                }
                let sel = ui.peek().selected.clone();
                let back = ui.peek().term_back;
                let t = sel.as_ref().and_then(|id| (h.term)(id, back));
                // The terminal says how far back it really went: keep the state honest.
                let real = t.as_ref().map_or(0, |t| t.back);
                if real != back {
                    ui.write().term_back = real;
                }
                if *term.peek() != t {
                    term.set(t);
                }
                // Detail (events, PRs, live flag): at once on selection change, else 4 Hz.
                let why = ui.peek().why;
                if sel != shown || why != shown_why || dirty || tick.is_multiple_of(6) {
                    let mut d = sel.as_ref().map(|id| (h.detail)(id)).unwrap_or_default();
                    // The rule trace replays the whole event log: only while it is shown.
                    if let (Some(id), true) = (sel.as_ref(), why) {
                        d.why = (h.why)(id);
                    }
                    shown_why = why;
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
                view: &|id| views.peek().iter().find(|v| &v.facts.id == id).cloned(),
                screen: &|id| (h.term)(id, 0).map(|t| t.text),
                now: now(),
            };
            reduce(&mut st, a, &ctx)
        };
        for cmd in cmds {
            if matches!(cmd, Cmd::Refresh) {
                kick += 1;
                continue;
            }
            let label = view::cmd_label(&cmd, &ui.peek().all);
            let types = view::cmd_types(&cmd);
            let task = h.rt.spawn(exec(h.orch.clone(), h.open.clone(), cmd));
            spawn(async move {
                let res = match tokio::task::unconstrained(task).await {
                    Ok(r) => r,
                    Err(e) => Err(e.to_string()),
                };
                // Every command reports back: "… ✓" or why nothing happened.
                if let Some(l) = label {
                    ui.write().toast = Some(view::cmd_feedback_for(&l, types, res));
                }
                kick += 1;
            });
        }
    });

    // Keys come from the window, not the DOM: blitz only delivers `keydown` to the focused
    // node and loses that focus after pointer clicks, which would leave the keyboard dead.
    let km = keymap.clone();
    let mut mods = use_signal(|| (false, false, false));
    // Pointer position in logical px, to know which pane the wheel is over.
    let pointer = use_hook(|| Arc::new(std::sync::Mutex::new((0.0f32, 0.0f32))));
    let wheel_win = dioxus_native::use_window();
    dioxus_native::use_window_event(move |e, _| match e {
        WindowEvent::PointerMoved { position, .. } => {
            let sf = wheel_win.scale_factor() as f32;
            let p = (position.x as f32 / sf, position.y as f32 / sf);
            *pointer.lock().unwrap_or_else(|e| e.into_inner()) = p;
        }
        WindowEvent::MouseWheel { delta, .. } => {
            // No scroll containers in blitz: the wheel moves our own windows instead.
            let notches = match delta {
                MouseScrollDelta::LineDelta(_, y) => *y,
                MouseScrollDelta::PixelDelta(p) => p.y as f32 / 40.0,
                _ => 0.0,
            };
            if notches == 0.0 || !matches!(ui.peek().mode, Mode::Normal) || ui.peek().help {
                return;
            }
            let up = notches > 0.0;
            let steps = (notches.abs().ceil() as i32).clamp(1, 10) * view::WHEEL_ROWS;
            let (x, _) = *pointer.lock().unwrap_or_else(|e| e.into_inner());
            let rail = if fit.peek().compact {
                200.0
            } else {
                crate::Layout::LEFT_PX as f32
            };
            let sz = wheel_win.surface_size();
            let w = sz.width as f32 / wheel_win.scale_factor() as f32;
            let inspector = fit.peek().inspector && x > w - crate::Layout::RIGHT_PX as f32;
            if x < rail {
                let px = *fleet_px.peek();
                view::scroll_fleet(&mut ui.write(), px, if up { -steps } else { steps });
            } else if !inspector {
                dispatch.call(Action::ScrollTerm(if up { steps } else { -steps }));
            }
        }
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
            let action = km.resolve_in(&c, &ui.peek(), event.repeat);
            match action {
                Some(a) => dispatch.call(a),
                // Backspace on an empty wizard input steps back.
                None if c.key == "backspace"
                    && !event.repeat
                    && matches!(ui.peek().mode, Mode::Wizard)
                    && ui.peek().input.is_empty() =>
                {
                    dispatch.call(Action::WizardBack)
                }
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
    let bar = view::top_bar_for(&st);
    // Only the rows of the visible window are annotated and rendered.
    let mut rows = view::fleet_window_at(view::fleet_rows_for(&st), fleet_px(), st.fleet_top);
    view::annotate_rows(&mut rows.rows, &views.read(), det.now, &st.moved);
    let notices = view::notices_view(&st, det.now.max(now()));
    let theme = if st.light_theme { " theme-light" } else { "" };
    let palette = view::palette_view(&st, &keymap);
    let confirm = view::confirm_view(&st);
    let why = (st.why && view.is_some()).then(|| view::why_view(&det.why, 6));
    let acts = view
        .as_ref()
        .map(|v| view::session_actions(v, &h.cfg, &keymap, det.now, st.why))
        .unwrap_or_default();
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
            class: if fit.compact { "app compact{theme}" } else { "app{theme}" },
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
                        win: rows,
                        compact: fit.compact,
                        empty: view::empty_fleet(&st.filter, &st.query, &keymap, &h.cfg),
                        onaction: move |a| dispatch.call(a),
                    }
                }
                div { class: "center",
                    if let Some(hd) = hdr {
                        div { class: "header",
                            Dot { light: hd.light }
                            span { class: "header-title", "{hd.title}" }
                            span { class: if hd.needs_me { "tag tag-red" } else { "tag" }, "{view::state_label(&hd.state)}" }
                            if !live && hd.status == "running" { span { class: "tag", "not attached" } }
                            if let Some(l) = snap.as_ref().and_then(|t| view::scroll_label(t.back, t.max_back, keymap.key_for(&Action::TermLive).as_deref())) {
                                span {
                                    class: "tag tag-scroll click",
                                    onclick: move |_| dispatch.call(Action::TermLive),
                                    "{l}"
                                }
                            }
                            span { class: "spacer" }
                            if !fit.compact {
                                if let Some(r) = hd.repo { span { class: "meta", "{r}" } }
                                if let Some(p) = hd.context_pct {
                                    span { class: view::context_class(p, &h.cfg), "context {p}%" }
                                }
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
                        actions: acts,
                        why,
                        prs: view::pr_cards(&det.prs, &h.cfg, det.now),
                        open_key: keymap.key_for(&Action::OpenPr),
                        timeline: view::timeline(&det.events, det.now, 14),
                        onaction: move |a| dispatch.call(a),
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
            if let Some(p) = palette {
                Palette { p, onaction: move |a| dispatch.call(a) }
            }
            if let Some(n) = notices {
                Notices { n, onaction: move |a| dispatch.call(a) }
            }
            if let Some(c) = confirm {
                ConfirmDialog { c, onaction: move |a| dispatch.call(a) }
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
