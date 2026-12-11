//! The action row: the keys that work now (plan E5, 1.6; UX.md "Layout", "Learn the keys").
//!
//! Mapping only. The chips are the stage reducer's (`neil_ui::stage::pane::ActionRow` of
//! the pane in focus, or the key row of a lens in focus, or the start chips of the stage
//! with no item: what `gui/stage.rs` `ActionRow` draws), so a chip shows only when its key
//! acts now, `.` and `,` are never dropped, and no key is written here.
//!
//! In cells:
//! - the acts are drawn left to right, then `.` and `,`, then `Ctrl+Q quit` (always: the
//!   first-frame probe waits for it). Acts that do not fit are dropped whole from the end
//!   and `.` says `all actions (+n)`.
//! - a chip whose chord a legacy terminal cannot send is not drawn (the app does not know
//!   the terminal's protocol in `view`, so it is never drawn, even under kitty); its act
//!   stays in the `.` list, which is clickable.
//! - a click presses the chip's chord (`drive::In::Chip`), only when the chord is
//!   [`click_safe`] (H7: a click never answers or sends), and never on a dim chip.
//! - right click on the stage presses `.`.
//!
//! The `.` list ([`dot_list`]) is `Layer::DotList`: its rows are `stage::dot_rows`, the
//! chosen row is `stage_vm.dot_row`; `Up`, `Down`, `Enter`, `Esc` are the reducer's keys,
//! a click on a row is `Click::DotRow`.

use crate::rt::MouseAct;
use crate::rt::hits::{self, Target};
use crate::rt::input::{Proto, deliver};
use crate::ui::{Node, Placement, RenderCx, Role, Widget, row};
use crate::views::stage::drive::{self, In};
use crate::views::stage::triage::{click_safe, width, wrap};
use crate::{App, Msg};
use neil_ui::KeyChord;
use neil_ui::stage::pane::{Chip, ChipRole, PaneSrc, StageScreen};
use neil_ui::stage::{self, Click, Layer};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;
use ratatui::widgets::{Block, Widget as _};

/// The hit id of a chip (item: its place in [`Shown::chips`]).
pub const CHIP: &str = "actions.chip";
/// The hit id of a row of the `.` list (item: the row).
pub const DOT_ROW: &str = "layer.dot.row";
/// The hit id of the body of the `.` list.
pub const DOT: &str = "layer.dot";
/// The hit layer of the `.` list (over the stage's layers).
const LAYER: u8 = 5;
/// The words at the right end, always drawn.
const QUIT: &str = "Ctrl+Q quit";
/// The hint while an app layer (menu, help) is open.
const LAYER_HINT: &str = " Esc close";

/// The chips on the row now, in order, and what else the row says.
#[derive(Debug, Default)]
pub struct Shown {
    /// Acts first (`n_acts` of them), then `.`, then `,`.
    pub chips: Vec<Chip>,
    pub n_acts: usize,
    /// One quiet line in place of chips (a pane without the keys).
    pub quiet: Option<&'static str>,
}

/// Whether a legacy terminal can send every chord of the chip: no hint for a key that
/// cannot be pressed.
fn reachable(c: &Chip) -> bool {
    !c.chords.is_empty()
        && c.chords
            .iter()
            .all(|k| deliver(&k.clone().normalized(), Proto::Legacy).is_some())
}

/// The cells of a chip: `cap label`.
fn chip_w(c: &Chip) -> usize {
    let cap = width(&c.cap);
    cap + usize::from(cap > 0) + width(&c.label)
}

/// The words of `.` without a count.
fn base_label(l: &str) -> &str {
    l.split(" (+").next().unwrap_or(l)
}

