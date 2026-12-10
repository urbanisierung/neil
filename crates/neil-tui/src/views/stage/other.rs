//! Workflow run, config change and Neil item panes (3.4): the cell view of
//! `neil_ui::stage::other_pane::OtherPaneVm`. The model is built off the loop by the shell
//! and arrives as [`Msg::Loaded`]; the view only lays it out.

use crate::rt::Fx;
use crate::rt::hits::{self, Target};
use crate::ui::{Node, RenderCx, Role, Widget, col, row, tone};
use crate::{App, Msg as RootMsg};
use neil_ui::stage::other_pane::{OtherBlock, OtherCard, OtherPaneVm, OtherRow};
use neil_ui::stage::pr_pane::{CardTone, DiffKind};
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;
use ratatui::text::Span;
use std::sync::Arc;

/// The hit id of the main column.
pub const ID: &str = "other";

/// Messages of the run / config change / Neil item panes.
#[derive(Clone, Debug)]
pub enum Msg {
    /// The view-model of the open pane (from a job; replaces the last).
    Loaded(Arc<OtherPaneVm>),
    /// Scroll the main column by rows (positive down).
    Scroll(i32),
    /// Back to the top.
    Top,
}

/// Their state, kept in the app (`App::lenses.other`).
#[derive(Debug, Default)]
pub struct State {
    pub vm: Option<Arc<OtherPaneVm>>,
    /// First line of the main column drawn.
    pub top: usize,
}

pub fn update(app: &mut App, m: Msg, _fx: &mut Fx) {
    let s = &mut app.lenses.other;
    match m {
        Msg::Loaded(vm) => {
            if s.vm.as_ref().is_none_or(|o| o.id != vm.id) {
                s.top = 0;
            }
            s.vm = Some(vm);
        }
        Msg::Scroll(d) => {
            let n = s.vm.as_ref().map_or(0, |v| lines(&v.main).len());
            s.top = s
                .top
                .saturating_add_signed(d as isize)
                .min(n.saturating_sub(1));
        }
        Msg::Top => s.top = 0,
    }
}

/// Keys of the panes: scroll only. No answer key acts here (stage spec §6 rule 3).
pub fn key(k: &KeyEvent) -> Option<RootMsg> {
    if k.modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
    {
        return None;
    }
    let m = match k.code {
        KeyCode::Char('j') | KeyCode::Down => Msg::Scroll(1),
        KeyCode::Char('k') | KeyCode::Up => Msg::Scroll(-1),
        KeyCode::PageDown => Msg::Scroll(10),
        KeyCode::PageUp => Msg::Scroll(-10),
        KeyCode::Char('g') | KeyCode::Home => Msg::Top,
        _ => return None,
    };
    Some(RootMsg::Stage(super::Msg::Other(m)))
}

/// The wheel over the main column.
pub fn mouse(ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    let t = ev.target.as_ref()?;
    match (&ev.act, t.id.as_ref()) {
        (crate::rt::MouseAct::Wheel(n), ID) => Some(RootMsg::Stage(super::Msg::Other(
            Msg::Scroll(i32::from(*n) * 3),
        ))),
        _ => None,
    }
}

/// One drawn line: coloured segments from the left, an optional right-aligned tail.
#[derive(Debug, Default, Clone)]
pub struct Ln {
    pub segs: Vec<(Role, String)>,
    pub right: Option<(Role, String)>,
    pub bold: bool,
}

fn ln(role: Role, s: impl Into<String>) -> Ln {
    Ln {
        segs: vec![(role, s.into())],
        ..Ln::default()
    }
}

fn card_role(t: CardTone) -> Role {
    match t {
        CardTone::Ready => Role::Success,
        CardTone::Warn => Role::Warning,
    }
}

fn row_ln(r: &OtherRow) -> Ln {
    match r {
        OtherRow::Text(t) => ln(Role::Fg, format!("  {t}")),
        OtherRow::Dim(t) => ln(Role::Muted, format!("  {t}")),
        OtherRow::Warn(t) => ln(Role::Warning, format!("  {t}")),
        OtherRow::Fact(k, v) => Ln {
            segs: vec![(Role::Muted, format!("  {k:<12}")), (Role::Fg, v.clone())],
            ..Ln::default()
        },
        OtherRow::Step { name, status } => {
            let mark = match status.as_str() {
                "ok" | "done" | "success" => "✓",
                "failed" | "error" => "✗",
                "running" => "…",
                _ => "·",
            };
            Ln {
                segs: vec![(Role::Fg, format!("  {mark} {name}"))],
                right: Some((tone::class(status), status.clone())),
                ..Ln::default()
            }
        }
        OtherRow::Item { tag, title, wait } => Ln {
            segs: vec![
                (Role::Muted, format!("  {tag:<8}")),
                (Role::Fg, title.clone()),
            ],
            right: Some((Role::Muted, wait.clone())),
            ..Ln::default()
        },
        OtherRow::Fleet { class, word, n } => {
            let role = match *class {
                "moving" => Role::Success,
                "review" => Role::Warning,
                _ => Role::Muted,
            };
            Ln {
                segs: vec![(role, format!("  {n:>4} {word}"))],
                ..Ln::default()
            }
        }
    }
}

