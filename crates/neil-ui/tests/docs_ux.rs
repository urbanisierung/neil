//! `docs/UX.md` lists the keys of each view ("Keys per view"). Every chord listed there must
//! be a built-in binding that works only in that view, and every built-in view-scoped chord
//! must be listed. `DUMP_UX_KEYS=1 cargo test -p neil-ui --test docs_ux -- --nocapture`
//! prints the tables from the live registry.
use neil_ui::registry::{SPECS, Scope, ViewId};
use std::collections::BTreeSet;

const VIEWS: [ViewId; 6] = [
    ViewId::Sessions,
    ViewId::Prs,
    ViewId::Feed,
    ViewId::Ledger,
    ViewId::Diary,
    ViewId::Settings,
];

/// (chord, label) of the built-in chords that work only in `v`.
fn live(v: ViewId) -> Vec<(String, String)> {
    let mut out = vec![];
    for s in SPECS {
        if s.scope == Scope::View(v) {
            for c in s.default_chords {
                let c = if *c == " " { "space" } else { c };
                out.push((c.to_string(), s.label.to_string()));
            }
        }
    }
    out.sort();
    out
}

/// The chords listed under `### <View label>` of the "Keys per view" section.
fn documented(md: &str, v: ViewId) -> BTreeSet<String> {
    let start = md
        .find("## Keys per view")
        .expect("section `## Keys per view`");
    let section = &md[start..];
    let end = section[3..].find("\n## ").map_or(section.len(), |i| i + 3);
    let section = &section[..end];
    let head = format!("### {}", v.label());
    let Some(at) = section.find(&head) else {
        return BTreeSet::new();
    };
    let body = &section[at + head.len()..];
    let body = &body[..body.find("\n### ").unwrap_or(body.len())];
    body.lines()
        .filter(|l| l.starts_with("| `"))
        .filter_map(|l| {
            let cell = l.trim_start_matches('|').split('|').next()?.trim();
            // a cell may list several chords: `a` `b`
            Some(
                cell.split('`')
                    .skip(1)
                    .step_by(2)
                    .map(str::to_lowercase)
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect()
}

#[test]
fn dump() {
    if std::env::var_os("DUMP_UX_KEYS").is_none() {
        return;
    }
    for v in VIEWS {
        println!("### {}\n\n| Key | Action |\n|---|---|", v.label());
        for (c, l) in live(v) {
            println!("| `{c}` | {l} |");
        }
        println!();
    }
}

#[test]
fn every_view_chord_in_the_docs_is_a_live_binding_and_none_is_missing() {
    let md =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/UX.md")).unwrap();
    for v in VIEWS {
        let docs = documented(&md, v);
        let live: BTreeSet<String> = live(v).into_iter().map(|(c, _)| c.to_lowercase()).collect();
        let missing_in_registry: Vec<_> = docs.difference(&live).collect();
        let missing_in_docs: Vec<_> = live.difference(&docs).collect();
        assert!(
            missing_in_registry.is_empty(),
            "{}: chords in docs/UX.md that are not built-in view keys: {missing_in_registry:?}",
            v.label()
        );
        assert!(
            missing_in_docs.is_empty(),
            "{}: built-in view keys missing from docs/UX.md: {missing_in_docs:?}",
            v.label()
        );
    }
}
