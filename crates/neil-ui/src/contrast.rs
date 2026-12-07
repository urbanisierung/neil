//! WCAG 2.x contrast checker for the colour tokens in `assets/neil.css`. The stylesheet is
//! the single source: [`tokens`] parses the `--cv-*` values of a theme out of it and
//! [`audit`] checks the text-on-surface pairs the UI really uses against their thresholds.
use std::collections::HashMap;

/// `#rgb` / `#rrggbb` to 0..=255 channels.
pub fn parse_hex(s: &str) -> Option<[u8; 3]> {
    let h = s.trim().strip_prefix('#')?;
    let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
    match h.len() {
        6 => Some([v(0, 2)?, v(2, 2)?, v(4, 2)?]),
        3 => Some([v(0, 1)? * 17, v(1, 1)? * 17, v(2, 1)? * 17]),
        _ => None,
    }
}

/// Relative luminance (WCAG).
pub fn luminance(c: [u8; 3]) -> f64 {
    let f = |v: u8| {
        let v = f64::from(v) / 255.0;
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * f(c[0]) + 0.7152 * f(c[1]) + 0.0722 * f(c[2])
}

/// Contrast ratio, 1..=21.
pub fn ratio(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn block<'a>(css: &'a str, head: &str) -> &'a str {
    let Some(i) = css.find(head) else { return "" };
    let rest = &css[i + head.len()..];
    &rest[..rest.find('}').unwrap_or(rest.len())]
}

fn declarations(b: &str, out: &mut HashMap<String, String>) {
    // strip comments, then `--name: value;`
    let mut clean = String::new();
    let mut rest = b;
    while let Some(i) = rest.find("/*") {
        clean.push_str(&rest[..i]);
        rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
    }
    clean.push_str(rest);
    for d in clean.split(';') {
        if let Some((k, v)) = d.split_once(':') {
            let k = k.trim();
            if let Some(name) = k.strip_prefix("--cv-") {
                out.insert(name.to_string(), v.trim().to_string());
            }
        }
    }
}

/// The token values of a theme: `:root` for dark, `:root` overridden by `.app.theme-light`.
pub fn tokens(css: &str, light: bool) -> HashMap<String, String> {
    let mut t = HashMap::new();
    declarations(block(css, ":root {"), &mut t);
    if light {
        declarations(block(css, ".app.theme-light {"), &mut t);
    }
    t
}

#[derive(Clone, Debug, PartialEq)]
pub struct Check {
    pub theme: &'static str,
    pub fg: String,
    pub bg: String,
    pub min: f64,
    /// `None` when a token is missing or not a hex colour.
    pub ratio: Option<f64>,
}

impl Check {
    pub fn ok(&self) -> bool {
        self.ratio.is_some_and(|r| r >= self.min)
    }
}

/// Surfaces text sits on.
const SURFACES: [&str; 5] = ["bg", "bg-panel", "bg-raised", "bg-hover", "sel"];

