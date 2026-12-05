use neil_runner::feedback::*;

fn env() -> EnvFacts {
    EnvFacts::new(&["web", "gui"], true, Some("2.1.4 (Claude Code)"))
}

fn draft(text: &str) -> Draft {
    Draft {
        kind: Kind::Bug,
        title: "crash on start".into(),
        text: text.into(),
        include_env: true,
    }
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut o = Vec::new();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            o.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            o.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(o).unwrap()
}

#[test]
fn url_has_template_labels_and_fields() {
    let b = build(&draft("it dies"), &env(), None);
    assert!(b.url.starts_with("https://github.com/urbanisierung/neil/issues/new?template=bug.yml&labels=bug&title=crash%20on%20start&description=it%20dies&environment="));
    assert_eq!(Kind::Feature.issue_label(), "enhancement");
    assert_eq!(Kind::Improvement.issue_label(), "idea");
    assert_eq!(Kind::parse("idea"), Some(Kind::Improvement));
    assert_eq!(Kind::parse("nope"), None);
}

#[test]
fn environment_is_exactly_the_allowlist() {
    let lines = env().lines();
    assert_eq!(
        lines,
        vec![
            format!("Neil: {}", env!("CARGO_PKG_VERSION")),
            "Build features: web, gui".to_string(),
            format!("OS: {} ({})", std::env::consts::OS, std::env::consts::ARCH),
            "claude CLI: 2.1.4".to_string(),
            "GUI: on".to_string(),
        ]
    );
}

#[test]
fn claude_output_keeps_only_the_version() {
    let e = EnvFacts::new(
        &[],
        false,
        Some("/home/alice/bin/claude 2.0.9 (Claude Code) alice@x.io"),
    );
    let t = e.text();
    assert!(t.contains("claude CLI: 2.0.9"));
    assert!(!t.contains("alice"));
    let e = EnvFacts::new(&[], false, Some("garbage"));
    assert!(e.text().contains("claude CLI: not found"));
    assert!(e.text().contains("Build features: none"));
}

#[test]
fn env_is_left_out_when_unchecked() {
    let mut d = draft("x");
    d.include_env = false;
    let b = build(&d, &env(), None);
    assert!(b.environment.is_none());
    assert!(!b.url.contains("environment="));
    assert!(!b.preview().contains("Neil:"));
}

#[test]
fn user_text_is_scrubbed() {
    let d = draft(
        "token ghp_abcdefghijklmnop1234 mail me bob@example.com at /home/bob/work/secret-repo \
         clone https://bob:hunter2@git.example.com/x.git password=swordfish /Users/Carol/proj C:\\Users\\Dave\\x",
    );
    let b = build(&d, &env(), Some("/srv/weird/h0me"));
    let all = decode(&b.url);
    for leak in [
        "ghp_abcdefghijklmnop1234",
        "bob@example.com",
        "bob",
        "hunter2",
        "swordfish",
        "Carol",
        "Dave",
        "secret-repo",
    ] {
        assert!(!all.contains(leak), "{leak} leaked: {all}");
    }
    let s = b.scrubbed.summary();
    assert!(
        s.contains("secrets")
            && s.contains("emails")
            && s.contains("home paths")
            && s.contains("url credentials"),
        "{s}"
    );
}

#[test]
fn real_home_dir_is_scrubbed() {
    let b = build(
        &draft("see /srv/weird/h0me/notes.txt"),
        &env(),
        Some("/srv/weird/h0me"),
    );
    assert!(decode(&b.url).contains("see [path hidden]"));
}

#[test]
fn only_allowlisted_facts_and_own_text_reach_the_url() {
    // Sentinels in every place Neil could read from must never appear.
    let b = build(&draft("hello"), &env(), Some("/home/sentinel_user"));
    let all = decode(&b.url);
    let user = std::env::var("USER").unwrap_or_default();
    let host = std::env::var("HOSTNAME").unwrap_or_default();
    for s in [user, host] {
        if s.len() > 3 {
            assert!(!all.contains(&s), "{s} in {all}");
        }
    }
    let cwd = std::env::current_dir().unwrap().display().to_string();
    assert!(!all.contains(&cwd));
    // Exactly: title, description, environment fields.
    let q = b.url.split_once('?').unwrap().1;
    let keys: Vec<_> = q.split('&').map(|p| p.split_once('=').unwrap().0).collect();
    assert_eq!(
        keys,
        ["template", "labels", "title", "description", "environment"]
    );
}

