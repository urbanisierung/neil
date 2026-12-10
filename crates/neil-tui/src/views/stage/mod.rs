//! The Stage (plan E5). Phase 0: the session list of the fleet as a frame for the lanes;
//! triage (1.2), focus panes (1.4) and the pane kinds replace it.

pub mod other;
pub mod pr;
pub mod session;
pub mod triage;
pub mod watched;

use crate::rt::Fx;
use crate::ui::vlist::VList;
use crate::ui::{Node, RenderCx, Role, col};
use crate::{App, Msg as RootMsg};
use neil_core::Light;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use std::rc::Rc;

/// The focus and hit id of the Stage list.
pub const ID: &str = "stage";

#[derive(Clone, Debug)]
pub enum Msg {
    Select(usize),
    /// Wheel: rows, positive down. The selection stays.
    Scroll(i32),
    Group(usize),
    ScrollGroups(i32),
    ToggleLeft,
    ToggleFacts,
    /// Run / config change / Neil item panes (3.4).
    Other(other::Msg),
    /// 3.3: the watch pane and its reply field.
    Watched(watched::Msg),
}

pub fn update(app: &mut App, m: Msg, fx: &mut Fx) {
    match m {
        Msg::Select(i) => {
            app.selected = i.min(app.fleet.rows.len().saturating_sub(1));
            app.list.follow();
        }
        Msg::Scroll(d) => app.list.scroll(d),
        Msg::Group(i) => {
            app.group_sel = i.min(app.fleet.groups.len().saturating_sub(1));
            app.groups.follow();
            if let Some(r) = app.fleet.rows.iter().position(|r| r.group == app.group_sel) {
                app.selected = r;
                app.list.follow();
            }
        }
        Msg::ScrollGroups(d) => app.groups.scroll(d),
        Msg::ToggleLeft => app.left_open = !app.left_open,
        Msg::ToggleFacts => app.facts_open = !app.facts_open,
        Msg::Other(m) => other::update(app, m, fx),
        Msg::Watched(m) => watched::update(app, m, fx),
    }
}

fn mark(l: Light) -> (&'static str, Role) {
    match l {
        Light::Red => ("●", Role::Danger),
        Light::Green => ("▶", Role::Success),
        Light::Pending => ("◌", Role::Info),
        _ => ("○", Role::Muted),
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    if let Some(lens) = crate::views::lens::view(app) {
        return lens;
    }
    if let Some(pane) = pr::view(app) {
        return pane;
    }
    if let Some(w) = watched::view(app) {
        return w;
    }
    let fleet = app.fleet.clone();
    let row = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
            let r = &fleet.rows[i];
            let st = cx.style();
            let (m, role) = mark(r.light);
            let mst = if sel { st } else { st.fg(cx.theme.color(role)) };
            b.set_stringn(a.x + 1, a.y, m, 1, mst);
            b.set_stringn(a.x + 3, a.y, &r.state, 9, mst);
            let w = usize::from(a.width);
            let repo = r.repo.as_deref().unwrap_or("");
            let repo_w = if w > 60 { 24 } else { 0 };
            b.set_stringn(a.x + 13, a.y, &r.title, w.saturating_sub(14 + repo_w), st);
            if repo_w > 0 {
                let rst = if sel {
                    st
                } else {
                    st.fg(cx.theme.color(Role::Muted))
                };
                b.set_stringn(a.x + a.width - repo_w as u16, a.y, repo, repo_w - 1, rst);
            }
        },
    );
    let list = Node::leaf(
        "grow",
        VList::new(
            ID,
            app.fleet.rows.len(),
            app.selected,
            app.list.clone(),
            row,
            Rc::new(|i| RootMsg::Stage(Msg::Select(i))),
        ),
    )
    .id(ID);
    col("grow border", [list]).title(if app.loaded {
        "Sessions"
    } else {
        "Sessions (reading…)"
    })
}
