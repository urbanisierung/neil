#![cfg(feature = "compile")]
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
[[command]]
id = "grow"
title = "Grow"
[[command]]
id = "sleep"
title = "Sleep"

[[step]]
kind = "echo"
[[step]]
kind = "raw"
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
        // Not under test here: the default 20 ms wall-clock event budget is shorter than a
        // loaded CI runner's scheduling gap. A trap after the first notify resets the plugin
        // (its event counter included) and queues a `Failed` ahead of the `count` notify.
        // Budgets are covered by `runaway_plugin_hits_budget_then_suspends`.
        event_budget: Duration::from_secs(10),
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
    assert_eq!(h.commands().len(), 9);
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

/// SA-23: a wait inside a WASI host call (`pollable.block` on a long clock) cannot be
/// preempted by fuel or the epoch, so the host traps the blocking poll functions.
#[test]
fn blocking_wasi_poll_traps_instead_of_outlasting_budget() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        call_budget: Duration::from_millis(200),
        ..HostConfig::default()
    };
    let (h, mut rx) = setup(t.path(), "palette,notify", cfg);
    let start = std::time::Instant::now();
    h.run_command("fx", "sleep", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Failed { call, .. } if call == "on-command"));
    assert!(start.elapsed() < Duration::from_secs(5));
    h.run_command("fx", "count", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Notify { .. }));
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

#[test]
fn memory_grow_past_cap_traps_and_host_keeps_running() {
    let t = tempfile::tempdir().unwrap();
    let (h, mut rx) = setup(t.path(), "palette,notify", HostConfig::default());
    // One `memory.grow` of 1 GiB: refused by the limiter, and a refusal traps (the
    // guest never sees -1 and cannot retry in smaller steps).
    h.run_command("fx", "grow", None).unwrap();
    match next(&mut rx) {
        Effect::Failed { call, error, .. } => {
            assert_eq!(call, "on-command");
            assert!(!error.contains("grow returned"), "{error}");
        }
        e => panic!("{e:?}"),
    }
    h.run_command("fx", "count", None).unwrap();
    assert!(matches!(next(&mut rx), Effect::Notify { .. }));
}

/// A core module with one funcref table and one memory, exporting
/// `tgrow(n) = table.grow(null, n)` and `mgrow(n) = memory.grow(n)`.
const GROW_MODULE: &[u8] = &[
    0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00, // magic, version
    0x01, 0x06, 0x01, 0x60, 0x01, 0x7f, 0x01, 0x7f, // type (i32) -> i32
    0x03, 0x03, 0x02, 0x00, 0x00, // two functions of type 0
    0x04, 0x04, 0x01, 0x70, 0x00, 0x01, // table funcref min 1
    0x05, 0x03, 0x01, 0x00, 0x01, // memory min 1 page
    0x07, 0x11, 0x02, // two exports
    0x05, b't', b'g', b'r', b'o', b'w', 0x00, 0x00, //
    0x05, b'm', b'g', b'r', b'o', b'w', 0x00, 0x01, //
    0x0a, 0x12, 0x02, // code
    0x09, 0x00, 0xd0, 0x70, 0x20, 0x00, 0xfc, 0x0f, 0x00, 0x0b, // ref.null; table.grow
    0x06, 0x00, 0x20, 0x00, 0x40, 0x00, 0x0b, // memory.grow
];

