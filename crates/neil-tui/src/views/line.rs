//! The Line: row 0 (plan E5, task 1.1). The cell port of the former GUI's `Line`
//! component: the same view-model (`neil_ui::stage::line::line_of`), the same
//! [`Drop`] order, a measure in cells instead of pixels, and the same click map (`go_of`).
//!
//! `view` builds the layout once: one `line_of`, fitted to `app.cols`, turned into a flat list
//! of [`Seg`]s (text parts and an optional click target). The leaf paints the segments and
//! records one hit region per clickable segment (`line.seg`, item = index in the layout).
//! `mouse` rebuilds the same layout to map the index back to its [`LineTarget`]; it owns
//! no state, so nothing can drift between frame and click.
//!
//! Never dropped (UX.md, stage-spec section 5): the menu, the mode, the total, asks, stuck,
//! `opened`, a stale chip and a filter chip. Never question text (I10): the view-model holds
//! none.

use crate::rt::Fx;
use crate::rt::hits::{self, MouseAct, Target};
use crate::ui::{Node, RenderCx, Role, Widget, tone};
use crate::views::stage::{Msg as StageMsg, drive};
use crate::{App, Msg as RootMsg};
use neil_ui::KeyChord;
use neil_ui::stage::fit::WIDE_FROM_COLS;
use neil_ui::stage::line::{Drop, FleetKind, LineTarget, LineVm, NEXT_MAX, Tone, line_of};
use neil_ui::stage::queue::ItemKind;
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;

#[derive(Clone, Debug)]
pub enum Msg {}

pub fn update(_app: &mut App, m: Msg, _fx: &mut Fx) {
    match m {}
}

/// Under this many columns `+12: 9 PR 2 run 1 config` is the short `+12` (700 px of the GUI).
const SHORT_PLUS_COLS: u16 = 88;
/// Cells between two segments.
const SEP: usize = 2;
/// The hit id of a clickable segment; the item is its index in the layout.
pub const SEG_ID: &str = "line.seg";

/// One run of text in one role.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    text: String,
    role: Role,
    bold: bool,
}

fn part(text: impl Into<String>, role: Role) -> Part {
    Part {
        text: text.into(),
        role,
        bold: false,
    }
}

/// A segment of the Line: what it says and what a click on it does.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seg {
    parts: Vec<Part>,
    target: Option<LineTarget>,
}

impl Seg {
    fn width(&self) -> usize {
        self.parts.iter().map(|p| cells(&p.text)).sum()
    }
}

/// Width of a text in cells.
fn cells(s: &str) -> usize {
    ratatui::text::Span::raw(s).width()
}

