//! Handoff both ways (S4): read-only checks, the brief, the cloud start with the fake backend,
//! the link rows, and the local route preview. Demo data only (`acme/widgets`).
mod common;
use common::*;
use neil_core::{
    Location,
    config::{Config, load_str},
};
use neil_orchestrator::SpawnRequest;
use neil_orchestrator::branch_here::{LocalRoute, local_route};
use neil_orchestrator::handoff::{
    self, ASK_PUSH, BriefInput, CheckKind, CheckState, FixAction, READ_SHAPES,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn g(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.invalid")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.invalid")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8_lossy(&o.stdout).into_owned()
}

/// An origin with `main` and `feat/x`, and a clone on `feat/x` whose origin URL reads as
/// `acme/widgets` on GitHub (never contacted: Neil does not fetch).
fn repo(root: &Path) -> PathBuf {
    let origin = root.join("origin");
    std::fs::create_dir(&origin).unwrap();
    g(&origin, &["init", "-q", "-b", "main"]);
    std::fs::write(origin.join("a"), "1").unwrap();
    g(&origin, &["add", "a"]);
    g(&origin, &["commit", "-qm", "one"]);
    g(&origin, &["branch", "feat/x"]);
    g(root, &["clone", "-q", origin.to_str().unwrap(), "clone"]);
    let c = root.join("clone");
    g(&c, &["switch", "-q", "feat/x"]);
    g(
        &c,
        &[
            "remote",
            "set-url",
            "origin",
            "https://github.com/acme/widgets.git",
        ],
    );
    c
}

fn any(_: &str) -> bool {
    true
}

fn states(dir: &Path) -> Vec<(CheckKind, CheckState, FixAction)> {
    handoff::to_cloud_checks(dir, &any)
        .into_iter()
        .map(|c| (c.kind, c.state, c.action))
        .collect()
}

#[test]
fn clean_pushed_branch_passes_every_check() {
    let t = tempfile::tempdir().unwrap();
    let c = repo(t.path());
    let checks = handoff::to_cloud_checks(&c, &any);
    assert!(handoff::all_pass(&checks), "{checks:?}");
    assert_eq!(
        checks[0].line,
        "Repository acme/widgets allowed in the cloud"
    );
    assert!(checks.iter().all(|c| c.fix.is_empty() && c.glyph() == "✓"));
}

#[test]
fn each_failing_check_has_a_fix() {
    let t = tempfile::tempdir().unwrap();
    let c = repo(t.path());
    // Not in scope.
    let v = handoff::to_cloud_checks(&c, &|r| r != "acme/widgets");
    assert_eq!(v[0].state, CheckState::Fail);
    assert!(v[0].fix.contains("cloud_scope"));
    // Dirty tree.
    std::fs::write(c.join("b"), "new").unwrap();
    let s = states(&c);
    assert_eq!(
        s[1],
        (CheckKind::Clean, CheckState::Fail, FixAction::AskPush)
    );
    std::fs::remove_file(c.join("b")).unwrap();
    // A commit not pushed.
    std::fs::write(c.join("a"), "2").unwrap();
    g(&c, &["commit", "-qam", "two"]);
    let v = handoff::to_cloud_checks(&c, &any);
    assert_eq!(v[2].state, CheckState::Fail);
    assert_eq!(v[2].line, "Branch feat/x: 1 commit not pushed");
    assert_eq!(v[2].action, FixAction::AskPush);
    // A branch that origin has not seen.
    g(&c, &["switch", "-q", "-c", "feat/new"]);
    let v = handoff::to_cloud_checks(&c, &any);
    assert_eq!(v[2].line, "Branch feat/new is not on origin");
    assert_eq!(v[3].state, CheckState::Unknown);
    // Behind origin (as of the last fetch).
    g(&c, &["switch", "-q", "main"]);
    g(&c, &["reset", "-q", "--hard", "HEAD"]);
    let main_head = g(&c, &["rev-parse", "HEAD"]);
    g(&c, &["commit", "-q", "--allow-empty", "-m", "x"]);
    g(&c, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    g(&c, &["reset", "-q", "--hard", main_head.trim()]);
    let v = handoff::to_cloud_checks(&c, &any);
    assert_eq!(v[3].state, CheckState::Fail, "{v:?}");
    assert_eq!(v[3].line, "1 commit on origin not here");
}

#[test]
fn no_repository_or_github_remote_is_unknown_not_a_pass() {
    let t = tempfile::tempdir().unwrap();
    let s = states(t.path());
    assert!(s.iter().all(|(_, st, _)| *st != CheckState::Pass), "{s:?}");
    let c = repo(t.path());
    g(
        &c,
        &["remote", "set-url", "origin", "https://example.invalid/x/y"],
    );
    assert_eq!(states(&c)[0].1, CheckState::Unknown);
}

/// Every file under `dir` (`.git` included): path -> (len, mtime, content hash).
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, (u64, std::time::SystemTime, u64)> {
    use std::hash::{Hash, Hasher};
    let mut out = BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p);
            } else {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                std::fs::read(&p).unwrap_or_default().hash(&mut h);
                out.insert(p, (m.len(), m.modified().unwrap(), h.finish()));
            }
        }
    }
    out
}

