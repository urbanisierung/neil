//! `docs/UX.md` lists the keys of each Stage object and lens ("Keys per view"). Every chord
//! listed there must be bound in the Stage key table (`neil_ui::stage::keys`, the golden
//! `tests/golden/stage_keys.txt`), so the doc names no key that does nothing.
use neil_ui::{
    KeyChord,
    stage::keys::{Scope, chord_text},
};
use std::collections::BTreeSet;

/// The chords in backticks in the tables and notes of the "Keys per view" section, as the
/// key table writes them (`shift+down`). Words that are not a chord (`Shift` of
/// `Shift`+click) are left out.
fn documented(md: &str) -> BTreeSet<String> {
    let start = md
        .find("## Keys per view")
        .expect("section `## Keys per view`");
    let section = &md[start..];
    let end = section[3..].find("\n## ").map_or(section.len(), |i| i + 3);
    let section = &section[..end];
    let mut out = BTreeSet::new();
    for l in section.lines().filter(|l| l.starts_with('|')) {
        for w in l.split('`').skip(1).step_by(2) {
            let w = w.to_lowercase();
            let w = w.replace("pgup", "pageup").replace("pgdn", "pagedown");
            let w = if w == "space" { " ".to_string() } else { w };
            if w == "shift" || w == "ctrl" || w == "alt" {
                continue;
            }
            let c: KeyChord = w
                .parse()
                .unwrap_or_else(|_| panic!("docs/UX.md Keys per view: `{w}` is no chord"));
            out.insert(chord_text(&c));
        }
    }
    out
}

/// Every chord bound in some scope of the Stage, to an action (not only held back).
fn bound() -> BTreeSet<String> {
    Scope::all()
        .into_iter()
        .flat_map(|s| s.bindings().iter())
        .filter(|b| b.action.is_some())
        .map(|b| chord_text(&b.chord))
        .collect()
}

#[test]
fn every_chord_in_keys_per_view_is_a_stage_binding() {
    let md =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/UX.md")).unwrap();
    let docs = documented(&md);
    assert!(docs.len() > 30, "the section lists the keys: {docs:?}");
    let live = bound();
    let unknown: Vec<_> = docs.difference(&live).collect();
    assert!(
        unknown.is_empty(),
        "chords in docs/UX.md Keys per view that the Stage does not bind: {unknown:?}"
    );
}

fn ux_path() -> std::path::PathBuf {
    std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/UX.md"))
}

const STAGE_BEGIN: &str = "<!-- stage-keymap:begin -->";
const STAGE_END: &str = "<!-- stage-keymap:end -->";

/// The text of one `## ` chapter (its heading line and the lines to the next `## `).
fn chapter<'a>(md: &'a str, heading: &str) -> &'a str {
    let start = md
        .find(&format!("\n{heading}\n"))
        .unwrap_or_else(|| panic!("chapter `{heading}` is missing from docs/UX.md"))
        + 1;
    let rest = &md[start + heading.len()..];
    let end = rest.find("\n## ").map_or(rest.len(), |i| i + 1);
    &md[start..start + heading.len() + end]
}

/// The Stage chapter says how to switch the layout, names its parts and has the keymap
/// table between its markers, which is `neil_ui::stage::keys::keymap_markdown()`.
/// `UPDATE_DOCS=1 cargo test -p neil-ui --test docs_ux` rewrites the table.
#[test]
fn stage_keymap_table_is_generated_and_the_chapter_exists() {
    let path = ux_path();
    let md = std::fs::read_to_string(&path).unwrap();
    let ch = chapter(&md, "## Stage");
    for want in [
        "global.layout = \"stage\"",
        "NEIL_LAYOUT=stage",
        "**Line.**",
        "**Stage.**",
        "**Triage.**",
        "**Focus.**",
        "**Lens.**",
        "**Strip.**",
        "**Menu.**",
    ] {
        assert!(ch.contains(want), "the Stage chapter lacks `{want}`");
    }
    let b = md.find(STAGE_BEGIN).expect("begin marker") + STAGE_BEGIN.len();
    let e = b + md[b..].find(STAGE_END).expect("end marker");
    let want = format!("\n{}", neil_ui::stage::keys::keymap_markdown());
    if std::env::var_os("UPDATE_DOCS").is_some() {
        std::fs::write(&path, format!("{}{want}{}", &md[..b], &md[e..])).unwrap();
        return;
    }
    assert_eq!(
        &md[b..e],
        want,
        "docs/UX.md: the Stage keymap table is not the registry's. Run `UPDATE_DOCS=1 cargo test -p neil-ui --test docs_ux` to rewrite it."
    );
}

/// The key probe of 3.2 has a row per environment; the rows nobody ran say so.
#[test]
fn key_probe_placeholder_names_the_unmeasured_rows() {
    let md = std::fs::read_to_string(ux_path()).unwrap();
    let at = md
        .find("### Key probe (3.2)")
        .expect("section `Key probe (3.2)`");
    let sec = &md[at..];
    let sec = &sec[..sec.find("\n### ").unwrap_or(sec.len())];
    assert!(sec.contains("Linux X11 (Xvfb)"), "the measured Linux row");
    assert!(sec.contains("macOS: not yet measured"), "macOS row");
    assert!(sec.contains("Windows: not yet measured"), "Windows row");
}
