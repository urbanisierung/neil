//! Activity icons: one kind → icon map (`KindSpec::icon`), with a plain fallback.
//!
//! Emoji mode draws `KindSpec::icon`; plain mode (`NO_COLOR`, `TERM=linux|dumb`,
//! `NEIL_ICONS=plain`) draws the one-cell `KindSpec::mark`. `NEIL_ICONS=emoji` forces emoji.
//! In emoji mode every lead is padded to two cells ([`lead`]), so labels of mixed rows
//! (a wide 🔀 next to a one-cell `⎇`) start in the same column. Widths are the terminal's
//! (`unicode-width` through ratatui); each icon is one codepoint, no VS16 or ZWJ.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

static EMOJI: AtomicBool = AtomicBool::new(true);

/// Whether the environment asks for plain marks.
pub fn plain_env(icons: Option<&str>, no_color: Option<&str>, term: &str) -> bool {
    match icons {
        Some("plain" | "ascii" | "0") => true,
        Some("emoji" | "1") => false,
        _ => no_color.is_some_and(|v| !v.is_empty()) || matches!(term, "linux" | "dumb"),
    }
}

/// Read the environment once at start.
pub fn init_from_env() {
    let v = |k| std::env::var(k).ok();
    let plain = plain_env(
        v("NEIL_ICONS").as_deref(),
        v("NO_COLOR").as_deref(),
        &v("TERM").unwrap_or_default(),
    );
    set_emoji(!plain);
}

pub fn set_emoji(on: bool) {
    EMOJI.store(on, Ordering::Relaxed);
}

pub fn emoji() -> bool {
    EMOJI.load(Ordering::Relaxed)
}

fn intern(pad: bool, s: &str) -> &'static str {
    static M: OnceLock<Mutex<HashMap<(bool, String), &'static str>>> = OnceLock::new();
    let mut m = M
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    m.entry((pad, s.to_string())).or_insert_with(|| {
        let w = ratatui::text::Span::raw(s).width();
        let out = if pad && w < 2 {
            format!("{s} ")
        } else {
            s.to_string()
        };
        Box::leak(out.into_boxed_str())
    })
}

/// A lead mark as drawn: padded to two cells in emoji mode, else as is.
pub fn lead(s: &'static str) -> &'static str {
    lead_in(s, emoji())
}

fn lead_in(s: &'static str, emoji: bool) -> &'static str {
    if emoji { intern(true, s) } else { s }
}

/// The lead of a kind's rows.
pub fn kind(k: neil_core::kind::ActivityKind) -> &'static str {
    kind_in(k, emoji())
}

fn kind_in(k: neil_core::kind::ActivityKind, emoji: bool) -> &'static str {
    let spec = k.spec();
    if emoji {
        intern(true, spec.icon)
    } else {
        intern(false, &spec.mark.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use neil_core::kind::KINDS;

    fn w(s: &str) -> usize {
        ratatui::text::Span::raw(s).width()
    }

    #[test]
    fn icons_are_one_codepoint_unique_and_1_or_2_cells() {
        let mut seen = std::collections::BTreeSet::new();
        for k in KINDS {
            assert_eq!(k.icon.chars().count(), 1, "{}", k.stored);
            assert!((1..=2).contains(&w(k.icon)), "{}", k.stored);
            assert!(seen.insert(k.icon), "dup icon {}", k.icon);
        }
    }

    #[test]
    fn emoji_leads_are_two_cells_plain_leads_one() {
        for k in KINDS {
            assert_eq!(w(kind_in(k.kind, true)), 2, "{}", k.stored);
            assert_eq!(kind_in(k.kind, false), k.mark.to_string());
            assert_eq!(w(kind_in(k.kind, false)), 1);
        }
        assert_eq!(w(lead_in("⎇", true)), 2);
        assert_eq!(lead_in("⎇", false), "⎇");
    }

    #[test]
    fn plain_when_no_color_or_dumb_unless_forced() {
        assert!(plain_env(None, Some("1"), "xterm"));
        assert!(plain_env(None, None, "linux"));
        assert!(!plain_env(None, None, "xterm-256color"));
        assert!(!plain_env(Some("emoji"), Some("1"), "linux"));
        assert!(plain_env(Some("plain"), None, "xterm"));
    }
}