/// H14: the checks and the route preview change no file in the repository or its `.git`.
#[test]
fn reads_change_nothing_in_the_repository() {
    let t = tempfile::tempdir().unwrap();
    let c = repo(t.path());
    std::fs::write(c.join("a"), "dirty").unwrap();
    // Let a racy index entry exist: a plain `git status` would rewrite the index.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let before = snapshot(&c);
    let _ = handoff::to_cloud_checks(&c, &any);
    let _ = local_route(&c, "main");
    let _ = handoff::read_facts(&c);
    assert_eq!(before, snapshot(&c));
}

/// Neil runs no `git push`, `commit`, `stash` or `fetch` in a handoff path.
#[test]
fn shape_list_has_no_write() {
    for s in READ_SHAPES {
        for bad in [
            "push", "commit", "stash", "fetch", "reset", "switch", "worktree",
        ] {
            assert!(!s.contains(&bad), "{s:?}");
        }
        assert!(
            ["symbolic-ref", "config", "status", "rev-parse", "rev-list"].contains(&s[0]),
            "{s:?}"
        );
    }
    let src = include_str!("../src/handoff.rs");
    let body = src.split("#[cfg(test)]").next().unwrap();
    for bad in [
        "\"push\"",
        "\"commit\"",
        "\"stash\"",
        "\"fetch\"",
        "git_run(",
        "::on_branch(",
    ] {
        assert!(!body.contains(bad), "handoff.rs mentions {bad}");
    }
}

#[test]
fn brief_is_assembled_without_a_model_and_masks_secrets() {
    let b = handoff::brief(&BriefInput {
        title: "Fix login".into(),
        repo: Some("acme/widgets".into()),
        branch: Some("feat/x".into()),
        last_prompt: Some("use token ghp_0123456789abcdefghijABCDEFGHIJ012345 and retry".into()),
        status: vec!["✓ Tree clean".into()],
    });
    assert!(b.starts_with("Continue the work of the local session \"Fix login\"."));
    assert!(b.contains("Repository: acme/widgets"));
    assert!(b.contains("Branch: feat/x"));
    assert!(b.contains("Last request: use token"));
    assert!(!b.contains("ghp_0123456789"), "{b}");
    assert!(b.contains("- ✓ Tree clean"));
    let empty = handoff::brief(&BriefInput {
        title: "t".into(),
        ..Default::default()
    });
    assert!(!empty.contains("Last request"));
}

#[test]
fn last_prompt_takes_the_newest_real_prompt() {
    let jsonl = [
        r#"{"type":"user","message":{"content":"first ask"}}"#,
        r#"{"type":"assistant","message":{"content":"ok"}}"#,
        r#"{"type":"user","message":{"content":[{"type":"text","text":"second ask"}]}}"#,
        r#"{"type":"user","isMeta":true,"message":{"content":"meta"}}"#,
        r#"{"type":"user","message":{"content":"<command-name>/x</command-name>"}}"#,
        r#"{"type":"user","message":{"content":[{"type":"tool_result","content":"r"}]}}"#,
        "not json",
    ]
    .join("\n");
    assert_eq!(
        handoff::last_prompt(jsonl.as_bytes()).as_deref(),
        Some("second ask")
    );
    assert_eq!(handoff::last_prompt(&b""[..]), None);
}

#[test]
fn ask_push_is_a_request_to_the_session() {
    assert!(ASK_PUSH.contains("push the branch") && ASK_PUSH.contains("Do not force-push"));
}

fn cfg_with(root: &Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

#[tokio::test]
async fn to_cloud_starts_a_linked_cloud_session_only_when_pushed() {
    let t = tempfile::tempdir().unwrap();
    let c = repo(t.path());
    let h = harness(cfg_with(t.path()), vec![]);
    let local =
        h.o.spawn(SpawnRequest {
            task: "fix it".into(),
            title: Some("Fix login".into()),
            location: Some(Location::Local),
            dir: Some(c.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    // Dirty: refused, nothing started, no link.
    std::fs::write(c.join("b"), "x").unwrap();
    let e =
        h.o.handoff_to_cloud(&local, "brief", Box::new(any))
            .await
            .unwrap_err();
    assert!(e.to_string().contains("not committed"), "{e}");
    assert!(h.o.handoff_links().is_empty());
    std::fs::remove_file(c.join("b")).unwrap();

    let new =
        h.o.handoff_to_cloud(&local, "Continue on feat/x", Box::new(any))
            .await
            .unwrap();
    let row = h.db.get_session(&new).unwrap();
    assert_eq!(row.location, "cloud");
    assert_eq!(row.title, "Fix login (cloud)");
    assert_eq!(row.repo.as_deref(), Some("acme/widgets"));
    let links = h.o.handoff_links();
    assert_eq!(links.len(), 1);
    assert_eq!((&links[0].local, &links[0].cloud), (&local, &new));
    // A cloud session does not hand off to the cloud again.
    assert!(
        h.o.handoff_to_cloud(&new, "x", Box::new(any))
            .await
            .is_err()
    );
}

#[test]
fn local_route_prefers_the_folder_and_names_the_worktree_reason() {
    let t = tempfile::tempdir().unwrap();
    let c = repo(t.path());
    assert!(matches!(local_route(&c, "main"), LocalRoute::Here { .. }));
    std::fs::write(c.join("a"), "dirty").unwrap();
    assert_eq!(
        local_route(&c, "main").why(),
        "this folder has changes, a separate worktree is used"
    );
}
