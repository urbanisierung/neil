//! No motion anywhere (stage-spec §11): no CSS asset animates outside the reduce-motion rule.

use std::fs;

/// CSS with comments and the reduced-motion rules removed.
fn without_guard(css: &str) -> String {
    let mut s = String::new();
    let mut rest = css;
    while let Some(i) = rest.find("/*") {
        s.push_str(&rest[..i]);
        rest = &rest[i + 2..];
        rest = rest.find("*/").map_or("", |j| &rest[j + 2..]);
    }
    s.push_str(rest);
    s.lines()
        .filter(|l| !l.contains("!important"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn assets() -> Vec<(String, String)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "css"))
        .map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (n, fs::read_to_string(e.path()).unwrap())
        })
        .collect()
}

#[test]
fn no_css_asset_moves() {
    let all = assets();
    assert!(!all.is_empty());
    for (name, css) in all {
        let s = without_guard(&css);
        for bad in ["@keyframes", "animation", "transition", "scroll-behavior"] {
            assert!(
                !s.contains(bad),
                "{name}: `{bad}` outside the reduce-motion rule"
            );
        }
    }
}

#[test]
fn reduced_motion_block_exists() {
    let css = include_str!("../assets/neil.css");
    // Blitz paints no media queries (iter6_hardening_b): the root class is the whole guard.
    assert!(css.contains(".reduce-motion, .reduce-motion * {"));
    for p in [
        "animation: none !important",
        "transition: none !important",
        "scroll-behavior: auto !important",
    ] {
        assert!(css.matches(p).count() >= 1, "{p}");
    }
}

#[test]
fn rsx_has_no_inline_motion() {
    fn walk(d: &std::path::Path, hits: &mut Vec<String>) {
        for e in fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, hits);
            } else if p.extension().is_some_and(|x| x == "rs") {
                for (i, l) in fs::read_to_string(&p).unwrap().lines().enumerate() {
                    let t = l.trim_start();
                    if t.starts_with("//") {
                        continue;
                    }
                    if l.contains("transition:")
                        || l.contains("animation:")
                        || l.contains("scroll-behavior:")
                    {
                        hits.push(format!("{}:{}", p.display(), i + 1));
                    }
                }
            }
        }
    }
    let mut hits = vec![];
    walk(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/src")),
        &mut hits,
    );
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn config_default_is_on() {
    assert!(neil_core::config::UiCfg::default().reduce_motion);
    let c = neil_core::config::load_str("").unwrap();
    assert!(c.ui.reduce_motion);
    let off = neil_core::config::load_str("[ui]\nreduce_motion = false\n").unwrap();
    assert!(!off.ui.reduce_motion);
}
