//! Accounts (plan 6.10): the `[profiles.<name>]` entries with their sign-in state.
//!
//! The list comes from `Store::accounts`; the status column is filled lazily, one job per
//! account (`Store::auth_status`: the account's own `claude auth status`; Neil never reads a
//! credential file). `l`/`Enter` asks `Store::login` for the argv and environment of
//! `claude auth login` and leaves it in [`State::request`]: the Stage opens it as a plain
//! terminal pane whose output is neither logged nor kept (no history sink is attached; the
//! login prints a URL and a code). Until the Stage hosts it, the page shows the command to
//! run in another terminal. `a` names a new account: Neil does not write the user's
//! config, so it shows the exact `[profiles.<name>]` block to add.

use super::store::{AccountLine, Login};
use super::{Msg as Home, job};
use crate::rt::{Fx, MouseIn};
use crate::ui::vlist::{ListState, nav};
use crate::ui::{Node, Role};
use crate::views::lens::artifacts::{self as a, Frame};
use crate::{App, Msg as Root};
use neil_core::config::profile::valid_profile_name;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

pub const LIST: &str = "home.accounts";

/// A sign-in to host in a pane: nothing of it is logged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub account: String,
    pub login: Login,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
    Loaded(Vec<AccountLine>),
    Status(String, String),
    Select(usize),
    Scroll(i32),
    Reload,
    /// Sign in to the selected account.
    Login,
    Request(String, Option<Login>),
    /// Start typing the name of a new account.
    Add,
    Key(KeyEvent),
}

#[derive(Debug)]
pub struct State {
    pub lines: Arc<Vec<AccountLine>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub loaded: bool,
    /// Typing a new account name.
    pub naming: Option<String>,
    /// A name that is not configured yet: its block is shown.
    pub new: Option<String>,
    /// For the Stage to take and host as a terminal pane.
    pub request: Option<Request>,
    pub note: String,
}

impl Default for State {
    fn default() -> Self {
        Self {
            lines: Default::default(),
            sel: 0,
            list: ListState::new(),
            loaded: false,
            naming: None,
            new: None,
            request: None,
            note: String::new(),
        }
    }
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Accounts(m))
}

