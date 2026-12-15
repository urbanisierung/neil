#![cfg(unix)]
//! The project CLI contract the magic palette plugin relies on (docs/PROJECTS.md, C1-C5):
//! tree-ordered `list --json`, `new --parent`, `move` (loop refused, missing id exit 3) and
//! `dirs --json` (recent, repo checkouts, work dirs).
use assert_cmd::Command;
use serde_json::Value;
use std::path::Path;

fn neil(home: &Path, args: &[&str]) -> (i32, String, String) {
    let cfg = home.join("neil.toml");
    let o = Command::cargo_bin("neil")
        .unwrap()
        .arg("--config")
        .arg(&cfg)
        .args(args)
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("XDG_DATA_HOME")
        .env_remove("NEIL_CONFIG")
        .env_remove("NEIL_PROFILE")
        .env_remove("NEIL_INSTANCE")
        .env("NEIL_NO_UPDATE_CHECK", "1")
        .output()
        .unwrap();
    (
        o.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&o.stdout).into_owned(),
        String::from_utf8_lossy(&o.stderr).into_owned(),
    )
}

fn setup() -> tempfile::TempDir {
    let d = tempfile::tempdir().unwrap();
    let work = d.path().join("src");
    std::fs::create_dir_all(&work).unwrap();
    std::fs::write(
        d.path().join("neil.toml"),
        format!(
            "[global]\ndefault_profile = \"work\"\n\n[profiles.work]\nwork_dirs = [\"{}\"]\n",
            work.display()
        ),
    )
    .unwrap();
    d
}

fn new(home: &Path, args: &[&str]) -> i64 {
    let mut a = vec!["project", "new"];
    a.extend_from_slice(args);
    let (code, out, err) = neil(home, &a);
    assert_eq!(code, 0, "{err}");
    out.trim().parse().unwrap()
}

fn list(home: &Path) -> Vec<Value> {
    let (code, out, err) = neil(home, &["project", "list", "--json"]);
    assert_eq!(code, 0, "{err}");
    serde_json::from_str::<Value>(&out)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn list_is_a_tree_with_depth_path_and_counts() {
    let d = setup();
    let h = d.path();
    let billing = new(h, &["Billing", "--repo", "acme/*"]);
    let ops = new(h, &["Ops"]);
    let api = new(
        h,
        &["api", "--parent", &billing.to_string(), "--account", "work"],
    );
    let v1 = new(h, &["v1", "--parent", &api.to_string()]);
    let l = list(h);
    let ids: Vec<i64> = l.iter().map(|p| p["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [billing, api, v1, ops], "parents before children");
    let api_j = &l[1];
    assert_eq!(api_j["parent_id"], billing);
    assert_eq!(api_j["depth"], 1);
    assert_eq!(api_j["path"], "Billing / api");
    assert_eq!(api_j["account"], "work");
    assert_eq!(api_j["children"], 1);
    assert_eq!(api_j["activities"], 0);
    assert_eq!(api_j["archived"], false);
    assert_eq!(l[2]["path"], "Billing / api / v1");
    assert_eq!(l[0]["repos"], serde_json::json!(["acme/*"]));
    assert_eq!(l[0]["parent_id"], Value::Null);
    for k in ["id", "name", "note", "account", "repos", "archived"] {
        assert!(l[3].get(k).is_some(), "old key {k} kept");
    }
}

#[test]
fn new_under_a_missing_parent_fails() {
    let d = setup();
    let (code, _, err) = neil(d.path(), &["project", "new", "x", "--parent", "99"]);
    assert_eq!(code, 1);
    assert!(
        err.trim_end().lines().last().unwrap().contains("parent"),
        "{err}"
    );
    assert!(list(d.path()).is_empty(), "nothing created");
}

#[test]
fn move_refuses_a_loop_and_says_3_for_a_missing_project() {
    let d = setup();
    let h = d.path();
    let a = new(h, &["a"]);
    let b = new(h, &["b", "--parent", &a.to_string()]);
    let (code, _, err) = neil(h, &["project", "move", &a.to_string(), &b.to_string()]);
    assert_eq!(code, 1, "loop: {err}");
    let (code, _, _) = neil(h, &["project", "move", "999"]);
    assert_eq!(code, 3);
    let (code, _, err) = neil(h, &["project", "move", &b.to_string()]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(list(h)[1]["depth"], 0, "b is top level now");
    let (code, _, err) = neil(h, &["project", "move", &b.to_string(), &a.to_string()]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(list(h)[1]["parent_id"], a);
}

fn git_checkout(dir: &Path, url: &str) {
    std::fs::create_dir_all(dir.join(".git")).unwrap();
    std::fs::write(
        dir.join(".git/config"),
        format!("[core]\n\tbare = false\n[remote \"origin\"]\n\turl = {url}\n"),
    )
    .unwrap();
}

#[test]
fn dirs_lists_matching_checkouts_then_the_work_dir() {
    let d = setup();
    let h = d.path();
    let src = h.join("src").canonicalize().unwrap();
    git_checkout(&src.join("acme/api"), "git@github.com:acme/api.git");
    git_checkout(&src.join("web"), "https://github.com/acme/web");
    git_checkout(&src.join("other/x"), "https://github.com/other/x.git");
    let p = new(h, &["Billing", "--repo", "acme/api", "--repo", "acme/web"]);
    let (code, out, err) = neil(h, &["project", "dirs", &p.to_string(), "--json"]);
    assert_eq!(code, 0, "{err}");
    let v: Vec<Value> = serde_json::from_str(&out).unwrap();
    let got: Vec<(String, String, String)> = v
        .iter()
        .map(|x| {
            (
                x["path"].as_str().unwrap().to_string(),
                x["label"].as_str().unwrap().to_string(),
                x["source"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    let s = |p: &Path| p.display().to_string();
    assert_eq!(
        got,
        [
            (s(&src.join("acme/api")), "acme/api".into(), "repo".into()),
            (s(&src.join("web")), "acme/web".into(), "repo".into()),
            (s(&src), "~/src".into(), "work_dir".into()),
        ]
    );
    let (code, _, _) = neil(h, &["project", "dirs", "999", "--json"]);
    assert_eq!(code, 1);
}