/// What a click on a Line target does (the GUI's `go_of`, for the stage reducer).
#[derive(Clone, Debug, PartialEq)]
enum Go {
    Chord(&'static str),
    Row(neil_core::SessionId),
}

/// The action of a target. `Setup` and `Integrations` have no screen on the stage yet (the
/// GUI opens its classic tabs), and `Neil`, run and config items have none either: `None`.
fn go_of(t: &LineTarget) -> Option<Go> {
    Some(match t {
        LineTarget::Menu => Go::Chord("ctrl+p"),
        LineTarget::Queue | LineTarget::Handled => Go::Chord("alt+g"),
        LineTarget::Sessions => Go::Chord("alt+s"),
        LineTarget::Profiles => Go::Chord("shift+p"),
        LineTarget::Filter => Go::Chord("/"),
        LineTarget::Ledger => Go::Chord("alt+l"),
        LineTarget::Settings => Go::Chord("ctrl+,"),
        LineTarget::Setup | LineTarget::Integrations => return None,
        LineTarget::Item(k) => match k.kind {
            ItemKind::Ask | ItemKind::Stuck => Go::Row(k.id.parse().ok()?),
            ItemKind::Pr => Go::Chord("alt+r"),
            ItemKind::Neil | ItemKind::Run | ItemKind::Config => return None,
        },
    })
}

fn msg_of(app: &App, t: &LineTarget) -> Option<RootMsg> {
    let ev = match go_of(t)? {
        Go::Chord(c) => drive::In::Chip(c.parse::<KeyChord>().ok()?),
        Go::Row(id) => drive::In::Click(neil_ui::stage::Click::Row(id)),
    };
    Some(RootMsg::Stage(StageMsg::In(ev, app.now_ms())))
}

fn fleet_mark(k: FleetKind) -> (&'static str, Role) {
    match k {
        FleetKind::Moving => ("▶", Role::Success),
        FleetKind::Review => ("◆", Role::Info),
        FleetKind::Quiet => ("·", Role::Muted),
    }
}

/// The segments of a fitted view-model, left to right; `usage` is the right-aligned one.
fn segs(vm: &LineVm) -> (Vec<Seg>, Option<Seg>) {
    let mut v: Vec<Seg> = vec![];
    let bold = |text: &str, role| Part {
        text: text.into(),
        role,
        bold: true,
    };
    v.push(Seg {
        parts: vec![bold("Neil ▾", Role::Accent)],
        target: Some(vm.menu_target()),
    });
    v.push(Seg {
        parts: vec![bold(&vm.mode, Role::Fg)],
        target: None,
    });
    v.push(Seg {
        parts: vec![part(vm.total_text(), Role::Fg)],
        target: Some(vm.total_target()),
    });
    for k in &vm.kinds {
        let role = if k.dim { Role::Muted } else { Role::Fg };
        let mut parts = vec![];
        match k.kind {
            ItemKind::Ask => parts.push(part("● ", Role::Warning)),
            ItemKind::Stuck => parts.push(part("▲ ", Role::Danger)),
            _ => {}
        }
        parts.push(part(k.text(vm.words), role));
        v.push(Seg {
            parts,
            target: Some(k.target()),
        });
    }
    if let Some(m) = &vm.more_kinds {
        v.push(Seg {
            parts: vec![part(m.text(), Role::Fg)],
            target: Some(m.target()),
        });
    }
    if vm.opened > 0 {
        v.push(Seg {
            parts: vec![
                part("opened ", Role::Muted),
                part(vm.opened.to_string(), Role::Fg),
            ],
            target: Some(vm.opened_target()),
        });
    }
    for f in &vm.fleet {
        let (mark, mr) = fleet_mark(f.kind);
        let role = if f.dim { Role::Muted } else { Role::Fg };
        v.push(Seg {
            parts: vec![part(format!("{mark} "), mr), part(f.text(vm.words), role)],
            target: Some(f.target()),
        });
    }
    if !vm.profiles.is_empty() {
        let mut parts = vec![];
        for (i, p) in vm.profiles.iter().enumerate() {
            if i > 0 {
                parts.push(part(" · ", Role::Muted));
            }
            parts.push(Part {
                text: p.text(),
                role: if p.active { Role::Fg } else { Role::Muted },
                bold: p.active,
            });
        }
        v.push(Seg {
            parts,
            target: Some(vm.profiles_target()),
        });
    }
    if let Some(s) = &vm.source {
        v.push(Seg {
            parts: vec![part(s.clone(), Role::Muted)],
            target: None,
        });
    }
    for c in &vm.chips {
        v.push(Seg {
            parts: vec![part(format!("[{}]", c.text), tone::line(c.tone))],
            target: c.target.clone(),
        });
    }
    if !vm.next.is_empty() {
        v.push(Seg {
            parts: vec![part("next", Role::Muted)],
            target: None,
        });
        for n in &vm.next {
            v.push(Seg {
                parts: vec![
                    part(format!("{} ", n.tag()), Role::Muted),
                    part(n.text(), Role::Fg),
                ],
                target: Some(n.target()),
            });
        }
        if vm.next_more > 0 {
            v.push(Seg {
                parts: vec![part(format!("+{}", vm.next_more), Role::Muted)],
                target: None,
            });
        }
    }
    let usage = (!vm.usage.is_empty()).then(|| {
        let mut parts = vec![];
        for (i, u) in vm.usage.iter().enumerate() {
            if i > 0 {
                parts.push(part(" · ", Role::Muted));
            }
            parts.push(part(format!("{} ", u.label), Role::Muted));
            let role = match u.tone {
                Tone::Plain => Role::Fg,
                t => tone::line(t),
            };
            parts.push(part(format!("{}%", u.pct), role));
        }
        Seg {
            parts,
            target: Some(vm.usage_target()),
        }
    });
    (v, usage)
}

/// Cells the Line takes as `vm` holds it: 1 of left pad, the segments with their gaps, the
/// right-aligned usage after one gap, 1 of right pad.
fn line_cells(vm: &LineVm) -> usize {
    let (v, u) = segs(vm);
    let n = v.len() + usize::from(u.is_some());
    1 + v.iter().map(Seg::width).sum::<usize>()
        + u.map_or(0, |u| u.width())
        + SEP * n.saturating_sub(1)
        + 1
}

/// `vm` fitted to `cols`: the class decides what starts shown (profiles and a second `next`
/// entry only at the wide class), then whole segments go in [`Drop::ORDER`] until it fits.
/// What is never dropped stays even when nothing fits (the paint clips).
fn fit(mut vm: LineVm, cols: u16) -> LineVm {
    let wide = cols >= WIDE_FROM_COLS;
    if !wide {
        vm.profiles.clear();
    }
    let cap = if wide { NEXT_MAX } else { 1 };
    if vm.next.len() > cap {
        vm.next.truncate(cap);
        vm.next_more = vm
            .total
            .saturating_sub(vm.on_stage)
            .saturating_sub(vm.next.len());
    }
    for d in Drop::ORDER {
        if line_cells(&vm) <= usize::from(cols) {
            break;
        }
        d.apply(&mut vm);
    }
    if cols < SHORT_PLUS_COLS
        && let Some(m) = vm.more_kinds.as_mut()
    {
        m.short = true;
    }
    vm
}

/// The layout of the Line for this state: one `line_of`, fitted.
fn layout(app: &App) -> (Vec<Seg>, Option<Seg>) {
    let (mut v, usage) = segs(&fit(line_of(&app.host.st), app.cols));
    // Config sync (09-config-sync): only while it is on; after the mode, so it is not cut.
    if let Some((text, role)) = crate::views::layers::sync::chip(app) {
        v.insert(
            v.len().min(2),
            Seg {
                parts: vec![part(text, role)],
                target: None,
            },
        );
    }
    (v, usage)
}

/// The leaf that paints the segments and records their hit regions.
struct Bar {
    segs: Vec<Seg>,
    usage: Option<Seg>,
}

impl Bar {
    fn paint(
        seg: &Seg,
        x: u16,
        area: Rect,
        buf: &mut Buffer,
        cx: &RenderCx<'_>,
        hit: Option<usize>,
    ) {
        let end = area.x + area.width;
        let mut cur = x;
        for p in &seg.parts {
            if cur >= end {
                break;
            }
            let mut st = cx.style().fg(cx.theme.color(p.role));
            if p.bold {
                st = st.add_modifier(Modifier::BOLD);
            }
            buf.set_stringn(cur, area.y, &p.text, usize::from(end - cur), st);
            cur = cur.saturating_add(cells(&p.text) as u16);
        }
        if let (Some(i), Some(_)) = (hit, &seg.target) {
            let w = cur.min(end).saturating_sub(x);
            if w > 0 {
                hits::push(Rect::new(x, area.y, w, 1), Target::new(SEG_ID).item(i));
            }
        }
    }
}

impl Widget<RootMsg> for Bar {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        buf.set_style(area, cx.style().bg(cx.theme.color(Role::Surface)));
        let mut x = area.x + 1;
        for (i, s) in self.segs.iter().enumerate() {
            Self::paint(s, x, area, buf, cx, Some(i));
            x = x.saturating_add((s.width() + SEP) as u16);
        }
        if let Some(u) = &self.usage {
            let w = u.width() as u16;
            let ux = (area.x + area.width).saturating_sub(w + 1);
            // Only when it does not run into the left part.
            if ux >= x {
                Self::paint(u, ux, area, buf, cx, Some(self.segs.len()));
            }
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

pub fn view(app: &App) -> Node<RootMsg> {
    let (segs, usage) = layout(app);
    Node::leaf("h-1 shrink-0", Bar { segs, usage })
}

/// A pointer event on the Line: a click on a segment does what the GUI's click does, as a
/// stage event (a chord target presses its chord; an item row puts the item on the stage).
/// `Setup` and `Integrations` chips have no action yet: `None`.
pub fn mouse(app: &App, ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    if !matches!(ev.act, MouseAct::Click { .. }) {
        return None;
    }
    let t = ev.target.as_ref()?;
    if t.id != SEG_ID {
        return None;
    }
    let (segs, usage) = layout(app);
    let seg = match t.item? {
        i if i < segs.len() => segs.get(i),
        i if i == segs.len() => usage.as_ref(),
        _ => None,
    }?;
    msg_of(app, seg.target.as_ref()?)
}
