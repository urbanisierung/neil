//! Accounts (plan 6.10): the `[profiles.<name>]` entries with their sign-in state.
//!
//! The list comes from `Store::accounts`; the status column is filled lazily, one job per
//! account (`Store::auth_status`: the account's own `claude auth status`; Neil never reads a
//! credential file). `l`/`Enter` asks `Store::login` for the argv and environment of
//! `claude auth login` and leaves it in [`State::request`]: the Stage opens it as a plain
//! terminal pane whose output is neither logged nor kept (no history sink is attached; the
//! login prints a URL and a code); when its process ends the accounts are read again and
//! their sign-in state asked again. `a` names a new account: after the name is checked,
//! `Store::add_account` writes `[profiles.<name>]` (never over an existing one) and the
//! login pane for it opens.

use super::store::{AccountLine, Login};
use super::{Msg as Home, job};
use crate::rt::{Fx, MouseIn};
use crate::term::{self, HostRef, Msg as TMsg, Tab, TermKey};
use crate::ui::vlist::{ListState, nav};
use crate::ui::{Node, Role, col, text};
use crate::views::lens::artifacts::{self as a, Frame};
use crate::{App, Msg as Root};
use neil_core::config::profile::valid_profile_name;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::rc::Rc;
use std::sync::Arc;

pub const LIST: &str = "home.accounts";

/// How the login pane's program is started (tests; the app uses its runtime).
pub type Spawn = Arc<dyn Fn(&Login) -> Result<HostRef, String> + Send + Sync>;

/// [`Spawn`] in the state (which is `Debug`).
#[derive(Clone)]
pub struct Spawner(pub Spawn);

impl std::fmt::Debug for Spawner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Spawner")
    }
}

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
    /// The pane's program runs: show it.
    Up(HostRef),
    /// It could not start.
    Failed(String),
    /// Its process ended: accounts and their state are read again.
    Ended,
    /// `add_account` ended: the summary line, or why not (then the login pane opens).
    Added(String, Result<String, String>),
    /// Start typing the name of a new account.
    Add,
    /// `Esc` on the login pane: ends the program, back to the list.
    ClosePane,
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
    /// The name just added.
    pub new: Option<String>,
    /// The sign-in being hosted in [`State::pane`].
    pub request: Option<Request>,
    /// The login pane (a terminal with no history or log sink).
    pub pane: Option<TermKey>,
    /// A seam for tests; `None`: the app's runtime starts the program.
    pub spawn: Option<Spawner>,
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
            pane: None,
            spawn: None,
            note: String::new(),
        }
    }
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Accounts(m))
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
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
                close_pane(app);
                app.home.accounts.request = Some(Request {
                    account: n,
                    login: login.clone(),
                });
                host(app, login, fx);
            }
            None => s.note = format!("Sign-in is not available for {n} here"),
        },
        Msg::Up(h) => {
            if let Some(k) = s.pane.clone() {
                term::update(app, TMsg::Watch(k.clone(), h), fx);
                term::update(app, TMsg::Enter(k), fx);
            }
        }
        Msg::Failed(e) => {
            s.pane = None;
            s.note = e;
        }
        Msg::Ended => {
            update(app, Msg::Reload, fx);
            app.home.accounts.note = "Sign-in ended; checking the accounts".into();
        }
        Msg::Added(n, r) => match r {
            Ok(line) => {
                s.new = Some(n.clone());
                s.note = line;
                job(app, move |st| {
                    let l = st.login(&n);
                    Home::Accounts(Msg::Request(n, l))
                });
                job(app, |st| Home::Accounts(Msg::Loaded(st.accounts())));
            }
            Err(e) => s.note = e,
        },
        Msg::Add => {
            s.naming = Some(String::new());
            s.new = None;
            s.note.clear();
        }
        Msg::ClosePane => close_pane(app),
        Msg::Key(k) => naming_key(app, &k),
    }
}

/// Starts `login` in a pane (off the loop). Its output reaches the terminal grid only.
fn host(app: &mut App, login: Login, fx: &mut Fx) {
    let key = TermKey {
        session: neil_core::SessionId::new(),
        tab: Tab::Shell(0),
    };
    app.home.accounts.pane = Some(key.clone());
    term::watch_only(app, key);
    if let Some(sp) = app.home.accounts.spawn.clone() {
        let m = match (sp.0)(&login) {
            Ok(h) => Msg::Up(h),
            Err(e) => Msg::Failed(e),
        };
        update(app, m, fx);
        return;
    }
    let Some(j) = app.jobs.as_ref() else {
        update(app, Msg::Up(HostRef(term::host::Engine::test(30, 100))), fx);
        return;
    };
    let (h, wk) = (j.handle().clone(), j.wake().clone());
    let rt = h.rt.clone();
    h.rt.spawn_blocking(neil_core::task::blocking(move || {
        let w2 = wk.clone();
        let end = Box::new(move || {
            w2.send(w(Msg::Ended));
        });
        let m = match term::host::Engine::command(&rt, &login.argv, &login.env, (30, 100), end) {
            Ok(e) => Msg::Up(HostRef(e)),
            Err(e) => Msg::Failed(e),
        };
        wk.send(w(m));
    }));
}

/// Ends the login program and drops its pane.
pub fn close_pane(app: &mut App) {
    if let Some(k) = app.home.accounts.pane.take() {
        term::stop(app, &k);
        let mut fx = Fx::default();
        term::update(app, TMsg::Unwatch(k), &mut fx);
    }
    app.home.accounts.request = None;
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
                s.note = format!("Adding {name}…");
                job(app, move |st| {
                    let r = st.add_account(&name);
                    Home::Accounts(Msg::Added(name, r))
                });
            }
        }
        _ => {}
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = &app.home.accounts;
    if let Some(p) = &s.pane {
        // The pane has the keyboard (the Stage's own intercept is not reached from Home).
        if app.term.live(p)
            && let Some(m) = term::intercept(app, k)
        {
            return Some(m);
        }
        return match k.code {
            KeyCode::Esc => Some(w(Msg::ClosePane)),
            KeyCode::Enter => Some(Root::Term(TMsg::Enter(p.clone()))),
            _ => None,
        };
    }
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
    if !s.note.is_empty() {
        detail.push(s.note.clone());
    }
    let head = s.request.as_ref().map(|r| {
        format!(
            "Signing in {} ({}) · Ctrl+g Esc leaves the pane, Esc ends it",
            r.account,
            command_line(r)
        )
    });
    let pane = s.pane.as_ref().and_then(|k| term::view(app, k));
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
    let body = match pane {
        Some(p) => col(
            "grow",
            [
                Node::from(text(head.unwrap_or_default()).class("shrink-0 truncate")),
                p,
            ],
        ),
        None => body,
    };
    a::frame(
        app,
        Frame {
            title: "Accounts".into(),
            sub: if s.note.is_empty() {
                format!("{} accounts", lines.len())
            } else {
                format!("{} accounts · {}", lines.len(), s.note)
            },
            body,
            detail_title: dt,
            detail,
            hints: "j/k move · l sign in · a add · r reload · Esc back".into(),
        },
    )
}
