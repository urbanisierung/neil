//! Installs the test fixture plugin (subscribed to `tick`, which it only counts) into a
//! temp registry and starts a host.
#![allow(dead_code)]
use neil_plugin::{
    Registry,
    capability::parse_list,
    host::{HostConfig, PluginEvent, PluginHost},
};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};

const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/test-plugin.wasm");
const MANIFEST: &str = r#"
name = "fx"
version = "0.1.0"
api = 1
capabilities = ["events"]
events = ["tick"]
"#;

pub fn host(dir: &std::path::Path, queue: usize) -> PluginHost {
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.toml"), MANIFEST).unwrap();
    fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
    let r = Registry::open(dir.join("plugins"));
    // Installed once; a later start finds the precompiled cache.
    if r.get("fx").is_err() {
        r.install(&src).unwrap();
        r.enable("fx", &parse_list("events").unwrap()).unwrap();
    }
    let cfg = HostConfig {
        queue,
        ..HostConfig::default()
    };
    let (h, _rx, errs) = PluginHost::start(r.loadable().0, cfg);
    assert!(errs.is_empty(), "{errs:?}");
    h
}

pub fn event(kind: &str) -> Arc<PluginEvent> {
    Arc::new(PluginEvent {
        session_id: "0190d4c2-0000-7000-8000-000000000001".into(),
        kind: kind.into(),
        data_json: r#"{"from":"working","to":"needs_me","rule":"prompt"}"#.into(),
        ts_unix: 1_700_000_000,
    })
}

pub fn calls(h: &PluginHost) -> u64 {
    h.stats()[0]
        .1
        .calls
        .load(std::sync::atomic::Ordering::Relaxed)
}

/// Dispatches `n` events and waits until the plugin ran all of them; returns the
/// mean wall time per event (end to end, including the worker hop).
pub fn round_trip(h: &PluginHost, n: u64) -> Duration {
    let ev = event("tick");
    let before = calls(h);
    let t = Instant::now();
    for _ in 0..n {
        h.dispatch(ev.clone());
    }
    while calls(h) < before + n {
        std::hint::spin_loop();
        assert!(t.elapsed() < Duration::from_secs(60), "plugin stalled");
    }
    t.elapsed() / n as u32
}
