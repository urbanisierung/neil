//! What the five terminal dialogs of 4.7 (Slack thread, organize, attach, feedback, cloud
//! guide) share: key conversion, hook jobs and a modal frame that paints lines. Each dialog
//! keeps its renderer-free model of `neil_ui` and turns the model's view into [`Ln`]s.

use crate::rt::Fx;
use crate::rt::cursor::{self, Shape};
use crate::rt::hits::{self, Target};
use crate::ui::{Node, Placement, RenderCx, Role, Widget};
use crate::{App, Msg as RootMsg};
use neil_ui::keymap::{ChordFocus, ChordOutcome, ChordScope, KeyChord};
use neil_ui::view::Hint;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Direction, Position, Rect};
use ratatui::style::Modifier;
use ratatui::text::Span;
use ratatui::widgets::{Clear, Widget as _};

/// One painted line of a dialog.
#[derive(Clone, Debug)]
pub struct Ln {
    pub text: String,
    pub role: Role,
    pub bold: bool,
    pub sel: bool,
    /// The text cursor, in display columns from the line start.
    pub caret: Option<usize>,
    /// The item a click on this line means (`dlg.row`, see `dialogs::mouse`).
    pub hit: Option<usize>,
}

impl Ln {
    pub fn new(text: impl Into<String>, role: Role) -> Self {
        Self {
            text: text.into(),
            role,
            bold: false,
            sel: false,
            caret: None,
            hit: None,
        }
    }
    pub fn hit(mut self, i: usize) -> Self {
        self.hit = Some(i);
        self
    }
    pub fn plain(text: impl Into<String>) -> Self {
        Self::new(text, Role::Fg)
    }
    pub fn muted(text: impl Into<String>) -> Self {
        Self::new(text, Role::Muted)
    }
    pub fn blank() -> Self {
        Self::muted("")
    }
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }
    pub fn sel(mut self, on: bool) -> Self {
        self.sel = on;
        self
    }
}

/// Display width of `s` in cells.
pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

/// `s` cut to `w` cells (no marker).
pub fn clip(s: &str, w: usize) -> String {
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let cw = width(c.encode_utf8(&mut [0; 4]));
        if used + cw > w {
            break;
        }
        used += cw;
        out.push(c);
    }
    out
}

/// `s` wrapped to `w` cells: after the last space that fits, else mid-word. Explicit line
/// breaks stay; at least one line.
pub fn wrap(s: &str, w: usize) -> Vec<String> {
    let w = w.max(8);
    let mut out = Vec::new();
    for para in s.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ') {
            let mut word = word;
            loop {
                let need = width(&cur) + usize::from(!cur.is_empty()) + width(word);
                if need <= w {
                    if !cur.is_empty() {
                        cur.push(' ');
                    }
                    cur.push_str(word);
                    break;
                }
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    continue;
                }
                let head = clip(word, w);
                let n = head.len().max(1);
                out.push(head);
                word = &word[n.min(word.len())..];
                if word.is_empty() {
                    break;
                }
            }
        }
        out.push(cur);
    }
    out
}

/// One footer hint.
pub fn hint(keys: &str, label: &str) -> Hint {
    Hint {
        keys: keys.into(),
        label: label.into(),
    }
}

/// The hints that fit `w` cells, joined by two spaces: the middle ones go first (last first),
/// the first and the last (`Esc`) stay (kit `fit_hints_sep` with those two pinned).
pub fn fit_hints(h: &[Hint], w: usize) -> String {
    let last = h.len().saturating_sub(1);
    let v: Vec<cascivo_tui::keys::Hint> = (h.iter().enumerate())
        .map(|(i, x)| {
            let k = cascivo_tui::keys::Hint::new(x.keys.as_str(), x.label.as_str());
            if i == 0 || i == last { k.pinned() } else { k }
        })
        .collect();
    cascivo_tui::widgets::fit_hints_sep(&v, w, "  ")
}

/// Frame size: the screen less a margin, at most 100 x 36.
pub fn size(app: &App) -> (u16, u16) {
    (
        app.cols.saturating_sub(2).clamp(40, 100),
        app.rows.saturating_sub(2).clamp(12, 36),
    )
}

/// Cells a line can use inside the frame (border and padding off).
pub fn inner_w(app: &App) -> usize {
    usize::from(size(app).0.saturating_sub(4))
}

/// Rows of lines inside the frame (border and the footer row off).
pub fn inner_h(app: &App) -> usize {
    usize::from(size(app).1.saturating_sub(3))
}

/// What a key is, for a dialog: a chord, or text typed.
pub enum In {
    Chord(KeyChord),
    Text(String),
}

struct Scope(ChordFocus);
impl ChordScope for Scope {
    fn is_bound(&self, _: &KeyChord) -> bool {
        false
    }
    fn focus(&self) -> ChordFocus {
        self.0
    }
}

