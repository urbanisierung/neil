//! The headless test driver (plan 0.7), modelled on cascivo's `TestApp`, on Neil's [`Core`]:
//! keys (as the kitty protocol delivers them, or as a legacy terminal does), text, paste,
//! mouse, resize and a virtual clock; then buffer snapshots.
//!
//! A snapshot is the text grid plus two role layers (foreground and background, one letter
//! per cell naming the cascivo colour role, not a colour value). Files live under
//! `tests/snapshots/<area>/<name>.snap`; `UPDATE_SNAPSHOTS=1` rewrites them.

use crate::rt::input::{Input, Proto, deliver, sanitize_paste};
use crate::rt::loop_::{Core, Program};
use crate::ui::{ColorDepth, Role, Theme};
use neil_ui::keymap::KeyChord;
use ratatui::buffer::Buffer;
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Rect;
use ratatui::style::Color;
use std::time::{Duration, Instant};

/// For each role, the first role with the same colour at `depth` (roles that share a
/// colour cannot be told apart in a buffer; they get the first one's letter).
fn partition(t: &Theme, depth: ColorDepth) -> Vec<usize> {
    let q = t.quantize(depth);
    let c: Vec<Color> = Role::ALL.iter().map(|r| q.color(*r)).collect();
    c.iter()
        .map(|x| c.iter().position(|y| y == x).unwrap_or(0))
        .collect()
}

/// The theme snapshots render with: of the cascivo themes whose roles group the same way at
/// true colour and at 256 colours (so the role layer does not depend on the depth), the one
/// that tells the most roles apart.
pub fn snapshot_theme() -> Theme {
    Theme::names()
        .iter()
        .filter_map(|n| Theme::by_name(n))
        .filter(|t| partition(t, ColorDepth::TrueColor) == partition(t, ColorDepth::Ansi256))
        .max_by_key(|t| {
            let mut p = partition(t, ColorDepth::TrueColor);
            p.dedup();
            p.sort_unstable();
            p.dedup();
            p.len()
        })
        .cloned()
        .map(|t| crate::ui::theme::app_colors(t, ColorDepth::TrueColor))
        .unwrap_or_default()
}

/// The letter of a role in the role layers (`a` = the first of `Role::ALL`).
fn role_letter(i: usize) -> char {
    char::from(b'a' + i as u8)
}

/// One role layer line per row: the role whose colour the cell has, `.` for none.
pub fn role_layers(buf: &Buffer, theme: &Theme) -> (String, String) {
    let p = partition(theme, theme.depth());
    let table: Vec<(Color, char)> = Role::ALL
        .iter()
        .enumerate()
        .map(|(i, r)| (theme.color(*r), role_letter(p[i])))
        .collect();
    let find = |c: Color| match c {
        Color::Reset => '.',
        c => table.iter().find(|(t, _)| *t == c).map_or('?', |(_, l)| *l),
    };
    let (mut fg, mut bg) = (String::new(), String::new());
    let a = buf.area;
    for y in a.top()..a.bottom() {
        for x in a.left()..a.right() {
            let cell = &buf[(x, y)];
            fg.push(find(cell.fg));
            bg.push(find(cell.bg));
        }
        fg.push('\n');
        bg.push('\n');
    }
    (fg, bg)
}

/// The text of a buffer, one line per row, trailing spaces trimmed.
pub fn text_of(buf: &Buffer) -> String {
    let a = buf.area;
    let mut s = String::new();
    for y in a.top()..a.bottom() {
        let mut line = String::new();
        let mut skip = 0usize;
        for x in a.left()..a.right() {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let sym = buf[(x, y)].symbol();
            let w = unicode_width(sym);
            skip = w.saturating_sub(1);
            line.push_str(sym);
        }
        s.push_str(line.trim_end());
        s.push('\n');
    }
    s
}

fn unicode_width(s: &str) -> usize {
    use ratatui::text::Span;
    Span::raw(s).width()
}

/// Drives a [`Program`] without a terminal.
pub struct TestLoop<P: Program> {
    pub core: Core<P>,
    buf: Buffer,
    now: Instant,
    /// How keys arrive (`press`): the kitty protocol (default) or a legacy terminal.
    pub proto: Proto,
}

impl<P: Program> TestLoop<P> {
    pub fn new(app: P, cols: u16, rows: u16) -> Self {
        let mut t = Self {
            core: Core::new(app, snapshot_theme()),
            buf: Buffer::empty(Rect::new(0, 0, cols, rows)),
            now: Instant::now(),
            proto: Proto::Kitty,
        };
        t.core.input(Input::Resize(cols, rows), t.now);
        t.frame();
        t
    }

    /// Draws when something changed (as the real loop does after each burst).
    fn frame(&mut self) {
        if self.core.dirty() {
            let area = self.buf.area;
            self.buf = Buffer::empty(area);
            self.core.draw(&mut self.buf);
        }
    }

    pub fn input(&mut self, i: Input) -> &mut Self {
        self.core.input(i, self.now);
        self.frame();
        self
    }

