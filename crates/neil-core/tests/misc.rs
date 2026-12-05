use neil_core::*;

#[test]
fn light_worst() {
    let d = LightRank::default_rank();
    assert_eq!(
        d.worst([Light::Green, Light::Yellow, Light::Grey]),
        Light::Yellow
    );
    assert_eq!(d.worst([]), Light::Grey);
    let custom = LightRank::from_config(&[
        Light::Grey,
        Light::Green,
        Light::Pending,
        Light::Unknown,
        Light::Yellow,
        Light::Blue,
        Light::Red,
    ])
    .unwrap();
    assert_eq!(custom.worst([Light::Red, Light::Green]), Light::Green);
    assert!(LightRank::from_config(&[Light::Red]).is_err());
    assert!("blue".parse::<Light>().unwrap() == Light::Blue);
}

#[test]
fn ids() {
    assert!("a/b".parse::<RepoSlug>().is_ok());
    for bad in ["", "a", "a/", "/b", "a/b/c", "a b/c", "../x"] {
        assert!(bad.parse::<RepoSlug>().is_err(), "{bad}");
    }
    assert_ne!(SessionId::new(), SessionId::new());
    assert_eq!(
        serde_json::to_string(&"a/b".parse::<RepoSlug>().unwrap()).unwrap(),
        "\"a/b\""
    );
    assert!(serde_json::from_str::<RepoSlug>("\"nope\"").is_err());
}

#[tokio::test]
async fn bus_two_subscribers() {
    let bus = EventBus::new(8);
    let (mut a, mut b) = (bus.subscribe(), bus.subscribe());
    bus.publish(Event {
        id: 1,
        session_id: SessionId::new(),
        ts: time::OffsetDateTime::now_utc(),
        kind: "x".into(),
        data: serde_json::Value::Null,
    });
    assert_eq!(a.recv().await.unwrap().kind, "x");
    assert_eq!(b.recv().await.unwrap().id, 1);
}

#[test]
fn claude_install_hint_is_the_native_installer() {
    // `npm install -g @anthropic-ai/claude-code` is deprecated: `claude doctor` warns about a
    // leftover npm install. The native installer is the supported way.
    let hint = neil_core::integrations::CLAUDE_INSTALL;
    assert!(!hint.contains("npm"), "{hint}");
    assert!(hint.contains("https://claude.ai/install."), "{hint}");
}
