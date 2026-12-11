//! The Stage layers the reducer owns, drawn from its view-models (S4a): help, menu, profile
//! list, group picker and the two text fields. No state and no key path of their own: keys
//! reach the reducer through `App::intercept`; a click on a row is the keys that would have
//! chosen and acted on it (`Msg::Chords`).

use super::Msg as LayerMsg;
use super::help::{Doc, Row, clip, row, seg, tabs_row};
use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::rt::{MouseAct, MouseIn};
use crate::ui::palette::paint_cols;
use crate::ui::popup::Popup;
use crate::ui::{Node, RenderCx, Role, Widget};
use crate::views::stage::drive::with_ctx;
use crate::{App, Msg as RootMsg};
use neil_ui::help::{CHROME_PX, LINE_PX};
use neil_ui::lineedit::LineEdit;
use neil_ui::stage::layers::{self, LayerVm, ProfileRowVm};
use neil_ui::stage::menu::{self, Menu};
use neil_ui::view::Hint;
use ratatui::buffer::Buffer;
use ratatui::layout::{Position, Rect};
use ratatui::style::Modifier;
use std::rc::Rc;

/// Hit id of a menu result row (the item is its index).
pub const MENU_ROW: &str = "layer.menu.row";
/// Hit id of a row of the profile list and the group picker.
pub const LIST_ROW: &str = "layer.list.row";

fn vm(app: &App, height: f32) -> Option<LayerVm> {
    with_ctx(&app.src, app.now_ms(), |ctx| {
        layers::view(&app.host.st, ctx, height)
    })
}

fn hints_text(h: &[Hint]) -> String {
    (h.iter())
        .map(|x| format!("{} {}", x.keys, x.label))
        .collect::<Vec<_>>()
        .join(" · ")
}

fn pad(s: &str, n: usize) -> String {
    let c = clip(s, n);
    format!("{c:<n$}")
}

// ---- help ---------------------------------------------------------------------------

pub fn help(app: &App) -> Option<Node<RootMsg>> {
    let w = app.cols.saturating_sub(6).clamp(40, 100);
    let h = app.rows.saturating_sub(6).clamp(10, 30);
    let list_h = usize::from(h) - 3;
    let px = CHROME_PX + list_h as f32 * LINE_PX;
    let Some(LayerVm::Help(v)) = vm(app, px) else {
        return None;
    };
    // V2: over the lanes the focused lane's keys come first.
    let first = super::help::lanes_sections(app);
    let v = if first.is_empty() {
        v
    } else {
        with_ctx(&app.src, app.now_ms(), |ctx| {
            layers::help_with(&app.host.st, ctx, px, first)
        })
    };
    let cw = usize::from(w.saturating_sub(1)) / 2;
    let kw = 16.min(cw / 2);
    let mut rows: Vec<Row> = vec![
        tabs_row(&v.tabs),
        row(vec![seg("─".repeat(usize::from(w)), Role::Border)]),
    ];
    for i in 0..list_h {
        let mut segs = vec![];
        for (c, col) in v.cols.iter().enumerate() {
            let last = c + 1 == v.cols.len();
            let n = if last { cw } else { cw + 1 };
            match col.get(i) {
                Some(neil_ui::help::HelpLine::Title(t)) => segs.push(seg(pad(t, n), Role::Accent)),
                Some(neil_ui::help::HelpLine::Key(k)) => {
                    segs.push(seg(format!("  {}", pad(&k.keys, kw)), Role::Info));
                    segs.push(seg(pad(&k.label, n.saturating_sub(kw + 2)), Role::Fg));
                }
                _ => segs.push(seg(" ".repeat(n), Role::Fg)),
            }
        }
        rows.push(row(segs));
    }
    let marker = v.marker.map(|m| format!("{m}  ")).unwrap_or_default();
    rows.push(row(vec![seg(
        clip(&format!("{marker}{}", hints_text(&v.hints)), usize::from(w)),
        Role::Muted,
    )]));
    let body = move |a: Rect, b: &mut Buffer, cx: &RenderCx<'_>| {
        Widget::<RootMsg>::render(&Doc(rows.clone()), a, b, cx);
    };
    Some(popup(app, "layer.help", "Help", w + 4, h + 2, body))
}

// ---- popups -------------------------------------------------------------------------

