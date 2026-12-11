//! Project page (plan 6.8): the project's name, note and repositories, then its activities
//! grouped by kind (Local, Cloud, Terminal, PR, Slack, watched PR, command watcher), the
//! children of an activity (`parent_id`) indented under it. `Esc` goes back to Projects,
//! `u` files the selected activity back to Unsorted. `Enter` (or a double click) on a Local
//! or Cloud activity (its key is the session id) puts that session on the Stage and closes Home.

use super::projects::{Rows, frame};
use super::{Msg as Home, Page, store::Snapshot};
use crate::rt::{Fx, MouseAct, MouseIn};
use crate::ui::vlist::{ListState, VList, nav};
use crate::ui::{Node, Role, col, text};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::project::{ActivityKind, ProjectId};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::style::Modifier;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
    Select(usize),
    Scroll(i32),
    /// Put the session of this activity key on the Stage (closes Home).
    Go(String),
}

#[derive(Debug, Default)]
pub struct State {
    pub sel: usize,
    pub list: Rc<ListState>,
    pub area: Rc<std::cell::Cell<ratatui::layout::Rect>>,
}

/// A kind heading with its count, or an activity (index into `snap.acts`) at a depth.
#[derive(Clone, Copy, PartialEq, Eq)]
enum R {
    Head(ActivityKind, usize),
    Act(usize, u8),
}

fn rows(s: &Snapshot, p: ProjectId) -> Vec<R> {
    let mine: Vec<usize> = (0..s.acts.len())
        .filter(|&i| s.acts[i].project_id == Some(p))
        .collect();
    let has = |id| mine.iter().any(|&i| s.acts[i].id == id);
    let is_root = |i: usize| s.acts[i].parent_id.is_none_or(|q| !has(q));
    fn add(s: &Snapshot, mine: &[usize], at: usize, depth: u8, out: &mut Vec<R>) {
        out.push(R::Act(at, depth));
        for &c in mine {
            if s.acts[c].parent_id == Some(s.acts[at].id) && depth < 6 {
                add(s, mine, c, depth + 1, out);
            }
        }
    }
    let mut out = Vec::new();
    for k in ActivityKind::ALL {
        let roots: Vec<usize> = (mine.iter().copied())
            .filter(|&i| s.acts[i].kind == k && is_root(i))
            .collect();
        if roots.is_empty() {
            continue;
        }
        let at = out.len();
        out.push(R::Head(k, 0));
        for r in roots {
            add(s, &mine, r, 0, &mut out);
        }
        out[at] = R::Head(k, out.len() - at - 1);
    }
    out
}

