#![cfg(unix)]
use assert_cmd::Command;
use neil_core::capabilities::ALL;
use std::collections::BTreeSet;

fn neil(home: &std::path::Path, args: &[&str]) -> std::process::Output {
    Command::cargo_bin("neil")
        .unwrap()
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .env("PATH", home.join("fakebin"))
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .write_stdin("")
        .output()
        .unwrap()
}

/// Names under `Commands:` of `neil <path> --help`.
fn subcommands(home: &std::path::Path, path: &[&str]) -> Vec<String> {
    let mut args = path.to_vec();
    args.push("--help");
    let out = neil(home, &args);
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut v = vec![];
    let mut on = false;
    for l in text.lines() {
        if l.starts_with("Commands:") {
            on = true;
        } else if on {
            if l.trim().is_empty() {
                break;
            }
            let Some(name) = l.split_whitespace().next() else {
                continue;
            };
            if name != "help" {
                v.push(name.to_string());
            }
        }
    }
    v
}

fn all_paths(home: &std::path::Path, prefix: &mut Vec<String>, out: &mut Vec<String>) {
    let refs: Vec<&str> = prefix.iter().map(String::as_str).collect();
    for s in subcommands(home, &refs) {
        prefix.push(s);
        out.push(prefix.join(" "));
        all_paths(home, prefix, out);
        prefix.pop();
    }
}

#[test]
fn every_command_is_in_a_capability() {
    let home = tempfile::tempdir().unwrap();
    let mut paths = vec![];
    all_paths(home.path(), &mut vec![], &mut paths);
    assert!(paths.iter().any(|p| p == "config explain"), "{paths:?}");
    assert!(paths.iter().any(|p| p == "wf schedule ls"), "{paths:?}");
    let listed: BTreeSet<&str> = ALL
        .iter()
        .flat_map(|c| c.commands.iter().copied())
        .collect();
    for p in &paths {
        let covered = listed
            .iter()
            .any(|c| p == c || p.starts_with(&format!("{c} ")));
        assert!(
            covered,
            "command `neil {p}` belongs to no capability: list it in `commands` in neil_core::capabilities::ALL"
        );
    }
}

#[test]
fn json_lists_every_capability() {
    let home = tempfile::tempdir().unwrap();
    let out = neil(home.path(), &["capabilities", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let ids: BTreeSet<&str> = v["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), ALL.len());
    assert!(ids.contains("sessions.local"));
    let first = &v["capabilities"][0];
    assert!(first["status"]["state"].is_string());
    assert!(first["title"].is_string() && first["docs"].is_string());
}

#[test]
fn text_is_grouped_with_status_and_docs() {
    let home = tempfile::tempdir().unwrap();
    let out = neil(home.path(), &["capabilities"]);
    assert!(out.status.success());
    let t = String::from_utf8_lossy(&out.stdout);
    assert!(t.contains("Sessions\n"), "{t}");
    assert!(t.contains("Local sessions - "), "{t}");
    assert!(t.contains("docs/LOCAL.md"), "{t}");
}
