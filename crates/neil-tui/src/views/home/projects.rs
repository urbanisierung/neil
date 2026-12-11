//! Projects page (plan 6.8): the projects with their activity counts, then the Unsorted
//! activities with the project suggested for each.
//!
//! Keys: `j k` rows, `Enter` opens a project, `f` files an Unsorted row to its suggestion,
//! `F` picks a project by number, `n` new project, `a` accounts, `p` prompts, `Esc` closes.
//! Mouse: a click selects, a double click opens, DRAGGING an Unsorted row onto a project row
//! files it (the drop is found from the list's last frame; the press selects the row).

use super::{Msg as Home, Page, store::Snapshot};
use crate::rt::{
    Fx, MouseAct, MouseIn,
    hits::{self, Target},
};
use crate::ui::vlist::{ListState, VList, nav};
use crate::ui::{Node, RenderCx, Role, Widget, col, text};
use crate::views::lens::artifacts::paint;
use crate::{App, Msg as Root};
use neil_core::SessionId;
use neil_core::project::{ActivityId, ActivityKind, ProjectId};
use neil_storage::ActivityRow;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Debug)]
pub enum Msg {
    Opened,
    Snapshot,
    Select(usize),
    Scroll(i32),
    /// `F`: choose the project of this activity by number (`None`: close the picker).
    Pick(Option<ActivityId>),
}

#[derive(Debug, Default)]
pub struct State {
    pub sel: usize,
    pub list: Rc<ListState>,
    /// Where the list was drawn last frame (a drop is resolved against it).
    pub area: Rc<Cell<Rect>>,
    pub pick: Option<ActivityId>,
    /// `Reload` was asked once for the Left column (see `app.rs`).
    pub asked: bool,
}

/// What a row is: a project (index into `snap.projects`), the Unsorted heading, an
/// Unsorted activity (index into `snap.acts`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum R {
    Project(usize),
    Head,
    Act(usize),
}

/// Which activities [`needs`] counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Project(ProjectId),
    /// Activities in no project.
    Unsorted,
    /// Every filed activity (the Projects heading).
    Filed,
}

/// How many activities of `scope` need the person: a session-like activity (Local, Cloud;
/// its key is the session id) whose session is on the board's needs-me list (`Board::needs_me`) (red, not
/// silenced). A child session counts as its own activity wherever it is filed; terminals,
/// pull requests and watchers have no light of their own. Pure: no IO.
pub fn needs(snap: &Snapshot, needs_me: &[SessionId], scope: Scope) -> usize {
    let hit = |a: &&ActivityRow| match scope {
        Scope::Project(p) => a.project_id == Some(p),
        Scope::Unsorted => a.project_id.is_none(),
        Scope::Filed => a.project_id.is_some(),
    };
    (snap.acts.iter().filter(hit))
        .filter(|a| matches!(a.kind, ActivityKind::Local | ActivityKind::Cloud))
        .filter(|a| needs_me.iter().any(|s| s.as_str() == a.key))
        .count()
}

fn rows(s: &Snapshot) -> Vec<R> {
    let un: Vec<R> = (s.acts.iter().enumerate())
        .filter(|(_, a)| a.project_id.is_none())
        .map(|(i, _)| R::Act(i))
        .collect();
    let mut v: Vec<R> = (0..s.projects.len()).map(R::Project).collect();
    if !un.is_empty() {
        v.push(R::Head);
        v.extend(un);
    }
    v
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let rs = rows(&app.home.snap);
    let n = rs.len();
    let s = &mut app.home.projects;
    match m {
        Msg::Opened => {}
        Msg::Snapshot => {
            s.sel = s.sel.min(n.saturating_sub(1));
            s.pick = None;
            if rs.get(s.sel) == Some(&R::Head) && s.sel + 1 < n {
                s.sel += 1;
            }
        }
        Msg::Select(i) => {
            s.sel = i.min(n.saturating_sub(1));
            s.list.follow();
        }
        Msg::Scroll(d) => s.list.scroll(d),
        Msg::Pick(a) => s.pick = a,
    }
}

fn w(m: Msg) -> Root {
    Root::Home(Home::Projects(m))
}

