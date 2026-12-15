//! Gate (docs/design/tui/03-plan.md, 6.3 / G6): no source file of the workspace reads a
//! credential file. A login is checked with the CLI (`claude auth status`, `gh auth status`)
//! or by a file's presence (`is_file`), never by its content.
use std::path::{Path, PathBuf};

/// Files that hold a login. Named in a line, they may only be tested for presence.
const CREDENTIAL_FILES: [&str; 4] = [
    ".credentials.json",
    "credentials.json",
    "hosts.yml",
    ".netrc",
];
/// Calls that read or open a file.
const READS: [&str; 7] = [
    "read_to_string",
    "fs::read(",
    "File::open",
    "OpenOptions",
    "read_bounded(",
    "BufReader::new",
    "read_file",
];

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        let name = name.to_string_lossy();
        if p.is_dir() {
            if !matches!(name.as_ref(), "target" | "vendor" | "node_modules" | ".git") {
                rs_files(&p, out);
            }
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

/// The offending lines of `src`: a credential file name and a read within 3 lines of it.
fn offenders(src: &str) -> Vec<usize> {
    let lines: Vec<&str> = src.lines().collect();
    let mut bad = vec![];
    for (i, l) in lines.iter().enumerate() {
        if l.trim_start().starts_with("//") || !CREDENTIAL_FILES.iter().any(|f| l.contains(f)) {
            continue;
        }
        let near = lines[i.saturating_sub(3)..(i + 4).min(lines.len())].join("\n");
        if READS.iter().any(|r| near.contains(r)) {
            bad.push(i + 1);
        }
    }
    bad
}

#[test]
fn the_gate_catches_a_read() {
    assert_eq!(
        offenders("let t = std::fs::read_to_string(dir.join(\".credentials.json\"));"),
        [1]
    );
    assert!(offenders("dir.join(\".credentials.json\").is_file()").is_empty());
}

#[test]
fn no_credential_file_is_read_in_the_workspace() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = vec![];
    for d in ["crates", "apps"] {
        rs_files(&root.join(d), &mut files);
    }
    assert!(files.len() > 100, "workspace sources not found");
    let me = Path::new(file!()).file_name().unwrap();
    let bad: Vec<String> = files
        .iter()
        .filter(|p| p.file_name() != Some(me))
        .filter_map(|p| {
            let src = std::fs::read_to_string(p).ok()?;
            let o = offenders(&src);
            (!o.is_empty()).then(|| format!("{}: lines {o:?}", p.display()))
        })
        .collect();
    assert!(bad.is_empty(), "credential file read: {bad:#?}");
}