    pub fn msg(&mut self, m: P::Msg) -> &mut Self {
        self.core.msg(m);
        self.frame();
        self
    }

    /// Presses a chord (`"ctrl+k"`, `"esc"`, `"j"`, `"alt+enter"`), delivered as the
    /// current [`Proto`] delivers it. Panics on a chord the terminal cannot send.
    pub fn press(&mut self, chord: &str) -> &mut Self {
        let c: KeyChord = chord
            .parse()
            .unwrap_or_else(|_| panic!("bad chord {chord:?}"));
        let ev = deliver(&c.normalized(), self.proto)
            .unwrap_or_else(|| panic!("{chord:?} cannot be sent in {:?}", self.proto));
        self.input(Input::Key(ev))
    }

    /// Types text key by key.
    pub fn type_text(&mut self, s: &str) -> &mut Self {
        for c in s.chars() {
            let m = if c.is_uppercase() {
                KeyModifiers::SHIFT
            } else {
                KeyModifiers::NONE
            };
            self.input(Input::Key(KeyEvent::new(KeyCode::Char(c), m)));
        }
        self
    }

    /// A bracketed paste (sanitized as the reader does).
    pub fn paste(&mut self, s: &str) -> &mut Self {
        self.input(Input::Paste(sanitize_paste(s)))
    }

    fn mouse(&mut self, kind: MouseEventKind, x: u16, y: u16) -> &mut Self {
        self.input(Input::Mouse(MouseEvent {
            kind,
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }))
    }

    pub fn click(&mut self, x: u16, y: u16) -> &mut Self {
        self.mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        self.mouse(MouseEventKind::Up(MouseButton::Left), x, y)
    }

    pub fn right_click(&mut self, x: u16, y: u16) -> &mut Self {
        self.mouse(MouseEventKind::Down(MouseButton::Right), x, y)
    }

    /// Wheel notches at a cell; positive scrolls down.
    pub fn wheel(&mut self, x: u16, y: u16, notches: i32) -> &mut Self {
        let kind = if notches > 0 {
            MouseEventKind::ScrollDown
        } else {
            MouseEventKind::ScrollUp
        };
        for _ in 0..notches.unsigned_abs() {
            self.mouse(kind, x, y);
        }
        self
    }

