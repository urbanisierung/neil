mod common;
use common::*;
use neil_core::config::{Config, load_str};
use neil_orchestrator::SpawnRequest;

const PROMPT: &[u8] = b"Do you want to proceed? (y/n) ";

fn two_profiles() -> Config {
    let src = format!(
        "{}\n{}",
        include_str!("../../../examples/neil.toml")
            .replace(
                "default_environment = \"default\"",
                "default_environment = \"default\"\ndefault_profile = \"work\""
            )
            // The mock remote bridge is named "slack" (the bridge trait is generic).
            .replace("notify = [\"os\"]", "notify = [\"slack\", \"os\"]"),
        r#"
[[environments]]
id = "oss"
cloud_env_id = "env_oss"

[profiles.work]
claude_config_dir = "/cfg/work"
environments = ["default"]
repos = ["acme/api"]
work_dirs = ["/srv/acme"]
notify = ["os"]

[profiles.personal]
claude_config_dir = "/cfg/personal"
home = "/home/personal"
claude_bin = "/opt/claude-personal"
default_environment = "oss"
"#
    );
    load_str(&src).unwrap()
}

fn get<'a>(env: &'a [(String, String)], k: &str) -> Vec<&'a str> {
    env.iter()
        .filter(|(a, _)| a == k)
        .map(|(_, v)| v.as_str())
        .collect()
}

#[tokio::test]
async fn each_session_runs_with_its_own_profile_env() {
    let h = harness(two_profiles(), vec![b"x".to_vec()]);
    assert_eq!(h.o.active_profile(), "work");
    let w = h.o.spawn(req("a")).await.unwrap();
    h.o.set_active_profile("personal").unwrap();
    let p = h.o.spawn(req("b")).await.unwrap();
    let specs = h.fake.spawned();
    let ws = specs.iter().find(|s| s.session_id == w).unwrap();
    let ps = specs.iter().find(|s| s.session_id == p).unwrap();
    assert_eq!(ws.profile, "work");
    assert_eq!(get(&ws.profile_env, "CLAUDE_CONFIG_DIR"), vec!["/cfg/work"]);
    assert!(get(&ws.profile_env, "HOME").is_empty());
    assert_eq!(ws.cwd.as_deref(), Some(std::path::Path::new("/srv/acme")));
    assert_eq!(ws.cloud_env_id, "env_xxx");
    assert_eq!(ws.agent_bin, "claude");
    assert_eq!(ps.profile, "personal");
    assert_eq!(
        get(&ps.profile_env, "CLAUDE_CONFIG_DIR"),
        vec!["/cfg/personal"]
    );
    assert_eq!(get(&ps.profile_env, "HOME"), vec!["/home/personal"]);
    assert_eq!(ps.cloud_env_id, "env_oss");
    assert_eq!(ps.agent_bin, "/opt/claude-personal");
    assert_eq!(h.db.get_session(&w).unwrap().profile, "work");
    assert_eq!(h.db.get_session(&p).unwrap().profile, "personal");
}

#[tokio::test]
async fn child_inherits_parent_profile_and_cannot_switch() {
    let h = harness(two_profiles(), vec![b"x".to_vec()]);
    let parent = h.o.spawn(req("p")).await.unwrap(); // work
    h.o.set_active_profile("personal").unwrap();
    let child =
        h.o.spawn(SpawnRequest {
            parent: Some(parent.clone()),
            ..req("c")
        })
        .await
        .unwrap();
    assert_eq!(h.db.get_session(&child).unwrap().profile, "work");
    let spec = h
        .fake
        .spawned()
        .into_iter()
        .find(|s| s.session_id == child)
        .unwrap();
    assert_eq!(
        get(&spec.profile_env, "CLAUDE_CONFIG_DIR"),
        vec!["/cfg/work"]
    );
    let err =
        h.o.spawn(SpawnRequest {
            parent: Some(parent),
            profile: Some("personal".into()),
            ..req("c2")
        })
        .await;
    assert!(err.is_err());
}

