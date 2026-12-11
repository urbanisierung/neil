//! The one theme module (docs/design/tui/07-best-practices.md): focus frames and the palette
//! pick. Views name roles or these classes, never colours.
//!
//! A focused frame (lane, pane, dialog, menu) has a heavy accent border and a bold accent
//! title; an idle one a plain muted border and a plain muted title (vendor patch,
//! vendor/cascivo-tui/PATCH.md). Under `NO_COLOR` the weight alone shows focus.

use super::{ColorDepth, RenderCx, Role, Theme};
use ratatui::style::{Color, Modifier, Style};
use ratatui::widgets::{Block, BorderType};

/// Class of a focused frame.
pub const FOCUS: &str = "border border-thick border-accent";
/// Class of an idle frame.
pub const IDLE: &str = "border border-muted";
/// Appended to a modal surface (always focused).
pub const MODAL: &str = "border-thick border-accent";

/// The colour of one status glyph: a kit role, or [`Tone::Merged`], the one colour the kit
/// has no role for (a merged pull request is purple, as on GitHub; no other state shares it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Role(Role),
    Merged,
}

impl From<Role> for Tone {
    fn from(r: Role) -> Self {
        Self::Role(r)
    }
}

impl Tone {
    /// The colour at this theme's depth.
    pub fn color(self, theme: &Theme) -> Color {
        match self {
            Self::Role(r) => theme.color(r),
            Self::Merged => merged(theme),
        }
    }
}

/// Purple of a merged pull request: `#a371f7` on dark, `#8250df` on light at truecolor;
/// 256 colours 141 / 98; magenta at 16 colours; none under `NO_COLOR` (the glyph carries it).
pub fn merged(theme: &Theme) -> Color {
    let light = theme.name() == "light";
    match theme.depth() {
        ColorDepth::TrueColor if light => Color::Rgb(0x82, 0x50, 0xdf),
        ColorDepth::TrueColor => Color::Rgb(0xa3, 0x71, 0xf7),
        ColorDepth::Ansi256 => Color::Indexed(if light { 98 } else { 141 }),
        ColorDepth::Ansi16 => Color::Magenta,
        ColorDepth::None => Color::Reset,
    }
}

/// The frame class for a focus state.
pub fn frame(on: bool) -> &'static str {
    if on { FOCUS } else { IDLE }
}

/// A hand-drawn frame (popups, dialogs) on `base`, as [`frame`] draws it.
pub fn block<'a>(cx: &RenderCx<'_>, base: Style, on: bool) -> Block<'a> {
    let (t, r) = if on {
        (BorderType::Thick, Role::Accent)
    } else {
        (BorderType::Plain, Role::Muted)
    };
    let st = base.fg(cx.theme.color(r));
    let title = if on {
        st.add_modifier(Modifier::BOLD)
    } else {
        st
    };
    Block::bordered()
        .border_type(t)
        .border_style(st)
        .title_style(title)
}

/// The selected row on `base`: selection background, bold; reverse video too under
/// `NO_COLOR`, where the background is gone.
pub fn selected(cx: &RenderCx<'_>, base: Style) -> Style {
    let st = base
        .bg(cx.theme.color(Role::Selection))
        .add_modifier(Modifier::BOLD);
    if cx.theme.depth() == ColorDepth::None {
        st.add_modifier(Modifier::REVERSED)
    } else {
        st
    }
}

/// The palette for this terminal: `light` on a light background (`COLORFGBG` background 7 or
/// 9-15), else `terminal`; 16 colours on terminals that have no more.
pub fn pick(no_color: Option<&str>, colorterm: Option<&str>, term: &str, fgbg: &str) -> Theme {
    let light = matches!(
        fgbg.rsplit(';').next().map(str::parse::<u8>),
        Some(Ok(7 | 9..=15))
    );
    let name = if light { "light" } else { "terminal" };
    let mut depth = ColorDepth::from_vars(no_color, colorterm);
    let basic = matches!(term, "linux" | "vt100" | "vt220" | "ansi") || term.ends_with("-16color");
    if depth == ColorDepth::Ansi256 && colorterm.is_none() && basic {
        depth = ColorDepth::Ansi16;
    }
    Theme::by_name(name)
        .cloned()
        .unwrap_or_default()
        .quantize(depth)
}

/// [`pick`] from the environment.
pub fn from_env() -> Theme {
    let v = |k| std::env::var(k).ok();
    pick(
        v("NO_COLOR").as_deref(),
        v("COLORTERM").as_deref(),
        &v("TERM").unwrap_or_default(),
        &v("COLORFGBG").unwrap_or_default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merged_is_purple_by_depth() {
        let dark = Theme::by_name("terminal").cloned().unwrap();
        let light = Theme::by_name("light").cloned().unwrap();
        let at = |t: &Theme, d| merged(&t.quantize(d));
        assert_eq!(at(&dark, ColorDepth::TrueColor), Color::Rgb(163, 113, 247));
        assert_eq!(at(&light, ColorDepth::TrueColor), Color::Rgb(130, 80, 223));
        assert_eq!(at(&dark, ColorDepth::Ansi256), Color::Indexed(141));
        assert_eq!(at(&light, ColorDepth::Ansi256), Color::Indexed(98));
        assert_eq!(at(&dark, ColorDepth::Ansi16), Color::Magenta);
        assert_eq!(at(&dark, ColorDepth::None), Color::Reset);
    }

    #[test]
    fn pick_follows_the_terminal() {
        let t = pick(None, Some("truecolor"), "xterm-256color", "0;15");
        assert_eq!((t.name(), t.depth()), ("light", ColorDepth::TrueColor));
        let t = pick(None, None, "xterm-256color", "15;0");
        assert_eq!((t.name(), t.depth()), ("terminal", ColorDepth::Ansi256));
        assert_eq!(pick(None, None, "linux", "").depth(), ColorDepth::Ansi16);
        assert_eq!(pick(Some("1"), None, "linux", "").depth(), ColorDepth::None);
        assert_eq!(pick(None, None, "", "").name(), "terminal");
    }
}
