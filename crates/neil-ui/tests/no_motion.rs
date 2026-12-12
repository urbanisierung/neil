//! No motion anywhere (stage-spec §11): no source declares motion.

use std::fs;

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
