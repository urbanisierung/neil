//! Golden snapshot of the six lists the action registry derives (S2). Taken before the
//! refactor; the refactor must leave it byte-equal. Lists whose order was an accident of how
//! they were hand-written (default bindings, the legacy reference) are compared sorted.
//! Regenerate with `UPDATE_GOLDEN=1 cargo test -p neil-ui --test registry_golden`.
mod common;
use common::{cfg, view};
use neil_core::Light;
use neil_ui::{Keymap, UiState, default_bindings, help, palette, view as v};
use std::fmt::Write;

fn render() -> String {
    let mut out = String::new();
    let c = cfg();
    let km = Keymap::defaults();

    let mut b: Vec<String> = default_bindings()
        .into_iter()
        .map(|(k, a)| format!("{k} => {a:?}"))
        .collect();
    b.sort();
    writeln!(out, "## default_bindings ({})", b.len()).unwrap();
    for l in b {
        writeln!(out, "{l}").unwrap();
    }

    let sel = view("a-1", Light::Green, "working", None);
    let mut st = UiState::default();
    st.marked.insert(sel.facts.id.clone());
    for (name, st, sel) in [
        ("none", UiState::default(), None),
        ("selected+marked", st, Some(&sel)),
    ] {
        writeln!(out, "## palette commands ({name})").unwrap();
        for it in palette::snapshot(&st, &c, sel, Some(&km), 0) {
            writeln!(
                out,
                "{:?} | {} | {:?} | {:?}",
                it.label, it.detail, it.keys, it.action
            )
            .unwrap();
        }
    }

    writeln!(out, "## help::sections").unwrap();
    for s in help::sections(&km, &c) {
        writeln!(out, "# {}", s.title).unwrap();
        for h in s.hints {
            writeln!(out, "{} | {}", h.keys, h.label).unwrap();
        }
    }

    writeln!(out, "## view::help_sections (sorted)").unwrap();
    for s in v::help_sections(&km, &c) {
        let mut hs: Vec<String> = s
            .hints
            .iter()
            .map(|h| format!("{} | {}", h.keys, h.label))
            .collect();
        hs.sort();
        writeln!(out, "# {}", s.title).unwrap();
        for h in hs {
            writeln!(out, "{h}").unwrap();
        }
    }
    out
}

#[test]
fn lists_equal_the_snapshot() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/golden/registry.txt");
    let now = render();
    if std::env::var_os("UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
        std::fs::write(path, &now).unwrap();
    }
    let want = std::fs::read_to_string(path).expect("golden file");
    assert_eq!(
        now, want,
        "a derived list changed; see tests/golden/registry.txt"
    );
}