/// The block to add to `neil.toml` for a new account, and its folder.
pub fn toml_block(name: &str) -> (String, String) {
    let dir = format!("~/.claude-{name}");
    (
        format!("[profiles.{name}]\nclaude_config_dir = \"{dir}\""),
        dir,
    )
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let s = &mut app.home.accounts;
    match m {
        Msg::Opened | Msg::Reload => {
            s.note.clear();
            job(app, |st| Home::Accounts(Msg::Loaded(st.accounts())));
        }
        Msg::Snapshot => {}
        Msg::Loaded(v) => {
            s.loaded = true;
            s.sel = s.sel.min(v.len().saturating_sub(1));
            let names: Vec<String> = v.iter().map(|l| l.name.clone()).collect();
            s.lines = Arc::new(v);
            for n in names {
                job(app, move |st| {
                    let r = st.auth_status(&n);
                    Home::Accounts(Msg::Status(n, r))
                });
            }
        }
        Msg::Status(n, r) => {
            let mut v = (*s.lines).clone();
            if let Some(l) = v.iter_mut().find(|l| l.name == n) {
                l.login = Some(r);
            }
            s.lines = Arc::new(v);
        }
        Msg::Select(i) => {
            s.sel = i.min(s.lines.len().saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Login => {
            let Some(l) = s.lines.get(s.sel) else { return };
            let n = l.name.clone();
            job(app, move |st| {
                let r = st.login(&n);
                Home::Accounts(Msg::Request(n, r))
            });
        }
        Msg::Request(n, l) => match l {
            Some(login) => {
                s.note = String::new();
                s.request = Some(Request { account: n, login });
            }
            None => s.note = format!("Sign-in is not available for {n} here"),
        },
        Msg::Add => {
            s.naming = Some(String::new());
            s.new = None;
            s.note.clear();
        }
        Msg::Key(k) => naming_key(app, &k),
    }
}

fn naming_key(app: &mut App, k: &KeyEvent) {
    let s = &mut app.home.accounts;
    let Some(buf) = s.naming.as_mut() else { return };
    match k.code {
        KeyCode::Esc => s.naming = None,
        KeyCode::Backspace => {
            buf.pop();
        }
        KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) && buf.len() < 32 => {
            buf.push(c);
        }
        KeyCode::Enter => {
            let name = std::mem::take(buf);
            s.naming = None;
            if !valid_profile_name(&name) {
                s.note = "A name is lower-case letters, digits, - and _ (up to 32)".into();
            } else if let Some(i) = s.lines.iter().position(|l| l.name == name) {
                s.sel = i;
                s.note = format!("{name} exists: l signs in to it");
            } else {
                s.new = Some(name);
            }
        }
        _ => {}
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = &app.home.accounts;
    if s.naming.is_some() {
        return Some(w(Msg::Key(*k)));
    }
    if let Some(i) = nav(k, s.sel, s.lines.len(), s.list.rows()) {
        return Some(w(Msg::Select(i)));
    }
    match k.code {
        KeyCode::Esc => Some(Root::Home(Home::Close)),
        KeyCode::Enter | KeyCode::Char('l') => Some(w(Msg::Login)),
        KeyCode::Char('a') => Some(w(Msg::Add)),
        KeyCode::Char('r') => Some(w(Msg::Reload)),
        _ => None,
    }
}

pub fn mouse(_app: &App, ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, LIST, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

fn status_role(s: &str) -> Role {
    match s {
        "signed in" => Role::Success,
        "not signed in" => Role::Warning,
        _ => Role::Muted,
    }
}

/// The command a user can run by hand (paths only; no secret is in it).
pub fn command_line(r: &Request) -> String {
    let env: Vec<String> = r
        .login
        .env
        .iter()
        .filter(|(k, _)| k == "CLAUDE_CONFIG_DIR" || k == "GH_CONFIG_DIR")
        .map(|(k, v)| format!("{k}={v}"))
        .collect();
    format!("{} {}", env.join(" "), r.login.argv.join(" "))
        .trim()
        .to_string()
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.home.accounts;
    let lines = s.lines.clone();
    let ls = lines.clone();
    let status = |l: &AccountLine| l.login.clone().unwrap_or_else(|| "checking…".into());
    let mut detail = vec![];
    let dt = match lines.get(s.sel) {
        Some(l) => {
            detail.push(a::field("Name", &l.name));
            detail.push(a::field("Label", &l.label));
            detail.push(a::field("Folder", l.dir.as_deref().unwrap_or("default")));
            if !l.repos.is_empty() {
                detail.push(a::field("Repos", &l.repos.join(", ")));
            }
            detail.push(a::field("Status", &status(l)));
            l.label.clone()
        }
        None => "Accounts".into(),
    };
    if let Some(n) = &s.naming {
        detail.push(format!("New account name: {n}▏"));
    }
    if let Some(n) = &s.new {
        let (block, dir) = toml_block(n);
        detail.push(format!(
            "Add to neil.toml, then run `claude auth login` with CLAUDE_CONFIG_DIR={dir}:"
        ));
        detail.extend(block.lines().map(str::to_string));
    }
    if let Some(r) = &s.request {
        detail.push(format!(
            "Sign in {} (a terminal on the Stage; or run):",
            r.account
        ));
        detail.push(command_line(r));
    }
    if !s.note.is_empty() {
        detail.push(s.note.clone());
    }
    let body = a::list(
        LIST,
        lines.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, r, b, cx, sel| {
            let l = &ls[i];
            let st = status(l);
            a::paint(
                r,
                b,
                cx,
                sel,
                ("●", status_role(&st)),
                &format!("{}  {}", l.name, l.label),
                &st,
            );
        }),
        |i| w(Msg::Select(i)),
        Rc::new(|_| None),
        (
            if s.loaded { "No accounts" } else { "Accounts" },
            if s.loaded {
                "Add a [profiles.<name>] to neil.toml; a adds one."
            } else {
                "Reading…"
            },
        ),
    );
    a::frame(
        app,
        Frame {
            title: "Accounts".into(),
            sub: format!("{} accounts", lines.len()),
            body,
            detail_title: dt,
            detail,
            hints: "j/k move · l sign in · a add · r reload · Esc back".into(),
        },
    )
}