fn open(p: Page) -> Option<Root> {
    Some(Root::Home(Home::Open(p)))
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let (snap, s) = (&app.home.snap, &app.home.projects);
    let rs = rows(snap);
    let cur = rs.get(s.sel).copied();
    if let Some(a) = s.pick {
        return match k.code {
            KeyCode::Char(c @ '1'..='9') => {
                let p = snap.projects.get(c as usize - '1' as usize)?;
                Some(Root::Home(Home::File(a, Some(p.id))))
            }
            _ => Some(w(Msg::Pick(None))),
        };
    }
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    if let Some(i) = nav(k, s.sel, rs.len(), s.list.rows()) {
        // The heading is not a row to stand on.
        let i = match rs.get(i) {
            Some(R::Head) if i > s.sel => i + 1,
            Some(R::Head) => i.saturating_sub(1),
            _ => i,
        };
        return (i < rs.len()).then(|| w(Msg::Select(i)));
    }
    match (k.code, cur) {
        (KeyCode::Esc, _) => Some(Root::Home(Home::Close)),
        (KeyCode::Enter, Some(R::Project(i))) => open(Page::Project(snap.projects[i].id)),
        (KeyCode::Char('f'), Some(R::Act(i))) => {
            let a = snap.acts[i].id;
            Some(Root::Home(Home::File(a, Some(snap.suggestion(a)?))))
        }
        (KeyCode::Char('F'), Some(R::Act(i))) if !snap.projects.is_empty() => {
            Some(w(Msg::Pick(Some(snap.acts[i].id))))
        }
        (KeyCode::Char('n'), _) => open(Page::Plan),
        (KeyCode::Char('a'), _) => open(Page::Accounts),
        (KeyCode::Char('p'), _) => open(Page::Prompts),
        _ => None,
    }
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    let (snap, s) = (&app.home.snap, &app.home.projects);
    let t = ev.target.as_ref().filter(|t| t.id == super::ID)?;
    let rs = rows(snap);
    match (&ev.act, t.item) {
        (MouseAct::Click { count }, Some(i)) => match rs.get(i)? {
            R::Project(p) if *count >= 2 => open(Page::Project(snap.projects[*p].id)),
            R::Head => None,
            _ => Some(w(Msg::Select(i))),
        },
        (MouseAct::DragStart, Some(i)) => Some(w(Msg::Select(i))),
        (MouseAct::DragEnd { .. }, Some(from)) => {
            let (a, y0) = (s.area.get(), s.area.get().y);
            let inside = ev.x >= a.x && ev.x < a.x + a.width && ev.y >= y0 && ev.y < y0 + a.height;
            let over = s.list.top() + usize::from(ev.y.saturating_sub(y0));
            match (rs.get(from)?, rs.get(over)) {
                (R::Act(i), Some(R::Project(p))) if inside => Some(Root::Home(Home::File(
                    snap.acts[*i].id,
                    Some(snap.projects[*p].id),
                ))),
                _ => None,
            }
        }
        (MouseAct::Wheel(n), _) => Some(w(Msg::Scroll(i32::from(*n) * 3))),
        _ => None,
    }
}

pub fn paste(_app: &App, _t: String) -> Option<Root> {
    None
}

/// The windowed rows of a page; keys are the page's (`home::key`), the leaf takes none.
pub struct Rows {
    pub list: VList<Root>,
    pub area: Rc<Cell<Rect>>,
    /// Rows from this index on start a drag when pressed.
    pub drag_from: usize,
}

