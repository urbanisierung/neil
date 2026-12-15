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

impl Picker {
    /// The filter typed into the prompt list.
    pub fn filter(&self) -> &str {
        self.sel.filter()
    }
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
    /// A click on picker row `i` (of the filtered rows): highlights and confirms it.
    Click(usize),
    /// The wheel over the picker: rows to scroll.
    Wheel(i32),
}

/// The pointer over the picker (hit id `home.paste`); `None` while it is closed.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Root> {
    use crate::rt::MouseAct;
    app.home.paste.picker.as_ref()?;
    let t = ev.target.as_ref().filter(|t| t.id.as_ref() == ID)?;
    let m = match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) => Msg::Click(i),
        (MouseAct::Wheel(n), _) => Msg::Wheel(i32::from(*n) * 3),
        _ => return None,
    };
    Some(Root::Home(Home::Paste(m)))
}

const ID: &str = "home.paste";

/// The bytes written into a pane for `text`: no trailing newline; bracketed markers only
/// when the pane's app enabled bracketed paste.
pub fn pane_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    paste_bytes(text, bracketed)
}

/// The terminal pane with the focus: its app's bracketed-paste state (DECSET 2004) and a
/// writer that queues bytes for its host on the feed (never on the loop). `State::pane`
/// (a host that sets it itself) wins.
pub fn pane(app: &App) -> Option<PaneTarget> {
    if let Some(p) = &app.home.paste.pane {
        return Some(p.clone());
    }
    let key = app.term.focus.clone()?;
    let feed = app.term.feed.clone()?;
    let bracketed = app.term.views.get(&key)?.frame.modes.bracketed_paste;
    Some(PaneTarget {
        bracketed,
        write: Arc::new(move |b| feed.send(crate::term::feed::Cmd::Write(key.clone(), b))),
    })
}

fn dest(app: &App) -> Option<Dest> {
    if pane(app).is_some() {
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
        Msg::Click(i) => {
            let Some(p) = app.home.paste.picker.as_mut().filter(|p| p.vars.is_none()) else {
                return;
            };
            p.sel.highlight_row(i);
            if let Some((i, _)) = p.sel.current() {
                let l = p.prompts[i].clone();
                choose(app, l, fx);
            }
        }
        Msg::Wheel(d) => {
            if let Some(p) = &app.home.paste.picker {
                p.sel.scroll(d);
            }
        }
    }
}

fn dest_for_page(app: &App) -> Dest {
    if pane(app).is_some() {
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
            if let Some(p) = pane(app) {
                (p.write)(pane_bytes(&t, p.bracketed));
            }
            if matches!(app.home.page, Some(Page::Prompts)) {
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
                p.sel.node(ID),
                Node::from(text("Enter paste (never sends) · Esc cancel").class("text-muted")),
            ],
        ),
    };
    // Not a cascivo `modal`: that would take the keys before the shell's hook (`intercept`).
    Some(
        col(
            &format!("bg-surface2 px-1 {}", crate::ui::theme::FOCUS),
            [body],
        )
        .title("Saved prompts")
        .overlay(Placement::Center),
    )
}
