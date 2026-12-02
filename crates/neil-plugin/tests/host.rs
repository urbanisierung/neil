#![cfg(feature = "runtime")]
use neil_plugin::{
    Registry,
    capability::parse_list,
    host::{Effect, FleetEntry, HostConfig, PluginEvent, PluginHost},
};
use std::{fs, path::Path, sync::Arc, time::Duration};
use tokio::sync::mpsc::Receiver;

const FIXTURE: &[u8] = include_bytes!("fixtures/test-plugin.wasm");

fn manifest(caps: &str) -> String {
    format!(
        r#"
name = "fx"
version = "0.1.0"
api = 1
capabilities = [{caps}]
events = ["ping", "tick"]

[[command]]
id = "count"
title = "Count"
[[command]]
id = "fleet"
title = "Fleet"
[[command]]
id = "write"
title = "Write"
[[command]]
id = "spam"
title = "Spam"
[[command]]
id = "spin"
title = "Spin"
[[command]]
id = "alloc"
title = "Alloc"
[[command]]
id = "trap"
title = "Trap"

[[step]]
kind = "echo"
"#
    )
}

const ALL: &str =
    r#""events", "palette", "notify", "inbox", "read-fleet", "request-write", "workflow-steps""#;

fn setup(dir: &Path, grant: &str, cfg: HostConfig) -> (PluginHost, Receiver<Effect>) {
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.toml"), manifest(ALL)).unwrap();
    fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
    let r = Registry::open(dir.join("plugins"));
    r.install(&src).unwrap();
    r.enable("fx", &parse_list(grant).unwrap()).unwrap();
    let (ok, errs) = r.loadable();
    assert!(errs.is_empty(), "{errs:?}");
    let (h, rx, errs) = PluginHost::start(ok, cfg);
    assert!(errs.is_empty(), "{errs:?}");
    (h, rx)
}

fn next(rx: &mut Receiver<Effect>) -> Effect {
    let t = std::time::Instant::now();
    loop {
        if let Ok(e) = rx.try_recv() {
            return e;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no effect");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn ev(kind: &str) -> Arc<PluginEvent> {
    Arc::new(PluginEvent {
        session_id: "s1".into(),
        kind: kind.into(),
        data_json: "{\"secret\":\"hunter2\"}".into(),
        ts_unix: 1,
    })
}

#[test]
fn events_reach_plugin_and_output_is_redacted() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        redact: Arc::new(|s: &str| s.replace("hunter2", "[redacted]")),
        ..HostConfig::default()
    };
    let (h, mut rx) = setup(t.path(), "events,notify,palette", cfg);
    assert!(h.wants("ping") && !h.wants("other"));
    h.dispatch(ev("tick"));
    h.dispatch(ev("ping"));
    match next(&mut rx) {
        Effect::Notify {
            plugin,
            title,
            body,
        } => {
            assert_eq!(plugin, "fx");
            assert_eq!(title, "pong 2");
            assert!(body.contains("[redacted]") && !body.contains("hunter2"));
        }
        e => panic!("{e:?}"),
    }
    h.run_command("fx", "count", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Notify { body, .. } if body == "2"));
    assert_eq!(h.commands().len(), 7);
}

#[test]
fn ungranted_capabilities_are_denied() {
    let t = tempfile::tempdir().unwrap();
    let (h, mut rx) = setup(t.path(), "palette", HostConfig::default());
    // No `events` grant: nothing is delivered.
    assert!(!h.wants("ping"));
    h.dispatch(ev("ping"));
    for c in ["write", "fleet", "count"] {
        h.run_command("fx", c, None).unwrap();
        match next(&mut rx) {
            Effect::Failed { error, .. } => assert!(error.contains("denied"), "{error}"),
            e => panic!("{c}: {e:?}"),
        }
    }
    assert!(
        h.run_step("echo", "{}").is_err(),
        "workflow-steps not granted"
    );
}

