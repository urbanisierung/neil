//! Pull-request pane (3.2). Painting only: every word, count and page is
//! `neil_ui::stage::pr_pane::PrPaneVm` (and the pane's head, confirm and action row,
//! `stage::pane::PaneVm`). The confirm bar is pinned to the bottom with the head commit it
//! is bound to; its commit key (`Ctrl+S`, E1) is the reducer's.
//! A local confirm bar is drawn here until `views/layers/confirm.rs` (S1) exists.

use crate::ui::{Node, RenderCx, Role, Widget, col, text};
use crate::{App, Msg as RootMsg};
use neil_ui::stage::Confirm;
use neil_ui::stage::pane::PaneVm;
use neil_ui::stage::pr_pane::{CardTone, DiffKind, EvRow, PrMain, PrPaneVm};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;
use std::rc::Rc;

/// One painted line: its text and look.
#[derive(Clone)]
struct Ln {
    t: String,
    role: Option<Role>,
    bold: bool,
    /// Longer than the column: continues on the next lines (cards), not cut.
    wrap: bool,
}

fn ln(t: impl Into<String>) -> Ln {
    Ln {
        t: t.into(),
        role: None,
        bold: false,
        wrap: false,
    }
}
fn wrap(l: Ln) -> Ln {
    Ln { wrap: true, ..l }
}
fn dim(t: impl Into<String>) -> Ln {
    Ln {
        role: Some(Role::Muted),
        ..ln(t)
    }
}
fn tone(t: impl Into<String>, r: Role) -> Ln {
    Ln {
        role: Some(r),
        ..ln(t)
    }
}
fn bold(t: impl Into<String>) -> Ln {
    Ln {
        bold: true,
        ..ln(t)
    }
}

fn bucket_role(b: &str) -> Role {
    match b {
        "pass" => Role::Success,
        "fail" | "cancel" => Role::Danger,
        "pending" => Role::Warning,
        _ => Role::Muted,
    }
}

fn evidence_rows(out: &mut Vec<Ln>, r: &EvRow) {
    match r {
        EvRow::Text(t) => out.push(ln(format!("  {t}"))),
        EvRow::File {
            path,
            add,
            del,
            opened,
        } => out.push(ln(format!(
            "  {} {path}  +{add} −{del}",
            if *opened { "●" } else { "○" }
        ))),
        EvRow::Check { name, bucket } => {
            out.push(tone(format!("  {bucket:<8} {name}"), bucket_role(bucket)))
        }
        EvRow::Comment { author, text } => out.push(ln(format!("  {author}: {text}"))),
        EvRow::Commit {
            sha,
            headline,
            author,
        } => out.push(ln(format!("  {sha} {headline} ({author})"))),
        EvRow::More(t) => out.push(dim(format!("  {t}"))),
    }
}

fn main_lines(pr: &PrPaneVm) -> Vec<Ln> {
    lines_of(&pr.main)
}

/// The main column `m` painted as the pull-request pane paints it: the review view (S3)
/// draws its diff through this, so both diffs look the same.
pub(crate) fn main_node(m: &PrMain) -> Node<RootMsg> {
    Node::leaf(
        "grow",
        Body {
            left: lines_of(m),
            right: vec![],
        },
    )
}

fn lines_of(main: &PrMain) -> Vec<Ln> {
    let mut out = Vec::new();
    match main {
        PrMain::State { text, warn } => out.push(if *warn {
            tone(text.clone(), Role::Warning)
        } else {
            dim(text.clone())
        }),
        PrMain::Evidence { note, blocks, foot } => {
            if let Some(n) = note {
                out.push(tone(n.clone(), Role::Warning));
            }
            for b in blocks {
                out.push(bold(b.title.clone()));
                for r in &b.rows {
                    evidence_rows(&mut out, r);
                }
            }
            out.push(dim(foot.clone()));
        }
        PrMain::Diff {
            head,
            path,
            add,
            del,
            lines,
            foot,
            find,
        } => {
            out.push(bold(format!("{head} · {path}  +{add} −{del}")));
            if let Some(f) = find {
                out.push(ln(format!("/ {f}▏")));
            }
            for l in lines {
                let (mark, role) = match l.kind {
                    DiffKind::Add => ("", Some(Role::Success)),
                    DiffKind::Del => ("", Some(Role::Danger)),
                    DiffKind::Hunk => ("", Some(Role::Info)),
                    DiffKind::Meta => ("", Some(Role::Muted)),
                    DiffKind::Ctx => ("", None),
                };
                out.push(Ln {
                    t: format!("{}{mark}", l.text),
                    role,
                    bold: l.hit,
                    wrap: false,
                });
            }
            out.push(dim(foot.clone()));
        }
    }
    out
}

fn card_lines(pr: &PrPaneVm) -> Vec<Ln> {
    let mut out = Vec::new();
    if let Some(r) = &pr.refused {
        out.push(Ln {
            bold: true,
            ..tone(r.head.clone(), Role::Danger)
        });
        out.push(wrap(ln(r.reason.clone())));
        out.push(dim(r.note.clone()));
        return out;
    }
    let c = &pr.card;
    let role = match c.tone {
        CardTone::Ready => Role::Success,
        CardTone::Warn => Role::Warning,
    };
    out.push(Ln {
        bold: true,
        ..tone(c.head.clone(), role)
    });
    out.extend(c.lines.iter().map(|l| wrap(ln(l.clone()))));
    if !c.opened.is_empty() {
        out.push(dim(c.opened.clone()));
    }
    out
}

