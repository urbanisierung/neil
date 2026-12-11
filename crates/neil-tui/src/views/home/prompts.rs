//! Saved prompts (plan 6.10): `<config folder>/prompts/*.md` with their variables.
//! `Enter` pastes the selected prompt (the same path as `Ctrl+P`: variables are asked one
//! per line, nothing is ever sent); `d` deletes after a confirm. `n` makes a new prompt: a
//! name and a body (`Tab` switches, `Alt+Enter` saves through `Store::prompt_save`).

use super::paste as picker;
use super::store::PromptLine;
use super::{Msg as Home, job};
use crate::rt::{Fx, MouseIn};
use crate::ui::textarea::{Edit, TextArea};
use crate::ui::vlist::{ListState, nav};
use crate::ui::{Node, col, text};
use crate::views::lens::artifacts::{self as a, Frame};
use crate::{App, Msg as Root};
use neil_core::snippets::valid_name;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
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
    /// `n`: a new prompt.
    New,
    Key(KeyEvent),
    FormPaste(String),
    /// `prompt_save` ended.
    Saved(Result<(), String>),
}

/// The form of a new prompt.
#[derive(Debug, Default)]
pub struct Form {
    pub name: String,
    pub body: TextArea,
    /// `true`: typing in the body.
    pub in_body: bool,
    pub error: String,
}

#[derive(Debug)]
pub struct State {
    pub items: Arc<Vec<PromptLine>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub loaded: bool,
    /// The name asked about by the delete confirm.
    pub confirm: Option<String>,
    /// The new-prompt form while open.
    pub form: Option<Form>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            items: Default::default(),
            sel: 0,
            list: ListState::new(),
            loaded: false,
            confirm: None,
            form: None,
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
        Msg::New => s.form = Some(Form::default()),
        Msg::FormPaste(t) => {
            if let Some(f) = s.form.as_mut().filter(|f| f.in_body) {
                f.body.paste(&t);
            }
        }
        Msg::Key(k) => form_key(app, &k),
        Msg::Saved(r) => match r {
            Ok(()) => {
                s.form = None;
                update(app, Msg::Reload, fx);
            }
            Err(e) => {
                if let Some(f) = s.form.as_mut() {
                    f.error = e;
                }
            }
        },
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

fn form_key(app: &mut App, k: &KeyEvent) {
    let Some(f) = app.home.prompts.form.as_mut() else {
        return;
    };
    f.error.clear();
    if k.code == KeyCode::Tab || k.code == KeyCode::BackTab {
        f.in_body = !f.in_body;
        return;
    }
    if f.in_body {
        match f.body.key(k) {
            Edit::Cancel => app.home.prompts.form = None,
            Edit::Send => save(app),
            _ => {}
        }
        return;
    }
    match k.code {
        KeyCode::Esc => app.home.prompts.form = None,
        KeyCode::Enter if k.modifiers.contains(KeyModifiers::ALT) => save(app),
        KeyCode::Enter => f.in_body = true,
        KeyCode::Backspace => {
            f.name.pop();
        }
        KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) && f.name.len() < 64 => {
            f.name.push(c);
        }
        _ => {}
    }
}

fn save(app: &mut App) {
    let s = &mut app.home.prompts;
    let Some(f) = s.form.as_mut() else { return };
    let (name, body) = (f.name.clone(), f.body.text());
    if !valid_name(&name) {
        f.error = "A name is lower-case letters, digits, - and _ (up to 64)".into();
    } else if body.trim().is_empty() {
        f.error = "Type the prompt text".into();
    } else if s.items.iter().any(|l| l.name == name) {
        f.error = format!("{name} exists: pick another name");
    } else {
        job(app, move |st| {
            Home::Prompts(Msg::Saved(st.prompt_save(&name, &body)))
        });
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = &app.home.prompts;
    if s.form.is_some() {
        return Some(w(Msg::Key(*k)));
    }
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
        KeyCode::Char('n') => Some(w(Msg::New)),
        KeyCode::Char('d') => Some(w(Msg::Delete)),
        KeyCode::Char('r') => Some(w(Msg::Reload)),
        _ => None,
    }
}

pub fn mouse(_app: &App, ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, LIST, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

/// A paste goes into the new prompt's body.
pub fn paste(app: &App, t: String) -> Option<Root> {
    // The name is one line: a paste there is typed (the shell's input rule).
    (app.home.prompts.form.as_ref())
        .filter(|f| f.in_body)
        .map(|_| w(Msg::FormPaste(t)))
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
    let body = match &s.form {
        Some(f) => form_view(f),
        None => body,
    };
    a::frame(
        app,
        Frame {
            title: "Prompts".into(),
            sub: format!("{} saved prompts", items.len()),
            body,
            detail_title: dt,
            detail,
            hints: if s.form.is_some() {
                "Tab name/text · Alt+Enter save · Esc cancel"
            } else {
                "j/k move · Enter paste (never sends) · n new · d delete · Esc back"
            }
            .into(),
        },
    )
}

fn form_view(f: &Form) -> Node<Root> {
    let caret = if f.in_body { "" } else { "▏" };
    let mut kids = vec![
        Node::from(text(format!("Name: {}{caret}", f.name)).class("shrink-0")),
        col(
            "grow border",
            [Node::leaf(
                "grow",
                f.body.view(
                    "home.prompts.body",
                    "The prompt; {{var}} asks a value",
                    f.in_body,
                ),
            )],
        )
        .title("Text"),
    ];
    if !f.error.is_empty() {
        kids.push(Node::from(
            text(f.error.clone()).class("text-warning shrink-0"),
        ));
    }
    col("grow", kids)
}
