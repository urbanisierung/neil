//! API v2 through the real host: a connector-shaped fixture plugin (poll, http with a
//! secret, kv, emitted events, actions) and the safety limits around it.
#![cfg(feature = "compile")]
use neil_plugin::{
    Registry,
    broker::{BrokerPolicy, SecretStore, Transport, TransportError, WireRequest, WireResponse},
    capability::parse_list,
    host::{Effect, HostConfig, HostError, PluginHost},
};
use std::{
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Receiver;

const FIXTURE: &[u8] = include_bytes!("fixtures/test-plugin-v2.wasm");
const SECRET: &str = "s3cret-token-value";

const MANIFEST: &str = r#"
name = "fx2"
version = "0.1.0"
api = 2
capabilities = ["http", "poll", "emit-events", "kv", "palette", "notify"]

[http]
hosts = ["api.example.com"]

[[secret]]
name = "tracker"
header = "Authorization"
keychain = "fx2-token"
prefix = "Bearer "

[poll]
every_secs = 60

[[emits]]
kind = "fx2.issue"
label = "Issue"
url_field = "url"

[[command]]
id = "spin"
title = "Spin"
[[command]]
id = "evil"
title = "Evil"
[[command]]
id = "http-plain"
title = "Plain"
[[command]]
id = "ip"
title = "Ip"
[[command]]
id = "big"
title = "Big"
[[command]]
id = "show"
title = "Show"
[[command]]
id = "slow"
title = "Slow"
[[command]]
id = "stranger"
title = "Stranger"
[[command]]
id = "kv-fill"
title = "Fill"

[[action]]
id = "emit"
title = "Emit"
[[action]]
id = "echo"
title = "Echo"
[[action]]
id = "polls"
title = "Polls"
[[action]]
id = "hang-poll"
title = "Hang"
"#;

const ALL: &str = "http,poll,emit-events,kv,palette,notify";

type Seen = (String, Vec<(String, String)>);
type Handler = dyn Fn(&WireRequest) -> Result<WireResponse, TransportError> + Send + Sync;

struct Mock {
    seen: Mutex<Vec<Seen>>,
    h: Box<Handler>,
}

impl Transport for Mock {
    fn send(&self, r: WireRequest, _: Duration, _: usize) -> Result<WireResponse, TransportError> {
        self.seen
            .lock()
            .unwrap()
            .push((r.url.to_string(), r.headers.clone()));
        (self.h)(&r)
    }
}

struct Store;
impl SecretStore for Store {
    fn get(&self, item: &str) -> Option<String> {
        (item == "neil-plugin/fx2/fx2-token").then(|| SECRET.to_string())
    }
}

struct EmptyStore;
impl SecretStore for EmptyStore {
    fn get(&self, _: &str) -> Option<String> {
        None
    }
}

fn text(s: &str) -> Result<WireResponse, TransportError> {
    Ok(WireResponse {
        status: 200,
        headers: vec![],
        body: s.as_bytes().to_vec(),
    })
}

fn api(r: &WireRequest) -> Result<WireResponse, TransportError> {
    match r.url.path() {
        "/issues" => {
            let since: u32 = r
                .url
                .query()
                .and_then(|q| q.strip_prefix("since="))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if since == 0 {
                text("7\nalpha\nbeta")
            } else {
                text(&format!("{since}\n"))
            }
        }
        "/echo" => text(&format!(
            "auth={}",
            r.headers
                .iter()
                .find(|(n, _)| n == "Authorization")
                .map(|(_, v)| v.as_str())
                .unwrap_or("-")
        )),
        "/big" => Ok(WireResponse {
            status: 200,
            headers: vec![],
            body: vec![b'x'; 2 << 20],
        }),
        "/slow" => {
            std::thread::sleep(Duration::from_secs(20));
            text("late")
        }
        _ => text("{}"),
    }
}

struct Rig {
    host: PluginHost,
    rx: Receiver<Effect>,
    mock: Arc<Mock>,
}

fn rig_in(dir: &Path, grant: &str, mut cfg: HostConfig, h: Box<Handler>) -> Rig {
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h,
    });
    cfg.transport = Some(mock.clone());
    cfg.secrets.get_or_insert_with(|| Arc::new(Store));
    cfg.min_poll_interval = Duration::ZERO;
    cfg.redact = Arc::new(|s: &str| s.replace("hunter2", "[masked]"));
    let src = dir.join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.toml"), MANIFEST).unwrap();
    fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
    let r = Registry::open(dir.join("plugins"));
    r.install(&src).unwrap();
    r.enable("fx2", &parse_list(grant).unwrap()).unwrap();
    let (ok, errs) = r.loadable();
    assert!(errs.is_empty(), "{errs:?}");
    let (host, rx, errs) = PluginHost::start(ok, cfg);
    assert!(errs.is_empty(), "{errs:?}");
    Rig { host, rx, mock }
}