/// Every pair that must hold, as `(fg token, bg token, minimum ratio)`.
fn pairs() -> Vec<(String, String, f64)> {
    let mut v: Vec<(String, String, f64)> = vec![];
    let mut add = |f: &str, b: &str, m: f64| v.push((f.into(), b.into(), m));
    for s in SURFACES {
        add("fg", s, 7.0);
        add("fg-dim", s, 4.5);
    }
    // faint text is real text (row sub-lines, labels, ages): AA on the main surfaces,
    // the large-text / UI-component threshold on hover and selection tints
    for s in ["bg", "bg-panel", "bg-raised"] {
        add("fg-faint", s, 4.5);
    }
    for s in ["bg-hover", "sel"] {
        add("fg-faint", s, 3.0);
    }
    // accent as text (mode badge background excluded: that is on-accent below)
    for s in ["bg", "bg-panel", "bg-raised"] {
        add("accent", s, 4.5);
    }
    add("on-accent", "accent", 4.5);
    add("on-accent", "light-blue", 4.5);
    // red is the loud colour: tag / card text on its backgrounds
    for b in [
        "red-bg",
        "red-bg-soft",
        "red-bg-ghost",
        "red-bg-toast",
        "red-bg-hover",
    ] {
        add("red-fg", b, 4.5);
    }
    add("red-fg-hover", "red-bg-hover", 4.5);
    add("warn-fg", "warn-bg", 4.5);
    // lights: dots / rings are graphics (3:1), but green / red / yellow also colour text
    for l in [
        "light-red",
        "light-blue",
        "light-yellow",
        "light-green",
        "light-grey",
        "light-pending",
        "light-unknown",
    ] {
        for s in ["bg", "bg-panel", "bg-raised"] {
            add(l, s, 3.0);
        }
    }
    for l in ["light-green", "light-red"] {
        add(l, "bg-raised", 4.5);
    }
    // onboarding: step states as text in the setup rail and checklist (panel, card, the
    // current step's selection tint, where "done" turns to plain fg), the plan's tags, the
    // safe-mode banner
    for s in ["bg-panel", "bg-raised"] {
        add("light-green", s, 4.5);
    }
    for s in ["bg-panel", "bg-raised", "sel"] {
        add("red-fg", s, 4.5);
    }
    add("warn-fg", "bg-raised", 4.5);
    add("accent", "sel", 4.5);
    // round 3 (docs/design/ui-redesign/round-3.md §5.7): text on the yellow and red brief
    // cards (failed list block, CI card, question card), the footer's stale / failed source
    // ages, the unread dot and marks on a selected row
    for b in ["warn-bg", "red-bg-soft"] {
        add("fg", b, 4.5);
        add("fg-dim", b, 4.5);
        add("fg-faint", b, 3.0);
    }
    add("accent", "red-bg-soft", 3.0);
    for s in ["bg", "bg-panel"] {
        add("warn-fg", s, 4.5);
        add("red-fg", s, 4.5);
    }
    for l in ["light-red", "light-blue", "light-yellow", "light-green"] {
        add(l, "sel", 3.0);
    }
    // terminal
    add("term-fg", "bg", 7.0);
    for n in (1..=7).chain(9..=15) {
        add(&format!("ansi-{n}"), "bg", 4.5);
    }
    add("ansi-8", "bg", 3.0);
    v
}

/// All checks for one theme, resolved against the stylesheet.
pub fn audit(css: &str, light: bool) -> Vec<Check> {
    let t = tokens(css, light);
    let theme = if light { "light" } else { "dark" };
    let rgb = |k: &str| t.get(k).and_then(|v| parse_hex(v));
    pairs()
        .into_iter()
        .map(|(f, b, min)| Check {
            theme,
            ratio: rgb(&f).zip(rgb(&b)).map(|(x, y)| ratio(x, y)),
            fg: f,
            bg: b,
            min,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(t: &HashMap<String, String>, k: &str) -> [u8; 3] {
        let v = t.get(k).unwrap_or_else(|| panic!("missing --cv-{k}"));
        parse_hex(v).unwrap_or_else(|| panic!("--cv-{k} is not hex: {v}"))
    }

    fn check(css: &str, light: bool, fg: &str, bg: &str, min: f64) {
        let t = tokens(css, light);
        let r = ratio(hex(&t, fg), hex(&t, bg));
        let theme = if light { "light" } else { "dark" };
        assert!(r >= min, "{theme} {fg} on {bg}: {r:.2} < {min}");
    }

    #[test]
    fn info_and_ok_text_on_their_tints_meet_the_fg_threshold() {
        let css = include_str!("../assets/neil.css");
        // info text is fg-grade in both themes
        check(css, false, "info-fg", "info-bg", 7.0);
        check(css, true, "info-fg", "info-bg", 7.0);
        // light ok-fg is #145837, not round3's #17623f (6.17): darkened to reach 7.
        check(css, false, "ok-fg", "ok-bg", 7.0);
        check(css, true, "ok-fg", "ok-bg", 7.0);
    }

    #[test]
    fn new_state_tokens_are_defined_in_both_themes() {
        let css = include_str!("../assets/neil.css");
        for light in [false, true] {
            let t = tokens(css, light);
            for k in [
                "info-bg",
                "info-fg",
                "info-border",
                "ok-bg",
                "ok-fg",
                "ok-border",
            ] {
                hex(&t, k);
            }
            assert_eq!(t.get("line-h").map(String::as_str), Some("32px"));
        }
    }
}
