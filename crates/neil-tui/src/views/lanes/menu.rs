//! The context menu of a lane entry: right click on a project or an activity, or `.` /
//! Shift+F10 / the Menu key on the selected one. It lists what can be done to that entry,
//! each row with the lane key that does the same; Enter (or the row's key, or a click) runs
//! it, Esc or a click outside closes it. Every row is an existing [`super::Msg`].

use super::rows::ASel;
use super::{Lane, Mode, Msg, Op, local};
use crate::rt::hits::{self, Target};
use crate::rt::{MouseAct, MouseIn};
use crate::ui::popup::Popup;
use crate::ui::{Node, RenderCx, Role, Widget};
use crate::{App, Msg as Root};
use neil_core::project::ProjectId;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use std::rc::Rc;

/// Hit ids: the rows, and the screen around the box (a click there closes).
pub const ID: &str = "lanes.menu";
pub const ID_OUT: &str = "lanes.menu.out";

/// One row: what it says, the lane key that does the same, and what it does.
#[derive(Clone, Debug)]
pub struct Item {
    pub label: String,
    /// Static for Neil's rows; a plugin action brings its own key.
    pub key: std::borrow::Cow<'static, str>,
    pub msg: Msg,
    /// Destructive (drawn in the danger colour).
    pub danger: bool,
}

#[derive(Clone, Debug)]
pub struct State {
    pub title: String,
    pub items: Vec<Item>,
    pub sel: usize,
    /// The cell the box hangs from (the pointer, or the selected row).
    pub at: (u16, u16),
}

#[derive(Clone, Debug)]
pub enum CMsg {
    Sel(usize),
    Run(usize),
    Close,
}

fn item(label: impl Into<String>, key: &'static str, msg: Msg) -> Item {
    Item {
        label: label.into(),
        key: key.into(),
        msg,
        danger: false,
    }
}

fn danger(mut i: Item) -> Item {
    i.danger = true;
    i
}

fn name(app: &App, p: ProjectId) -> String {
    (app.home.snap.projects.iter())
        .find(|x| x.id == p)
        .map_or_else(String::new, |x| x.name.clone())
}

/// The rows for project `p`.
pub fn for_project(app: &App, p: ProjectId) -> State {
    if p == super::rows::LOOSE {
        let q = || Msg::Profiles(super::profiles::Msg::Open);
        return State {
            title: super::rows::LOOSE_LABEL.into(),
            items: vec![
                item("Open sessions", "Enter", Msg::Focus(Lane::Activities)),
                item("Quick session from profile…", "Q", q()),
                item(
                    "New project…",
                    "n",
                    Msg::Begin(Mode::Name {
                        parent: None,
                        rename: None,
                        text: String::new(),
                    }),
                ),
            ],
            sel: 0,
            at: (0, 0),
        };
    }
    let nm = |parent, rename, text| {
        Msg::Begin(Mode::Name {
            parent,
            rename,
            text,
        })
    };
    let title = name(app, p);
    let items = vec![
        item("Open activities", "Enter", Msg::Focus(Lane::Activities)),
        item("Add activity…", "a", Msg::Add),
        item("New local session…", "a l", Msg::Local(local::Msg::Open(p))),
        item(
            "Subscriptions…",
            "S",
            Msg::Subs(super::subs::Msg::Open(Some(p))),
        ),
        item("New sub-project…", "N", nm(Some(p), None, String::new())),
        item("Rename…", "r", nm(None, Some(p), title.clone())),
        item("Move…", "m", Msg::Begin(Mode::Move(p))),
        item("Archive…", "x", Msg::Begin(Mode::Archive(p))),
        danger(item("Delete…", "d", Msg::Begin(Mode::Delete(p)))),
        item("New project…", "n", nm(None, None, String::new())),
    ];
    State {
        title,
        items,
        sel: 0,
        at: (0, 0),
    }
}