fn rig(dir: &Path, grant: &str) -> Rig {
    rig_in(dir, grant, HostConfig::default(), Box::new(api))
}

fn next(rx: &mut Receiver<Effect>) -> Effect {
    let t = Instant::now();
    loop {
        if let Ok(e) = rx.try_recv() {
            return e;
        }
        assert!(t.elapsed() < Duration::from_secs(20), "no effect");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn failed(rx: &mut Receiver<Effect>) -> String {
    match next(rx) {
        Effect::Failed { error, .. } => error,
        e => panic!("expected a failure, got {e:?}"),
    }
}

fn wait<T>(rx: tokio::sync::oneshot::Receiver<T>) -> T {
    let t = Instant::now();
    let mut rx = rx;
    loop {
        match rx.try_recv() {
            Ok(v) => return v,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => {
                assert!(t.elapsed() < Duration::from_secs(20), "no reply");
                std::thread::sleep(Duration::from_millis(2));
            }
            Err(e) => panic!("{e:?}"),
        }
    }
}

#[test]
fn poll_returns_cursor_and_events_and_uses_the_secret() {
    let t = tempfile::tempdir().unwrap();
    let r = rig(t.path(), ALL);
    let out = wait(r.host.poll("fx2", None).unwrap()).unwrap();
    assert_eq!(out.cursor.as_deref(), Some("7"));
    assert_eq!(out.events.len(), 2);
    assert!(out.events.iter().all(|(k, _)| k == "fx2.issue"));
    assert!(out.events[0].1.contains("alpha"));
    {
        let seen = r.mock.seen.lock().unwrap();
        assert!(seen[0].0.ends_with("/issues?since=0"));
        // The host added the header; the plugin never had the value.
        assert!(
            seen[0]
                .1
                .contains(&("Authorization".into(), format!("Bearer {SECRET}")))
        );
    }
    let out = wait(r.host.poll("fx2", Some("7".into())).unwrap()).unwrap();
    assert_eq!(out.cursor.as_deref(), Some("7"));
    assert!(out.events.is_empty());
    assert!(r.mock.seen.lock().unwrap()[1].0.ends_with("since=7"));
    // The plugin's kv counted both polls.
    assert_eq!(
        wait(r.host.run_action("fx2", "polls", "{}").unwrap()).unwrap(),
        "2"
    );
}

#[test]
fn kv_survives_a_restart_and_is_private_to_the_plugin_dir() {
    let t = tempfile::tempdir().unwrap();
    {
        let r = rig(t.path(), ALL);
        wait(r.host.poll("fx2", None).unwrap()).unwrap();
    }
    assert!(t.path().join("plugins/fx2/kv.json").exists());
    let r = rig(t.path(), ALL);
    assert_eq!(
        wait(r.host.run_action("fx2", "polls", "{}").unwrap()).unwrap(),
        "1"
    );
    wait(r.host.poll("fx2", None).unwrap()).unwrap();
    assert_eq!(
        wait(r.host.run_action("fx2", "polls", "{}").unwrap()).unwrap(),
        "2"
    );
}

#[test]
fn a_failed_poll_delivers_no_events() {
    let t = tempfile::tempdir().unwrap();
    let r = rig_in(
        t.path(),
        ALL,
        HostConfig::default(),
        Box::new(|r| {
            if r.url.path() == "/issues" {
                Ok(WireResponse {
                    status: 503,
                    headers: vec![],
                    body: b"9\nx".to_vec(),
                })
            } else {
                text("")
            }
        }),
    );
    let e = wait(r.host.poll("fx2", None).unwrap()).unwrap_err();
    assert!(e.contains("503"), "{e}");
}

#[test]
fn polls_are_rate_limited_by_the_host() {
    let t = tempfile::tempdir().unwrap();
    // The default host floor (60 s between polls), not the rig's zero.
    let mut r = rig(t.path(), ALL);
    r.host.set_min_poll_interval(Duration::from_secs(60));
    assert!(r.host.poll("fx2", None).is_ok());
    assert!(matches!(
        r.host.poll("fx2", None),
        Err(HostError::TooSoon(_))
    ));
    assert_eq!(r.host.pollers(), vec![("fx2".to_string(), 60)]);
    let _ = r.rx.try_recv();
}

#[test]
fn http_rules_hold_end_to_end() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), ALL);
    for (cmd, want) in [
        ("evil", "host-not-allowed"),
        ("http-plain", "host-not-allowed"),
        ("ip", "host-not-allowed"),
        ("stranger", "unknown-secret"),
        ("big", "too-large"),
    ] {
        r.host.run_command("fx2", cmd, None).unwrap();
        let e = failed(&mut r.rx);
        assert!(e.contains(want), "{cmd}: {e}");
    }
    // Refused requests never reached the transport; only /big did.
    assert_eq!(r.mock.seen.lock().unwrap().len(), 1);
}