impl Widget<Root> for Rows {
    fn render(&self, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
        self.area.set(a);
        self.list.render(a, b, cx);
        let top = self.list.state.top();
        let end = (top + usize::from(a.height)).min(self.list.len);
        for i in top.max(self.drag_from)..end {
            let line = Rect::new(a.x, a.y + (i - top) as u16, a.width, 1);
            hits::push(line, Target::new(self.list.id.clone()).item(i).draggable());
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
    fn focusable(&self) -> bool {
        true
    }
}

/// Page frame: title, a status line, the body, one hint line.
pub fn frame(title: &str, sub: String, body: Node<Root>, hints: &str) -> Node<Root> {
    let t = |s: String| -> Node<Root> { text(s).class("text-muted truncate shrink-0").into() };
    col("grow border", [t(sub), body, t(hints.into())]).title(title)
}

pub fn view(app: &App) -> Node<Root> {
    let (snap, s) = (app.home.snap.clone(), &app.home.projects);
    let nm = Rc::new(app.host.st.all.needs_me.clone());
    let rs = Rc::new(rows(&snap));
    let sub = match (app.home.store.is_some(), app.home.loaded, &s.pick) {
        (false, ..) => "Projects are not available in this session".to_string(),
        (_, false, _) => "Reading…".into(),
        (.., Some(_)) => {
            let n = snap.projects.iter().take(9).enumerate();
            let l: Vec<String> = n.map(|(i, p)| format!("{} {}", i + 1, p.name)).collect();
            format!("File to: {} · Esc cancels", l.join(" · "))
        }
        _ if rs.is_empty() => "No projects yet: n starts one".to_string(),
        _ => format!(
            "{} projects · {} unsorted{}{}",
            snap.projects.len(),
            snap.unsorted().count(),
            if app.home.status.is_empty() {
                ""
            } else {
                " · "
            },
            app.home.status
        ),
    };
    let (sn, r2) = (snap.clone(), rs.clone());
    let first_act = rs
        .iter()
        .position(|r| matches!(r, R::Act(_)))
        .unwrap_or(usize::MAX);
    let body = Node::leaf(
        "grow",
        Rows {
            list: VList::new(
                super::ID,
                rs.len(),
                s.sel,
                s.list.clone(),
                Rc::new(move |i, a, b, cx, sel| match r2[i] {
                    R::Project(p) => {
                        let p = &sn.projects[p];
                        let n = sn.in_project(p.id).count();
                        let k = needs(&sn, &nm, Scope::Project(p.id));
                        let (lead, d) = match k {
                            0 => (("◆", Role::Accent), format!("{n} activities")),
                            _ => (
                                ("●", Role::Danger),
                                format!("{n} activities · {k} need you"),
                            ),
                        };
                        paint(a, b, cx, sel, lead, &p.name, &d);
                    }
                    R::Head => {
                        let st = cx.style().add_modifier(ratatui::style::Modifier::BOLD);
                        let n = sn.unsorted().count();
                        b.set_stringn(
                            a.x,
                            a.y,
                            format!("Unsorted ({n})"),
                            usize::from(a.width),
                            st,
                        );
                    }
                    R::Act(i) => {
                        let x = &sn.acts[i];
                        let to = sn
                            .suggestion(x.id)
                            .and_then(|p| sn.projects.iter().find(|q| q.id == p))
                            .map_or("no suggestion".to_string(), |p| format!("→ {}", p.name));
                        let d = format!("{} {to}", x.kind.label());
                        paint(a, b, cx, sel, ("○", Role::Muted), &x.title, &d);
                    }
                }),
                Rc::new(|i| w(Msg::Select(i))),
            ),
            area: s.area.clone(),
            drag_from: first_act,
        },
    )
    .id(super::ID);
    let hints = "j/k · Enter open · f file · F pick · drag to a project · n new · a · p · Esc";
    frame("Projects", sub, body, hints)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(id: i64, kind: ActivityKind, key: &str, project: Option<i64>) -> ActivityRow {
        ActivityRow {
            id,
            kind,
            key: key.into(),
            project_id: project,
            parent_id: None,
            title: key.into(),
            repo: None,
            account: None,
            ord: 0,
            created_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn needs_counts_session_activities_on_the_needs_me_list() {
        use ActivityKind as K;
        let snap = Snapshot {
            acts: vec![
                act(1, K::Local, "s1", Some(7)),
                act(2, K::Cloud, "s2", Some(7)),
                act(3, K::Local, "s3", Some(7)),
                act(4, K::Terminal, "s1", Some(7)),
                act(5, K::Local, "s4", None),
                act(6, K::Cloud, "s5", Some(8)),
            ],
            ..Default::default()
        };
        let nm: Vec<SessionId> = ["s1", "s2", "s4", "s5"]
            .map(|s| s.parse().unwrap())
            .to_vec();
        assert_eq!(
            needs(&snap, &nm, Scope::Project(7)),
            2,
            "terminal has no light"
        );
        assert_eq!(needs(&snap, &nm, Scope::Project(8)), 1);
        assert_eq!(needs(&snap, &nm, Scope::Unsorted), 1);
        assert_eq!(needs(&snap, &nm, Scope::Filed), 3);
        assert_eq!(needs(&snap, &[], Scope::Filed), 0);
    }
}
