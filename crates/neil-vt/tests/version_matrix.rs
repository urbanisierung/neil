//! Version matrix (improve PLAN 3.5): every fixture set `tests/screens/real-<version>/`
//! against `tests/screens/TESTED_VERSIONS`. A version is listed exactly when Neil reads
//! the permission prompts of its set; the screens every set must classify the same way
//! (trust, working, finished turn) are checked for all of them.
use neil_vt::*;
use std::path::{Path, PathBuf};

const TESTED: &str = include_str!("screens/TESTED_VERSIONS");

fn tested() -> Vec<&'static str> {
    TESTED
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect()
}

/// (version, its fixture files).
fn sets() -> Vec<(String, Vec<PathBuf>)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/screens");
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if let Some(v) = name.strip_prefix("real-") {
            let mut files: Vec<PathBuf> = std::fs::read_dir(e.path())
                .unwrap()
                .flatten()
                .map(|f| f.path())
                .collect();
            files.sort();
            out.push((v.to_string(), files));
        }
    }
    out.sort();
    out
}

/// `perm_bash_100x35.bin` on a fresh engine of its captured size (text: line by line).
fn engine(p: &Path) -> Vt100Engine {
    let stem = p.file_stem().unwrap().to_string_lossy();
    let (c, r) = stem.rsplit('_').next().unwrap().split_once('x').unwrap();
    let mut e = Vt100Engine::new(Size {
        cols: c.parse().unwrap(),
        rows: r.parse().unwrap(),
    });
    let b = std::fs::read(p).unwrap();
    if p.extension().is_some_and(|x| x == "txt") {
        let t = String::from_utf8(b).unwrap();
        e.feed(t.trim_end().replace('\n', "\r\n").as_bytes());
    } else {
        e.feed(&b);
    }
    e
}

fn named<'a>(files: &'a [PathBuf], prefix: &str) -> Vec<&'a PathBuf> {
    files
        .iter()
        .filter(|f| f.file_name().unwrap().to_string_lossy().starts_with(prefix))
        .collect()
}

#[test]
fn every_tested_version_has_a_fixture_set_with_a_permission_prompt() {
    let sets = sets();
    assert!(!tested().is_empty());
    for v in tested() {
        let (_, files) = sets
            .iter()
            .find(|(s, _)| s == v)
            .unwrap_or_else(|| panic!("TESTED_VERSIONS lists {v} but there is no real-{v}/"));
        assert!(!named(files, "perm_").is_empty(), "real-{v}/ has no perm_*");
    }
}

#[test]
fn a_version_is_listed_exactly_when_its_permission_prompts_are_read() {
    let mut seen = 0;
    for (v, files) in sets() {
        let listed = tested().contains(&v.as_str());
        for f in named(&files, "perm_") {
            let e = engine(f);
            let read = matches!(
                probe(&e, &ProbePatterns::default())
                    .decision
                    .map(|d| d.kind),
                Some(DecisionKind::Numbered(_))
            );
            assert_eq!(
                read,
                listed,
                "{}: prompt read = {read}, version listed = {listed}. Read and not listed: add \
                 {v} to TESTED_VERSIONS. Listed and not read: detection broke for {v}.",
                f.display()
            );
            seen += 1;
        }
    }
    assert!(seen >= 4, "{seen} permission fixtures");
}

#[test]
fn trust_working_and_finished_turn_read_the_same_in_every_set() {
    for (v, files) in sets() {
        for f in named(&files, "trust_") {
            let b = screen_state(&engine(f)).blocked.map(|b| b.kind);
            assert_eq!(b, Some(BlockedKind::TrustFolder), "{v} {}", f.display());
        }
        for f in named(&files, "working_") {
            let s = screen_state(&engine(f));
            assert!(s.working && !s.turn_idle, "{v} {}", f.display());
        }
        for f in named(&files, "turn_done_") {
            let s = screen_state(&engine(f));
            assert!(s.turn_idle && !s.working, "{v} {}", f.display());
            assert!(s.turn_done.is_some(), "{v} {}", f.display());
        }
        // No set may read a prompt where there is none.
        for f in files
            .iter()
            .filter(|f| named(&files, "perm_").iter().all(|p| p != f))
        {
            let name = f.file_name().unwrap().to_string_lossy().into_owned();
            if name.starts_with("askuserquestion_") {
                continue;
            }
            let d = probe(&engine(f), &ProbePatterns::default()).decision;
            assert!(d.is_none(), "{v} {name}: {d:?}");
        }
    }
}