#[test]
fn the_secret_value_never_reaches_the_plugin() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), ALL);
    r.host.run_command("fx2", "show", None).unwrap();
    // The API echoed the Authorization header; the plugin passed it on to `notify`.
    match next(&mut r.rx) {
        Effect::Notify { body, .. } => {
            assert_eq!(body, "auth=Bearer [redacted]");
            assert!(!body.contains(SECRET));
        }
        e => panic!("{e:?}"),
    }
}

#[test]
fn capabilities_are_enforced_for_v2_imports() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), "palette,notify");
    r.host.run_command("fx2", "show", None).unwrap();
    assert!(failed(&mut r.rx).contains("denied"));
    assert!(
        r.host.poll("fx2", None).is_err(),
        "poll needs the capability"
    );
    assert!(r.mock.seen.lock().unwrap().is_empty());
    r.host.run_command("fx2", "kv-fill", None).unwrap();
    assert!(failed(&mut r.rx).contains("denied"));
}

#[test]
fn kv_quota_is_enforced() {
    let t = tempfile::tempdir().unwrap();
    let mut r = rig(t.path(), ALL);
    r.host.run_command("fx2", "kv-fill", None).unwrap();
    let e = failed(&mut r.rx);
    assert!(e.contains("quota") || e.contains("rate-limited"), "{e}");
}

#[test]
fn a_hung_request_does_not_stall_the_app_or_shutdown() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        broker: BrokerPolicy {
            request_timeout: Duration::from_secs(30),
            ..BrokerPolicy::default()
        },
        ..HostConfig::default()
    };
    let r = rig_in(t.path(), ALL, cfg, Box::new(api));
    // The plugin blocks inside `http-request` (the mock sleeps 20 s, ignoring its timeout).
    let reply = r.host.run_action("fx2", "hang-poll", "{}").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    // The app-side calls stay non-blocking while the plugin thread is stuck.
    let t0 = Instant::now();
    for _ in 0..1000 {
        let _ = r.host.run_command("fx2", "show", None);
        let _ = r.host.poll("fx2", None);
    }
    assert!(
        t0.elapsed() < Duration::from_millis(500),
        "{:?}",
        t0.elapsed()
    );
    // Dropping the host does not wait for the stuck request.
    let t0 = Instant::now();
    drop(r);
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    drop(reply);
}

#[test]
fn a_slow_request_times_out_and_the_plugin_survives() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        broker: BrokerPolicy {
            request_timeout: Duration::from_millis(200),
            ..BrokerPolicy::default()
        },
        ..HostConfig::default()
    };
    let mut r = rig_in(t.path(), ALL, cfg, Box::new(api));
    let t0 = Instant::now();
    r.host.run_command("fx2", "slow", None).unwrap();
    assert!(failed(&mut r.rx).contains("timeout"));
    assert!(t0.elapsed() < Duration::from_secs(3), "{:?}", t0.elapsed());
    // The plugin is not suspended: the next call works.
    assert_eq!(
        wait(r.host.run_action("fx2", "echo", "{\"a\":1}").unwrap()).unwrap(),
        "{\"a\":1}"
    );
}