/// The reducer's chips for what has the keyboard now (the row the GUI draws).
fn chips_of(app: &App) -> (Vec<Chip>, usize, Option<&'static str>) {
    drive::with_ctx(&drive::src_of(app), app.now_ms(), |ctx| {
        let ui = &app.host.st;
        match stage::pane::screen_with(ui, ctx, &PaneSrc::default(), ui.win_w, ui.stage_clock) {
            Some(StageScreen::Pane(v)) => (v.actions.chips, v.actions.dropped, v.actions.quiet),
            Some(StageScreen::Lens(_)) => {
                let r = stage::pane::hub_lens_row(ui, ctx, ui.win_w);
                (r.chips, r.dropped, r.quiet)
            }
            Some(StageScreen::Clear(c)) => (c.start, 0, None),
            None => (vec![], 0, None),
        }
    })
}

/// The row at `cols` cells: the reducer's chips, the unreachable ones out, then fitted.
pub fn shown(app: &App, cols: u16) -> Shown {
    let (all, dropped, quiet) = chips_of(app);
    let total = all.len();
    let mut acts: Vec<Chip> = Vec::new();
    let mut tail: Vec<Chip> = Vec::new();
    for c in all.into_iter().filter(reachable) {
        if c.role == ChipRole::Act {
            acts.push(c);
        } else {
            tail.push(c);
        }
    }
    // Chips the reducer drew as acts but a legacy terminal cannot send are in the list.
    let mut hidden = dropped + total - acts.len() - tail.len();
    let room = usize::from(cols).saturating_sub(width(QUIT) + 3);
    let used = |a: &[Chip], t: &[Chip]| -> usize {
        let n = a.len() + t.len();
        let set_off = if a.is_empty() || t.is_empty() { 0 } else { 2 };
        a.iter().chain(t).map(chip_w).sum::<usize>() + 2 * n.saturating_sub(1) + set_off
    };
    // Whole acts leave from the end until the row fits; `.` and `,` stay.
    while !acts.is_empty() && used(&acts, &tail) > room {
        acts.pop();
        hidden += 1;
    }
    let dot_idx = tail.iter().position(|c| c.role == ChipRole::AllActions);
    if let Some(d) = dot_idx.map(|i| &mut tail[i]) {
        let words = base_label(&d.label).to_string();
        d.label = if hidden > 0 {
            format!("{words} (+{hidden})")
        } else {
            words
        };
    }
    let n_acts = acts.len();
    acts.extend(tail);
    Shown {
        chips: acts,
        n_acts,
        quiet,
    }
}

/// Whether a click may press chip `c` now.
fn clickable(app: &App, c: &Chip) -> bool {
    let scope = drive::scope(app, app.now_ms());
    !c.inert && c.chords.first().is_some_and(|k| click_safe(scope, k))
}

pub fn view(app: &App) -> Node<Msg> {
    // An open dialog is modal: the row shows its keys.
    if let Some(h) = super::dialogs::hints(app) {
        let bar = Bar {
            chips: vec![],
            n_acts: 0,
            quiet: Some(h),
            layer: false,
        };
        return row("h-1", [Node::leaf("grow h-1", bar)]);
    }
    if !app.layers.is_empty() {
        return row("h-1", [Node::leaf("grow h-1", Bar::layer())]);
    }
    let s = shown(app, app.cols);
    let chips = s
        .chips
        .iter()
        .map(|c| (c.clone(), clickable(app, c)))
        .collect();
    row(
        "h-1",
        [Node::leaf(
            "grow h-1",
            Bar {
                chips,
                n_acts: s.n_acts,
                quiet: s.quiet.map(Into::into),
                layer: false,
            },
        )],
    )
}

struct Bar {
    chips: Vec<(Chip, bool)>,
    n_acts: usize,
    quiet: Option<std::borrow::Cow<'static, str>>,
    layer: bool,
}

impl Bar {
    fn layer() -> Self {
        Bar {
            chips: vec![],
            n_acts: 0,
            quiet: None,
            layer: true,
        }
    }
}

