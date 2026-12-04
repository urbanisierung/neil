//! The HTTP broker's network rules, against a recording mock transport.
use neil_plugin::{
    PluginManifest,
    broker::{
        Broker, BrokerError, BrokerPolicy, CallBudget, HttpReq, SecretStore, Transport,
        TransportError, WireRequest, WireResponse, ip_is_public,
    },
};
use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

const MANIFEST: &str = r#"
name = "conn"
version = "0.1.0"
api = 2
capabilities = ["http"]
[http]
hosts = ["api.example.com", "cdn.example.com"]
post = true
[[secret]]
name = "tok"
header = "Authorization"
keychain = "conn-token"
prefix = "Bearer "
hosts = ["api.example.com"]
"#;

type Handler = dyn Fn(&WireRequest) -> Result<WireResponse, TransportError> + Send + Sync;

struct Mock {
    seen: Mutex<Vec<WireRequest>>,
    h: Box<Handler>,
}

impl Transport for Mock {
    fn send(
        &self,
        req: WireRequest,
        _t: Duration,
        _m: usize,
    ) -> Result<WireResponse, TransportError> {
        let r = (self.h)(&req);
        self.seen.lock().unwrap().push(req);
        r
    }
}

struct Store(HashMap<&'static str, &'static str>);
impl SecretStore for Store {
    fn get(&self, item: &str) -> Option<String> {
        self.0.get(item).map(|s| s.to_string())
    }
}

fn ok(body: &str) -> Result<WireResponse, TransportError> {
    Ok(WireResponse {
        status: 200,
        headers: vec![
            ("Content-Type".into(), "application/json".into()),
            ("Set-Cookie".into(), "sid=1".into()),
        ],
        body: body.as_bytes().to_vec(),
    })
}

fn make(
    policy: BrokerPolicy,
    h: impl Fn(&WireRequest) -> Result<WireResponse, TransportError> + Send + Sync + 'static,
) -> (Broker, Arc<Mock>) {
    let m = PluginManifest::from_toml(MANIFEST).unwrap();
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h: Box::new(h),
    });
    let store: Arc<dyn SecretStore> = Arc::new(Store(HashMap::from([(
        "neil-plugin/conn/conn-token",
        "S3CRET",
    )])));
    let b = Broker::new(
        &m,
        mock.clone(),
        Some(store),
        policy,
        Arc::new(|s: &str| s.replace("hunter2", "[masked]")),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    (b, mock)
}

fn get(url: &str) -> HttpReq {
    HttpReq {
        method: "GET".into(),
        url: url.into(),
        headers: vec![],
        body: None,
        secret: None,
    }
}

fn run(b: &Broker, r: HttpReq) -> Result<neil_plugin::broker::HttpResp, BrokerError> {
    b.request(&mut CallBudget::new(b.policy(), Duration::from_secs(5)), r)
}

#[test]
fn only_declared_https_hosts() {
    let (b, mock) = make(BrokerPolicy::default(), |_| ok("{}"));
    assert!(run(&b, get("https://api.example.com/x?a=1")).is_ok());
    assert!(
        run(&b, get("https://API.EXAMPLE.COM/x")).is_ok(),
        "host is case-insensitive"
    );
    for bad in [
        "https://evil.example.org/",
        "http://api.example.com/",
        "https://api.example.com:8443/",
        "https://user:pw@api.example.com/",
        "https://api.example.com.evil.org/",
        "https://sub.api.example.com/",
        "https://api.example.com@evil.org/",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://2130706433/",
        "ftp://api.example.com/",
        "file:///etc/passwd",
        "https://api.example.com/#frag",
    ] {
        let e = run(&b, get(bad)).unwrap_err();
        assert!(
            matches!(e, BrokerError::HostNotAllowed | BrokerError::Invalid),
            "{bad}: {e:?}"
        );
    }
    assert_eq!(
        mock.seen.lock().unwrap().len(),
        2,
        "refused requests never reach the transport"
    );
}