    /// Press at `from`, move in a straight line, release at `to`.
    pub fn drag(&mut self, from: (u16, u16), to: (u16, u16)) -> &mut Self {
        self.mouse(MouseEventKind::Down(MouseButton::Left), from.0, from.1);
        let steps = from.0.abs_diff(to.0).max(from.1.abs_diff(to.1)).max(1);
        for i in 1..=steps {
            let lerp = |a: u16, b: u16| {
                (i32::from(a) + (i32::from(b) - i32::from(a)) * i32::from(i) / i32::from(steps))
                    as u16
            };
            self.mouse(
                MouseEventKind::Drag(MouseButton::Left),
                lerp(from.0, to.0),
                lerp(from.1, to.1),
            );
        }
        self.mouse(MouseEventKind::Up(MouseButton::Left), to.0, to.1)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> &mut Self {
        self.buf = Buffer::empty(Rect::new(0, 0, cols, rows));
        self.core.input(Input::Resize(cols, rows), self.now);
        self.core.draw(&mut self.buf);
        self
    }

    /// Moves the virtual clock (double-click windows, timers).
    pub fn advance(&mut self, ms: u64) -> &mut Self {
        self.now += Duration::from_millis(ms);
        self
    }

    pub fn buffer(&self) -> &Buffer {
        &self.buf
    }

    /// The screen as text.
    pub fn render(&self) -> String {
        text_of(&self.buf)
    }

    /// The snapshot text: size line, text grid, foreground and background role layers.
    pub fn snapshot_text(&self) -> String {
        let a = self.buf.area;
        let (fg, bg) = role_layers(&self.buf, &self.core.theme);
        let legend: Vec<String> = Role::ALL
            .iter()
            .enumerate()
            .map(|(i, r)| format!("{}={}", role_letter(i), r.name()))
            .collect();
        format!(
            "# {}x{}\n{}-- fg ({})\n{fg}-- bg\n{bg}",
            a.width,
            a.height,
            self.render(),
            legend.join(" ")
        )
    }

    /// Compares with `tests/snapshots/<area>/<name>.snap`; `UPDATE_SNAPSHOTS=1` writes it.
    pub fn snapshot(&self, area: &str, name: &str) {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/snapshots")
            .join(area);
        let path = dir.join(format!("{name}.snap"));
        let got = self.snapshot_text();
        if let Some(out) = std::env::var_os("NEIL_SHOT_DIR") {
            let d = std::path::Path::new(&out).join(area);
            std::fs::create_dir_all(&d).expect("shot dir");
            std::fs::write(
                d.join(format!("{name}.html")),
                shot_html(&self.buf, &self.core.theme),
            )
            .expect("write shot");
        }
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            std::fs::create_dir_all(&dir).expect("snapshot dir");
            std::fs::write(&path, &got).expect("write snapshot");
            return;
        }
        // A Windows checkout may turn LF into CRLF (core.autocrlf): compare without it.
        let want = std::fs::read_to_string(&path)
            .unwrap_or_else(|_| {
                panic!(
                    "no snapshot {}; run with UPDATE_SNAPSHOTS=1\n{got}",
                    path.display()
                )
            })
            .replace("\r\n", "\n");
        if want != got {
            let first = want
                .lines()
                .zip(got.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            panic!(
                "snapshot {} differs from line {}:\n--- want\n{}\n--- got\n{}",
                path.display(),
                first + 1,
                want.lines()
                    .skip(first)
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("\n"),
                got.lines()
                    .skip(first)
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("\n"),
            );
        }
    }
}

/// A colored HTML `<pre>` of `buf` in the default theme (`NEIL_SHOT_DIR`, review only).
fn shot_html(buf: &Buffer, theme: &Theme) -> String {
    let real = Theme::default();
    let css = |c: Color, reset: Role| {
        let c = match c {
            Color::Reset => real.color(reset),
            c => Role::ALL
                .into_iter()
                .find(|r| theme.color(*r) == c)
                .map_or(c, |r| real.color(r)),
        };
        match c {
            Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
            Color::Indexed(i) => format!("var(--x{i})"),
            c => format!("{c}").to_lowercase(),
        }
    };
    let mut o = format!(
        "<pre style=\"background:{};color:{}\">",
        css(Color::Reset, Role::Bg),
        css(Color::Reset, Role::Fg)
    );
    for y in 0..buf.area.height {
        let mut skip = 0;
        for x in 0..buf.area.width {
            if skip > 0 {
                skip -= 1;
                continue;
            }
            let c = &buf[(x, y)];
            let sym = c.symbol();
            skip = unicode_width(sym).saturating_sub(1);
            let m = c.modifier;
            let (mut fg, mut bg) = (css(c.fg, Role::Fg), css(c.bg, Role::Bg));
            if m.contains(ratatui::style::Modifier::REVERSED) {
                std::mem::swap(&mut fg, &mut bg);
            }
            let mut st = format!("color:{fg};background:{bg}");
            if m.contains(ratatui::style::Modifier::BOLD) {
                st.push_str(";font-weight:bold");
            }
            if m.contains(ratatui::style::Modifier::DIM) {
                st.push_str(";opacity:.6");
            }
            if m.contains(ratatui::style::Modifier::UNDERLINED) {
                st.push_str(";text-decoration:underline");
            }
            if m.contains(ratatui::style::Modifier::ITALIC) {
                st.push_str(";font-style:italic");
            }
            let t = sym
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            o.push_str(&format!("<span style=\"{st}\">{t}</span>"));
        }
        o.push('\n');
    }
    o.push_str("</pre>");
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::Fx;
    use crate::ui::{Node, Text, col, row, text};

    struct Hello {
        n: u32,
        pasted: String,
    }
    impl Program for Hello {
        type Msg = u32;
        fn update(&mut self, m: u32, _: &mut Fx) {
            self.n += m;
        }
        fn view(&self) -> Node<u32> {
            col(
                "border",
                [
                    Node::from(text(format!("count {}", self.n)).class("text-accent") as Text),
                    row(
                        "bg-surface",
                        [Node::from(text(format!("paste {}", self.pasted)) as Text)],
                    ),
                ],
            )
        }
        fn key(&self, k: &KeyEvent, _: bool) -> Option<u32> {
            (k.code == KeyCode::Char('j')).then_some(1)
        }
        fn paste(&self, s: String) -> Option<u32> {
            Some(s.len() as u32)
        }
    }

    #[test]
    fn snapshot_round_trip() {
        let mut t = TestLoop::new(
            Hello {
                n: 0,
                pasted: String::new(),
            },
            24,
            5,
        );
        t.press("j").press("j").paste("ab\x1b");
        assert!(t.render().contains("count 4"));
        t.snapshot("rt", "hello");
        // A second render of the same state gives the same file.
        let again = t.snapshot_text();
        assert_eq!(again, t.snapshot_text());
        assert!(again.starts_with("# 24x5\n"));
    }

    #[test]
    fn role_layer_is_stable_across_colour_depths() {
        let mk = |depth| {
            let mut t = TestLoop::new(
                Hello {
                    n: 1,
                    pasted: "x".into(),
                },
                24,
                5,
            );
            t.core.theme = crate::ui::theme::app_colors(snapshot_theme(), depth).quantize(depth);
            t.core.msg(0);
            let mut b = Buffer::empty(Rect::new(0, 0, 24, 5));
            t.core.draw(&mut b);
            role_layers(&b, &t.core.theme)
        };
        let tc = mk(ColorDepth::TrueColor);
        assert_eq!(tc, mk(ColorDepth::Ansi256));
        assert!(tc.0.contains(role_letter(
            Role::ALL.iter().position(|r| *r == Role::Accent).unwrap()
        )));
        assert!(!tc.0.contains('?') && !tc.1.contains('?'));
    }
}