/// The chord (or text) of a key. In a text field `Alt+Enter` is `Shift+Enter` (a new line):
/// a terminal without the kitty protocol cannot send the latter.
pub fn input(k: &KeyEvent, text: bool) -> Option<In> {
    if text && k.code == KeyCode::Enter && k.modifiers.contains(KeyModifiers::ALT) {
        return Some(In::Chord(KeyChord {
            shift: true,
            ..KeyChord::plain("enter")
        }));
    }
    let f = if text {
        ChordFocus::TextField
    } else {
        ChordFocus::Object
    };
    match crate::rt::input::chord_of(k, &Scope(f)) {
        ChordOutcome::Chord(c) => Some(In::Chord(c)),
        ChordOutcome::Text(t) => Some(In::Text(t)),
        ChordOutcome::Nothing => None,
    }
}

/// Runs `work` off the loop (on the app runtime) and feeds `done(result)` back as a message.
/// Without jobs (tests, benches) it runs at once: there is no loop to protect.
pub fn run<T: Send + 'static>(
    app: &mut App,
    fx: &mut Fx,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) -> RootMsg + Send + 'static,
) {
    match app.jobs.clone() {
        Some(j) => j.blocking(move |_| Some(done(work()))),
        None => {
            let m = done(work());
            crate::views::update(app, m, fx);
        }
    }
}

/// Sends `m` after `secs` seconds (nothing without jobs).
pub fn after(app: &App, secs: u64, m: RootMsg) {
    if let Some(j) = &app.jobs {
        j.after(std::time::Duration::from_secs(secs), move || m);
    }
}

struct Body {
    title: String,
    size: (u16, u16),
    lines: Vec<Ln>,
    /// Lines to keep in view (first, last).
    focus: (usize, usize),
    footer: String,
}

impl<M> Widget<M> for Body {
    fn render(&self, r: Rect, buf: &mut Buffer, cx: &RenderCx<'_>) {
        // The dialog is modal: the pointer does nothing behind it.
        let old = hits::set_layer(8);
        hits::push(buf.area, Target::block());
        hits::push(r, Target::new("dlg"));
        Clear.render(r, buf);
        let base = cx.style().bg(cx.theme.color(Role::Surface2));
        buf.set_style(r, base);
        let b = crate::ui::theme::block(cx, base, true).title(self.title.as_str());
        let inner = b.inner(r);
        b.render(r, buf);
        crate::views::dialogs::close_button(r, buf, cx);
        let area = Rect::new(
            inner.x + 1,
            inner.y,
            inner.width.saturating_sub(2),
            inner.height,
        );
        if area.is_empty() {
            hits::set_layer(old);
            return;
        }
        let rows = usize::from(area.height.saturating_sub(1));
        let (lo, hi) = self.focus;
        let start = if hi < rows {
            0
        } else {
            (hi + 1 - rows).min(lo)
        };
        let w = usize::from(area.width);
        for (i, l) in self.lines.iter().skip(start).take(rows).enumerate() {
            let y = area.y + i as u16;
            if let Some(h) = l.hit {
                hits::push(
                    Rect::new(r.x, y, r.width, 1),
                    Target::new("dlg.row").item(h),
                );
            }
            let mut st = base.fg(cx.theme.color(l.role));
            if l.bold {
                st = st.add_modifier(Modifier::BOLD);
            }
            if l.sel {
                st = st.bg(cx.theme.color(Role::Selection));
                buf.set_style(Rect::new(area.x, y, area.width, 1), st);
            }
            buf.set_stringn(area.x, y, &l.text, w, st);
            if let Some(c) = l.caret {
                let x = area.x + c.min(w.saturating_sub(1)) as u16;
                cursor::request(Position::new(x, y), Shape::Bar);
            }
        }
        let y = area.y + area.height - 1;
        let st = base.fg(cx.theme.color(Role::Muted));
        buf.set_stringn(area.x, y, &self.footer, w, st);
        hits::set_layer(old);
    }

    fn intrinsic(&self, axis: Direction) -> u16 {
        match axis {
            Direction::Horizontal => self.size.0,
            Direction::Vertical => self.size.1,
        }
    }

    fn focusable(&self) -> bool {
        true
    }
}

/// The modal: a bordered, centred frame that takes every key but `Ctrl+Q` (the app's quit)
/// and hands it to `key`. `focus` is the line range that must stay on screen.
pub fn frame(
    app: &App,
    title: &str,
    lines: Vec<Ln>,
    focus: (usize, usize),
    hints: &[Hint],
    key: fn(KeyEvent) -> RootMsg,
) -> Node<RootMsg> {
    let body = Body {
        title: title.into(),
        size: size(app),
        lines,
        focus,
        footer: fit_hints(hints, inner_w(app)),
    };
    Node::leaf("", body)
        .id("dlg")
        .overlay(Placement::Center)
        .trap(move |k| {
            let quit = k.modifiers.contains(KeyModifiers::CONTROL) && k.code == KeyCode::Char('q');
            (k.kind != KeyEventKind::Release && !quit).then(|| key(*k))
        })
}

/// A plain key press (what a click on a field or button stands for).
pub fn press(code: KeyCode) -> KeyEvent {
    KeyEvent::new_with_kind(code, KeyModifiers::NONE, KeyEventKind::Press)
}

/// Closes the open dialog.
pub fn close(app: &mut App) {
    app.dialogs.open = None;
}