#[test]
fn long_text_is_cut_to_fit_with_a_note() {
    let big = "ä".repeat(20_000);
    let b = build(&draft(&big), &env(), None);
    assert!(b.url.len() <= MAX_URL, "{}", b.url.len());
    assert!(b.truncated);
    assert!(
        b.description.ends_with(
            TRUNCATED_NOTE
                .trim_start_matches('\n')
                .trim_start_matches('\n')
        )
    );
    assert!(b.preview().contains("cut by Neil"));
}

#[test]
fn title_is_one_line_and_short() {
    let mut d = draft("x");
    d.title = format!("first\nsecond {}", "a".repeat(300));
    let b = build(&d, &env(), None);
    assert_eq!(b.title, "first");
    d.title = "b".repeat(300);
    assert_eq!(build(&d, &env(), None).title.chars().count(), MAX_TITLE);
}

#[test]
fn preview_matches_the_link() {
    let b = build(&draft("line one\nline two"), &env(), None);
    let p = b.preview();
    assert!(p.contains("Title: crash on start"));
    assert!(p.contains("Label: bug"));
    assert!(p.contains("line one\nline two"));
    assert!(p.contains(&env().text()));
    assert!(decode(&b.url).contains("line one\nline two"));
}

#[test]
fn ai_data_holds_only_note_kind_and_env() {
    let d = ai_data(
        Kind::Bug,
        "crash, mail me@x.org, see /home/jane/app, key sk-ant-api03-abcdefghijklmnopqrstuvwxyz",
        Some(&env()),
        Some("/home/jane"),
    );
    assert!(d.starts_with("kind: Bug\nnote: "));
    assert!(!d.contains("me@x.org") && !d.contains("jane") && !d.contains("sk-ant"));
    assert!(d.contains("Neil: ") && d.contains("claude CLI: 2.1.4"));
    let none = ai_data(Kind::Feature, "", None, None);
    assert_eq!(none, "kind: Feature request\n");
    assert!(ai_prompt(&d).contains("untrusted"));
}

#[test]
fn ai_note_is_cut() {
    let d = ai_data(Kind::Bug, &"a".repeat(5000), None, None);
    assert!(d.len() < MAX_NOTE + 40);
}

#[test]
fn template_uses_only_the_scrubbed_note() {
    let t = template(Kind::Bug, "Palette dies\nmail a@b.co", None);
    assert_eq!(t.title, "Palette dies");
    assert!(t.body.contains("**What happened**") && !t.body.contains("a@b.co"));
    assert!(t.hidden.contains("emails"));
    assert_eq!(template(Kind::Feature, "", None).title, "Feature request");
}

#[test]
fn parse_ai_is_strict_and_scrubs_again() {
    let ok = parse_ai(
        r#"{"title":"Crash\nsecond line","body":"see /home/jane/x and a@b.co"}"#,
        Some("/home/jane"),
    )
    .unwrap();
    assert_eq!(ok.title, "Crash");
    assert!(!ok.body.contains("jane") && !ok.body.contains("a@b.co"));
    assert!(parse_ai("not json", None).is_err());
    assert!(parse_ai(r#"{"title":"t","body":"b","x":1}"#, None).is_err());
    assert!(parse_ai(r#"{"title":" ","body":"b"}"#, None).is_err());
    let long = format!(r#"{{"title":"t","body":"{}"}}"#, "x".repeat(9000));
    assert!(parse_ai(&long, None).unwrap().body.len() <= MAX_BODY);
}

#[test]
fn agent_draft_is_scrubbed_capped_and_roundtrips() {
    let d = AgentDraft::new(
        Kind::Bug,
        "claude\u{1b}[31m <x>",
        "Title here\nbody mail a@b.co \u{7}bell\n/root/secret",
        100,
        None,
    )
    .unwrap();
    assert_eq!(d.title, "Title here");
    assert!(!d.body.contains("a@b.co") && !d.body.contains("secret") && !d.body.contains('\u{7}'));
    assert_eq!(d.agent, "claude31m x");
    assert_eq!(AgentDraft::from_json(&d.to_json()), Some(d));
    assert!(AgentDraft::new(Kind::Bug, "a", "  \n ", 1, None).is_none());
    let big = AgentDraft::new(Kind::Feature, "a", &"y".repeat(100_000), 1, None).unwrap();
    assert!(big.body.len() <= MAX_BODY && big.title.chars().count() <= MAX_TITLE);
    assert!(AgentDraft::from_json("{\"id\":1}").is_none());
}
