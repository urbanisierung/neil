//! The Left column (plan E5). Phase 0: the board's groups with counts; folding, marks and
//! the project tree arrive in phase 1 (1.3) and 6 (6.8).

use crate::ui::vlist::VList;
use crate::ui::{Node, RenderCx, Role, col, heading, modal};
use crate::{App, Msg, rt::RtMsg, views::stage};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use std::rc::Rc;

/// The focus and hit id of the group list.
pub const ID: &str = "left";

fn list(app: &App) -> Node<Msg> {
    let fleet = app.fleet.clone();
    let row = Rc::new(
        move |i: usize, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, sel: bool| {
            let g = &fleet.groups[i];
            let st = cx.style();
            let count = format!("{}", g.sessions);
            let w = usize::from(a.width);
            b.set_stringn(
                a.x + 1,
                a.y,
                &g.title,
                w.saturating_sub(count.len() + 3),
                st,
            );
            let role = if g.needs > 0 {
                Role::Danger
            } else {
                Role::Muted
            };
            let st = if sel { st } else { st.fg(cx.theme.color(role)) };
            b.set_stringn(
                a.x + a.width.saturating_sub(count.len() as u16 + 1),
                a.y,
                &count,
                count.len(),
                st,
            );
        },
    );
    Node::leaf(
        "grow",
        VList::new(
            ID,
            app.fleet.groups.len(),
            app.group_sel,
            app.groups.clone(),
            row,
            Rc::new(|i| Msg::Stage(stage::Msg::Group(i))),
        ),
    )
    .id(ID)
}

pub fn view(app: &App, width: u16) -> Node<Msg> {
    col(
        &format!("w-{width} border shrink-0"),
        [heading("Groups"), list(app)],
    )
}

/// Compact: the column as an overlay (`0` toggles, `Esc` closes).
pub fn overlay(app: &App) -> Node<Msg> {
    modal(
        "Groups",
        col("w-40 h-16", [list(app)]),
        Msg::Rt(RtMsg::CloseLayer),
    )
}

/// A pointer event on the Left column.
pub fn mouse(_app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    use crate::rt::MouseAct;
    let t = ev.target.as_ref()?;
    match (&ev.act, t.item) {
        (MouseAct::Click { .. }, Some(i)) => Some(Msg::Stage(stage::Msg::Group(i))),
        (MouseAct::Wheel(n), _) => Some(Msg::Stage(stage::Msg::ScrollGroups(i32::from(*n) * 3))),
        _ => None,
    }
}