fn popup(
    app: &App,
    id: &'static str,
    title: &str,
    w: u16,
    h: u16,
    body: impl Fn(Rect, &mut Buffer, &RenderCx<'_>) + 'static,
) -> Node<RootMsg> {
    let w = w.min(app.cols);
    let h = h.min(app.rows.saturating_sub(4)).max(5);
    let p = Popup {
        id: id.into(),
        anchor: Rect::new(app.cols.saturating_sub(w) / 2, 2, w, 0),
        size: (w, h),
        title: title.to_string().into(),
        layer: 1,
        body: Rc::new(body),
    };
    Node::leaf("w-full h-full", p).id(id)
}

/// The window of `h` rows that shows `sel`, as the first row of it.
fn start(n: usize, h: usize, sel: Option<usize>) -> usize {
    sel.map_or(0, |s| (s + 1).saturating_sub(h))
        .min(n.saturating_sub(h))
}

/// Paints rows `from..` of an `n`-row list into `a`, one hit per row.
fn paint_rows(
    a: Rect,
    b: &mut Buffer,
    cx: &RenderCx<'_>,
    id: &'static str,
    (n, sel): (usize, Option<usize>),
    one: &dyn Fn(usize, Rect, &mut Buffer),
) {
    let first = start(n, usize::from(a.height), sel);
    let on = cx
        .style()
        .bg(cx.theme.color(Role::Selection))
        .add_modifier(Modifier::BOLD);
    for (y, i) in (first..n).take(usize::from(a.height)).enumerate() {
        let line = Rect::new(a.x, a.y + y as u16, a.width, 1);
        if sel == Some(i) {
            b.set_style(line, on);
        }
        one(i, line, b);
        hits::push(line, Target::new(id).item(i));
    }
}

fn footer(a: Rect, b: &mut Buffer, cx: &RenderCx<'_>, hints: &[Hint]) {
    let muted = cx.style().fg(cx.theme.color(Role::Muted));
    let y = a.bottom().saturating_sub(1);
    b.set_stringn(
        a.x + 1,
        y,
        hints_text(hints),
        usize::from(a.width) - 1,
        muted,
    );
}

fn narrow(app: &App) -> u16 {
    app.cols.saturating_sub(4).clamp(30, 76)
}

// ---- menu ---------------------------------------------------------------------------

pub fn menu(app: &App) -> Option<Node<RootMsg>> {
    let m: Menu = menu::menu(&app.host.st)?.clone();
    let h = app.rows.saturating_sub(4).clamp(6, 20);
    Some(popup(
        app,
        "layer.menu",
        "Menu",
        narrow(app),
        h,
        move |a, b, cx| {
            paint_menu(&m, a, b, cx);
        },
    ))
}

fn paint_menu(m: &Menu, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
    if a.height < 3 {
        return;
    }
    let st = cx.style();
    let muted = st.fg(cx.theme.color(Role::Muted));
    b.set_stringn(a.x + 1, a.y, "> ", 2, muted);
    let field_w = usize::from(a.width.saturating_sub(4));
    b.set_stringn(a.x + 3, a.y, m.find.as_str(), field_w, st);
    let caret = m.find.text[..m.find.cursor].chars().count().min(field_w) as u16;
    cursor::request(Position::new(a.x + 3 + caret, a.y), Shape::Bar);
    let count = if m.shows_map() {
        String::new()
    } else {
        m.hits.len().to_string()
    };
    let cw = count.len() as u16;
    b.set_string(a.x + a.width.saturating_sub(cw + 1), a.y, &count, muted);
    let sep = "─".repeat(usize::from(a.width));
    b.set_stringn(a.x, a.y + 1, &sep, usize::from(a.width), muted);
    let list = Rect::new(a.x, a.y + 2, a.width, a.height - 2);
    if let Some(t) = m.empty_text() {
        b.set_stringn(list.x + 1, list.y, t, usize::from(list.width), muted);
        return;
    }
    if m.shows_map() {
        let mut y = list.y;
        let accent = st.fg(cx.theme.color(Role::Accent));
        let w = usize::from(list.width);
        for g in menu::map() {
            for line in
                std::iter::once((g.name, None)).chain(g.rows.iter().map(|(c, l)| (*l, Some(c))))
            {
                if y >= list.bottom() {
                    return;
                }
                match line.1 {
                    None => b.set_stringn(list.x + 1, y, line.0, w, accent),
                    Some(c) => {
                        b.set_stringn(
                            list.x + 3,
                            y,
                            pad(c, 14),
                            w,
                            st.fg(cx.theme.color(Role::Info)),
                        );
                        b.set_stringn(list.x + 18, y, line.0, w.saturating_sub(18), st)
                    }
                };
                y += 1;
            }
        }
        return;
    }
    let rows: Vec<_> = m.rows().collect();
    paint_rows(list, b, cx, MENU_ROW, (rows.len(), m.row), &|i, r, buf| {
        let it = rows[i];
        let keys = it.chord.as_ref().map(|c| c.label()).unwrap_or_default();
        paint_cols(&it.label, &it.detail, &keys, r, buf, cx);
    });
}

// ---- profile list, group picker ---------------------------------------------------------

pub fn list(app: &App) -> Option<Node<RootMsg>> {
    let (title, rows, hints) = match vm(app, 0.0)? {
        LayerVm::Profile(p) => ("Profile".to_string(), p.rows, p.hints),
        LayerVm::GroupPick(g) => (g.title, g.rows, g.hints),
        _ => return None,
    };
    let h = (rows.len() as u16 + 4).min(app.rows.saturating_sub(4));
    Some(popup(
        app,
        "layer.list",
        &title.clone(),
        narrow(app),
        h,
        move |a, b, cx| {
            let list = Rect::new(a.x, a.y, a.width, a.height.saturating_sub(1));
            let sel = rows.iter().position(|r| r.chosen);
            paint_rows(list, b, cx, LIST_ROW, (rows.len(), sel), &|i, r, buf| {
                paint_list_row(&rows[i], r, buf, cx);
            });
            footer(a, b, cx, &hints);
        },
    ))
}

fn paint_list_row(r: &ProfileRowVm, a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
    let st = cx.style();
    let muted = st.fg(cx.theme.color(Role::Muted));
    let w = usize::from(a.width);
    let items = r.items.chars().count();
    b.set_stringn(a.x + 1, a.y, &r.label, w.saturating_sub(items + 8), st);
    if r.current {
        let x = a.x + 3 + r.label.chars().count().min(w.saturating_sub(items + 8)) as u16;
        b.set_stringn(x, a.y, "now", 3, st.fg(cx.theme.color(Role::Accent)));
    }
    if items > 0 && items + 2 < w {
        b.set_stringn(a.x + (w - items - 1) as u16, a.y, &r.items, items, muted);
    }
}

// ---- text fields ----------------------------------------------------------------------

pub fn field(app: &App) -> Option<Node<RootMsg>> {
    let t = match vm(app, 0.0)? {
        LayerVm::GroupName(t) | LayerVm::Text(t) => t,
        _ => return None,
    };
    let lines = t.edit.text.lines().count().clamp(1, 5) as u16;
    let h = lines + 2 + u16::from(t.error.is_some()) + 1;
    let title = t.title.clone();
    Some(popup(
        app,
        "layer.field",
        &title,
        narrow(app),
        h,
        move |a, b, cx| {
            let st = cx.style();
            let muted = st.fg(cx.theme.color(Role::Muted));
            let edit: &LineEdit = &t.edit;
            let w = usize::from(a.width.saturating_sub(2));
            let rows = usize::from(lines);
            if edit.text.is_empty() {
                b.set_stringn(a.x + 1, a.y, t.placeholder, w, muted);
                cursor::request(Position::new(a.x + 1, a.y), Shape::Bar);
            } else {
                let before = &edit.text[..edit.cursor];
                let at = before.matches('\n').count();
                let col = before.rsplit('\n').next().map_or(0, |l| l.chars().count());
                let first = (at + 1).saturating_sub(rows);
                for (y, l) in edit.text.split('\n').skip(first).take(rows).enumerate() {
                    b.set_stringn(a.x + 1, a.y + y as u16, l, w, st);
                }
                let (cx_, cy) = (col.min(w), (at - first) as u16);
                cursor::request(Position::new(a.x + 1 + cx_ as u16, a.y + cy), Shape::Bar);
            }
            if let Some(e) = &t.error {
                let danger = st.fg(cx.theme.color(Role::Danger));
                b.set_stringn(a.x + 1, a.y + lines, e, w, danger);
            }
            footer(a, b, cx, &t.hints);
        },
    ))
}

// ---- pointer ----------------------------------------------------------------------------

/// The keys that move the choice from `cur` to row `to` of a list and act on it: `Enter`
/// acts only directly after `Up`, `Down` or a click, so the last move is always one.
fn to_row(cur: Option<usize>, to: usize) -> Vec<&'static str> {
    let mut v = vec![];
    match cur {
        None => v.extend(std::iter::repeat_n("down", to + 1)),
        Some(c) if c < to => v.extend(std::iter::repeat_n("down", to - c)),
        Some(c) if c > to => v.extend(std::iter::repeat_n("up", c - to)),
        Some(_) if to > 0 => v.extend(["up", "down"]),
        Some(_) => v.extend(["down", "up"]),
    }
    v.push("enter");
    v
}

/// A click on a row of the menu, the profile list or the group picker: the keys.
pub fn mouse(app: &App, ev: &MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    let (MouseAct::Click { .. }, Some(i)) = (&ev.act, t.item) else {
        return None;
    };
    let cur = match t.id.as_ref() {
        MENU_ROW => menu::menu(&app.host.st)?.row,
        LIST_ROW => app.host.st.stage_vm.dot_row,
        _ => return None,
    };
    Some(RootMsg::Layer(LayerMsg::Chords(to_row(cur, i))))
}

#[cfg(test)]
mod tests {
    use super::to_row;

    #[test]
    fn clicks_become_moves_then_enter() {
        assert_eq!(to_row(None, 1), ["down", "down", "enter"]);
        assert_eq!(to_row(Some(2), 0), ["up", "up", "enter"]);
        assert_eq!(to_row(Some(0), 0), ["down", "up", "enter"]);
        assert_eq!(to_row(Some(3), 3), ["up", "down", "enter"]);
    }
}