#[test]
fn methods_headers_and_bodies() {
    let (b, _) = make(BrokerPolicy::default(), |_| ok("{}"));
    let mut r = get("https://api.example.com/");
    r.method = "DELETE".into();
    assert_eq!(run(&b, r).unwrap_err(), BrokerError::Invalid);
    let mut r = get("https://api.example.com/");
    r.body = Some(vec![1]);
    assert_eq!(
        run(&b, r).unwrap_err(),
        BrokerError::Invalid,
        "GET has no body"
    );
    let mut r = get("https://api.example.com/");
    r.method = "post".into();
    r.body = Some(vec![0; 70_000]);
    assert_eq!(
        run(&b, r).unwrap_err(),
        BrokerError::Invalid,
        "body too large"
    );
    let mut r = get("https://api.example.com/");
    r.method = "post".into();
    r.body = Some(b"{}".to_vec());
    assert!(run(&b, r).is_ok());
    for h in [
        "Cookie",
        "Host",
        "Transfer-Encoding",
        "Authorization",
        "authorization",
        "X\n",
    ] {
        let mut r = get("https://api.example.com/");
        r.headers = vec![(h.into(), "v".into())];
        assert_eq!(run(&b, r).unwrap_err(), BrokerError::Invalid, "{h}");
    }
}

#[test]
fn post_needs_the_declaration() {
    let m = PluginManifest::from_toml(&MANIFEST.replace("post = true", "post = false")).unwrap();
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h: Box::new(|_| ok("{}")),
    });
    let b = Broker::new(
        &m,
        mock,
        None,
        BrokerPolicy::default(),
        Arc::new(|s: &str| s.into()),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let mut r = get("https://api.example.com/");
    r.method = "POST".into();
    assert_eq!(run(&b, r).unwrap_err(), BrokerError::Invalid);
}

#[test]
fn secret_is_added_by_the_host_only_for_its_hosts() {
    let (b, mock) = make(BrokerPolicy::default(), |_| ok("{}"));
    let mut r = get("https://api.example.com/");
    r.secret = Some("tok".into());
    run(&b, r).unwrap();
    let seen = mock.seen.lock().unwrap();
    assert!(
        seen[0]
            .headers
            .contains(&("Authorization".into(), "Bearer S3CRET".into()))
    );
    drop(seen);
    // The secret may not be sent to another declared host, or by an undeclared name.
    let mut r = get("https://cdn.example.com/");
    r.secret = Some("tok".into());
    assert_eq!(run(&b, r).unwrap_err(), BrokerError::UnknownSecret);
    let mut r = get("https://api.example.com/");
    r.secret = Some("other".into());
    assert_eq!(run(&b, r).unwrap_err(), BrokerError::UnknownSecret);
    assert_eq!(mock.seen.lock().unwrap().len(), 1);
}

#[test]
fn unset_secret_is_refused_not_sent_empty() {
    let m = PluginManifest::from_toml(MANIFEST).unwrap();
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h: Box::new(|_| ok("{}")),
    });
    let b = Broker::new(
        &m,
        mock.clone(),
        Some(Arc::new(Store(HashMap::new()))),
        BrokerPolicy::default(),
        Arc::new(|s: &str| s.into()),
        Arc::new(AtomicBool::new(false)),
    )
    .unwrap();
    let mut r = get("https://api.example.com/");
    r.secret = Some("tok".into());
    assert_eq!(run(&b, r).unwrap_err(), BrokerError::UnknownSecret);
    assert!(mock.seen.lock().unwrap().is_empty());
}

#[test]
fn secret_value_never_comes_back() {
    let (b, _) = make(BrokerPolicy::default(), |r| {
        // An API that echoes the Authorization header (and a password the redactor knows).
        let auth = r
            .headers
            .iter()
            .find(|(n, _)| n == "Authorization")
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        let mut w = ok(&format!("you sent {auth} and hunter2"))?;
        w.headers.push(("X-Echo".into(), auth));
        w.headers.push(("X-RateLimit-Remaining".into(), "9".into()));
        Ok(w)
    });
    let mut r = get("https://api.example.com/");
    r.secret = Some("tok".into());
    let resp = run(&b, r).unwrap();
    let body = String::from_utf8(resp.body).unwrap();
    assert_eq!(body, "you sent Bearer [redacted] and [masked]");
    assert!(
        resp.headers
            .iter()
            .all(|(n, v)| !v.contains("S3CRET") && n != "set-cookie" && n != "x-echo")
    );
    assert!(
        resp.headers
            .iter()
            .any(|(n, _)| n == "x-ratelimit-remaining")
    );
}

#[test]
fn secret_value_is_removed_from_binary_bodies_too() {
    let (b, _) = make(BrokerPolicy::default(), |_| {
        Ok(WireResponse {
            status: 200,
            headers: vec![],
            body: [&[0xff, 0xfe][..], b"S3CRET", &[0xff]].concat(),
        })
    });
    let mut r = get("https://api.example.com/");
    r.secret = Some("tok".into());
    let body = run(&b, r).unwrap().body;
    assert!(!body.windows(6).any(|w| w == b"S3CRET"));
    assert!(body.windows(10).any(|w| w == b"[redacted]"));
}

