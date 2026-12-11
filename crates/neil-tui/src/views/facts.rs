//! The Facts column (plan 1.5, E5): the facts block of the focused pane's view-model
//! (`neil_ui::stage::pane::Block::Facts`, the one the GUI draws), in cells. The words, the
//! rows of a page and the page count are the reducer's; `Alt+B` and `[` `]` go to it as
//! keys (`Pane::facts`, `Pane::facts_page`). No stage rule is written here.
//!
//! A column when `app.fit.facts` has a width (mid, wide) and the pane's `facts` is on;
//! an overlay otherwise (compact, narrow). With no pane on the stage (phase-0 shell) the
//! column shows the selected row of the fleet.

use super::stage::drive::{self, In};
use crate::ui::{Node, Text, col, heading, modal, row, text};
use crate::{App, Msg, rt::RtMsg, views::stage::Msg as StageMsg};
use neil_ui::stage::pane::{Block, PaneSrc, StageScreen, screen_with};

/// The facts block of the pane that has the keys, as the reducer lays it out in a pane
/// of the class `cols` falls in: its rows, page, page count, head and note.
struct Page {
    rows: Vec<(String, String)>,
    page: usize,
    pages: usize,
    head: String,
    note: Option<String>,
}

fn page_of(app: &App, cols: u16) -> Option<Page> {
    app.host.st.stage_vm.pane()?;
    let (w, _) = drive::win_px(cols, app.rows);
    let now = app.now_ms();
    let screen = drive::with_ctx(&drive::src_of(app), now, |ctx| {
        screen_with(
            &app.host.st,
            ctx,
            &PaneSrc::default(),
            w,
            app.host.st.stage_clock,
        )
    })?;
    let StageScreen::Pane(vm) = screen else {
        return None;
    };
    vm.blocks.into_iter().find_map(|b| match b.block {
        Block::Facts {
            rows,
            page,
            pages,
            head,
            note,
            ..
        } => Some(Page {
            rows,
            page,
            pages,
            head,
            note,
        }),
        _ => None,
    })
}

/// Whether the focused pane has its facts on; no pane counts as on (the phase-0 column).
pub fn on(app: &App) -> bool {
    app.host.st.stage_vm.pane().is_none_or(|p| p.facts)
}

fn chip(app: &App, k: &str) -> Msg {
    Msg::Stage(StageMsg::In(
        In::Chip(k.parse().expect("a chord")),
        app.now_ms(),
    ))
}

fn fallback(app: &App) -> Vec<Node<Msg>> {
    let Some(r) = app.fleet.rows.get(app.selected) else {
        let t: Text = text("No session selected.").class("text-muted");
        return vec![heading("Facts"), Node::from(t)];
    };
    let title: Text = text(r.title.as_str()).class("wrap bold");
    let repo: Text =
        text(r.repo.as_deref().unwrap_or("no repository")).class("text-muted truncate");
    let state: Text = text(format!("state: {}", r.state)).class("truncate");
    vec![heading("Facts"), title.into(), repo.into(), state.into()]
}

fn body(app: &App, cols: u16, title: bool) -> Vec<Node<Msg>> {
    let Some(p) = page_of(app, cols) else {
        return fallback(app);
    };
    let mut v: Vec<Node<Msg>> = if title {
        vec![heading("Facts")]
    } else {
        vec![]
    };
    if !p.head.is_empty() {
        let t: Text = text(p.head).class("text-muted truncate");
        v.push(t.into());
    }
    for (k, val) in p.rows {
        let key: Text = text(k).class("text-muted w-11 shrink-0 truncate");
        let lines: Vec<Node<Msg>> = val
            .split('\n')
            .map(|l| Node::from(text(l.to_string()).class("wrap")))
            .collect();
        v.push(row("", [Node::from(key), col("grow", lines)]));
    }
    if let Some(n) = p.note {
        let t: Text = text(n).class("text-muted wrap");
        v.push(t.into());
    }
    if p.pages > 1 {
        let at: Text = text(format!("page {} of {}", p.page + 1, p.pages)).class("text-muted px-1");
        v.push(row(
            "",
            [
                Node::leaf("shrink-0", Label::new("facts.prev", "[ prev")),
                Node::from(at),
                Node::leaf("shrink-0", Label::new("facts.next", "next ]")),
            ],
        ));
    }
    v
}

/// A clickable page label: draws its text and is a hit target.
struct Label {
    id: &'static str,
    text: &'static str,
}

impl Label {
    fn new(id: &'static str, text: &'static str) -> Self {
        Label { id, text }
    }
}

impl crate::ui::Widget<Msg> for Label {
    fn render(
        &self,
        area: ratatui::layout::Rect,
        buf: &mut ratatui::buffer::Buffer,
        cx: &crate::ui::RenderCx<'_>,
    ) {
        crate::rt::hits::push(area, crate::rt::hits::Target::new(self.id));
        buf.set_stringn(
            area.x,
            area.y,
            self.text,
            usize::from(area.width),
            cx.style(),
        );
    }
    fn intrinsic(&self, axis: ratatui::layout::Direction) -> u16 {
        if axis == ratatui::layout::Direction::Horizontal {
            self.text.chars().count() as u16
        } else {
            1
        }
    }
}

/// The column, `width` cells wide.
pub fn view(app: &App, width: u16) -> Node<Msg> {
    col(
        &format!("w-{width} border px-1 shrink-0"),
        body(app, app.cols, true),
    )
    .id("facts")
}

/// Compact and narrow: the column as an overlay (`Alt+B` toggles it).
pub fn overlay(app: &App) -> Node<Msg> {
    // The overlay shows the rows the mid class has room for, as `Alt+B` would in a column.
    let cols = neil_ui::stage::fit::MID_FROM_COLS;
    modal(
        "Facts",
        col("w-40", body(app, cols, false)),
        Msg::Rt(RtMsg::CloseLayer),
    )
}

/// A pointer event on the Facts column: the page labels are `[` and `]`.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    use crate::rt::MouseAct;
    let t = ev.target.as_ref()?;
    match (t.id.as_ref(), &ev.act) {
        ("facts.prev", MouseAct::Click { .. }) => Some(chip(app, "[")),
        ("facts.next", MouseAct::Click { .. }) => Some(chip(app, "]")),
        _ => None,
    }
}

/// Whether the overlay shows: `Alt+B` opened it where no column fits.
pub fn on_overlay(app: &App) -> bool {
    app.facts_open
}
