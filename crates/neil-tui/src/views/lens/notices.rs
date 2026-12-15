//! Notices lens (plan 3.6): what Neil sent to say a session needs you, newest first.
//! Data: `AppHandle::notices`, read by a job off the loop thread. Keys: `j k` rows, `Enter`
//! picks the session (`State::goto`, read by the shell), `r` reload, `/` filter. Read-only.

use super::artifacts::{self as a, Fk, Frame, Io, Job};
use crate::rt::{Fx, MouseIn};
use crate::ui::vlist::ListState;
use crate::ui::{Node, Role, tone};
use crate::{App, Msg as Root};
use ratatui::crossterm::event::KeyCode;
use std::rc::Rc;
use std::sync::Arc;

pub const ID: &str = "lens.notices";

/// One notice as the job read it (session id as text).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub session: String,
    pub reason: String,
    pub bridge: String,
    pub at: i64,
}

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Reload,
    Loaded(Vec<Item>, i64),
    Status(String),
    Select(usize),
    Scroll(i32),
    Filter(Fk),
    Open,
}

#[derive(Debug)]
pub struct State {
    pub io: Io,
    pub items: Arc<Vec<Item>>,
    pub shown: Arc<Vec<usize>>,
    pub sel: usize,
    pub list: Rc<ListState>,
    pub filter: String,
    pub editing: bool,
    pub status: String,
    pub loaded: bool,
    pub now: i64,
    /// `Enter`: the session to show on the stage (the shell takes it).
    pub goto: Option<String>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            io: Io::default(),
            items: Default::default(),
            shown: Default::default(),
            sel: 0,
            list: ListState::new(),
            filter: String::new(),
            editing: false,
            status: String::new(),
            loaded: false,
            now: 0,
            goto: None,
        }
    }
}

fn title(n: &Item) -> String {
    format!("session {}", n.session.chars().take(8).collect::<String>())
}

fn why(n: &Item) -> String {
    let red = neil_runner::Redactor::default();
    let r = match n.reason.as_str() {
        "needs_me" => "needs you".to_string(),
        s => s.replace('_', " "),
    };
    neil_ui::artifacts::one_line(&red, &r, 40)
}

fn channel(n: &Item) -> String {
    match n.bridge.as_str() {
        "os" => "desktop notification".into(),
        b => neil_ui::artifacts::one_line(&neil_runner::Redactor::default(), b, 24),
    }
}

fn detail(n: &Item, now: i64) -> String {
    format!(
        "{} · {} · {}",
        why(n),
        channel(n),
        neil_ui::stage::age::age_short(n.at, now)
    )
}

impl State {
    fn refilter(&mut self) {
        self.shown = Arc::new(
            (0..self.items.len())
                .filter(|&i| {
                    let n = &self.items[i];
                    a::matches(
                        &self.filter,
                        &format!("{} {}", title(n), detail(n, self.now)),
                    )
                })
                .collect(),
        );
        self.sel = self.sel.min(self.shown.len().saturating_sub(1));
    }
    fn current(&self) -> Option<&Item> {
        self.items.get(*self.shown.get(self.sel)?)
    }
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let s = &mut app.lenses.notices;
    match m {
        Msg::Opened | Msg::Reload => {
            s.status = if s.io.send(Job::Notices) {
                "Reading…".into()
            } else {
                "Unavailable: this session has no notice log".into()
            };
        }
        Msg::Loaded(v, now) => {
            (s.items, s.now, s.loaded, s.status) = (Arc::new(v), now, true, String::new());
            s.refilter();
        }
        Msg::Status(t) => s.status = t,
        Msg::Select(i) => {
            s.sel = i.min(s.shown.len().saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Filter(f) => {
            a::apply(f, &mut s.filter, &mut s.editing);
            s.sel = 0;
            s.refilter();
        }
        Msg::Open => s.goto = s.current().map(|n| n.session.clone()),
    }
}

fn w(m: Msg) -> Root {
    Root::Lens(super::Msg::Notices(m))
}

pub fn mouse(ev: &MouseIn) -> Option<Root> {
    a::pointer(ev, ID, |i| w(Msg::Select(i)), |d| w(Msg::Scroll(d)))
}

pub fn view(app: &App) -> Node<Root> {
    let s = &app.lenses.notices;
    let (items, shown, now) = (s.items.clone(), s.shown.clone(), s.now);
    let sub = format!(
        "{} of {}{}{}",
        shown.len(),
        items.len(),
        if s.filter.is_empty() && !s.editing {
            String::new()
        } else {
            format!(
                " · filter: {}{}",
                s.filter,
                if s.editing { "▏" } else { "" }
            )
        },
        if s.status.is_empty() {
            String::new()
        } else {
            format!(" · {}", s.status)
        }
    );
    let (dt, detail_lines) = match s.current() {
        Some(n) => (
            title(n),
            vec![
                a::field("Why", &why(n)),
                a::field("Channel", &channel(n)),
                a::field(
                    "When",
                    &format!("{} ago", neil_ui::stage::age::age_short(n.at, now)),
                ),
                "Enter picks the session on the stage.".to_string(),
            ],
        ),
        None => ("Notices".to_string(), vec![]),
    };
    let note = if !s.loaded {
        ("Notices", s.status.as_str())
    } else if items.is_empty() {
        (
            "Notices is empty.",
            "When a session needs you, Neil notifies you through the channels of its attention rule; each one is listed here.",
        )
    } else {
        ("No match", "Nothing matches the filter; Esc clears it.")
    };
    let (it, sh) = (items, shown.clone());
    let (editing, has) = (s.editing, !s.filter.is_empty());
    let body = a::list(
        ID,
        shown.len(),
        s.sel,
        s.list.clone(),
        Rc::new(move |i, r, b, cx, sel| {
            let n = &it[sh[i]];
            let role = tone::class(if n.reason == "needs_me" {
                "attention"
            } else {
                &n.reason
            });
            let role = if role == Role::Fg { Role::Muted } else { role };
            a::paint(r, b, cx, sel, ("●", role), &title(n), &detail(n, now));
        }),
        |i| w(Msg::Select(i)),
        Rc::new(move |k| {
            if let Some(f) = a::fk(editing, has, k) {
                return Some(w(Msg::Filter(f)));
            }
            match (editing, k.code) {
                (false, KeyCode::Enter) => Some(w(Msg::Open)),
                (false, KeyCode::Char('r')) => Some(w(Msg::Reload)),
                _ => None,
            }
        }),
        note,
    );
    a::frame(
        app,
        Frame {
            title: "Notices".into(),
            sub,
            body,
            detail_title: dt,
            detail: detail_lines,
            hints: "j/k move · Enter open the session · r reload · / filter · Esc back".into(),
        },
    )
}
