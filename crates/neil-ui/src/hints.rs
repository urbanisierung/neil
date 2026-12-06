//! Footer fitting: the hint bar must never overflow its row. Widths are estimated the same
//! way `view::ellipsize` does (blitz paints what overflows only as a clipped half-word, so
//! the cut is made here, on whole hints). All sizes are logical px at 100 % zoom: callers pass
//! the window width already divided by the zoom (`zoom::logical`).
use crate::view::{Hint, char_em};

const PAD_X: f32 = 12.0 * 2.0;
const GAP: f32 = 16.0;
const KBD_PAD: f32 = 6.0 * 2.0 + 2.0;
const KBD_FONT: f32 = 11.0;
const LABEL_FONT: f32 = 12.0;
const INNER_GAP: f32 = 8.0;
/// Estimates err on the wide side.
const SLACK: f32 = 1.05;

fn text_px(s: &str, font: f32) -> f32 {
    s.chars().map(char_em).sum::<f32>() * font * SLACK
}

/// Width of the mode badge (`NORMAL`, bold 11 px, +0.06 em tracking, 8 px side padding).
pub fn badge_px(label: &str) -> f32 {
    16.0 + text_px(label, KBD_FONT) * 1.06 + label.chars().count() as f32 * 0.66
}

/// Width of one hint: key cap (mono) and, when `labels`, its label.
pub fn hint_px(h: &Hint, labels: bool) -> f32 {
    let caps = (h.keys.chars().count() as f32 * KBD_FONT * 0.602 * SLACK).max(8.0) + KBD_PAD;
    if labels {
        caps + INNER_GAP + text_px(&h.label, LABEL_FONT)
    } else {
        caps
    }
}

/// Estimated width of the whole footer row; `show[i]` says whether hint `i` keeps its label.
/// Round 3 WP8: the footer shows at most this many hints for the center kind.
pub const MAX_FOOTER_HINTS: usize = 6;

pub fn footer_px(mode: &str, hints: &[Hint], show: &[bool]) -> f32 {
    PAD_X
        + badge_px(mode)
        + hints
            .iter()
            .zip(show)
            .map(|(h, l)| GAP + hint_px(h, *l))
            .sum::<f32>()
}

#[derive(Clone, Debug, PartialEq)]
pub struct FooterFit {
    pub hints: Vec<Hint>,
    /// Per hint: label shown.
    pub show: Vec<bool>,
}

impl FooterFit {
    pub fn labels(&self) -> usize {
        self.show.iter().filter(|s| **s).count()
    }
}

/// Fit `hints` (most important first, the last one — `?` / `Esc` — is kept) into a window
/// `width` px wide. Order of sacrifice: labels one at a time from the lowest priority up
/// (the last hint's label goes last), then whole hints from the back (second to last first).
/// The mode badge and the last hint always stay, even when nothing fits at all.
pub fn fit_hints(hints: Vec<Hint>, mode: &str, width: f32, labels_wanted: bool) -> FooterFit {
    let n = hints.len();
    let mut show = vec![labels_wanted; n];
    // lowest priority first: n-2, n-3, … 0, then the pinned last one
    let order: Vec<usize> = (0..n.saturating_sub(1))
        .rev()
        .chain(n.checked_sub(1))
        .collect();
    for i in order {
        if footer_px(mode, &hints, &show) <= width {
            return FooterFit { hints, show };
        }
        show[i] = false;
    }
    let mut hints = hints;
    while footer_px(mode, &hints, &vec![false; hints.len()]) > width && hints.len() > 1 {
        hints.remove(hints.len() - 2);
    }
    let show = vec![false; hints.len()];
    FooterFit { hints, show }
}

// ---- top bar ----

const BAR_PAD_X: f32 = 12.0 * 2.0;
const BAR_GAP: f32 = 8.0;
/// "Neil" (bold 14 px) and its right margin.
const BRAND_PX: f32 = 34.0 + 8.0;

/// Width of one top-bar pill (`chip` = the quieter filter chip style), dot included.
pub fn pill_px(p: &crate::view::Pill, chip: bool) -> f32 {
    let pad = if chip { 8.0 * 2.0 } else { 10.0 * 2.0 } + 2.0;
    let dot = if p.light.is_some() { 8.0 + 6.0 } else { 0.0 };
    pad + dot + text_px(&p.label, 12.0)
}

/// Width of one view tab (digit, label, badge).
pub fn tab_px(t: &crate::view::Tab) -> f32 {
    let mut s = t.view.digit().to_string();
    for part in [Some(&t.label), t.badge.as_ref()].into_iter().flatten() {
        if !part.is_empty() {
            s.push(' ');
            s.push_str(part);
        }
    }
    8.0 * 2.0 + text_px(&s, 12.0)
}

/// Below this width the tabs use their short labels (`1 Ses 2 PRs`).
pub const TABS_SHORT_BELOW: f32 = 1100.0;
/// Below this width the tabs show digits and badges only.
pub const TABS_DIGITS_BELOW: f32 = 760.0;

/// Estimated width of the whole top bar.
pub fn top_bar_px(bar: &crate::view::TopBar) -> f32 {
    let items = bar.pills.len() + bar.filters.len() + bar.tabs.len();
    BAR_PAD_X
        + BRAND_PX
        + BAR_GAP * (items + 1) as f32
        + bar.tabs.iter().map(tab_px).sum::<f32>()
        + bar.pills.iter().map(|p| pill_px(p, false)).sum::<f32>()
        + bar.filters.iter().map(|p| pill_px(p, true)).sum::<f32>()
}

/// Fit the top bar into a window `width` px wide (logical, 100 % zoom): blitz clips what
/// overflows mid-word, so whole chips go instead. The view tabs shorten by width alone. Only quiet things are dropped, least
/// useful first: inactive filter chips (this profile only, archived, unread only), then the
/// plain session count, then a quiet usage pill (no amber or red), then the profile chip
/// (Shift+P and the palette still reach it). A quiet updates chip goes with the filters. The
/// light pills, an amber or red usage pill,
/// an active filter and the notices bell always stay.
pub fn fit_top_bar(mut bar: crate::view::TopBar, width: f32) -> crate::view::TopBar {
    use crate::keymap::Action as A;
    // Tabs: full labels, short labels below 1100 px, digits and badges below 760 px.
    for t in &mut bar.tabs {
        t.label = if width < TABS_DIGITS_BELOW {
            String::new()
        } else if width < TABS_SHORT_BELOW {
            t.view.short().into()
        } else {
            t.view.label().into()
        };
    }
    let drops: [&dyn Fn(&crate::view::Pill) -> bool; 7] = [
        &|p| !p.active && p.action == Some(A::ToggleProfileFilter),
        &|p| !p.active && p.action == Some(A::ToggleArchived),
        &|p| !p.active && p.action == Some(A::ToggleUnread),
        // A quiet updates chip (nothing unread): Shift+U still opens the drawer.
        &|p| !p.active && p.action == Some(A::ToggleUpdates),
        &|p| p.light.is_none() && p.action.is_none() && p.label.ends_with("sessions"),
        &|p| {
            matches!(p.light, None | Some(neil_core::Light::Grey))
                && p.action == Some(A::GoView(crate::registry::ViewId::Ledger))
        },
        &|p| p.action == Some(A::ProfilePicker),
    ];
    for d in drops {
        if top_bar_px(&bar) <= width {
            break;
        }
        bar.filters.retain(|p| !d(p));
        bar.pills.retain(|p| !d(p));
    }
    bar
}