#[tokio::test]
async fn profile_allowlists_refuse_other_envs_and_repos() {
    let h = harness(two_profiles(), vec![b"x".to_vec()]);
    let n = h.fake.spawned().len();
    assert!(
        h.o.spawn(SpawnRequest {
            env: Some("oss".parse().unwrap()),
            ..req("x")
        })
        .await
        .is_err()
    );
    assert!(
        h.o.spawn(SpawnRequest {
            repo: Some("evil/repo".parse().unwrap()),
            ..req("x")
        })
        .await
        .is_err()
    );
    assert!(
        h.o.spawn(SpawnRequest {
            profile: Some("nope".into()),
            ..req("x")
        })
        .await
        .is_err()
    );
    assert_eq!(h.fake.spawned().len(), n, "nothing spawned on refusal");
    assert!(h.o.set_active_profile("nope").is_err());
    assert_eq!(h.o.active_profile(), "work");
    // explicit profile wins over the active one (a cloud repo session needs a checkout)
    h.o.set_checkout_finder(std::sync::Arc::new(|_, _, home| {
        home.map(std::path::Path::to_path_buf)
    }));
    let id =
        h.o.spawn(SpawnRequest {
            profile: Some("personal".into()),
            repo: Some("evil/repo".parse().unwrap()),
            ..req("x")
        })
        .await
        .unwrap();
    assert_eq!(h.db.get_session(&id).unwrap().profile, "personal");
}

#[tokio::test]
async fn notifications_only_over_the_profiles_bridges() {
    let h = harness(two_profiles(), vec![PROMPT.to_vec()]);
    let _w = h.o.spawn(req("a")).await.unwrap(); // work: notify = ["os"]
    h.o.tick().await;
    assert_eq!(h.bridge.sent().len(), 0, "slack not allowed for work");
    assert_eq!(h.os.sent().len(), 1);
    h.o.set_active_profile("personal").unwrap();
    let _p = h.o.spawn(req("b")).await.unwrap(); // personal: all bridges
    h.o.tick().await;
    assert_eq!(h.bridge.sent().len(), 1);
}

#[tokio::test]
async fn cloud_session_id_read_from_screen_once() {
    let h = harness(
        cfg(),
        vec![b"Session started: https://claude.ai/code/session_01AbCdEfGh\r\n".to_vec()],
    );
    let id = h.o.spawn(req("a")).await.unwrap();
    // at the end of a line it may still be printing: kept after two identical reads
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&id).unwrap().cloud_session_id.as_deref(),
        Some("session_01AbCdEfGh")
    );
    h.fake
        .push_output(
            &id,
            b"\x1b[2J\x1b[Hhttps://claude.ai/code/session_ZZZZZZZZZZ\r\n",
        )
        .unwrap();
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&id).unwrap().cloud_session_id.as_deref(),
        Some("session_01AbCdEfGh"),
        "first id wins"
    );
}

#[tokio::test]
async fn claude_ai_id_in_the_task_prompt_is_not_captured() {
    // Claude Code echoes the prompt; that link is not this session's own.
    let h = harness(
        cfg(),
        vec![b"> continue https://claude.ai/code/session_aaaaaaaa\r\nSession: https://claude.ai/code/session_bbbbbbbb\r\n".to_vec()],
    );
    let id =
        h.o.spawn(req("continue https://claude.ai/code/session_aaaaaaaa"))
            .await
            .unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&id).unwrap().cloud_session_id.as_deref(),
        Some("session_bbbbbbbb")
    );
}

#[tokio::test]
async fn claude_ai_id_followed_by_text_is_read_at_once() {
    let h = harness(
        cfg(),
        vec![b"Session https://claude.ai/code/session_01AbCdEfGh (open)\r\n".to_vec()],
    );
    let id = h.o.spawn(req("a")).await.unwrap();
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&id).unwrap().cloud_session_id.as_deref(),
        Some("session_01AbCdEfGh")
    );
}

#[tokio::test]
async fn claude_ai_id_cut_at_the_right_margin_is_not_kept() {
    // claude wraps lines itself: the id fills the row to the last column and goes on below
    let line = format!(
        "{}https://claude.ai/code/session_01AbCdEf",
        " ".repeat(120 - "https://claude.ai/code/session_01AbCdEf".len())
    );
    assert_eq!(line.len(), 120);
    let h = harness(cfg(), vec![format!("{line}\r\nGh12\r\n").into_bytes()]);
    let id = h.o.spawn(req("a")).await.unwrap();
    for _ in 0..3 {
        h.o.tick().await;
    }
    assert_eq!(h.db.get_session(&id).unwrap().cloud_session_id, None);
}

#[tokio::test]
async fn claude_ai_id_with_a_dash_is_kept_whole() {
    // claude's ids may hold `-`: the whole id is kept, never the prefix before the `-`
    let h = harness(
        cfg(),
        vec![b"Session https://claude.ai/code/session_01AbCdEfGh-xyz (open)\r\n".to_vec()],
    );
    let id = h.o.spawn(req("a")).await.unwrap();
    h.o.tick().await;
    h.o.tick().await;
    assert_eq!(
        h.db.get_session(&id).unwrap().cloud_session_id.as_deref(),
        Some("session_01AbCdEfGh-xyz")
    );
}
