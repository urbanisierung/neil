//! Drawing the lanes: the three columns, the footer and the picker on top.

use super::rows::{AData, ASel, PData};
use super::{Lane, Mode, Msg, picker};
use crate::ui::scroll::ScrollView;
use crate::ui::tree::{Act, Tree};
use crate::ui::{Node, col, row, text};
use crate::{App, Msg as Root};
use neil_ui::stage::keys::lanes as hints;
use std::rc::Rc;

fn muted(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("text-muted wrap shrink-0").into()
}

fn line(s: impl Into<String>) -> Node<Root> {
    text(s.into()).class("truncate shrink-0").into()
}

fn title(app: &App, l: Lane, name: &str) -> String {
    if app.lanes.focus == l {
        format!("▶ {name}")
    } else {
        name.to_string()
    }
}

/// Whether the lanes have the keys: nothing (picker, menu, dialog, layer) draws over them.
pub fn active(app: &App) -> bool {
    app.lanes.picker.is_none()
        && app.lanes.local.is_none()
        && app.layers.is_empty()
        && app.dialogs.open.is_none()
        && app.host.st.stage_vm.layer.is_none()
}

/// The frame class of lane `l` (focused: heavy accent; idle: plain muted).
fn frame(app: &App, l: Lane) -> &'static str {
    crate::ui::theme::frame(app.lanes.focus == l && active(app))
}

/// Lane widths at `cols`: Projects, Activities (Details takes the rest).
pub fn widths(cols: u16) -> (u16, u16) {
    let p = (cols * 22 / 100).clamp(18, 36);
    let a = (cols * 30 / 100).clamp(24, 56);
    (p, a)
}

pub fn body(app: &App) -> Node<Root> {
    let (pw, aw) = widths(app.cols);
    row(
        "grow",
        [
            col(
                &format!("w-{pw} shrink-0 {}", frame(app, Lane::Projects)),
                projects(app),
            )
            .title(&title(app, Lane::Projects, "Projects")),
            col(
                &format!("w-{aw} shrink-0 {}", frame(app, Lane::Activities)),
                activities(app),
            )
            .title(&title(app, Lane::Activities, "Activities")),
            col(&format!("grow {}", frame(app, Lane::Details)), details(app)).title(&title(
                app,
                Lane::Details,
                "Details",
            )),
        ],
    )
}

fn tree_act(lane: Lane) -> Rc<dyn Fn(Act) -> Option<Root>> {
    Rc::new(move |a| {
        Some(Root::Lanes(match (a, lane) {
            (Act::Move(i), Lane::Projects) => super::Msg::SelProject(i),
            (Act::Move(i), _) => super::Msg::SelAct(i),
            (Act::Fold(i, o), l) => super::Msg::Fold(l, i, o),
            (Act::Activate(_), l) => super::Msg::Focus(l.next(1)),
        }))
    })
}

fn projects(app: &App) -> Vec<Node<Root>> {
    let l = &app.lanes;
    let snap = &app.home.snap;
    let name_of = |id| {
        (snap.projects.iter())
            .find(|p| p.id == id)
            .map_or(String::new(), |p| p.name.clone())
    };
    let mut out = Vec::new();
    match &l.mode {
        Mode::Name {
            parent,
            rename,
            text,
        } => {
            let what = match (rename, parent) {
                (Some(_), _) => "Rename".to_string(),
                (None, Some(p)) => format!("New sub-project of {}", name_of(*p)),
                (None, None) => "New project".to_string(),
            };
            out.push(muted(format!("{what}:")));
            out.push(line(format!("{text}▏")));
        }
        Mode::Delete(id) => {
            let parents: Vec<_> = snap.projects.iter().map(|p| (p.id, p.parent_id)).collect();
            let n = neil_core::project::subtree(&parents, *id)
                .len()
                .saturating_sub(1);
            let sub = match n {
                0 => String::new(),
                n => format!(" and {n} sub-project{}", if n == 1 { "" } else { "s" }),
            };
            out.push(muted(format!(
                "Delete {}{sub}? Its activities stay, unassigned. y deletes · Esc keeps",
                name_of(*id)
            )));
        }
        Mode::Archive(id) => out.push(muted(format!(
            "Archive {} with its sub-projects and activities? Running sessions stop. y archives · Esc keeps",
            name_of(*id)
        ))),
        Mode::Move(id) => out.push(muted(format!(
            "Move {} under the selected project · Enter · t top level · Esc",
            name_of(*id)
        ))),
        Mode::Normal => {}
    }
    let (r, i) = super::project_rows(app);
    if r.is_empty() {
        let s = if app.home.loaded || app.home.store.is_none() {
            "No projects — press n to create one"
        } else {
            "Reading…"
        };
        out.push(muted(s));
    } else {
        out.push(
            Node::leaf(
                "grow",
                Tree::new(
                    super::ID_P,
                    Rc::new(PData(r)),
                    i,
                    l.plist.clone(),
                    tree_act(Lane::Projects),
                ),
            )
            .id(super::ID_P),
        );
    }
    if !l.status.is_empty() {
        out.push(muted(l.status.clone()));
    }
    out
}

fn activities(app: &App) -> Vec<Node<Root>> {
    if super::project(app).is_none() {
        return vec![muted("Select a project first")];
    }
    let (r, i) = super::act_rows(app);
    if r.is_empty() {
        return vec![muted("No activities — press a to add one")];
    }
    vec![
        Node::leaf(
            "grow",
            Tree::new(
                super::ID_A,
                Rc::new(AData(r, app.home.snap.clone())),
                i,
                app.lanes.alist.clone(),
                tree_act(Lane::Activities),
            ),
        )
        .id(super::ID_A),
    ]
}