/// The rows for the Activities row `sel`.
pub fn for_activity(app: &App, sel: ASel) -> State {
    match sel {
        ASel::Group(g) => State {
            title: name(app, g),
            items: vec![
                item("Open sub-project", "Enter", Msg::GoProject(g)),
                item("Add activity…", "a", Msg::Add),
            ],
            sel: 0,
            at: (0, 0),
        },
        ASel::Title(_) => State {
            title: "Title group".into(),
            items: vec![
                item("Show details", "→", Msg::Focus(Lane::Details)),
                item("Add activity…", "a", Msg::Add),
            ],
            sel: 0,
            at: (0, 0),
        },
        ASel::Act(a) => {
            let x = app.home.snap.acts.iter().find(|x| x.id == a);
            let title = x.map_or_else(String::new, |x| x.title.clone());
            let web = super::open::is_link(app, a);
            let mut items = vec![item(
                "Show details",
                if web { "→" } else { "Enter" },
                Msg::Focus(Lane::Details),
            )];
            items.push(item(
                super::open::menu_label(app, a),
                if web { "Enter" } else { "o" },
                Msg::Open(a),
            ));
            items.push(item("Move to project…", "m", Msg::Begin(Mode::MoveAct(a))));
            items.push(item("Archive", "x", Msg::Run(Op::Archive(a))));
            if x.is_some_and(|x| x.project_id.is_some()) {
                items.push(item("Remove from project", "u", Msg::Run(Op::Unassign(a))));
            }
            items.push(item("Add activity…", "a", Msg::Add));
            if let Some(x) = x {
                items.extend(super::kinds::ext::menu_items(app, x));
            }
            State {
                title,
                items,
                sel: 0,
                at: (0, 0),
            }
        }
        ASel::Branch(..) | ASel::Pr(..) => {
            let r = super::rows::ref_of(&app.lanes.refs, sel);
            let (title, branch, pr) = match r {
                Some((b, Some(p))) => (
                    format!("#{} {}", p.pr.number, p.pr.title),
                    b.name.clone(),
                    true,
                ),
                Some((b, None)) => (b.name.clone(), b.name.clone(), false),
                None => (String::new(), String::new(), false),
            };
            let open = if pr {
                "Open PR in browser"
            } else {
                "Open on GitHub"
            };
            State {
                title,
                items: vec![
                    item(open, "o", Msg::OpenRef(sel)),
                    item("Copy branch name", "c", Msg::Copy(branch)),
                    item("Show details", "→", Msg::Focus(Lane::Details)),
                ],
                sel: 0,
                at: (0, 0),
            }
        }
    }
}

/// The cell a keyboard-opened menu hangs from: under the selected row of `lane`.
pub fn anchor(app: &App, lane: Lane) -> (u16, u16) {
    let (st, i) = match lane {
        Lane::Projects => (&app.lanes.plist, super::project_rows(app).1),
        _ => (&app.lanes.alist, super::act_rows(app).1),
    };
    st.row_at(i).map_or((2, 3), |(x, y)| (x + 2, y))
}

fn wrap(m: CMsg) -> Root {
    Root::Lanes(Msg::Menu(m))
}

/// Whether `k` opens the menu: `.`, Shift+F10, the Menu key.
pub fn opens(k: &KeyEvent) -> bool {
    match k.code {
        KeyCode::Char('.') => !k
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT),
        KeyCode::F(10) => k.modifiers.contains(KeyModifiers::SHIFT),
        KeyCode::Menu => true,
        _ => false,
    }
}

pub fn key(app: &App, k: &KeyEvent) -> Option<Root> {
    let s = app.lanes.menu.as_ref()?;
    let n = s.items.len();
    let m = match k.code {
        KeyCode::Esc => CMsg::Close,
        _ if opens(k) => CMsg::Close,
        KeyCode::Up | KeyCode::Char('k') => CMsg::Sel((s.sel + n - 1) % n.max(1)),
        KeyCode::Down | KeyCode::Char('j') | KeyCode::Tab => CMsg::Sel((s.sel + 1) % n.max(1)),
        KeyCode::Home => CMsg::Sel(0),
        KeyCode::End => CMsg::Sel(n.saturating_sub(1)),
        KeyCode::Enter => CMsg::Run(s.sel),
        KeyCode::Char(c) => {
            let i = (s.items.iter()).position(|it| it.key.len() == 1 && it.key.starts_with(c));
            CMsg::Run(i?)
        }
        _ => return None,
    };
    Some(wrap(m))
}