#[test]
fn redirects_are_checked_per_hop() {
    let (b, mock) = make(BrokerPolicy::default(), |r| {
        let loc = |l: &str| {
            Ok(WireResponse {
                status: 302,
                headers: vec![("Location".into(), l.into())],
                body: vec![],
            })
        };
        match r.url.path() {
            "/to-cdn" => loc("https://cdn.example.com/f"),
            "/to-evil" => loc("https://evil.example.org/"),
            "/to-http" => loc("http://api.example.com/"),
            "/to-ip" => loc("https://10.0.0.1/"),
            "/loop" => loc("/loop"),
            "/relative" => loc("/ok"),
            _ => ok("done"),
        }
    });
    let mut r = get("https://api.example.com/to-cdn");
    r.secret = Some("tok".into());
    assert_eq!(run(&b, r).unwrap().body, b"done");
    {
        let seen = mock.seen.lock().unwrap();
        assert!(seen[0].headers.iter().any(|(n, _)| n == "Authorization"));
        assert_eq!(seen[1].url.host_str(), Some("cdn.example.com"));
        assert!(
            !seen[1].headers.iter().any(|(n, _)| n == "Authorization"),
            "secret must not follow a redirect to another host"
        );
    }
    assert_eq!(
        run(&b, get("https://api.example.com/relative"))
            .unwrap()
            .body,
        b"done"
    );
    for p in ["to-evil", "to-http", "to-ip"] {
        assert_eq!(
            run(&b, get(&format!("https://api.example.com/{p}"))).unwrap_err(),
            BrokerError::HostNotAllowed,
            "{p}"
        );
    }
    assert_eq!(
        run(&b, get("https://api.example.com/loop")).unwrap_err(),
        BrokerError::Network
    );
}

#[test]
fn size_and_count_limits() {
    let policy = BrokerPolicy {
        max_response: 1000,
        bytes_per_call: 1500,
        requests_per_call: 3,
        requests_per_minute: 4,
        ..BrokerPolicy::default()
    };
    let (b, _) = make(policy, |r| {
        ok(&"x".repeat(if r.url.path() == "/big" { 1001 } else { 800 }))
    });
    assert_eq!(
        run(&b, get("https://api.example.com/big")).unwrap_err(),
        BrokerError::TooLarge
    );
    // Per call: 3 requests and 1500 bytes.
    let mut call = CallBudget::new(b.policy(), Duration::from_secs(5));
    assert!(
        b.request(&mut call, get("https://api.example.com/a"))
            .is_ok()
    );
    assert_eq!(
        b.request(&mut call, get("https://api.example.com/a"))
            .unwrap_err(),
        BrokerError::TooLarge
    );
    // Per minute: 4 allowed in total, 2 used above.
    let mut call = CallBudget::new(b.policy(), Duration::from_secs(5));
    assert!(
        b.request(&mut call, get("https://api.example.com/small"))
            .is_ok()
    );
    assert!(
        b.request(&mut call, get("https://api.example.com/small"))
            .is_err()
    );
    let mut call = CallBudget::new(b.policy(), Duration::from_secs(5));
    assert_eq!(
        b.request(&mut call, get("https://api.example.com/small"))
            .unwrap_err(),
        BrokerError::RateLimited
    );
}

#[test]
fn per_call_request_count() {
    let policy = BrokerPolicy {
        requests_per_call: 2,
        ..BrokerPolicy::default()
    };
    let (b, _) = make(policy, |_| ok("{}"));
    let mut call = CallBudget::new(b.policy(), Duration::from_secs(5));
    assert!(
        b.request(&mut call, get("https://api.example.com/"))
            .is_ok()
    );
    assert!(
        b.request(&mut call, get("https://api.example.com/"))
            .is_ok()
    );
    assert_eq!(
        b.request(&mut call, get("https://api.example.com/"))
            .unwrap_err(),
        BrokerError::RateLimited
    );
}

#[test]
fn a_hung_transport_cannot_hang_the_caller() {
    let policy = BrokerPolicy {
        request_timeout: Duration::from_millis(150),
        max_in_flight: 2,
        ..BrokerPolicy::default()
    };
    let (b, _) = make(policy, |_| {
        std::thread::sleep(Duration::from_secs(4)); // ignores its timeout
        ok("late")
    });
    let t = Instant::now();
    assert_eq!(
        run(&b, get("https://api.example.com/")).unwrap_err(),
        BrokerError::Timeout
    );
    assert!(t.elapsed() < Duration::from_secs(1), "{:?}", t.elapsed());
    // Hung helper threads are capped: more than `max_in_flight` are refused at once.
    let _ = run(&b, get("https://api.example.com/"));
    let t = Instant::now();
    assert_eq!(
        run(&b, get("https://api.example.com/")).unwrap_err(),
        BrokerError::Network
    );
    assert!(t.elapsed() < Duration::from_millis(100));
}

