//! `Ctrl+P` (plan 6.7): pick a saved prompt, fill its variables, PASTE it. Never sends: no
//! trailing newline or Enter is written, and no send command is made.
//!
//! Where it works: while a terminal pane has the focus (the pane host sets
//! [`State::pane`]: whether the pane's app enabled bracketed paste and how to write bytes to
//! it), while the reply field of a watched session is open, and on the plan page's prompt
//! field. Elsewhere the key is not taken (the menu's key is not shadowed).

use super::{Msg as Home, Page};
use crate::rt::Fx;
use crate::ui::select::{Item, Pick, Select};
use crate::ui::{Node, Placement, col, text};
use crate::{App, Msg as Root};
use neil_core::snippets::{Snippet, paste_bytes, paste_text};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::collections::BTreeMap;
use std::sync::Arc;

use super::store::PromptLine;

/// The focused terminal pane, as the pane host reports it.
#[derive(Clone)]
pub struct PaneTarget {
    /// The pane's app turned bracketed paste on (`CSI ? 2004 h`).
    pub bracketed: bool,
    /// Writes bytes to the pane's PTY.
    pub write: Arc<dyn Fn(Vec<u8>) + Send + Sync>,
}

impl std::fmt::Debug for PaneTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PaneTarget(bracketed: {})", self.bracketed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dest {
    Pane,
    Reply,
    Plan,
}

#[derive(Debug)]
struct Vars {
    prompt: PromptLine,
    i: usize,
    values: BTreeMap<String, String>,
    buf: String,
}

#[derive(Debug)]
pub struct Picker {
    dest: Dest,
    prompts: Vec<PromptLine>,
    sel: Select,
    vars: Option<Vars>,
}

#[derive(Debug, Default)]
pub struct State {
    pub pane: Option<PaneTarget>,
    pub picker: Option<Picker>,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Open(Dest),
    Loaded(Dest, Vec<PromptLine>),
    Key(KeyEvent),
    /// A prompt chosen on the Prompts page.
    Use(PromptLine),
}

/// The bytes written into a pane for `text`: no trailing newline; bracketed markers only
/// when the pane's app enabled bracketed paste.
pub fn pane_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    paste_bytes(text, bracketed)
}

fn dest(app: &App) -> Option<Dest> {
    if app.home.paste.pane.is_some() {
        Some(Dest::Pane)
    } else if app.watched.reply.is_some() {
        Some(Dest::Reply)
    } else if matches!(app.home.page, Some(Page::Plan))
        && matches!(app.home.plan.phase, super::plan::Phase::Edit)
    {
        Some(Dest::Plan)
    } else {
        None
    }
}

/// The shell's key hook: the open picker takes every key; `Ctrl+P` opens it where it can paste.
pub fn intercept(app: &App, k: &KeyEvent) -> Option<Root> {
    let w = |m| Some(Root::Home(Home::Paste(m)));
    if app.home.paste.picker.is_some() {
        return w(Msg::Key(*k));
    }
    if k.code == KeyCode::Char('p') && k.modifiers == KeyModifiers::CONTROL {
        return w(Msg::Open(dest(app)?));
    }
    None
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Open(d) => super::job(app, move |s| Home::Paste(Msg::Loaded(d, s.prompts()))),
        Msg::Loaded(d, p) => {
            if p.is_empty() {
                app.home.status = "No saved prompts (see `neil prompts path`)".into();
                return;
            }
            let items = p
                .iter()
                .map(|l| Item::new(l.name.clone(), preview(&l.body)))
                .collect();
            app.home.paste.picker = Some(Picker {
                dest: d,
                prompts: p,
                sel: Select::new(items),
                vars: None,
            });
        }
        Msg::Use(l) => {
            let d = dest_for_page(app);
            let p = Picker {
                dest: d,
                prompts: vec![],
                sel: Select::default(),
                vars: None,
            };
            app.home.paste.picker = Some(p);
            choose(app, l, fx);
        }
        Msg::Key(k) => key_in(app, &k, fx),
    }
}