fn page(app: &App) -> Option<ProjectId> {
    match app.home.page? {
        Page::Project(p) => Some(p),
        _ => None,
    }
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    let rs = page(app).map_or(vec![], |p| rows(&app.home.snap, p));
    let n = rs.len();
    let s = &mut app.home.project;
    match m {
        Msg::Opened => s.sel = 0,
        Msg::Snapshot => {
            s.sel = s.sel.min(n.saturating_sub(1));
            if matches!(rs.get(s.sel), Some(R::Head(..))) && s.sel + 1 < n {
                s.sel += 1;
            }
        }
        Msg::Select(i) => {
            s.sel = i.min(n.saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Go(key) => go(app, &key, fx),
    }
}

/// `Go`: the session on the Stage, as a click on its row in the Left column does.
fn go(app: &mut App, key: &str, fx: &mut Fx) {
    use crate::ui::Kind as Tk;
    use crate::views::toasts;
    let id = key
        .parse::<neil_core::SessionId>()
        .ok()
        .filter(|id| app.host.st.all.find(id).is_some());
    let Some(id) = id else {
        return toasts::toast(app, Tk::Warning, "That session is not on the board");
    };
    super::update(app, Home::Close, fx);
    let ev = crate::views::stage::drive::In::Click(neil_ui::stage::Click::Row(id));
    let m = Root::Stage(crate::views::stage::Msg::In(ev, app.now_ms()));
    crate::views::update(app, m, fx);
}

/// The session key of row `i`, for the kinds whose key is a session id.
fn session_key(app: &App, i: usize) -> Option<String> {
    let rs = rows(&app.home.snap, page(app)?);
    match rs.get(i)? {
        R::Act(j, _) => {
            let a = &app.home.snap.acts[*j];
            matches!(a.kind, ActivityKind::Local | ActivityKind::Cloud).then(|| a.key.clone())
        }
        R::Head(..) => None,
    }
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Project(m))
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = &app.home.project;
    let rs = rows(&app.home.snap, page(app)?);
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    if let Some(i) = nav(k, s.sel, rs.len(), s.list.rows()) {
        let i = match rs.get(i) {
            Some(R::Head(..)) if i > s.sel => i + 1,
            Some(R::Head(..)) => i.saturating_sub(1),
            _ => i,
        };
        return (i < rs.len()).then(|| w(Msg::Select(i)));
    }
    match (k.code, rs.get(s.sel)) {
        (KeyCode::Esc, _) => Some(Root::Home(Home::Open(Page::Projects))),
        (KeyCode::Enter, _) => session_key(app, s.sel).map(|k| w(Msg::Go(k))),
        (KeyCode::Char('u'), Some(R::Act(i, _))) => {
            Some(Root::Home(Home::File(app.home.snap.acts[*i].id, None)))
        }
        _ => None,
    }
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    let t = ev.target.as_ref().filter(|t| t.id == super::ID)?;
    match (&ev.act, t.item) {
        (MouseAct::Click { count }, Some(i)) if *count >= 2 => session_key(app, i)
            .map(|k| w(Msg::Go(k)))
            .or(Some(w(Msg::Select(i)))),
        (MouseAct::Click { .. }, Some(i)) => Some(w(Msg::Select(i))),
        (MouseAct::Wheel(n), _) => Some(w(Msg::Scroll(i32::from(*n) * 3))),
        _ => None,
    }
}

pub fn paste(_app: &App, _t: String) -> Option<Root> {
    None
}

pub fn view(app: &App) -> Node<Root> {
    let snap = app.home.snap.clone();
    let Some(p) = page(app).and_then(|p| snap.projects.iter().find(|x| x.id == p)) else {
        let sub = if app.home.loaded {
            "This project is gone"
        } else {
            "Reading…"
        };
        return frame(
            "Project",
            sub.into(),
            col("grow", Vec::<Node<Root>>::new()),
            "Esc back",
        );
    };
    let rs = Rc::new(rows(&snap, p.id));
    let s = &app.home.project;
    let t = |s: String, c: &str| -> Node<Root> { text(s).class(c).into() };
    let repos = if p.repos.is_empty() {
        "no repositories".into()
    } else {
        p.repos.join(", ")
    };
    let head = col(
        "shrink-0 px-1",
        [
            t(p.name.clone(), "bold truncate"),
            t(p.note.clone(), "truncate"),
            t(format!("Repos: {repos}"), "text-muted truncate"),
        ],
    );
    let (sn, r2) = (snap.clone(), rs.clone());
    let body = Node::leaf(
        "grow",
        Rows {
            list: VList::new(
                super::ID,
                rs.len(),
                s.sel,
                s.list.clone(),
                Rc::new(move |i, a, b, cx, sel| match r2[i] {
                    R::Head(k, n) => {
                        let st = cx.style().add_modifier(Modifier::BOLD);
                        b.set_stringn(a.x, a.y, format!("{} ({n})", k.label()), a.width.into(), st);
                    }
                    R::Act(j, d) => {
                        let x = &sn.acts[j];
                        let mut r = a;
                        let pad = u16::from(d) * 2 + 2;
                        r.x += pad.min(a.width);
                        r.width = a.width.saturating_sub(pad);
                        paint(r, b, cx, sel, ("○", Role::Muted), &x.title, x.kind.label());
                    }
                }),
                Rc::new(|i| w(Msg::Select(i))),
            ),
            area: s.area.clone(),
            drag_from: usize::MAX,
        },
    )
    .id(super::ID);
    let sub = format!(
        "{} activities{}{}",
        snap.in_project(p.id).count(),
        if app.home.status.is_empty() {
            ""
        } else {
            " · "
        },
        app.home.status
    );
    let inner = col("grow", [head, body]);
    frame(
        "Project",
        sub,
        inner,
        "j/k move · Enter open session · u back to Unsorted · Esc back to Projects",
    )
}
