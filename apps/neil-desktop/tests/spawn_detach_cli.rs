#![cfg(unix)]
//! `neil spawn --local --detach` (C6): validates, leaves a request file in the data dir and
//! returns at once; nothing runs claude. No Neil runs here, so `running` is false.
use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

fn neil(home: &Path, args: &[&str]) -> (i32, String, String) {
    let o = Command::cargo_bin("neil")
        .unwrap()
        .arg("--config")
        .arg(home.join("neil.toml"))
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .env_remove("NEIL_INSTANCE")
        .env("NEIL_NO_UPDATE_CHECK", "1")
        .env("PATH", "/nonexistent")
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn inbox(home: &Path) -> Vec<Value> {
    let dir = home.join(".local/share/neil/spawn-requests");
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| serde_json::from_slice(&std::fs::read(e.path()).unwrap()).unwrap())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn detach_queues_a_request_and_returns_at_once() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let work = h.join("src");
    std::fs::create_dir_all(work.join("api")).unwrap();
    std::fs::write(
        h.join("neil.toml"),
        format!(
            "[global]\ndefault_profile = \"work\"\n\n[profiles.work]\nwork_dirs = [\"{}\"]\n",
            work.display()
        ),
    )
    .unwrap();
    let (code, out, err) = neil(h, &["project", "new", "Billing"]);
    assert_eq!(code, 0, "{err}");
    let p = out.trim().to_string();
    let api = work.join("api");
    let args = |dir: &str, project: &str| {
        vec![
            "spawn",
            "--local",
            "--detach",
            "--json",
            "--project",
            project,
            "--dir",
            dir,
            "--task",
            "add invoices",
        ]
        .into_iter()
        .map(String::from)
        .collect::<Vec<_>>()
    };
    let run = |a: Vec<String>| neil(h, &a.iter().map(String::as_str).collect::<Vec<_>>());

    let t = std::time::Instant::now();
    let (code, out, err) = run(args(api.to_str().unwrap(), &p));
    assert!(
        t.elapsed() < std::time::Duration::from_secs(1),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(code, 0, "{err}");
    let v: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["queued"], true);
    assert_eq!(v["running"], false);
    assert_eq!(v["instance"], "main");
    let req = inbox(h);
    assert_eq!(req.len(), 1);
    assert_eq!(req[0]["v"], 1);
    assert_eq!(req[0]["project"].to_string(), p);
    assert_eq!(req[0]["task"], "add invoices");
    assert_eq!(
        req[0]["dir"],
        api.canonicalize().unwrap().display().to_string()
    );
    assert!(
        v["request"]
            .as_str()
            .unwrap()
            .starts_with(&req[0]["created"].to_string())
    );

    // Outside work_dirs, a missing folder, a missing project: exit 1, nothing queued.
    for (dir, project) in [
        (h.to_str().unwrap().to_string(), p.clone()),
        (work.join("nope").display().to_string(), p.clone()),
        (api.display().to_string(), "999".into()),
    ] {
        let (code, _, err) = run(args(&dir, &project));
        assert_eq!(code, 1, "{dir} {project}: {err}");
    }
    assert_eq!(inbox(h).len(), 1);

    // --detach needs --local.
    let (code, _, _) = neil(
        h,
        &[
            "spawn",
            "--detach",
            "--project",
            &p,
            "--dir",
            "/",
            "--task",
            "x",
        ],
    );
    assert_eq!(code, 2);
}