#[test]
fn call_deadline_caps_the_request_time() {
    let (b, _) = make(BrokerPolicy::default(), |_| {
        std::thread::sleep(Duration::from_secs(3));
        ok("late")
    });
    let t = Instant::now();
    let mut call = CallBudget::new(b.policy(), Duration::from_millis(200));
    assert_eq!(
        b.request(&mut call, get("https://api.example.com/"))
            .unwrap_err(),
        BrokerError::Timeout
    );
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn shutdown_ends_a_pending_wait() {
    let m = PluginManifest::from_toml(MANIFEST).unwrap();
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h: Box::new(|_| {
            std::thread::sleep(Duration::from_secs(3));
            ok("")
        }),
    });
    let stop = Arc::new(AtomicBool::new(false));
    let b = Broker::new(
        &m,
        mock,
        None,
        BrokerPolicy::default(),
        Arc::new(|s: &str| s.into()),
        stop.clone(),
    )
    .unwrap();
    let s2 = stop.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        s2.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let t = Instant::now();
    assert!(run(&b, get("https://api.example.com/")).is_err());
    assert!(t.elapsed() < Duration::from_secs(1));
}

#[test]
fn no_broker_without_http_section() {
    let m = PluginManifest::from_toml("name = \"p\"\nversion = \"1\"\napi = 2\n").unwrap();
    let mock = Arc::new(Mock {
        seen: Mutex::default(),
        h: Box::new(|_| ok("")),
    });
    assert!(
        Broker::new(
            &m,
            mock,
            None,
            BrokerPolicy::default(),
            Arc::new(|s: &str| s.into()),
            Arc::new(AtomicBool::new(false))
        )
        .is_none()
    );
}

#[test]
fn address_ranges() {
    let no = [
        "127.0.0.1",
        "127.9.9.9",
        "10.0.0.1",
        "172.16.0.1",
        "172.31.255.255",
        "192.168.1.1",
        "169.254.169.254",
        "100.64.0.1",
        "100.127.255.255",
        "0.0.0.0",
        "0.1.2.3",
        "224.0.0.1",
        "255.255.255.255",
        "240.0.0.1",
        "192.0.2.1",
        "198.51.100.1",
        "203.0.113.1",
        "198.18.0.1",
        "192.0.0.1",
        "::",
        "::1",
        "fe80::1",
        "fc00::1",
        "fd12:3456::1",
        "ff02::1",
        "::ffff:127.0.0.1",
        "::ffff:10.1.2.3",
        "::ffff:169.254.169.254",
        "2001:db8::1",
        "64:ff9b::7f00:1",
        "64:ff9b::a9fe:a9fe",
        "2002:7f00:1::",
        "2002:0a00:0001::",
        "fec0::1",
    ];
    for a in no {
        assert!(
            !ip_is_public(a.parse::<IpAddr>().unwrap()),
            "{a} must be refused"
        );
    }
    for a in [
        "1.1.1.1",
        "8.8.8.8",
        "93.184.216.34",
        "172.32.0.1",
        "100.63.255.255",
        "2606:4700:4700::1111",
        "2001:4860:4860::8888",
        "64:ff9b::808:808",
    ] {
        assert!(
            ip_is_public(a.parse::<IpAddr>().unwrap()),
            "{a} must be allowed"
        );
    }
}

/// The real transport refuses names that resolve to a non-public address, before any
/// connection (no network needed: `localhost` resolves locally).
#[cfg(feature = "http")]
#[test]
fn real_transport_refuses_loopback_resolution() {
    let tr = neil_plugin::transport::ReqwestTransport::new(false);
    let t = Instant::now();
    let r = tr.send(
        WireRequest {
            method: "GET".into(),
            url: "https://localhost/".parse().unwrap(),
            headers: vec![],
            body: None,
        },
        Duration::from_secs(5),
        1000,
    );
    assert!(matches!(r, Err(TransportError::Network(_))), "{r:?}");
    assert!(t.elapsed() < Duration::from_secs(5));
    // Plain http is refused by the client itself.
    let r = tr.send(
        WireRequest {
            method: "GET".into(),
            url: "http://example.com/".parse().unwrap(),
            headers: vec![],
            body: None,
        },
        Duration::from_secs(5),
        1000,
    );
    assert!(r.is_err());
}