fn side_lines(pr: &PrPaneVm) -> Vec<Ln> {
    let mut out = vec![bold(pr.checks_head.clone())];
    out.extend(pr.checks.iter().map(|c| {
        tone(
            format!("{:<8} {}", c.bucket, c.name),
            bucket_role(&c.bucket),
        )
    }));
    out.push(bold(pr.review_head.clone()));
    out.extend(pr.reviewers.iter().map(|r| {
        ln(format!(
            "{} {}",
            r.author,
            r.state.to_lowercase().replace('_', " ")
        ))
    }));
    out.push(dim(pr.policy.join(" · ")));
    out
}

/// The body: cards and the main column on the left, checks and review on the right when
/// there is room. Clipped to its area.
struct Body {
    left: Vec<Ln>,
    right: Vec<Ln>,
}

fn paint(lines: &[Ln], a: Rect, b: &mut Buffer, cx: &RenderCx<'_>) {
    let st = cx.style();
    let w = usize::from(a.width).max(1);
    let mut y = 0u16;
    for l in lines {
        let chars: Vec<char> = l.t.chars().collect();
        let n = if l.wrap {
            chars.len().div_ceil(w).max(1)
        } else {
            1
        };
        for k in 0..n {
            if y >= a.height {
                return;
            }
            let seg: String = chars.iter().skip(k * w).take(w).collect();
            let mut s = match l.role {
                Some(r) => st.fg(cx.theme.color(r)),
                None => st,
            };
            if l.bold {
                s = s.add_modifier(Modifier::BOLD);
            }
            b.set_stringn(a.x, a.y + y, &seg, w, s);
            y += 1;
        }
    }
}

impl<M> Widget<M> for Body {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if self.right.is_empty() || area.width < 60 {
            paint(&self.left, area, buf, cx);
            return;
        }
        let rw = 38.min(area.width / 3);
        let lw = area.width - rw - 1;
        paint(&self.left, Rect { width: lw, ..area }, buf, cx);
        let r = Rect {
            x: area.x + lw + 1,
            width: rw,
            ..area
        };
        paint(&self.right, r, buf, cx);
    }
    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}

fn line(s: String, class: &str) -> Node<RootMsg> {
    Node::from(text(s).class(class))
}

fn pinned(app: &App) -> Option<String> {
    let c = app.host.st.stage_vm.pane()?.input.confirm.as_ref()?;
    match c {
        Confirm::ApprovePrs(items, _) => {
            let t = items.first()?;
            Some(format!(
                "pinned to head {}",
                t.head.chars().take(7).collect::<String>()
            ))
        }
        Confirm::AutoMergePr(t) => Some(format!(
            "pinned to head {}",
            t.head.chars().take(7).collect::<String>()
        )),
        _ => None,
    }
}

fn head_line(p: &PaneVm) -> String {
    let h = &p.head;
    let mut s = format!(" {} {}", h.boxed.unwrap_or("PULL REQUEST"), h.title);
    if !h.repo.is_empty() {
        s.push_str(&format!(" · {}", h.repo));
    }
    if !h.position.is_empty() {
        s.push_str(&format!(" · {}", h.position));
    }
    s
}

/// The pane of the pull request in focus, or `None` when the Stage shows something else.
pub fn view(app: &App) -> Option<Node<RootMsg>> {
    let p: Rc<PaneVm> = app.host.prs.pane.clone()?;
    let pr = p.pr.as_ref()?;
    let mut kids = vec![line(head_line(&p), "truncate")];
    if !p.head.because.is_empty() {
        kids.push(line(format!(" {}", p.head.because), "truncate text-muted"));
    }
    let mut left = card_lines(pr);
    left.push(ln(""));
    left.extend(main_lines(pr));
    let right = if p.compact || app.host.prs.cols < 100 {
        vec![]
    } else {
        side_lines(pr)
    };
    kids.push(Node::leaf("grow", Body { left, right }));
    if let Some(c) = &p.confirm {
        let pin = pinned(app).unwrap_or_default();
        kids.push(line(format!(" {c}"), "truncate"));
        kids.push(line(
            format!(
                " {pin} · {} confirms · any other key cancels",
                neil_ui::stage::keys::accept_key()
            ),
            "truncate text-warning",
        ));
    } else if let Some(t) = &app.host.st.toast {
        kids.push(line(format!(" {}", t.text), "truncate"));
    }
    let keys: Vec<String> = (p.actions.chips.iter())
        .map(|c| format!("{} {}", c.cap, c.label))
        .collect();
    kids.push(line(
        format!(
            " {}",
            p.actions
                .quiet
                .map_or_else(|| keys.join(" · "), str::to_string)
        ),
        "truncate text-muted",
    ));
    Some(col("grow border", kids).title("Pull request"))
}
