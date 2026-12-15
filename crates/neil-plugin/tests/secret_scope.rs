//! Per-plugin keychain scoping: a plugin reaches only `neil-plugin/<its id>/<item>`.
use neil_plugin::{
    PluginManifest,
    broker::{
        Broker, BrokerError, BrokerPolicy, CallBudget, HttpReq, SECRET_NAMESPACE, SecretStore,
        Transport, TransportError, WireRequest, WireResponse, scoped_secret_account,
    },
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};

fn manifest(name: &str, item: &str) -> String {
    format!(
        "name = \"{name}\"\nversion = \"1\"\napi = 2\ncapabilities = [\"http\"]\n\
         [http]\nhosts = [\"api.example.com\"]\n\
         [[secret]]\nname = \"tok\"\nheader = \"Authorization\"\nkeychain = \"{item}\"\n\
         hosts = [\"api.example.com\"]\n"
    )
}

/// A keychain with several owners' entries; records every account asked for.
struct Keys {
    map: HashMap<&'static str, &'static str>,
    asked: Mutex<Vec<String>>,
}
impl SecretStore for Keys {
    fn get(&self, account: &str) -> Option<String> {
        self.asked.lock().unwrap().push(account.to_string());
        self.map.get(account).map(|s| s.to_string())
    }
}

struct Echo(Mutex<Vec<String>>);
impl Transport for Echo {
    fn send(&self, r: WireRequest, _: Duration, _: usize) -> Result<WireResponse, TransportError> {
        for (n, v) in &r.headers {
            if n.eq_ignore_ascii_case("authorization") {
                self.0.lock().unwrap().push(v.clone());
            }
        }
        Ok(WireResponse {
            status: 200,
            headers: vec![],
            body: b"{}".to_vec(),
        })
    }
}

fn keys() -> Arc<Keys> {
    Arc::new(Keys {
        map: HashMap::from([
            ("neil-plugin/alpha/token", "ALPHA"),
            ("neil-plugin/beta/token", "BETA"),
            // Neil's own entries, plugin-shaped names included.
            ("token", "NEIL-OWN"),
            ("plugin.token", "OLD-FLAT"),
            ("work/token", "NEIL-PROFILE"),
            ("neil-plugin/token", "NS-ROOT"),
        ]),
        asked: Mutex::default(),
    })
}

fn call(plugin: &str, item: &str, k: Arc<Keys>) -> (Result<(), BrokerError>, Vec<String>) {
    let m = PluginManifest::from_toml(&manifest(plugin, item)).unwrap();
    let t = Arc::new(Echo(Mutex::default()));
    let b = Broker::new(
        &m,
        t.clone(),
        Some(k),
        BrokerPolicy::default(),
        Arc::new(|s: &str| s.to_string()),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let r = b.request(
        &mut CallBudget::new(b.policy(), Duration::from_secs(5)),
        HttpReq {
            method: "GET".into(),
            url: "https://api.example.com/".into(),
            headers: vec![],
            body: None,
            secret: Some("tok".into()),
        },
    );
    let seen = t.0.lock().unwrap().clone();
    (r.map(|_| ()), seen)
}

#[test]
fn own_entry_resolves() {
    let k = keys();
    let (r, seen) = call("alpha", "token", k.clone());
    assert!(r.is_ok());
    assert_eq!(seen, ["ALPHA"]);
    assert_eq!(*k.asked.lock().unwrap(), ["neil-plugin/alpha/token"]);
}

#[test]
fn same_item_name_in_another_plugin_is_a_different_entry() {
    let (_, seen) = call("beta", "token", keys());
    assert_eq!(seen, ["BETA"]);
    // gamma has no entry of its own, although alpha and beta both have `token`.
    let (r, seen) = call("gamma", "token", keys());
    assert_eq!(r.unwrap_err(), BrokerError::SecretNotSet);
    assert!(seen.is_empty());
}

#[test]
fn neils_own_keychain_names_are_unreachable() {
    // `token`, `plugin.token`, `work/token` and `neil-plugin/token` exist, but every lookup
    // is prefixed with the plugin's namespace, so a plugin that wants them gets nothing.
    let k = keys();
    let (r, seen) = call("delta", "token", k.clone());
    assert_eq!(r.unwrap_err(), BrokerError::SecretNotSet);
    assert!(seen.is_empty());
    for a in k.asked.lock().unwrap().iter() {
        assert!(a.starts_with(SECRET_NAMESPACE) && a.matches('/').count() == 2);
    }
}

#[test]
fn hostile_names_are_rejected() {
    let bad = [
        "", "..", "../token", "a/b", "/token", "token/", "a\\b", "a..b", "a b", "a\0b", "A", "-x",
        ".x", "a:b", "a\nb",
    ];
    for b in bad {
        assert_eq!(scoped_secret_account("alpha", b), None, "item {b:?}");
        assert_eq!(scoped_secret_account(b, "token"), None, "plugin {b:?}");
    }
    assert_eq!(
        scoped_secret_account("alpha", "token").as_deref(),
        Some("neil-plugin/alpha/token")
    );
    // The manifest refuses them too, so they never reach the broker.
    for item in ["../token", "a/b", "", "neil-plugin/beta/token"] {
        assert!(
            PluginManifest::from_toml(&manifest("alpha", item)).is_err(),
            "{item:?}"
        );
    }
}

#[test]
fn broker_never_queries_the_store_for_an_unscoped_name() {
    // Even a broker built from an unvalidated manifest cannot escape: the choke point
    // refuses a hostile item before the store is asked.
    let mut m = PluginManifest::from_toml(&manifest("alpha", "token")).unwrap();
    m.secrets[0].keychain = "../beta/token".into();
    let k = keys();
    let b = Broker::new(
        &m,
        Arc::new(Echo(Mutex::default())),
        Some(k.clone()),
        BrokerPolicy::default(),
        Arc::new(|s: &str| s.to_string()),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let r = b.request(
        &mut CallBudget::new(b.policy(), Duration::from_secs(5)),
        HttpReq {
            method: "GET".into(),
            url: "https://api.example.com/".into(),
            headers: vec![],
            body: None,
            secret: Some("tok".into()),
        },
    );
    assert_eq!(r.unwrap_err(), BrokerError::SecretNotSet);
    assert!(k.asked.lock().unwrap().is_empty());
}

#[test]
fn missing_secret_hint_names_the_command_and_no_migration() {
    let h = neil_plugin::broker::secret_missing_hint("gamma", "tok");
    assert!(h.contains("neil plugin secret set gamma tok"), "{h}");
    assert!(h.contains("re-enter"), "{h}");
    assert!(h.contains("not migrated"), "{h}");
}

#[test]
fn old_flat_entry_is_not_read_and_reports_not_set() {
    // `plugin.token` holds a value, but only the scoped account is ever asked for.
    let k = keys();
    let (r, seen) = call("gamma", "token", k.clone());
    assert_eq!(r.unwrap_err(), BrokerError::SecretNotSet);
    assert!(seen.is_empty());
    assert_eq!(*k.asked.lock().unwrap(), ["neil-plugin/gamma/token"]);
}
