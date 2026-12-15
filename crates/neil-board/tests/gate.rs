use neil_board::*;
use neil_core::{
    ConfigError, Light, LightRank,
    config::{GuardCeiling, load_str},
};
use neil_rules::SessionFacts;

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &[
        "view",
        "answer",
        "send_line",
        "compact",
        "archive",
        "spawn",
        "terminate",
    ],
    shapes: &[],
    fields: &["id", "title", "light", "state", "repo", "unread", "pinned"],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn board() -> Board {
    let mk = |i: &str, p: Option<&str>| SessionView {
        facts: SessionFacts {
            id: i.parse().unwrap(),
            repo: Some("acme/api".into()),
            status: "running".into(),
            state: "SECRETSTATE".into(),
            light: Light::Red,
            age_secs: 1,
            unread: 7,
            context: None,
            blocked_children: 0,
        },
        parent: p.map(|p| p.parse().unwrap()),
        title: format!("title-{i}"),
        overlay: Overlay {
            pinned: true,
            ..Default::default()
        },
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Default::default(),
        agent: Default::default(),
        discovered: false,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    };
    build(&BoardInput {
        cfg: &load_str(include_str!("../../../examples/neil.toml")).unwrap(),
        user_groups: &[],
        rank: &LightRank::default_rank(),
        sessions: &[mk("a", None), mk("b", Some("a"))],
        now: 0,
        filter: BoardFilter::default(),
    })
}

#[test]
fn default_and_disabled_deny() {
    let g = Gate::default();
    for v in [Verb::View, Verb::Answer, Verb::Terminate] {
        assert!(!g.allow(Surface::Web, v) && !g.allow(Surface::Remote, v));
        assert!(g.allow(Surface::Local, v));
    }
    assert!(g.redact(Surface::Web, &board()).is_null());
    // example config: surfaces disabled → verbs denied even though listed
    let c = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    let g = Gate::from_config(&c, &CEIL).unwrap();
    assert!(!g.allow(Surface::Remote, Verb::Answer));
    assert!(g.redact(Surface::Remote, &board()).is_null());
}

#[test]
fn only_allowlisted_fields_nested() {
    let mut c = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    c.surface.web.enabled = true;
    c.surface.web.fields = vec!["title".into(), "light".into()];
    c.surface.web.verbs = vec!["view".into()];
    let g = Gate::from_config(&c, &CEIL).unwrap();
    assert!(g.allow(Surface::Web, Verb::View) && !g.allow(Surface::Web, Verb::Answer));
    let j = g.redact(Surface::Web, &board()).to_string();
    for banned in [
        "SECRETSTATE",
        "acme/api",
        "\"unread\"",
        "\"id\"",
        "\"state\"",
        "\"repo\"",
        "needs_me",
        "\"pinned\"",
    ] {
        assert!(!j.contains(banned), "{banned} leaked: {j}");
    }
    assert!(j.contains("title-b") && j.contains("\"light\""));
    let local = Gate::default().redact(Surface::Local, &board()).to_string();
    assert!(local.contains("SECRETSTATE") && local.contains("acme/api"));
}

#[test]
fn widening_rejected() {
    let mut c = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    let small = GuardCeiling {
        verbs: &["view"],
        ..CEIL
    };
    c.surface.remote.verbs = vec!["answer".into()];
    assert!(matches!(
        Gate::from_config(&c, &small),
        Err(ConfigError::WidensGuard { .. })
    ));
    c.surface.remote.verbs = vec![];
    c.surface.web.fields = vec!["secret_field".into()];
    assert!(matches!(
        Gate::from_config(&c, &CEIL),
        Err(ConfigError::WidensGuard { .. })
    ));
}

#[test]
fn send_cloud_is_local_only() {
    let mut c = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    assert_eq!(Verb::parse("send_cloud"), Some(Verb::SendCloud));
    assert!(Gate::default().allow(Surface::Local, Verb::SendCloud));
    let wide = GuardCeiling {
        verbs: &[
            "view",
            "answer",
            "send_line",
            "compact",
            "archive",
            "spawn",
            "terminate",
            "send_cloud",
        ],
        ..CEIL
    };
    c.surface.web.enabled = true;
    c.surface.web.verbs = vec!["send_cloud".into()];
    // even a ceiling that lists it cannot open it on a remote surface
    assert!(matches!(
        Gate::from_config(&c, &wide),
        Err(ConfigError::WidensGuard { .. })
    ));
    c.surface.web.verbs = vec!["view".into()];
    let g = Gate::from_config(&c, &wide).unwrap();
    assert!(!g.allow(Surface::Web, Verb::SendCloud));
    assert!(!g.allow(Surface::Remote, Verb::SendCloud));
    assert!(g.allow(Surface::Local, Verb::SendCloud));
}

#[test]
fn grant_is_local_only() {
    let mut c = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    assert_eq!(Verb::parse("grant"), Some(Verb::Grant));
    assert!(Verb::Grant.local_only());
    assert!(Gate::default().allow(Surface::Local, Verb::Grant));
    assert!(!Gate::default().allow(Surface::Web, Verb::Grant));
    let wide = GuardCeiling {
        verbs: &["view", "answer", "grant"],
        ..CEIL
    };
    for remote in [false, true] {
        let s = if remote {
            &mut c.surface.remote
        } else {
            &mut c.surface.web
        };
        s.enabled = true;
        s.verbs = vec!["grant".into()];
        // Even a ceiling that lists it cannot open it on a remote surface.
        assert!(matches!(
            Gate::from_config(&c, &wide),
            Err(ConfigError::WidensGuard { .. })
        ));
        let s = if remote {
            &mut c.surface.remote
        } else {
            &mut c.surface.web
        };
        s.verbs = vec!["view".into(), "answer".into()];
    }
    let g = Gate::from_config(&c, &wide).unwrap();
    assert!(!g.allow(Surface::Web, Verb::Grant));
    assert!(!g.allow(Surface::Remote, Verb::Grant));
    assert!(g.allow(Surface::Local, Verb::Grant));
}