fn dest_for_page(app: &App) -> Dest {
    if app.home.paste.pane.is_some() {
        Dest::Pane
    } else {
        Dest::Plan
    }
}

fn preview(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .chars()
        .take(60)
        .collect()
}

fn key_in(app: &mut App, k: &KeyEvent, fx: &mut Fx) {
    let Some(p) = app.home.paste.picker.as_mut() else {
        return;
    };
    if let Some(v) = p.vars.as_mut() {
        match k.code {
            KeyCode::Esc => app.home.paste.picker = None,
            KeyCode::Backspace => {
                v.buf.pop();
            }
            KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => v.buf.push(c),
            KeyCode::Enter => {
                let name = v.prompt.vars[v.i].clone();
                v.values.insert(name, std::mem::take(&mut v.buf));
                v.i += 1;
                if v.i >= v.prompt.vars.len() {
                    let (prompt, values) = (v.prompt.clone(), std::mem::take(&mut v.values));
                    finish(app, &prompt, &values, fx);
                }
            }
            _ => {}
        }
        return;
    }
    match p.sel.key(k) {
        Pick::Cancel => app.home.paste.picker = None,
        Pick::Chosen(i) => {
            let l = p.prompts[i].clone();
            choose(app, l, fx);
        }
        _ => {}
    }
}

fn choose(app: &mut App, l: PromptLine, fx: &mut Fx) {
    if l.vars.is_empty() {
        finish(app, &l, &BTreeMap::new(), fx);
    } else if let Some(p) = app.home.paste.picker.as_mut() {
        p.vars = Some(Vars {
            prompt: l,
            i: 0,
            values: BTreeMap::new(),
            buf: String::new(),
        });
    }
}

/// Renders the prompt and delivers it: a pane gets bytes, a field gets text. Never sends.
fn finish(app: &mut App, l: &PromptLine, values: &BTreeMap<String, String>, fx: &mut Fx) {
    let d = app.home.paste.picker.take().map_or(Dest::Plan, |p| p.dest);
    let rendered =
        Snippet::parse(&l.name, &l.body).and_then(|s| s.render(values).map_err(|e| e.to_string()));
    let t = match rendered {
        Ok(t) => t,
        Err(e) => {
            app.home.status = e;
            return;
        }
    };
    match d {
        Dest::Pane => {
            if let Some(p) = &app.home.paste.pane {
                (p.write)(pane_bytes(&t, p.bracketed));
            }
            if app.home.page.is_some() {
                super::update(app, Home::Close, fx);
            }
        }
        Dest::Reply => {
            if let Some(r) = app.watched.reply.as_mut() {
                r.paste(&paste_text(&t));
            }
        }
        Dest::Plan => {
            app.home.plan.field.paste(&paste_text(&t));
            if !matches!(app.home.page, Some(Page::Plan)) {
                super::update(app, Home::Open(Page::Plan), fx);
            }
        }
    }
}

/// The picker (or its variable field) over the page; `None` while closed.
pub fn view(app: &App) -> Option<Node<Root>> {
    let p = app.home.paste.picker.as_ref()?;
    let body = match &p.vars {
        Some(v) => col(
            "w-50",
            [
                Node::from(text(format!("{}: {}", v.prompt.name, v.prompt.vars[v.i]))),
                Node::from(text(format!("> {}▏", v.buf))),
                Node::from(text("Enter next · Esc cancel").class("text-muted")),
            ],
        ),
        None => col(
            "w-50 h-12",
            [
                p.sel.node("home.paste"),
                Node::from(text("Enter paste (never sends) · Esc cancel").class("text-muted")),
            ],
        ),
    };
    // Not a cascivo `modal`: that would take the keys before the shell's hook (`intercept`).
    Some(
        col("border rounded bg-surface2 px-1", [body])
            .title("Saved prompts")
            .overlay(Placement::Center),
    )
}