pub fn mouse(app: &App, ev: &MouseIn) -> Option<Root> {
    app.lanes.menu.as_ref()?;
    let t = ev.target.as_ref()?;
    match (t.id.as_ref(), &ev.act, t.item) {
        (ID, MouseAct::Click { .. }, Some(i)) => Some(wrap(CMsg::Run(i))),
        (ID, MouseAct::Hover, Some(i)) => Some(wrap(CMsg::Sel(i))),
        (ID, MouseAct::Wheel(d), _) => {
            let s = app.lanes.menu.as_ref()?;
            let n = s.items.len().max(1) as i32;
            let i = (s.sel as i32 + i32::from(d.signum())).rem_euclid(n);
            Some(wrap(CMsg::Sel(i as usize)))
        }
        (ID_OUT, MouseAct::Click { .. } | MouseAct::Right, _) => Some(wrap(CMsg::Close)),
        _ => None,
    }
}

/// Runs a menu message; a row's own message goes on to the lanes.
pub fn update(app: &mut App, m: CMsg, fx: &mut crate::rt::Fx) {
    match m {
        CMsg::Sel(i) => {
            if let Some(s) = app.lanes.menu.as_mut() {
                s.sel = i.min(s.items.len().saturating_sub(1));
            }
        }
        CMsg::Close => app.lanes.menu = None,
        CMsg::Run(i) => {
            let run = (app.lanes.menu.take()).and_then(|s| s.items.get(i).map(|x| x.msg.clone()));
            if let Some(m) = run {
                super::update(app, m, fx);
            }
        }
    }
}

/// The box (and the click-outside region around it), or nothing when closed.
pub fn view(app: &App) -> Option<Node<Root>> {
    let s = app.lanes.menu.clone()?;
    let kw = (s.items.iter())
        .map(|i| i.key.chars().count())
        .max()
        .unwrap_or(0) as u16;
    let lw = (s.items.iter())
        .map(|i| i.label.chars().count())
        .max()
        .unwrap_or(0) as u16;
    let title: String = s.title.chars().take(28).collect();
    let w = (lw + kw + 7)
        .max(title.chars().count() as u16 + 6)
        .min(app.cols);
    let h = s.items.len() as u16 + 2;
    let screen = Rect::new(0, 0, app.cols, app.rows);
    let r = crate::ui::popup::place(Rect::new(s.at.0, s.at.1, 1, 1), w, h, screen);
    let (items, sel) = (Rc::new(s.items), s.sel);
    let body = move |a: Rect, b: &mut Buffer, cx: &RenderCx<'_>| {
        paint(a, b, cx, &items, sel, kw);
    };
    let o = Outside {
        screen,
        title: format!(" {title} "),
        body: Rc::new(body),
    };
    let at = crate::ui::Placement::At(r.x, r.y);
    Some(Node::leaf(&format!("w-{} h-{}", r.width, r.height), o).overlay(at))
}

fn paint(a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, items: &[Item], sel: usize, kw: u16) {
    let base = cx.style();
    let on = crate::ui::theme::selected(cx, base);
    let key = base.fg(cx.theme.color(Role::Info));
    for (y, it) in items.iter().enumerate().take(usize::from(a.height)) {
        let line = Rect::new(a.x, a.y + y as u16, a.width, 1);
        let mut st = base.fg(cx
            .theme
            .color(if it.danger { Role::Danger } else { Role::Fg }));
        if y == sel {
            b.set_style(line, on);
            st = st.patch(on);
        }
        let mark = if y == sel { "▸ " } else { "  " };
        b.set_stringn(line.x, line.y, mark, 2, st);
        let lw = usize::from(a.width.saturating_sub(kw + 3));
        b.set_stringn(line.x + 2, line.y, &it.label, lw, st);
        let kx = a.right().saturating_sub(kw + 1);
        let ks = if y == sel { key.patch(on) } else { key };
        b.set_stringn(kx, line.y, &it.key, usize::from(kw), ks);
        hits::push(line, Target::new(ID).item(y));
    }
}

/// The box, over a screen-wide region that closes the menu on a click outside it. The
/// node is the box's own rect (placed with `Placement::At`), so the lanes stay drawn.
struct Outside {
    screen: Rect,
    title: String,
    body: Rc<crate::ui::popup::BodyFn>,
}

impl<M> Widget<M> for Outside {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        let old = hits::set_layer(2);
        hits::push(self.screen, Target::new(ID_OUT));
        hits::set_layer(old);
        let p = Popup {
            id: ID.into(),
            anchor: Rect::new(area.x, area.y, 0, 0),
            size: (area.width, area.height),
            title: self.title.clone().into(),
            layer: 3,
            body: self.body.clone(),
        };
        Widget::<M>::render(&p, area, buf, cx);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}
