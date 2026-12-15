#![cfg(unix)]
//! The hook layer of a local `claude` (improve PLAN 3.2): a 0600 settings file in the data
//! dir with async hooks, merged with the user's inline `--settings`, skipped when theirs is
//! a file. The nonce travels in the child's environment only.
use neil_backend::*;
use neil_core::{
    Location, PermissionMode,
    ids::{EnvId, SessionId},
};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

const NONCE: &str = "00112233445566778899aabbccddeeff";

fn layer(data: &Path) -> HookLayer {
    HookLayer {
        dir: data.join("hooks"),
        exe: PathBuf::from("/opt/demo app/neil"),
        sock: data.join("hooks/sock"),
        nonce: NONCE.to_string().into(),
    }
}

fn spec(bin: &str, cwd: &Path, data: &Path, args: &[&str]) -> SpawnSpec {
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
            args: args.iter().map(|s| s.to_string()).collect(),
            hooks: Some(layer(data)),
            ..Default::default()
        },
        location: Location::Local,
        permission_mode: PermissionMode::Default,
        granted_env: vec![],
    }
}

fn script(dir: &Path) -> String {
    let bin = dir.join("fake-claude");
    std::fs::write(
        &bin,
        "#!/bin/bash\necho \"ARGS[$*]\"\necho \"NONCE[${NEIL_HOOK_NONCE:+set}] SOCK[$NEIL_HOOK_SOCK]\"\nsleep 0.3\necho DONE\n",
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

/// Every file under `root`, relative.
fn files(root: &Path) -> Vec<String> {
    fn walk(d: &Path, root: &Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, root, out);
            } else {
                out.push(p.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }
    let mut out = vec![];
    walk(root, root, &mut out);
    out.sort();
    out
}

#[test]
fn wake_hooks_are_async_and_grant_hooks_mcp_only() {
    let v = hook_settings(Path::new("/opt/demo app/it's/neil"));
    let h = v["hooks"].as_object().unwrap();
    let mut names: Vec<_> = h.keys().map(String::as_str).collect();
    names.sort();
    assert_eq!(
        names,
        [
            "Notification",
            "PermissionRequest",
            "PreToolUse",
            "Stop",
            "UserPromptSubmit"
        ]
    );
    // Session grants: synchronous, MCP tools only, one helper, never a broader matcher.
    for name in ["PreToolUse", "PermissionRequest"] {
        let e = &h[name];
        assert_eq!(e.as_array().unwrap().len(), 1);
        assert_eq!(e[0]["matcher"], "mcp__.*", "{name}: MCP tools only");
        let hook = &e[0]["hooks"][0];
        assert_eq!(hook["command"], "'/opt/demo app/it'\\''s/neil' hook-grant");
        assert_eq!(hook["async"], serde_json::Value::Null);
        assert_eq!(hook["timeout"], 2);
    }
    for (name, ev) in [
        ("Stop", "stop"),
        ("Notification", "permission"),
        ("UserPromptSubmit", "prompt"),
    ] {
        let hook = &h[name][0]["hooks"][0];
        assert_eq!(hook["type"], "command");
        assert_eq!(hook["async"], true, "{name} may never block claude");
        assert_eq!(
            hook["command"],
            format!("'/opt/demo app/it'\\''s/neil' hook-event {ev}")
        );
    }
    assert_eq!(h["Notification"][0]["matcher"], "permission_prompt");
}

#[test]
fn user_hooks_are_kept() {
    let user = r#"{"model":"demo","hooks":{"Stop":[{"hooks":[{"type":"command","command":"say done"}]}],"PreToolUse":[{"matcher":"Bash","hooks":[]}]}}"#;
    let args: Vec<String> = ["--model", "x", "--settings", user, "--verbose"]
        .map(String::from)
        .to_vec();
    let file = Path::new("/data/hooks/s.json");
    let (out, v) = layered_settings(&args, file, Path::new("/n")).unwrap();
    assert_eq!(
        out,
        [
            "--model",
            "x",
            "--settings",
            "/data/hooks/s.json",
            "--verbose"
        ]
    );
    assert_eq!(v["model"], "demo");
    let stop = v["hooks"]["Stop"].as_array().unwrap();
    assert_eq!(stop.len(), 2);
    assert_eq!(stop[0]["hooks"][0]["command"], "say done", "theirs first");
    assert_eq!(stop[1]["hooks"][0]["command"], "'/n' hook-event stop");
    assert_eq!(
        v["hooks"]["PreToolUse"][0]["matcher"], "Bash",
        "theirs first"
    );
    assert_eq!(v["hooks"]["PreToolUse"][1]["matcher"], "mcp__.*");
    assert!(v["hooks"]["Notification"].is_array());
    // No `--settings` of theirs: ours is added.
    let (out, v) = layered_settings(&["--verbose".to_string()], file, Path::new("/n")).unwrap();
    assert_eq!(out, ["--verbose", "--settings", "/data/hooks/s.json"]);
    assert_eq!(v, hook_settings(Path::new("/n")));
}

#[test]
fn unmergeable_user_settings_skip_the_layer() {
    let file = Path::new("/data/hooks/s.json");
    for args in [
        vec!["--settings", "/home/demo/settings.json"],
        vec!["--settings=/home/demo/settings.json"],
        vec!["--settings", "[1]"],
        vec!["--settings", r#"{"hooks":[]}"#],
        vec!["--settings", r#"{"hooks":{"Stop":"x"}}"#],
        vec!["--settings"],
        vec!["--settings", "{}", "--settings", "{}"],
    ] {
        let args: Vec<String> = args.into_iter().map(String::from).collect();
        assert!(
            layered_settings(&args, file, Path::new("/n")).is_none(),
            "{args:?}"
        );
    }
}

#[tokio::test]
async fn file_path_settings_mean_no_hook_and_the_spawn_is_unchanged() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let theirs = d.path().join("their-settings.json");
    std::fs::write(&theirs, "{}").unwrap();
    let sp = spec(
        &script(d.path()),
        d.path(),
        &data,
        &["--settings", theirs.to_str().unwrap()],
    );
    let mut s = LocalClaudeBackend::new().spawn(sp).await.unwrap();
    let out = until(&mut s, "DONE").await;
    assert!(
        out.contains(&format!(
            "ARGS[--permission-mode default --settings {}]",
            theirs.display()
        )),
        "{out}"
    );
    assert!(out.contains("NONCE[] SOCK[]"), "{out}");
    assert_eq!(files(&data), Vec::<String>::new(), "nothing written");
}

#[tokio::test]
async fn no_nonce_in_argv_and_nothing_written_outside_the_data_dir() {
    let d = tempfile::tempdir().unwrap();
    let (data, work) = (d.path().join("data"), d.path().join("work"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&work).unwrap();
    let bin = script(d.path());
    let before = files(d.path());
    let sp = spec(&bin, &work, &data, &["--settings", r#"{"model":"demo"}"#]);
    let id = sp.session_id.clone();
    let file = settings_path(&data.join("hooks"), &id);
    let mut s = LocalClaudeBackend::new().spawn(sp).await.unwrap();
    let out = until(&mut s, "DONE").await;
    assert!(
        out.contains(&format!(
            "ARGS[--permission-mode default --settings {}]",
            file.display()
        )),
        "{out}"
    );
    assert!(
        !out.split("NONCE[").next().unwrap().contains(NONCE),
        "{out}"
    );
    assert!(
        out.contains(&format!(
            "NONCE[set] SOCK[{}]",
            data.join("hooks/sock").display()
        )),
        "{out}"
    );
    // The file: 0600 in a 0700 directory, the user's keys and our hooks, no nonce.
    let body = std::fs::read_to_string(&file).unwrap();
    assert!(!body.contains(NONCE));
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["model"], "demo");
    assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["async"], true);
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&file), mode(&data.join("hooks"))), (0o600, 0o700));
    // Only that one file is new, and it is in the data dir.
    let new: Vec<String> = files(d.path())
        .into_iter()
        .filter(|f| !before.contains(f))
        .collect();
    assert_eq!(new, [format!("data/hooks/{id}.json")]);
    // Deleted when the session is over.
    remove_hook_settings(&data.join("hooks"), &id);
    assert_eq!(files(&data), Vec::<String>::new());
}

#[tokio::test]
async fn a_failed_spawn_leaves_no_settings_file_and_an_unwritable_dir_no_layer() {
    let d = tempfile::tempdir().unwrap();
    let data = d.path().join("data");
    std::fs::create_dir(&data).unwrap();
    let sp = spec("/nonexistent/claude", d.path(), &data, &[]);
    assert!(LocalClaudeBackend::new().spawn(sp).await.is_err());
    assert_eq!(files(&data), Vec::<String>::new());
    // The hooks dir cannot be made (a file is in the way): the session starts without hooks.
    std::fs::write(data.join("hooks"), "").unwrap();
    let sp = spec(&script(d.path()), d.path(), &data, &[]);
    let mut s = LocalClaudeBackend::new().spawn(sp).await.unwrap();
    let out = until(&mut s, "DONE").await;
    assert!(out.contains("ARGS[--permission-mode default]"), "{out}");
    assert!(out.contains("NONCE[] SOCK[]"), "{out}");
}
