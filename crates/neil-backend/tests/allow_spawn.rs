#![cfg(unix)]
//! Accepted allow rules reach a new local claude through the per-session settings file in
//! Neil's data dir only (improve PLAN 12.3): nothing in the repository, nothing in
//! `~/.claude`, nothing in argv but the file's path.
use neil_backend::*;
use neil_core::{
    Location, PermissionMode,
    ids::{EnvId, SessionId},
};
use serde_json::json;
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

fn spec(bin: &str, cwd: &Path, data: &Path, allow: &[&str]) -> SpawnSpec {
    SpawnSpec {
        session_id: SessionId::new(),
        env: "default".parse::<EnvId>().unwrap(),
        cloud_env_id: String::new(),
        prompt: String::new(),
        cwd: Some(cwd.to_path_buf()),
        size: PtySize {
            rows: 24,
            cols: 200,
        },
        agent_bin: bin.into(),
        agent: neil_core::Agent::Claude,
        profile: "default".into(),
        profile_env: vec![],
        extra: LaunchExtras {
            hooks: Some(HookLayer {
                dir: data.join("hooks"),
                exe: PathBuf::from("/opt/demo/neil"),
                sock: data.join("hooks/sock"),
                nonce: "00112233445566778899aabbccddeeff".to_string().into(),
            }),
            allow: allow.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        },
        location: Location::Local,
        permission_mode: PermissionMode::Default,
        granted_env: vec![],
    }
}

/// A fake claude that prints its argv and the settings file it was given.
fn script(dir: &Path) -> String {
    let bin = dir.join("fake-claude");
    std::fs::write(
        &bin,
        "#!/bin/bash\necho \"ARGS[$*]\"\nf=\nwhile [ $# -gt 0 ]; do [ \"$1\" = --settings ] && f=$2; shift; done\necho \"SET[$(cat \"$f\")]\"\nsleep 0.3\necho DONE\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    bin.to_str().unwrap().to_string()
}

async fn until(s: &mut SpawnedSession, needle: &str) -> String {
    let mut acc = String::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while !acc.contains(needle) {
            match s.output.recv().await {
                Some(x) => acc.push_str(&String::from_utf8_lossy(&x)),
                None => break,
            }
        }
    })
    .await;
    acc
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

#[tokio::test]
async fn rules_land_in_the_data_dir_settings_file_only() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    let data = d.path().join("data");
    let bin_dir = d.path().join("bin");
    for x in [&repo, &data, &bin_dir] {
        std::fs::create_dir(x).unwrap();
    }
    let home_claude = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".claude"));
    let before = home_claude.as_deref().and_then(mtime);
    let sp = spec(
        &script(&bin_dir),
        &repo,
        &data,
        &["Bash(git status)", "Bash(ls -la)"],
    );
    let file = data.join("hooks").join(format!("{}.json", sp.session_id));
    let mut s = LocalClaudeBackend::new().spawn(sp).await.unwrap();
    let out = until(&mut s, "DONE").await;
    assert!(
        out.contains(&format!(
            "ARGS[--permission-mode default --settings {}]",
            file.display()
        )),
        "{out}"
    );
    assert!(!out.contains("Bash(git status)]"), "no rule in argv: {out}");
    let set = out.split("SET[").nth(1).unwrap();
    let set: String = set.chars().filter(|c| !c.is_control()).collect();
    let v: serde_json::Value = serde_json::from_str(&set[..set.rfind("}]").unwrap() + 1]).unwrap();
    assert_eq!(
        v["permissions"]["allow"],
        json!(["Bash(git status)", "Bash(ls -la)"])
    );
    assert_eq!(
        std::fs::read_dir(&repo).unwrap().count(),
        0,
        "nothing written to the repository"
    );
    assert_eq!(
        home_claude.as_deref().and_then(mtime),
        before,
        "~/.claude untouched"
    );
}

#[test]
fn user_allow_entries_are_kept_first_without_duplicates() {
    let mut v =
        json!({"permissions": {"allow": ["Read(src)", "Bash(ls -la)"], "deny": ["Bash(rm)"]}});
    add_allow(&mut v, &["Bash(ls -la)".into(), "Bash(git diff)".into()]).unwrap();
    assert_eq!(
        v["permissions"]["allow"],
        json!(["Read(src)", "Bash(ls -la)", "Bash(git diff)"])
    );
    assert_eq!(v["permissions"]["deny"], json!(["Bash(rm)"]));
    let mut odd = json!({"permissions": {"allow": "x"}});
    assert!(add_allow(&mut odd, &["Bash(ls)".into()]).is_none());
    let mut none = json!({});
    add_allow(&mut none, &[]).unwrap();
    assert_eq!(none, json!({}), "no rules, no permissions key");
}
