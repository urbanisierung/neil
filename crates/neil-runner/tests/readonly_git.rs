//! Rule H14: the read-only git shapes never write to the repository, not even the index
//! or `.git` directory metadata, even when the index's stat info is stale (which is what
//! tempts git to refresh and rewrite it).
use neil_runner::*;
use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};

fn git_available() -> bool {
    Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

fn write(dir: &Path, rel: &str, data: &[u8]) {
    let p = dir.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

fn commit(dir: &Path, msg: &str) {
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", msg]);
}

const BIN: &[u8] = &[0, 1, 2, 3, 0, 255, 254, 0, 9, 9];

/// main: two commits; work: a text change, a new file and a binary file.
/// Then uncommitted edits and a tracked file with a stale index stat entry.
fn fixture(dir: &Path) {
    git(dir, &["init", "-q", "-b", "main"]);
    git(dir, &["config", "user.name", "demo"]);
    git(dir, &["config", "user.email", "demo@example.com"]);
    write(dir, "README.md", b"# widgets\n");
    write(dir, "src/lib.rs", b"pub fn a() {}\n");
    write(dir, "notes.txt", b"same content\n");
    commit(dir, "init");
    write(dir, "src/lib.rs", b"pub fn a() {}\npub fn b() {}\n");
    commit(dir, "add b");
    git(dir, &["checkout", "-q", "-b", "work"]);
    write(
        dir,
        "src/lib.rs",
        b"pub fn a() {}\npub fn b() {}\npub fn c() {}\n",
    );
    write(dir, "docs/guide.md", b"guide\n");
    write(dir, "logo.bin", BIN);
    commit(dir, "work changes");
    // uncommitted edits
    write(dir, "README.md", b"# widgets\nacme/widgets demo\n");
    write(dir, "untracked.txt", b"new\n");
    // bump mtime of a tracked, unchanged file so the index stat info is stale
    std::thread::sleep(Duration::from_millis(50));
    let f = std::fs::OpenOptions::new()
        .write(true)
        .open(dir.join("notes.txt"))
        .unwrap();
    f.set_modified(SystemTime::now() + Duration::from_secs(5))
        .unwrap();
}

type Snap = BTreeMap<String, (String, u64, Option<SystemTime>)>;

fn snapshot(root: &Path) -> Snap {
    fn walk(root: &Path, dir: &Path, out: &mut Snap) {
        for e in std::fs::read_dir(dir).unwrap() {
            let p = e.unwrap().path();
            let rel = p.strip_prefix(root).unwrap().display().to_string();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                out.insert(rel, ("dir".into(), 0, m.modified().ok()));
                walk(root, &p, out);
            } else {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                std::fs::read(&p).unwrap_or_default().hash(&mut h);
                out.insert(
                    rel,
                    (format!("{:016x}", h.finish()), m.len(), m.modified().ok()),
                );
            }
        }
    }
    let mut out = Snap::new();
    out.insert(
        ".".into(),
        (
            "dir".into(),
            0,
            std::fs::metadata(root).unwrap().modified().ok(),
        ),
    );
    walk(root, root, &mut out);
    out
}

#[test]
fn names_are_read_only_and_allowed() {
    let p = RunnerPolicy::read_only();
    for n in ["git_merge_base", "git_diff_stat", "git_diff_file"] {
        assert!(Shape::NAMES.contains(&n), "{n}");
        assert!(!Shape::WRITE_NAMES.contains(&n), "{n}");
        assert!(p.allows(n), "{n}");
    }
}

#[tokio::test]
async fn read_only_git_shapes_leave_the_repository_untouched() {
    if !git_available() {
        eprintln!("git not on PATH; skipping");
        return;
    }
    let t = tempfile::tempdir().unwrap();
    fixture(t.path());
    let d = SafeDir::new(t.path(), &[t.path().to_path_buf()]).unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    let runner = Runner::new(
        ProcessExec::from_env([("PATH".to_string(), path)]),
        RunnerPolicy::read_only(),
        Redactor::default(),
    );

    let before = snapshot(t.path());

    let mb = runner
        .run(Shape::GitMergeBase {
            dir: d.clone(),
            base: BranchName::new("main").unwrap(),
        })
        .await
        .unwrap();
    assert_eq!(mb.code, 0);
    let base_sha = mb.stdout.trim().to_string();
    assert_eq!(base_sha, git(t.path(), &["rev-parse", "main"]).trim());
    let base = neil_runner::shape::CommitSha::new(&base_sha).unwrap();

    let stat = runner
        .run(Shape::GitDiffStat {
            dir: d.clone(),
            base: base.clone(),
        })
        .await
        .unwrap();
    assert_eq!(stat.code, 0);
    let entries: Vec<&str> = stat.stdout.split('\0').filter(|e| !e.is_empty()).collect();
    for want in ["src/lib.rs", "docs/guide.md", "logo.bin", "README.md"] {
        assert!(
            entries.iter().any(|e| e.ends_with(&format!("\t{want}"))),
            "{want} in {entries:?}"
        );
    }
    assert!(
        entries.contains(&"-\t-\tlogo.bin"),
        "binary shows -\\t-\\t: {entries:?}"
    );
    assert!(entries.contains(&"1\t0\tREADME.md"), "{entries:?}");

    for (file, marker) in [("src/lib.rs", "@@"), ("README.md", "@@")] {
        let o = runner
            .run(Shape::GitDiffFile {
                dir: d.clone(),
                base: base.clone(),
                path: RelPath::new(file).unwrap(),
            })
            .await
            .unwrap();
        assert_eq!(o.code, 0);
        assert!(o.stdout.contains(marker), "{file}: {}", o.stdout);
    }
    let bin = runner
        .run(Shape::GitDiffFile {
            dir: d.clone(),
            base: base.clone(),
            path: RelPath::new("logo.bin").unwrap(),
        })
        .await
        .unwrap();
    assert_eq!(bin.code, 0);
    assert!(bin.stdout.contains("Binary files"), "{}", bin.stdout);

    let st = runner
        .run(Shape::GitStatus { dir: d.clone() })
        .await
        .unwrap();
    assert_eq!(st.code, 0);
    assert!(st.stdout.contains("README.md"), "{}", st.stdout);
    assert!(st.stdout.contains("?? untracked.txt"), "{}", st.stdout);

    let after = snapshot(t.path());
    assert_eq!(
        before, after,
        "the repository changed under read-only shapes"
    );
}
