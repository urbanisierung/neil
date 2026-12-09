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

/// `stage-spec.md` §15, one row per pair: `(text token, grounds it is drawn on, minimum,
/// expected dark, expected light)`. The expected values are the lowest ratio over the
/// grounds, as `tokens.cjs` in the mockups prints them. Grounds are `--cv-*` names;
/// `bg` on `fg` is the inverse kind word (`.stage-kword`).
// 3.14 is a contrast ratio (the `ctl` row), not pi.
#[allow(clippy::approx_constant)]
#[cfg(test)]
const STAGE_PAIRS: [(&str, &[&str], f64, f64, f64); 19] = [
    (
        "fg",
        &[
            "bg",
            "st-panel",
            "st-raised",
            "st-sel",
            "st-term",
            "st-cardr",
        ],
        7.0,
        12.82,
        13.11,
    ),
    ("bg", &["fg"], 7.0, 15.87, 15.44),
    (
        "dim",
        &[
            "bg",
            "st-panel",
            "st-raised",
            "st-sel",
            "st-term",
            "st-cardr",
        ],
        4.5,
        6.94,
        6.57,
    ),
    (
        "faint",
        &[
            "bg",
            "st-panel",
            "st-raised",
            "st-sel",
            "st-term",
            "st-cardr",
        ],
        4.5,
        5.19,
        5.04,
    ),
    (
        "acc",
        &["bg", "st-panel", "st-raised", "st-sel", "st-term"],
        4.5,
        6.71,
        6.02,
    ),
    ("accfg", &["acc"], 4.5, 8.10, 7.73),
    (
        "redfg",
        &["bg", "st-cardr", "st-redbg", "st-term", "st-panel"],
        4.5,
        8.20,
        7.17,
    ),
    (
        "yelfg",
        &["bg", "st-warnbg", "st-term", "st-panel"],
        4.5,
        10.17,
        7.15,
    ),
    (
        "okfg",
        &["bg", "st-okbg", "st-term", "st-panel", "st-raised"],
        4.5,
        9.17,
        6.49,
    ),
    (
        "red",
        &[
            "bg",
            "st-panel",
            "st-raised",
            "st-sel",
            "st-redbg",
            "st-cardr",
        ],
        3.0,
        4.62,
        4.10,
    ),
    (
        "yel",
        &["bg", "st-panel", "st-raised", "st-sel", "st-warnbg"],
        3.0,
        8.75,
        4.07,
    ),
    (
        "green",
        &["bg", "st-panel", "st-raised", "st-sel"],
        3.0,
        6.32,
        4.00,
    ),
    (
        "teal",
        &["bg", "st-panel", "st-raised", "st-sel"],
        3.0,
        6.38,
        4.35,
    ),
    (
        "violet",
        &["bg", "st-panel", "st-raised", "st-sel"],
        3.0,
        5.77,
        5.00,
    ),
    (
        "grey",
        &["bg", "st-panel", "st-raised", "st-sel"],
        3.0,
        3.99,
        3.96,
    ),
    (
        "ctl",
        &["bg", "st-panel", "st-raised", "st-sel", "st-cardr"],
        3.0,
        3.14,
        3.44,
    ),
    ("redbd", &["bg", "st-cardr", "st-redbg"], 3.0, 3.62, 3.63),
    ("warnbd", &["bg", "st-warnbg"], 3.0, 3.88, 3.88),
    ("okbd", &["bg", "st-okbg"], 3.0, 3.74, 3.52),
];