#[test]
fn write_requests_are_only_effects() {
    let t = tempfile::tempdir().unwrap();
    let (h, mut rx) = setup(t.path(), "palette,request-write", HostConfig::default());
    h.run_command("fx", "write", None).unwrap();
    assert_eq!(
        next(&mut rx),
        Effect::WriteRequest {
            plugin: "fx".into(),
            shape: "pr_comment".into(),
            session: "s1".into(),
            args_json: "{}".into()
        }
    );
}

#[test]
fn fleet_snapshot_and_steps() {
    let t = tempfile::tempdir().unwrap();
    let (h, mut rx) = setup(
        t.path(),
        "palette,read-fleet,inbox,workflow-steps",
        HostConfig::default(),
    );
    h.set_fleet(vec![FleetEntry {
        id: "s1".into(),
        title: "t".into(),
        repo: None,
        status: "running".into(),
        state: "working".into(),
        light: "green".into(),
    }]);
    h.run_command("fx", "fleet", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Inbox { body, .. } if body == "1"));
    let r = h
        .run_step("echo", "{\"a\":1}")
        .unwrap()
        .blocking_recv()
        .unwrap();
    assert_eq!(r.unwrap(), "{\"kind\":\"echo\",\"len\":7}");
}

#[test]
fn notify_is_rate_limited() {
    let t = tempfile::tempdir().unwrap();
    let (h, mut rx) = setup(t.path(), "palette,notify", HostConfig::default());
    h.run_command("fx", "spam", None).unwrap();
    for _ in 0..10 {
        assert!(matches!(next(&mut rx), Effect::Notify { .. }));
    }
    assert!(
        matches!(next(&mut rx), Effect::Failed { error, .. } if error.contains("rate-limited"))
    );
}

#[test]
fn runaway_plugin_hits_budget_then_suspends() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        call_budget: Duration::from_millis(50),
        call_fuel: u64::MAX / 4,
        max_failures: 2,
        ..HostConfig::default()
    };
    let (h, mut rx) = setup(t.path(), "palette,notify", cfg);
    let start = std::time::Instant::now();
    h.run_command("fx", "spin", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { call, .. } if call == "on-command"));
    assert!(start.elapsed() < Duration::from_secs(5));
    // The instance is rebuilt after a trap; the plugin still works.
    h.run_command("fx", "count", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Notify { .. }));
    h.run_command("fx", "trap", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { .. }));
    h.run_command("fx", "trap", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { .. }));
    assert!(matches!(next(&mut rx), Effect::Suspended { .. }));
    std::thread::sleep(Duration::from_millis(50));
    assert!(h.run_command("fx", "count", None).is_err(), "suspended");
}

#[test]
fn fuel_and_memory_are_capped() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        call_fuel: 1_000_000,
        call_budget: Duration::from_secs(30),
        ..HostConfig::default()
    };
    let (h, mut rx) = setup(t.path(), "palette", cfg);
    h.run_command("fx", "spin", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { .. }));
    h.run_command("fx", "alloc", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { .. }));
}

#[test]
fn precompiled_cache_is_written_and_reused() {
    let t = tempfile::tempdir().unwrap();
    let (h, _rx) = setup(t.path(), "palette", HostConfig::default());
    drop(h);
    let d = t.path().join("plugins/fx");
    assert!(d.join("plugin.cwasm").exists() && d.join("plugin.cwasm.key").exists());
    let r = Registry::open(t.path().join("plugins"));
    let p = r.loadable().0;
    let e = neil_plugin::host::engine().unwrap();
    neil_plugin::host::load_component(&e, &d, &p[0].sha256, true).unwrap();
    // A corrupted cache is ignored (recompiled), never trusted.
    fs::write(d.join("plugin.cwasm"), b"garbage").unwrap();
    neil_plugin::host::load_component(&e, &d, &p[0].sha256, true).unwrap();
    assert_ne!(fs::read(d.join("plugin.cwasm")).unwrap(), b"garbage");
    // A tampered component fails closed even with a valid grant on record.
    assert!(neil_plugin::host::load_component(&e, &d, &"0".repeat(64), true).is_err());
}