fn card_lines(c: &OtherCard, out: &mut Vec<Ln>) {
    out.push(Ln {
        segs: vec![(card_role(c.tone), c.head.clone())],
        right: (!c.age.is_empty()).then(|| (Role::Muted, c.age.clone())),
        bold: true,
    });
    out.extend(c.lines.iter().map(|l| ln(Role::Fg, format!("  {l}"))));
}

/// The lines of a column of blocks, a blank line between blocks.
pub fn lines(blocks: &[OtherBlock]) -> Vec<Ln> {
    let mut v: Vec<Ln> = Vec::new();
    for b in blocks {
        if !v.is_empty() {
            v.push(Ln::default());
        }
        match b {
            OtherBlock::List(l) => {
                if !l.title.is_empty() {
                    v.push(Ln {
                        segs: vec![(Role::Accent, l.title.clone())],
                        right: (!l.note.is_empty()).then(|| (Role::Muted, l.note.clone())),
                        bold: true,
                    });
                }
                v.extend(l.rows.iter().map(row_ln));
            }
            OtherBlock::Diff(d) => {
                v.push(Ln {
                    segs: vec![(Role::Accent, d.head.clone())],
                    right: Some((Role::Muted, format!("+{} -{}", d.add, d.del))),
                    bold: true,
                });
                v.push(ln(Role::Muted, format!("  {}", d.path)));
                v.extend(d.lines.iter().map(|l| {
                    let role = match l.kind {
                        DiffKind::Add => Role::Success,
                        DiffKind::Del => Role::Danger,
                        DiffKind::Hunk => Role::Info,
                        DiffKind::Meta => Role::Muted,
                        DiffKind::Ctx => Role::Fg,
                    };
                    ln(role, format!("  {}", l.text))
                }));
                if !d.foot.is_empty() {
                    v.push(ln(Role::Muted, format!("  {}", d.foot)));
                }
            }
            OtherBlock::Card(c) => card_lines(c, &mut v),
        }
    }
    v
}

/// A scrolled column of coloured lines. Shared with the Workflows lens.
pub struct Lines {
    pub id: Option<&'static str>,
    pub rows: Vec<Ln>,
    pub top: usize,
}

impl<M> Widget<M> for Lines {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if let Some(id) = self.id {
            hits::push(area, Target::new(id));
        }
        let base = cx.style();
        let w = usize::from(area.width);
        for (y, l) in self
            .rows
            .iter()
            .skip(self.top)
            .take(usize::from(area.height))
            .enumerate()
        {
            let y = area.y + y as u16;
            let right_w = l.right.as_ref().map_or(0, |(_, s)| Span::raw(s).width());
            let mut x = 0usize;
            for (role, s) in &l.segs {
                let mut st = base.fg(cx.theme.color(*role));
                if l.bold {
                    st = st.add_modifier(Modifier::BOLD);
                }
                let room = w.saturating_sub(x + if right_w > 0 { right_w + 1 } else { 0 });
                let (nx, _) = buf.set_stringn(area.x + x as u16, y, s, room, st);
                x = usize::from(nx - area.x);
            }
            if let Some((role, s)) = &l.right {
                if right_w < w {
                    let at = area.x + (w - right_w) as u16;
                    buf.set_stringn(at, y, s, right_w, base.fg(cx.theme.color(*role)));
                }
            }
        }
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

/// The pane: main column and, from 100 columns, the side column beside it (below it when
/// compact).
pub fn view(app: &App) -> Node<RootMsg> {
    let s = &app.lenses.other;
    let Some(vm) = &s.vm else {
        let l = Lines {
            id: None,
            rows: vec![ln(Role::Muted, "Reading…")],
            top: 0,
        };
        return col("grow border", [Node::leaf("grow", l)]);
    };
    let main = Node::leaf(
        "grow",
        Lines {
            id: Some(ID),
            rows: lines(&vm.main),
            top: s.top,
        },
    );
    let side = lines(&vm.side);
    if side.is_empty() {
        return col("grow border", [main]);
    }
    if app.cols >= 100 {
        let w = if app.cols >= 140 { 44 } else { 34 };
        row(
            "grow",
            [
                col("grow border", [main]),
                col(
                    &format!("w-{w} border shrink-0"),
                    [Node::leaf(
                        "grow",
                        Lines {
                            id: None,
                            rows: side,
                            top: 0,
                        },
                    )],
                ),
            ],
        )
    } else {
        let h = side.len().min(8) + 2;
        col(
            "grow",
            [
                col("grow border", [main]),
                col(
                    &format!("h-{h} border shrink-0"),
                    [Node::leaf(
                        "grow",
                        Lines {
                            id: None,
                            rows: side,
                            top: 0,
                        },
                    )],
                ),
            ],
        )
    }
}