fn details(app: &App) -> Vec<Node<Root>> {
    let snap = &app.home.snap;
    let Some(sel) = super::selected(app) else {
        return vec![muted(match super::project(app) {
            Some(_) => "Nothing selected — press a to add an activity",
            None => "No project yet — press n to create one",
        })];
    };
    match sel {
        ASel::Group(g) => {
            let p = snap.projects.iter().find(|p| p.id == g);
            let n = snap.in_project(g).count();
            vec![
                line(format!("Sub-project {}", p.map_or("", |p| p.name.as_str()))),
                muted(format!("{n} activities")),
                muted("Select it in Projects to add to it (a)"),
            ]
        }
        ASel::Act(a) => {
            if let Some(k) =
                (app.lanes.term.as_ref()).filter(|k| super::term_of(app, a).as_ref() == Some(*k))
            {
                return vec![term_pane(app, k)];
            }
            if let Some(id) = (app.lanes.opened.as_ref())
                .filter(|o| super::session_of(app, a).as_ref() == Some(*o))
            {
                return vec![crate::views::stage::session::pane(app, id, false)];
            }
            let Some(x) = snap.acts.iter().find(|x| x.id == a) else {
                return vec![muted("Gone")];
            };
            if x.kind == neil_core::project::ActivityKind::WatchCmd {
                return watch_pane(app, x);
            }
            let mut v = vec![
                line(x.title.clone()),
                muted(x.kind.label()),
                muted(format!("repository: {}", x.repo.as_deref().unwrap_or("—"))),
                muted(format!(
                    "account: {}",
                    x.account.as_deref().unwrap_or("default")
                )),
                muted(format!("id: {}", x.key)),
            ];
            if matches!(
                x.kind,
                neil_core::project::ActivityKind::Local | neil_core::project::ActivityKind::Cloud
            ) {
                v.push(muted(
                    "The session is not running here; its pane shows when it does.",
                ));
            }
            v
        }
    }
}

/// A command watch: the command, how its newest run stands, then its live output (stdout,
/// `! `-marked stderr, the exit status of each run), scrollable; it follows the newest line
/// until scrolled up.
fn watch_pane(app: &App, x: &neil_storage::ActivityRow) -> Vec<Node<Root>> {
    let snap = &app.home.snap;
    let rows = snap.log(x.id);
    let all: std::sync::Arc<[String]> = super::watchlog::lines(rows).into();
    let l = &app.lanes;
    // Follow the end, unless the user scrolled up and has not come back to it.
    let (top, h) = (l.dlist.top(), usize::from(l.dlist.rows()));
    if l.log_pinned.get() && h > 0 && top + h >= all.len() {
        l.log_pinned.set(false);
    }
    if !l.log_pinned.get() {
        l.dlist.scroll(i32::MAX / 2);
    }
    let body: Node<Root> = if all.is_empty() {
        muted("No output yet.")
    } else {
        Node::leaf(
            "grow",
            ScrollView {
                id: super::ID_D.into(),
                lines: all,
                state: l.dlist.clone(),
                moved: Root::Lanes(Msg::Scroll(Lane::Details, 0)),
            },
        )
    };
    vec![
        line(format!("$ {}", x.title)),
        muted(super::watchlog::status(rows, snap.now)),
        muted("j/k PgUp/PgDn scroll · End follows"),
        body,
    ]
}

/// A terminal activity's shell: the strip, then the terminal (or why there is none yet).
fn term_pane(app: &App, k: &crate::term::TermKey) -> Node<Root> {
    let (s, class) =
        crate::views::stage::session::strip(app, k, crate::views::stage::session::idle_hint(app));
    let body = match crate::term::view(app, k) {
        Some(n) => n,
        None if app.lanes.starting.contains(k) => muted("Starting the shell…"),
        None => muted("No shell running — press Enter to start one"),
    };
    col(
        "grow",
        [text(s).class(&format!("{class} h-1 truncate")).into(), body],
    )
}

/// The footer: the keys of the focused lane (or of the open edit).
pub fn footer(app: &App) -> Node<Root> {
    let l = &app.lanes;
    if app.term.focus.is_some() {
        // The terminal has every key but the prefix's.
        return text(hints::line(&[hints::TERMINAL]))
            .class("text-muted truncate h-1")
            .into();
    }
    let keys: Vec<&[(&str, &str)]> = match (&l.mode, l.focus) {
        (Mode::Name { .. }, _) => vec![hints::NAME],
        (Mode::Delete(_), _) => vec![hints::DELETE],
        (Mode::Archive(_), _) => vec![hints::ARCHIVE],
        (Mode::Move(_), _) => vec![hints::MOVE],
        (_, Lane::Projects) => vec![hints::PROJECTS],
        (_, Lane::Activities) => vec![hints::ACTIVITIES],
        (_, Lane::Details) => vec![hints::DETAILS],
    };
    // The lane's keys left (cut when narrow), the shell's keys always on the right.
    let always = format!(" {}", hints::line(&[hints::ALWAYS]));
    let w = always.chars().count();
    row(
        "h-1",
        [
            text(hints::line(&keys))
                .class("text-muted truncate grow")
                .into(),
            text(always)
                .class(&format!("text-muted w-{w} shrink-0"))
                .into(),
        ],
    )
}

/// What draws over the lanes: the new-local-session flow or the add-activity picker.
pub fn overlay(app: &App) -> Option<Node<Root>> {
    super::local::view(app).or_else(|| picker::view(app))
}