/// `stage-spec.md` §15 hex values, `(token, dark, light)`, one row per token that has one.
#[cfg(test)]
const SECTION_15_HEX: [(&str, &str, &str); 19] = [
    ("fg", "#e7e8ec", "#1c1d22"),
    ("dim", "#a9acb8", "#4b4d55"),
    ("faint", "#9194a0", "#5c5e66"),
    ("acc", "#8aa6ff", "#2a48b8"),
    ("accfg", "#0b1020", "#ffffff"),
    ("redfg", "#ffa3a6", "#8a1b18"),
    ("yelfg", "#f2d37a", "#5e4700"),
    ("okfg", "#7fd6a8", "#15593a"),
    ("red", "#f2555a", "#c9302c"),
    ("yel", "#f2c037", "#8a6700"),
    ("green", "#3fb97f", "#1c7d4f"),
    ("teal", "#3bb4c6", "#0b7285"),
    ("violet", "#a78bfa", "#6d3fd0"),
    ("grey", "#7d808c", "#6c6e76"),
    ("ctl", "#6b6f7d", "#7d7868"),
    ("redbd", "#c05a60", "#b8554e"),
    ("warnbd", "#9c7f2a", "#8a6f1f"),
    ("okbd", "#2f8a60", "#3d8a63"),
    ("bd", "#23252e", "#d6d2c6"),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every §15 failure in `css`, both themes. Each theme reads only its own block (no
    /// fallback to the dark value), so a token the light block lacks is a failure.
    fn stage_failures(css: &str) -> Vec<String> {
        let mut out = vec![];
        for light in [false, true] {
            let theme = if light { "light" } else { "dark" };
            let head = if light {
                ".app.theme-light {"
            } else {
                ":root {"
            };
            let mut t = HashMap::new();
            declarations(block(css, head), &mut t);
            let hex_of = |k: &str| t.get(k).and_then(|v| parse_hex(v));
            for (name, dark, lite) in SECTION_15_HEX {
                let want = if light { lite } else { dark };
                match t.get(name) {
                    None => out.push(format!("{theme} --{name} missing")),
                    Some(v) if !v.eq_ignore_ascii_case(want) => {
                        out.push(format!("{theme} --{name} is {v}, §15 says {want}"));
                    }
                    _ => {}
                }
            }
            for (fg, grounds, min, dark, lite) in STAGE_PAIRS {
                let want = if light { lite } else { dark };
                let Some(f) = hex_of(fg) else {
                    out.push(format!("{theme} --{fg} missing or not hex"));
                    continue;
                };
                let mut lowest = f64::INFINITY;
                let mut complete = true;
                for g in grounds {
                    let Some(b) = hex_of(g) else {
                        out.push(format!("{theme} --{g} missing or not hex"));
                        complete = false;
                        continue;
                    };
                    let r = ratio(f, b);
                    if r < min {
                        out.push(format!("{theme} --{fg} on --{g}: {r:.2} < {min}"));
                    }
                    lowest = lowest.min(r);
                }
                if complete && (lowest - want).abs() > 0.02 {
                    out.push(format!(
                        "{theme} --{fg}: lowest {lowest:.2}, §15 says {want:.2}"
                    ));
                }
            }
        }
        out
    }

    fn hex(t: &HashMap<String, String>, k: &str) -> [u8; 3] {
        let v = t.get(k).unwrap_or_else(|| panic!("missing --cv-{k}"));
        parse_hex(v).unwrap_or_else(|| panic!("--cv-{k} is not hex: {v}"))
    }

    #[test]
    fn stage_pairs_meet_section_15_in_both_themes() {
        let failures = stage_failures(include_str!("../assets/neil.css"));
        assert!(failures.is_empty(), "{failures:#?}");
    }

    #[test]
    fn a_token_missing_from_the_light_block_fails() {
        // the light block must define it itself, not inherit the dark value
        let css = include_str!("../assets/neil.css").replacen("--cv-dim: #4b4d55;", "", 1);
        let f = stage_failures(&css);
        assert!(f.iter().any(|m| m.contains("light --dim")), "{f:?}");
    }

    #[test]
    fn a_hex_off_the_section_15_table_fails() {
        let css = include_str!("../assets/neil.css").replacen(
            "--cv-fg: #1c1d22;",
            "--cv-fg: #1c1d23;",
            1,
        );
        let f = stage_failures(&css);
        assert!(f.iter().any(|m| m.starts_with("light --fg is")), "{f:?}");
    }

    #[test]
    fn a_low_contrast_pair_fails() {
        let css = include_str!("../assets/neil.css").replacen(
            "--cv-fg: #1c1d22;",
            "--cv-fg: #9194a0;",
            1,
        );
        let f = stage_failures(&css);
        assert!(
            f.iter().any(|m| m.starts_with("light --fg on --bg")),
            "{f:?}"
        );
    }

    #[test]
    fn ok_text_on_its_tint_meets_the_fg_threshold() {
        let css = include_str!("../assets/neil.css");
        // light ok-fg is #145837, not round3's #17623f (6.17): darkened to reach 7.
        for light in [false, true] {
            let t = tokens(css, light);
            let r = ratio(hex(&t, "ok-fg"), hex(&t, "ok-bg"));
            assert!(r >= 7.0, "ok-fg on ok-bg: {r:.2} < 7");
        }
    }

    #[test]
    fn new_state_tokens_are_defined_in_both_themes() {
        let css = include_str!("../assets/neil.css");
        for light in [false, true] {
            let t = tokens(css, light);
            for k in ["ok-bg", "ok-fg", "ok-border"] {
                hex(&t, k);
            }
            assert!(
                !t.keys().any(|k| k.starts_with("info-")),
                "info tokens are gone"
            );
            assert_eq!(t.get("line-h").map(String::as_str), Some("32px"));
        }
    }
}