#[test]
fn table_and_memory_growth_are_capped_and_trap() {
    use neil_plugin::host::{TABLE_ELEMENTS, engine, store_limits};
    use wasmtime::{Instance, Module, Store};
    let e = engine().unwrap();
    let m = Module::new(&e, GROW_MODULE).unwrap();
    let cap = HostConfig::default().memory_limit;
    let mk = || {
        let mut st = Store::new(&e, store_limits(cap));
        st.limiter(|s| s);
        st.set_fuel(1_000_000).unwrap();
        st.set_epoch_deadline(1_000_000);
        let i = Instance::new(&mut st, &m, &[]).unwrap();
        let tg = i.get_typed_func::<i32, i32>(&mut st, "tgrow").unwrap();
        let mg = i.get_typed_func::<i32, i32>(&mut st, "mgrow").unwrap();
        (st, tg, mg)
    };
    let (mut st, tg, mg) = mk();
    // Within the caps: fine.
    assert_eq!(tg.call(&mut st, 10).unwrap(), 1);
    assert_eq!(mg.call(&mut st, 1).unwrap(), 1);
    // ~1e9 table slots in one instruction: trap, not a multi-GB allocation.
    assert!(tg.call(&mut st, 1_000_000_000).is_err());
    let (mut st, tg, mg) = mk();
    assert!(tg.call(&mut st, TABLE_ELEMENTS as i32).is_err());
    // Memory past the cap (64 KiB pages): trap.
    assert!(mg.call(&mut st, (cap / 65536) as i32).is_err());
    // The host is fine and a fresh store works.
    let (mut st, tg, _) = mk();
    assert_eq!(tg.call(&mut st, 1).unwrap(), 1);
    // Only one linear memory per store: a second instance with its own memory fails.
    let mut st = Store::new(&e, store_limits(cap));
    st.limiter(|s| s);
    st.set_fuel(1_000_000).unwrap();
    st.set_epoch_deadline(1_000_000);
    Instance::new(&mut st, &m, &[]).unwrap();
    assert!(Instance::new(&mut st, &m, &[]).is_err());
}

#[test]
fn run_step_output_is_stripped_redacted_and_cut() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        redact: Arc::new(|s: &str| s.replace("hunter2", "[redacted]")),
        ..HostConfig::default()
    };
    let (h, _rx) = setup(t.path(), "workflow-steps", cfg);
    let input = format!(
        "\u{1b}[31mred\u{7} hun\u{1}ter2\nok\t{}",
        "x".repeat(200_000)
    );
    let out = h
        .run_step("raw", &input)
        .unwrap()
        .blocking_recv()
        .unwrap()
        .unwrap();
    assert!(
        out.starts_with("[31mred [redacted]\nok\t"),
        "{}",
        &out[..40]
    );
    assert!(
        !out.chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
    );
    assert_eq!(
        out.chars().count(),
        neil_plugin::host::STEP_MAX + 1,
        "cut + ellipsis"
    );
}

#[cfg(unix)]
#[test]
fn cache_not_private_to_user_is_ignored() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let t = tempfile::tempdir().unwrap();
    let (h, _rx) = setup(t.path(), "palette", HostConfig::default());
    drop(h);
    let d = t.path().join("plugins/fx");
    let mode = |p: &Path| fs::symlink_metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&d), 0o700);
    assert_eq!(mode(&d.join("plugin.cwasm")), 0o600);
    assert_eq!(mode(&d.join("plugin.cwasm.key")), 0o600);
    let sha = Registry::open(t.path().join("plugins")).loadable().0[0]
        .sha256
        .clone();
    let e = neil_plugin::host::engine().unwrap();
    let load = || neil_plugin::host::load_component(&e, &d, &sha, true).unwrap();

    // A world-writable cache file (key still matching) is not trusted: the component
    // is compiled from the verified wasm and the cache rewritten privately.
    fs::set_permissions(d.join("plugin.cwasm"), fs::Permissions::from_mode(0o666)).unwrap();
    load();
    assert_eq!(mode(&d.join("plugin.cwasm")), 0o600);

    // A symlinked cache file is never followed.
    let elsewhere = t.path().join("planted.cwasm");
    fs::rename(d.join("plugin.cwasm"), &elsewhere).unwrap();
    symlink(&elsewhere, d.join("plugin.cwasm")).unwrap();
    load();
    assert!(
        fs::symlink_metadata(d.join("plugin.cwasm"))
            .unwrap()
            .is_file()
    );

    // A group-writable directory is tightened back to private before use.
    fs::set_permissions(&d, fs::Permissions::from_mode(0o775)).unwrap();
    load();
    assert_eq!(mode(&d), 0o700);
}
