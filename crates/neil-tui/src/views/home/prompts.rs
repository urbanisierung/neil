//! Saved prompts (plan 6.10): `<config folder>/prompts/*.md` with their variables.
//! `Enter` pastes the selected prompt (the same path as `Ctrl+P`: variables are asked one
//! per line, nothing is ever sent); `d` deletes after a confirm. Making a new prompt is a
//! file in the folder (`neil prompts path`); there is no editor here.

use super::paste as picker;
use super::store::PromptLine;
use super::{Msg as Home, job};
use crate::rt::{Fx, MouseIn};
use crate::ui::Node;
use crate::ui::vlist::{ListState, nav};
use crate::views::lens::artifacts::{self as a, Frame};
use crate::{App, Msg as Root};
use ratatui::crossterm::event::{KeyCode, KeyEvent};
use std::rc::Rc;
use std::sync::Arc;

pub const LIST: &str = "home.prompts";

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
    Loaded(Vec<PromptLine>),
    Select(usize),
    Scroll(i32),
    Reload,
    Paste,
    /// `d`: asks first.
    Delete,
    ConfirmDelete(bool),
}

#[derive(Debug)]
pub struct State {
    pub items: Arc<Vec<PromptLine>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub loaded: bool,
    /// The name asked about by the delete confirm.
    pub confirm: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Default::default(),
            sel: 0,
            list: ListState::new(),
            loaded: false,
            confirm: None,
        }
    }
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Prompts(m))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let s = &mut app.home.prompts;
    match m {
        Msg::Opened | Msg::Reload => {
            s.confirm = None;
            job(app, |st| Home::Prompts(Msg::Loaded(st.prompts())));
        }
        Msg::Snapshot => {}
        Msg::Loaded(v) => {
            s.loaded = true;
            s.sel = s.sel.min(v.len().saturating_sub(1));
            s.items = Arc::new(v);
        }
        Msg::Select(i) => {
            s.sel = i.min(s.items.len().saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Paste => {
            if let Some(l) = s.items.get(s.sel).cloned() {
                picker::update(app, picker::Msg::Use(l), fx);
            }
        }
        Msg::Delete => s.confirm = s.items.get(s.sel).map(|l| l.name.clone()),
        Msg::ConfirmDelete(yes) => {
            let Some(n) = s.confirm.take() else { return };
            if yes {
                job(app, move |st| match st.prompt_remove(&n) {
                    Ok(()) => Home::Prompts(Msg::Loaded(st.prompts())),
                    Err(e) => Home::Done(Err(e)),
                });
            }
        }
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = &app.home.prompts;
    if s.confirm.is_some() {
        return match k.code {
            KeyCode::Char('y') | KeyCode::Enter => Some(w(Msg::ConfirmDelete(true))),
            _ => Some(w(Msg::ConfirmDelete(false))),
        };
    }
    if let Some(i) = nav(k, s.sel, s.items.len(), s.list.rows()) {
        return Some(w(Msg::Select(i)));
    }
    match k.code {
        KeyCode::Esc => Some(Root::Home(Home::Close)),
        KeyCode::Enter => Some(w(Msg::Paste)),
        KeyCode::Char('d') => Some(w(Msg::Delete)),
        KeyCode::Char('r') => Some(w(Msg::Reload)),
        _ => None,
    }
}

pub fn mouse(_app: &App, ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, LIST, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

/// A paste into the page is not a thing.
pub fn paste(_app: &App, _t: String) -> Option<Root> {
    None
}

fn first_line(body: &str) -> String {
    body.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.home.prompts;
    let items = s.items.clone();
    let it = items.clone();
    let mut detail = vec![];
    let dt = match items.get(s.sel) {
        Some(l) => {
            detail.push(a::field(
                "Vars",
                &if l.vars.is_empty() {
                    "none".to_string()
                } else {
                    l.vars.join(", ")
                },
            ));
            detail.extend(l.body.lines().take(6).map(str::to_string));
            l.name.clone()
        }
        None => "Prompts".into(),
    };
    if let Some(n) = &s.confirm {
        detail.insert(0, format!("Delete {n}? y yes · any other key no"));
    }
    let body = a::list(
        LIST,
        items.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, r, b, cx, sel| {
            let l = &it[i];
            let v = if l.vars.is_empty() {
                String::new()
            } else {
                format!("{{{}}}", l.vars.join(","))
            };
            a::paint(
                r,
                b,
                cx,
                sel,
                ("›", crate::ui::Role::Muted),
                &format!("{}  {}", l.name, first_line(&l.body)),
                &v,
            );
        }),
        |i| w(Msg::Select(i)),
        Rc::new(|_| None),
        if s.loaded {
            (
                "No saved prompts",
                "Put a .md file in the prompts folder (neil prompts path).",
            )
        } else {
            ("Prompts", "Reading…")
        },
    );
    a::frame(
        app,
        Frame {
            title: "Prompts".into(),
            sub: format!("{} saved prompts", items.len()),
            body,
            detail_title: dt,
            detail,
            hints: "j/k move · Enter paste (never sends) · d delete · r reload · Esc back".into(),
        },
    )
}