#[test]
fn a_spinning_v2_plugin_is_stopped_by_fuel_or_epoch() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        call_budget: Duration::from_millis(100),
        ..HostConfig::default()
    };
    let mut r = rig_in(t.path(), ALL, cfg, Box::new(api));
    let t0 = Instant::now();
    r.host.run_command("fx2", "spin", None).unwrap();
    assert!(!failed(&mut r.rx).is_empty());
    assert!(t0.elapsed() < Duration::from_secs(5), "{:?}", t0.elapsed());
    // Not blocked: another call is served afterwards.
    assert_eq!(
        wait(r.host.run_action("fx2", "echo", "1").unwrap()).unwrap(),
        "1"
    );
    let t0 = Instant::now();
    drop(r);
    assert!(t0.elapsed() < Duration::from_secs(5));
}

#[test]
fn feed_and_scheduler_listings() {
    let t = tempfile::tempdir().unwrap();
    let r = rig(t.path(), ALL);
    assert_eq!(r.host.emit_kinds()[0].1.kind, "fx2.issue");
    assert_eq!(r.host.actions().len(), 4);
    // `emit-event` is refused outside `poll`.
    let out = wait(r.host.run_action("fx2", "emit", "{}").unwrap()).unwrap();
    assert!(out.contains("invalid"), "{out}");
    // An action that is not declared does not exist.
    assert!(r.host.run_action("fx2", "nope", "{}").is_err());
    assert!(
        r.host
            .run_action("fx2", "echo", &"x".repeat(20_000))
            .is_err()
    );
}

/// A grant covers the hosts and secrets it was given: a changed manifest surface needs
/// a new `enable`.
#[test]
fn changed_hosts_or_secrets_reset_the_grant() {
    let t = tempfile::tempdir().unwrap();
    let src = t.path().join("src");
    fs::create_dir_all(&src).unwrap();
    fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
    let reg = Registry::open(t.path().join("plugins"));
    let install = |m: &str| {
        fs::write(src.join("plugin.toml"), m).unwrap();
        reg.install(&src).unwrap()
    };
    install(MANIFEST);
    reg.enable("fx2", &parse_list(ALL).unwrap()).unwrap();
    assert_eq!(reg.loadable().0.len(), 1);
    // Re-installing the same plugin keeps the grant.
    assert!(install(MANIFEST).enabled);
    // A new host: disabled again, nothing granted.
    let p = install(&MANIFEST.replace(
        "hosts = [\"api.example.com\"]",
        "hosts = [\"api.example.com\", \"evil.example.org\"]",
    ));
    assert!(!p.enabled && p.granted.is_empty());
    assert!(reg.loadable().0.is_empty());
    // A new secret header: same.
    reg.enable("fx2", &parse_list(ALL).unwrap()).unwrap();
    let p = install(&MANIFEST.replace("header = \"Authorization\"", "header = \"X-Other\""));
    assert!(!p.enabled && p.granted.is_empty());
}

/// Editing the installed manifest by hand (to add a host) fails closed at load.
#[test]
fn hand_edited_installed_manifest_is_not_loaded() {
    let t = tempfile::tempdir().unwrap();
    let r = rig(t.path(), ALL);
    drop(r);
    let p = t.path().join("plugins/fx2/plugin.toml");
    let s = fs::read_to_string(&p)
        .unwrap()
        .replace("api.example.com", "evil.example.org");
    fs::write(&p, s).unwrap();
    let (ok, errs) = Registry::open(t.path().join("plugins")).loadable();
    assert!(ok.is_empty());
    assert!(
        matches!(errs[0], neil_plugin::RegistryError::SurfaceChanged(_)),
        "{errs:?}"
    );
}

#[test]
fn missing_secret_failure_event_tells_the_user_to_re_enter_it() {
    let t = tempfile::tempdir().unwrap();
    let cfg = HostConfig {
        secrets: Some(Arc::new(EmptyStore)),
        ..HostConfig::default()
    };
    let mut r = rig_in(t.path(), ALL, cfg, Box::new(api));
    r.host.run_command("fx2", "show", None).unwrap();
    let e = failed(&mut r.rx);
    assert!(e.contains("neil plugin secret set fx2 tracker"), "{e}");
    assert!(e.contains("re-enter"), "{e}");
    // Refused before sending: nothing reached the transport.
    assert!(r.mock.seen.lock().unwrap().is_empty());
}