impl<M> Widget<M> for Bar {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.is_empty() {
            return;
        }
        let base = cx.style();
        let muted = base.fg(cx.theme.color(Role::Muted));
        let accent = base
            .fg(cx.theme.color(Role::Accent))
            .add_modifier(Modifier::BOLD);
        let fg = base.fg(cx.theme.color(Role::Fg));
        let right = area.right();
        // `Ctrl+Q quit`, right-aligned, always.
        let qx = right.saturating_sub(width(QUIT) as u16 + 1).max(area.x);
        buf.set_stringn(qx, area.y, QUIT, usize::from(right - qx), muted);
        let stop = qx.saturating_sub(1);
        let mut x = area.x + 1;
        if self.layer {
            buf.set_stringn(
                area.x,
                area.y,
                LAYER_HINT,
                usize::from(stop - area.x),
                muted,
            );
            return;
        }
        if let Some(q) = &self.quiet {
            buf.set_stringn(
                x,
                area.y,
                q.as_ref(),
                usize::from(stop.saturating_sub(x)),
                muted,
            );
        }
        for (i, (c, click)) in self.chips.iter().enumerate() {
            if x >= stop {
                break;
            }
            let start = x;
            let (cs, ls) = if c.inert {
                (muted, muted)
            } else {
                (accent, fg)
            };
            if !c.cap.is_empty() {
                (x, _) = buf.set_stringn(x, area.y, &c.cap, usize::from(stop - x), cs);
                (x, _) = buf.set_stringn(x, area.y, " ", usize::from(stop - x), ls);
            }
            (x, _) = buf.set_stringn(x, area.y, &c.label, usize::from(stop - x), ls);
            if *click && x > start {
                hits::push(
                    Rect::new(start, area.y, x - start, 1),
                    Target::new(CHIP).item(i),
                );
            }
            // A gap, then the dim `.` and `,` after the acts.
            x += 2 + 2 * u16::from(i + 1 == self.n_acts);
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

/// A pointer event on the action row (`actions*` ids): a click presses the chip's chord.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    let t = ev.target.as_ref()?;
    let MouseAct::Click { .. } = ev.act else {
        return None;
    };
    if t.id.as_ref() != CHIP {
        return None;
    }
    let s = shown(app, app.cols);
    let c = s.chips.get(t.item?)?;
    if !clickable(app, c) {
        return None;
    }
    Some(press(app, c.chords.first()?.clone()))
}

fn press(app: &App, chord: KeyChord) -> Msg {
    Msg::Stage(crate::views::stage::Msg::In(In::Chip(chord), app.now_ms()))
}

/// Right click on the stage: the `.` list, as the `.` key opens it. Nothing where `.` is
/// no key (a field has it as text) and nothing while a layer is open.
pub fn right_click(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    let t = ev.target.as_ref()?;
    let area = t.id.split('.').next().unwrap_or(&t.id);
    if !matches!(area, "stage" | "pane" | "actions") || app.host.st.stage_vm.layer.is_some() {
        return None;
    }
    let dot: KeyChord = ".".parse().ok()?;
    let scope = drive::scope(app, app.now_ms());
    let a = scope.resolve(&dot)?;
    (*a == stage::keys::act::ALL_ACTIONS).then(|| press(app, dot))
}

// ---------------------------------------------------------------------------------------
// The `.` list
// ---------------------------------------------------------------------------------------

/// One row of the list as drawn.
struct Line {
    cap: String,
    label: &'static str,
}

/// The rows (reducer order) and the dim last line.
fn rows(app: &App) -> (Vec<Line>, Option<String>) {
    drive::with_ctx(&drive::src_of(app), app.now_ms(), |ctx| {
        let rows = stage::dot_rows(&app.host.st, ctx)
            .into_iter()
            .map(|r| Line {
                // No hint for a key a legacy terminal cannot send; the row still clicks.
                cap: if deliver(&r.chord.clone().normalized(), Proto::Legacy).is_some() {
                    r.chord.label()
                } else {
                    String::new()
                },
                label: r.action.label,
            })
            .collect();
        (rows, stage::dot::note(&app.host.st, ctx))
    })
}

const LIST_W: u16 = 44;

/// The `.` list (`Layer::DotList`). Not a cascivo modal: a modal takes the keys itself and
/// the reducer's `Up`, `Down`, `Enter` and `Esc` must reach the stage (`App::intercept`).
pub fn dot_list(app: &App) -> Node<Msg> {
    let (rows, note) = rows(app);
    let note_lines = note.map_or_else(Vec::new, |n| wrap(&n, usize::from(LIST_W) - 4));
    let h = (rows.len() + note_lines.len() + usize::from(!note_lines.is_empty())).max(1) + 2;
    let body = Body {
        rows,
        note: note_lines,
        chosen: app.host.st.stage_vm.dot_row,
    };
    Node::leaf(&format!("w-{LIST_W} h-{h}"), body).overlay(Placement::Center)
}

struct Body {
    rows: Vec<Line>,
    note: Vec<String>,
    chosen: Option<usize>,
}

impl<M> Widget<M> for Body {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.is_empty() {
            return;
        }
        let old = hits::set_layer(LAYER);
        hits::push(area, Target::block());
        hits::push(area, Target::new(DOT));
        let base = cx.style().bg(cx.theme.color(Role::Surface2));
        buf.set_style(area, base);
        for y in area.y..area.bottom() {
            for x in area.x..area.right() {
                buf[(x, y)].set_symbol(" ");
            }
        }
        let frame = Block::bordered()
            .title(" Actions ")
            .border_style(base.fg(cx.theme.color(Role::Accent)));
        let inner = frame.inner(area);
        frame.render(area, buf);
        let area = inner;
        let sel = base
            .bg(cx.theme.color(Role::Selection))
            .add_modifier(Modifier::BOLD);
        let accent = |s: ratatui::style::Style| {
            s.fg(cx.theme.color(Role::Accent))
                .add_modifier(Modifier::BOLD)
        };
        let cap_w = self.rows.iter().map(|r| width(&r.cap)).max().unwrap_or(0);
        let w = usize::from(area.width);
        for (i, r) in self.rows.iter().enumerate() {
            let y = area.y + i as u16;
            if y >= area.bottom() {
                break;
            }
            let line = Rect::new(area.x, y, area.width, 1);
            let st = if self.chosen == Some(i) { sel } else { base };
            buf.set_style(line, st);
            let pad = " ".repeat(cap_w - width(&r.cap));
            let (x, _) = buf.set_stringn(area.x + 1, y, &r.cap, w - 1, accent(st));
            let (x, _) = buf.set_stringn(x, y, &pad, w, st);
            buf.set_stringn(
                x + 2,
                y,
                r.label,
                w.saturating_sub(usize::from(x - area.x) + 2),
                st,
            );
            hits::push(line, Target::new(DOT_ROW).item(i));
        }
        let muted = base.fg(cx.theme.color(Role::Muted));
        let top = area.y + self.rows.len() as u16 + u16::from(!self.rows.is_empty());
        for (j, l) in self.note.iter().enumerate() {
            let y = top + j as u16;
            if y < area.bottom() {
                buf.set_stringn(area.x + 1, y, l, w - 1, muted);
            }
        }
        hits::set_layer(old);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

/// A pointer event on the `.` list (`layer.dot*` ids): a click on a row chooses it (the
/// reducer's `Click::DotRow`; `Enter` then acts). A click never runs a row (H7).
pub fn dot_mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<Msg> {
    let t = ev.target.as_ref()?;
    let MouseAct::Click { .. } = ev.act else {
        return None;
    };
    if t.id.as_ref() != DOT_ROW || app.host.st.stage_vm.layer != Some(Layer::DotList) {
        return None;
    }
    let i = t.item?;
    Some(Msg::Stage(crate::views::stage::Msg::In(
        In::Click(Click::DotRow(i)),
        app.now_ms(),
    )))
}
