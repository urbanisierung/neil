mod common;
use common::*;
use neil_core::Light;
use neil_ui::info::{DASH, session_info, short_tokens};
use neil_ui::view::Tone;
use neil_ui::{PrInfo, SessionDetail};
use neil_vt::context::parse_context_usage;

fn detail() -> SessionDetail {
    SessionDetail {
        now: 1_000,
        environment: Some("default".into()),
        ..Default::default()
    }
}

fn pr(n: u64, at: i64) -> PrInfo {
    PrInfo {
        repo: "acme/api".into(),
        number: n,
        updated_at: at,
        ..Default::default()
    }
}

#[test]
fn unknown_fields_are_dashes_never_guesses() {
    let mut v = view("s1", Light::Yellow, "working", None);
    v.facts.context = None;
    let i = session_info(&v, &SessionDetail::default(), None);
    let env: Vec<_> = i.environment.iter().map(|f| (f.label, f.shown())).collect();
    assert_eq!(env[0], ("Environment", DASH));
    assert_eq!(env[1], ("Repository", "acme/api"));
    assert_eq!(env[2], ("Branch", DASH));
    assert_eq!(i.connectors.shown(), DASH);
    assert!(!i.connectors.why.is_empty());
    assert_eq!(i.context.pct_used, None);
    assert!(i.context.rows.is_empty());
    assert!(i.context.source.contains("/context"));
    assert!(i.pr.is_none());
}

#[test]
fn status_line_percent_without_breakdown() {
    let mut v = view("s1", Light::Yellow, "working", None);
    v.facts.context = neil_rules::ContextUsage::resolve(None, Some(42));
    let i = session_info(&v, &detail(), None);
    assert_eq!(i.context.pct_used, Some(42));
    assert_eq!(i.context.totals, None);
    assert!(i.context.is_estimate);
    assert!(i.context.source.starts_with("estimate"));
    assert_eq!(i.environment[0].shown(), "default");
}

#[test]
fn context_breakdown_from_seen_report() {
    let v = view("s1", Light::Yellow, "working", None);
    let c = parse_context_usage(
        "opus · 70k/200k tokens (35%)\n System tools: 13.4k tokens (6.7%)\n Free space: 85k (42.6%)\n",
    )
    .unwrap();
    let i = session_info(&v, &detail(), Some(&(c, 880)));
    assert_eq!(i.context.pct_used, Some(35));
    assert_eq!(i.context.totals.as_deref(), Some("70k / 200k tokens"));
    assert_eq!(i.context.source, "/context, 2m ago");
    let r = &i.context.rows;
    assert_eq!(
        (r[0].key, r[0].tokens.as_str(), r[0].pct.as_str()),
        ("tools", "13.4k", "6.7%")
    );
    assert_eq!(r[1].key, "free");
    assert_eq!(r[1].width, 0.0, "free space is the bar background");
}

#[test]
fn newest_pr_with_title_diff_and_failing_checks() {
    let v = view("s1", Light::Red, "working", None);
    let mut d = detail();
    let mut new = pr(12, 50);
    new.title = Some("Add info panel".into());
    new.additions = Some(120);
    new.deletions = Some(7);
    new.checks = Some("failure".into());
    new.checks_failing = Some(7);
    new.head_ref = Some("feat/info".into());
    d.prs = vec![pr(3, 10), new];
    let i = session_info(&v, &d, None);
    let p = i.pr.unwrap();
    assert_eq!(p.number, 12);
    assert_eq!(p.title.as_deref(), Some("Add info panel"));
    assert_eq!((p.additions, p.deletions), (Some(120), Some(7)));
    assert_eq!(p.ci.as_deref(), Some("7 failing"));
    assert_eq!(p.ci_tone, Tone::Attention);
    assert_eq!(p.more, 1);
    assert_eq!(i.environment[2].shown(), "feat/info");
}

#[test]
fn pr_without_snapshot_details() {
    let v = view("s1", Light::Yellow, "working", None);
    let mut d = detail();
    d.prs = vec![pr(4, 1)];
    let p = session_info(&v, &d, None).pr.unwrap();
    assert_eq!((p.title, p.additions, p.ci), (None, None, None));
}

#[test]
fn token_short_form() {
    assert_eq!(short_tokens(611), "611");
    assert_eq!(short_tokens(13_400), "13.4k");
    assert_eq!(short_tokens(200_000), "200k");
    assert_eq!(short_tokens(1_000_000), "1M");
}

#[test]
fn shortcut_and_palette_toggle_the_panel() {
    use neil_ui::{Action, KeyChord, Keymap, Mode};
    let km = Keymap::defaults();
    let c = KeyChord::from_key_name("S", false, true, false);
    assert_eq!(km.resolve(&c, &Mode::Normal), Some(Action::ToggleInfo));
    assert_eq!(km.key_for(&Action::ToggleInfo).as_deref(), Some("Shift+S"));
    assert_eq!(Action::parse("session_info"), Some(Action::ToggleInfo));
}

#[test]
fn opencode_session_shows_agent_and_unsupported_context() {
    let mut v = view("s1", Light::Yellow, "working", None);
    v.facts.context = neil_rules::ContextUsage::resolve(None, Some(42)); // never shown for an agent without screen signals
    v.agent = neil_core::Agent::Opencode;
    let i = session_info(&v, &detail(), None);
    let agent = i.environment.iter().find(|f| f.label == "Agent").unwrap();
    assert_eq!(agent.shown(), "opencode");
    assert_eq!(i.context.pct_used, None);
    assert!(
        i.context.source.contains("not supported"),
        "{}",
        i.context.source
    );
    let c = view("s2", Light::Yellow, "working", None);
    let i = session_info(&c, &detail(), None);
    assert_eq!(
        i.environment
            .iter()
            .find(|f| f.label == "Agent")
            .unwrap()
            .shown(),
        "claude"
    );
}

#[test]
fn sidebar_badges_only_non_claude_agents() {
    use neil_board::BoardFilter;
    let c = cfg();
    let mut o = view("s1", Light::Yellow, "working", None);
    o.agent = neil_core::Agent::Opencode;
    let b = board(
        &c,
        &[o, view("s2", Light::Green, "working", None)],
        BoardFilter::default(),
    );
    let rows = neil_ui::view::fleet_rows(&b, None);
    let get = |id: &str| {
        rows.iter()
            .find(|r| r.id.as_ref().is_some_and(|x| x.as_str() == id))
            .unwrap()
    };
    assert_eq!(get("s1").agent, Some(neil_core::Agent::Opencode));
    assert_eq!(get("s2").agent, None);
}
