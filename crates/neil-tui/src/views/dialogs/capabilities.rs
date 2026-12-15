//! Capabilities dialog ("What can I do"). Phase 4 (4.2); lane S4a.
//!
//! The rows come from neil-ui's capability registry (`capabilities::rows`) and the logic from
//! its `CapUi`/`reduce`; this file maps keys to `CapEvent`s and paints the result.
use crate::rt::Fx;
use crate::ui::{Node, Role};
use crate::views::layers::Msg as LayerMsg;
use crate::views::layers::help::{self, Msg as HelpMsg, blank, clip, row, seg};
use crate::{App, Msg as RootMsg};
use neil_core::capabilities::Ctx;
use neil_core::config::Config;
use neil_ui::capabilities::{self as cap, CapEvent, CapUi};
use neil_ui::keymap::KeyChord;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

/// The dialog's state (lives in `help::State`).
#[derive(Default)]
pub struct CapState {
    pub ui: CapUi,
}

pub fn opened(app: &mut App, _fx: &mut Fx) {
    // Demo/default configuration until the TUI has the live config (4.4).
    let cfg = Config::default();
    let ctx = Ctx {
        cfg: &cfg,
        checklist: None,
        workflows: 0,
        tools: 0,
        plugins: 0,
    };
    app.lu.help.cap = CapState {
        ui: CapUi::new(cap::rows(&ctx, None)),
    };
}

fn msg(m: HelpMsg) -> Option<RootMsg> {
    Some(RootMsg::Layer(LayerMsg::Help(m)))
}

fn ev(e: CapEvent) -> Option<RootMsg> {
    msg(HelpMsg::Cap(e))
}

/// A key while the dialog is on top.
pub fn key(app: &App, k: &KeyEvent) -> Option<RootMsg> {
    let ui = &app.lu.help.cap.ui;
    let plain = !k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let chord = |key: &str| ev(CapEvent::Key(KeyChord::plain(key)));
    match k.code {
        KeyCode::Esc if plain && (ui.filtering || !ui.filter.is_empty()) => chord("esc"),
        KeyCode::Esc => None,
        KeyCode::Enter => chord("enter"),
        KeyCode::Up => chord("up"),
        KeyCode::Down => chord("down"),
        KeyCode::PageDown => msg(HelpMsg::CapPage(1)),
        KeyCode::PageUp => msg(HelpMsg::CapPage(-1)),
        KeyCode::Tab | KeyCode::BackTab => msg(HelpMsg::ToKeys),
        KeyCode::Backspace if ui.filtering => ev(CapEvent::Backspace),
        KeyCode::Char(c) if plain && ui.filtering => ev(CapEvent::Type(c.to_string())),
        KeyCode::Char(c) if plain => {
            let mut ch = KeyChord::plain(&c.to_lowercase().to_string());
            ch.shift = c.is_uppercase();
            ev(CapEvent::Key(ch))
        }
        _ => None,
    }
}

pub fn paste(app: &App, s: String) -> Option<RootMsg> {
    let s: String = s.chars().filter(|c| !c.is_control()).take(200).collect();
    (app.lu.help.cap.ui.filtering && !s.is_empty()).then_some(RootMsg::Layer(LayerMsg::Help(
        HelpMsg::Cap(CapEvent::Type(s)),
    )))
}

pub fn view(app: &App) -> Node<RootMsg> {
    let v = cap::view(&app.lu.help.cap.ui);
    let (w, h) = help::body_size(app);
    let (w, h) = (usize::from(w), usize::from(h));
    let mut rows = vec![help::tab_row(neil_ui::help::HelpTab::Capabilities)];
    let filter = if v.filter.is_empty() && !v.filtering {
        seg("/ to filter", Role::Muted)
    } else {
        seg(
            format!(
                "{}{}",
                v.filter.as_str(),
                if v.filtering { "▏" } else { "" }
            ),
            Role::Fg,
        )
    };
    rows.push(row(vec![
        seg("Filter: ", Role::Muted),
        filter,
        seg(format!("   {}", v.count), Role::Muted),
    ]));
    if let Some(e) = &v.empty {
        rows.push(row(vec![seg(e.clone(), Role::Muted)]));
    }
    let mut selected = None;
    for g in &v.groups {
        rows.push(row(vec![seg(g.title, Role::Accent)]));
        for rv in &g.rows {
            let r = &rv.row;
            if rv.cursor {
                selected = Some(r.summary);
            }
            let mut line = row(vec![
                seg(if rv.cursor { "> " } else { "  " }, Role::Fg),
                seg(format!("{} ", r.light), crate::ui::tone::timeline(r.tone)),
                seg(format!("{:<26}", clip(r.title, 25)), Role::Fg),
                seg(clip(&r.status_text(), w.saturating_sub(31)), Role::Muted),
            ]);
            line.sel = rv.cursor;
            rows.push(line);
        }
    }
    let body = h.saturating_sub(2);
    while rows.len() < body {
        rows.push(blank());
    }
    rows.truncate(body.saturating_sub(0));
    if let Some(s) = selected {
        rows.push(row(vec![seg(clip(s, w), Role::Muted)]));
    }
    let hints: Vec<String> = v
        .hints
        .iter()
        .map(|x| format!("{} {}", x.keys, x.label))
        .collect();
    let marker = v.marker.map(|m| format!("{m}  ")).unwrap_or_default();
    rows.push(row(vec![seg(
        clip(&format!("{marker}{}", hints.join(" · ")), w),
        Role::Muted,
    )]));
    let ui = &app.lu.help.cap.ui;
    let esc = if ui.filtering || !ui.filter.is_empty() {
        RootMsg::Layer(LayerMsg::Help(HelpMsg::Cap(CapEvent::Key(
            KeyChord::plain("esc"),
        ))))
    } else {
        RootMsg::Rt(crate::rt::RtMsg::CloseLayer)
    };
    let tab = RootMsg::Layer(LayerMsg::Help(HelpMsg::ToKeys));
    help::frame("Capabilities", app, rows, esc, tab)
}
