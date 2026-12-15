//! Confirm bar for outward acts (plan 1.2; UX.md "Keys that answer": things that leave
//! Neil or cannot be undone have a confirm, the commit key `Ctrl+S` accepts it (E1; the old
//! chords are silent aliases), any other key closes it
//! and does nothing else).
//!
//! Drawn over the bottom of the shell while the stage reducer holds a confirm in the pane
//! in focus. The words are the reducer's (`neil_ui::stage::confirm_text`); the key cap is
//! the confirm scope's own (`chip_of`). Keys reach the reducer as every key does
//! (`App::intercept`): the commit key accepts there, nowhere here. The bar takes the pointer
//! and does nothing with it: accepting is never a click (H7), and the confirm scope binds
//! no other key a click could press.

use crate::rt::hits::{self, Target};
use crate::ui::{Node, Placement, RenderCx, Role, Widget};
use crate::views::stage::drive;
use crate::views::stage::triage::{width, wrap};
use crate::{App, Msg as RootMsg};
use neil_ui::stage::pane::{Chip, chip_of};
use ratatui::buffer::Buffer;
use ratatui::layout::{Direction, Rect};
use ratatui::style::Modifier;

/// The hit id of the bar.
pub const ID: &str = "layer.confirm";
/// The hit layer of the bar (over the stage's layers).
const LAYER: u8 = 6;
const WORD: &str = " CONFIRM ";
/// What every key but the accept does (UX.md).
pub const OTHER_KEYS: &str = "any other key closes";

/// The words of the open confirm, `None` with no confirm open.
pub fn text(app: &App) -> Option<String> {
    drive::with_ctx(&drive::src_of(app), app.now_ms(), |ctx| {
        neil_ui::stage::confirm_text(&app.host.st, ctx)
    })
}

/// The confirm bar, when the stage holds a confirm.
pub fn view(app: &App) -> Option<Node<RootMsg>> {
    // A pull-request pane draws its own confirm (3.2).
    if app.host.pr_id().is_some() {
        return None;
    }
    let words = text(app)?;
    let scope = drive::scope(app, app.now_ms());
    let accept = chip_of(scope, &neil_ui::stage::keys::commit::canon());
    let bar = Bar { words, accept };
    let h = bar.lines(app.cols).0.len() as u16;
    Some(Node::leaf(&format!("w-full h-{h}"), bar).overlay(Placement::BottomRight))
}

/// A pointer event on the bar (`layer.confirm*` ids): nothing (H7).
pub fn mouse(_app: &App, _ev: &crate::rt::MouseIn) -> Option<RootMsg> {
    None
}

struct Bar {
    words: String,
    accept: Option<Chip>,
}

impl Bar {
    /// The lines of the words at `cols`, and the keys' text.
    fn lines(&self, cols: u16) -> (Vec<String>, String) {
        let a = (self.accept.as_ref())
            .map_or_else(String::new, |c| format!("[{}] {}  ", c.cap, c.label));
        let keys = format!("{a}{OTHER_KEYS} ");
        let room = usize::from(cols)
            .saturating_sub(WORD.len() + 2 + width(&keys))
            .max(16);
        let mut l = wrap(&self.words, room);
        l.truncate(3);
        (l, keys)
    }
}

impl<M> Widget<M> for Bar {
    fn render(&self, area: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        if area.is_empty() {
            return;
        }
        let old = hits::set_layer(LAYER);
        hits::push(area, Target::block());
        hits::push(area, Target::new(ID));
        let base = cx.style().bg(cx.theme.color(Role::Surface2));
        buf.set_style(area, base);
        let word = base
            .fg(cx.theme.color(Role::Bg))
            .bg(cx.theme.color(Role::Warning))
            .add_modifier(Modifier::BOLD);
        buf.set_stringn(area.x, area.y, WORD, usize::from(area.width), word);
        let (lines, keys) = self.lines(area.width);
        let x0 = area.x + WORD.len() as u16 + 1;
        let fg = base
            .fg(cx.theme.color(Role::Fg))
            .add_modifier(Modifier::BOLD);
        for (i, l) in lines.iter().enumerate() {
            let y = area.y + i as u16;
            if y >= area.bottom() || x0 >= area.right() {
                break;
            }
            buf.set_stringn(x0, y, l, usize::from(area.right() - x0), fg);
        }
        // The keys, right-aligned on the first row: the accept cap, then the rule.
        let x = area.right().saturating_sub(width(&keys) as u16).max(x0);
        let room = usize::from(area.right() - x);
        let (cap, rest) = match keys.find("] ") {
            Some(i) if self.accept.is_some() => keys.split_at(i + 1),
            _ => ("", keys.as_str()),
        };
        let acc = base
            .fg(cx.theme.color(Role::Accent))
            .add_modifier(Modifier::BOLD);
        let (nx, _) = buf.set_stringn(x, area.y, cap, room, acc);
        let left = usize::from(area.right().saturating_sub(nx));
        buf.set_stringn(nx, area.y, rest, left, base.fg(cx.theme.color(Role::Muted)));
        hits::set_layer(old);
    }

    fn intrinsic(&self, _: Direction) -> u16 {
        0
    }
}
