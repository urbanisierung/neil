use super::{CSS, fleet::Fleet, handle, inspector::InspectorPane, terminal::Terminal};
use crate::{Cmd, KeyChord, Keymap, ReduceCtx, UiState, backspace, header, reduce, type_text};
use dioxus::prelude::*;
use neil_board::SessionView;
use neil_board::Surface;
use neil_orchestrator::Orchestrator;
use std::{sync::Arc, time::Duration};

fn chord(e: &KeyboardData) -> KeyChord {
    let m = e.modifiers();
    let k = e.key().to_string();
    let key = match k.as_str() {
        "Enter" => "enter".into(),
        "Escape" => "esc".into(),
        "ArrowUp" => "up".into(),
        "ArrowDown" => "down".into(),
        "Backspace" => "backspace".into(),
        _ => k.to_lowercase(),
    };
    KeyChord {
        ctrl: m.ctrl(),
        shift: m.shift(),
        alt: m.alt(),
        key,
    }
}

async fn exec(o: Arc<Orchestrator>, c: Cmd) {
    let _ = match c {
        Cmd::Answer { guard, a } => o.answer(guard, a, Surface::Local).await,
        Cmd::SendLine { guard, line } => o.send_line(guard, &line, Surface::Local).await,
        Cmd::Compact { guard } => o.compact(guard).await,
        Cmd::Spawn(r) => o.spawn(r).await.map(|_| ()),
        Cmd::Refresh => Ok(()),
    };
}

#[component]
pub fn App() -> Element {
    let h = handle();
    let keymap = use_hook(|| {
        Keymap::defaults()
            .with_config(&h.cfg.bind, &h.cfg.wizard)
            .unwrap_or_else(|_| Keymap::defaults())
    });
    let mut ui = use_signal(UiState::default);
    let mut views = use_signal(Vec::<SessionView>::new);
    let mut term = use_signal(String::new);

    // ≤30 fps refresh; also wakes on bus traffic via the short poll.
    use_future(move || async move {
        loop {
            let v = (h.views)();
            let b = (h.build)(&v, ui.read().filter.clone());
            let sel = ui.read().selected.clone();
            if let Some(id) = &sel {
                term.set(h.orch.vt_html(id).unwrap_or_default());
            }
            ui.write().board = b;
            views.set(v);
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
    });

    let onkey = move |e: KeyboardEvent| {
        let c = chord(&e.data());
        let mut st = ui.write();
        let action = keymap.resolve(&c, &st.mode);
        match action {
            Some(a) => {
                let ctx = ReduceCtx {
                    cfg: &h.cfg,
                    guard: &|id| h.orch.issue_guard(id),
                    has_decision: &|id| {
                        views
                            .read()
                            .iter()
                            .any(|v| &v.facts.id == id && v.facts.state == "needs_me")
                    },
                };
                for cmd in reduce(&mut st, a, &ctx) {
                    h.rt.spawn(exec(h.orch.clone(), cmd));
                }
            }
            None if !c.ctrl && !c.alt && c.key.chars().count() == 1 => type_text(&mut st, &c.key),
            None if c.key == "backspace" => backspace(&mut st),
            None => {}
        }
    };

    let st = ui.read();
    let sel = st.selected.clone();
    let view = sel
        .as_ref()
        .and_then(|id| views.read().iter().find(|v| &v.facts.id == id).cloned());
    let hdr = view.as_ref().map(header);
    let toast = st.toast.clone();
    rsx! {
        style { {CSS} }
        div { class: "app", tabindex: "0", onkeydown: onkey,
            div { class: "left", Fleet { html: crate::fleet_html(&st.board, sel.as_ref()) } }
            div { class: "center",
                if let Some(hd) = hdr {
                    div { class: "header",
                        span { class: "light-{crate::render::light_class(hd.light)}", "{crate::light_glyph(hd.light)}" }
                        span { "{hd.title}" }
                        span { class: "meta", "{hd.state} · {hd.age}" }
                    }
                }
                Terminal { html: term() }
                if let Some(t) = toast { div { class: "toast", "{t}" } }
            }
            div { class: "right", InspectorPane { prs: view.as_ref().map(|v| crate::inspector(v).prs).unwrap_or_default() } }
        }
    }
    .into()
}
