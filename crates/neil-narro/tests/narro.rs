use neil_narro::*;
use proptest::prelude::*;

fn hosts() -> Vec<String> {
    ["localhost", "127.0.0.1", "app.example.com", "*.preview.dev"]
        .map(String::from)
        .to_vec()
}

#[test]
fn target_accepts_allowed_hosts_only() {
    for ok in [
        "https://app.example.com/",
        "https://app.example.com:8443/a?b=c#d",
        "http://localhost:5173/login",
        "http://127.0.0.1:3000",
        "https://pr-12.preview.dev/x",
    ] {
        assert!(TargetUrl::new(ok, &hosts()).is_ok(), "{ok}");
    }
    for bad in [
        "",
        "ftp://app.example.com/",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "http://app.example.com/", // plain http off loopback
        "https://evil.com/",       // not allowed
        "https://preview.dev/",    // wildcard needs a subdomain
        "https://xpreview.dev/",   // suffix, not a subdomain
        "https://app.example.com.evil.com/",
        "https://user:pw@app.example.com/",
        "https://app.example.com@evil.com/",
        "https://APP.example.com/",
        "https://app.example.com/ space",
        "https://app.example.com/\n",
        "https://app.example.com:0/",
        "https://app.example.com:99999/",
        "https://app.example.com:/",
        "-https://app.example.com/",
        "https://app.example.com\\@evil.com/",
    ] {
        assert!(TargetUrl::new(bad, &hosts()).is_err(), "{bad:?}");
    }
    assert!(
        TargetUrl::new("http://localhost/", &[]).is_err(),
        "empty allowlist denies"
    );
    let long = format!("https://app.example.com/{}", "a".repeat(3000));
    assert!(TargetUrl::new(&long, &hosts()).is_err());
}

#[test]
fn viewport_bounds() {
    assert_eq!(
        Viewport::parse("1280x720").unwrap(),
        Viewport { w: 1280, h: 720 }
    );
    for bad in [
        "",
        "1280",
        "x720",
        "10x10",
        "99999x10",
        "1280x720x1",
        "-1x5",
        "1e3x720",
    ] {
        assert!(Viewport::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn shapes_render_fixed_argv() {
    let url = TargetUrl::new("https://app.example.com/", &hosts()).unwrap();
    let cap = NarroShape::Capture {
        url: url.clone(),
        out: ShotName(1),
        viewport: Viewport::default(),
        full_page: true,
        delay_ms: 99_999,
    };
    assert_eq!(
        cap.render(),
        [
            "capture-website",
            "https://app.example.com/",
            "--output",
            "shot-1.png",
            "--width",
            "1280",
            "--height",
            "800",
            "--delay",
            "30000",
            "--full-page"
        ]
    );
    let st = NarroShape::ExploreStart {
        url,
        viewport: Viewport::default(),
    };
    let argv = st.render();
    assert!(argv.contains(&"--json".to_string()));
    assert!(
        !argv
            .iter()
            .any(|a| a == "--headed" || a == "--auth" || a == "--connect")
    );
    for s in [cap, st, NarroShape::ExploreStopLast] {
        deny_scan(&s.render()).unwrap();
    }
    let stop = NarroShape::ExploreStop {
        id: ExploreId::new("a1_b-2").unwrap(),
    };
    assert_eq!(stop.render(), ["explore", "stop", "--session", "a1_b-2"]);
    assert!(ExploreId::new("--auth").is_err());
    assert!(ExploreId::new("a/b").is_err());
}

#[test]
fn deny_scan_refuses_unknown_and_forbidden() {
    let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(deny_scan(&v(&["explore", "start", "https://a/", "--headed"])).is_err());
    assert!(deny_scan(&v(&["explore", "ask", "hi"])).is_err());
    assert!(deny_scan(&v(&["capture-website", "-o", "x"])).is_err());
    assert!(deny_scan(&v(&["capture-website", "https://a/\u{7}"])).is_err());
}

proptest! {
    /// Whatever a user types, an accepted target renders into argv that passes the scan
    /// and keeps the URL as exactly one positional value that is not an option.
    #[test]
    fn any_accepted_url_renders_safely(s in "\\PC{0,80}") {
        let raw = format!("https://app.example.com/{s}");
        if let Ok(u) = TargetUrl::new(&raw, &hosts()) {
            let argv = NarroShape::ExploreStart { url: u.clone(), viewport: Viewport::default() }.render();
            prop_assert!(deny_scan(&argv).is_ok());
            prop_assert_eq!(argv.iter().filter(|a| a.as_str() == u.as_str()).count(), 1);
            prop_assert!(!u.as_str().starts_with('-'));
        }
    }

    #[test]
    fn arbitrary_text_never_passes_as_a_target_unless_allowed(s in "\\PC{0,60}") {
        if let Ok(u) = TargetUrl::new(&s, &hosts()) {
            let allowed = hosts().iter().any(|h| {
                h == u.host() || h.strip_prefix("*.").is_some_and(|x| u.host().ends_with(&format!(".{x}")))
            });
            prop_assert!(allowed);
        }
    }
}

#[test]
fn findings_parse_and_verdict() {
    let json = r##"[
      {"rule":"slow-step","severity":"warning","step":1,"url":"https://a/","evidence":"2.1 s"},
      {"rule":"console-error","severity":"error","step":0,"url":"https://a/","evidence":"TypeError: x\u0007 is undefined","selector":"#a","ref":"e3"},
      {"rule":"a11y:label","severity":"info","step":0,"url":"https://a/","evidence":"input has no label"}
    ]"##;
    let f = parse_findings(json).unwrap();
    assert_eq!(f.len(), 3);
    assert!(!f[1].evidence.contains('\u{7}'), "control chars cleaned");
    assert_eq!(Verdict::of(&f), Verdict::Failed);
    let s = Summary::of(&f);
    assert_eq!((s.errors, s.warnings, s.infos), (1, 1, 1));
    assert_eq!(s.top[0].rule, "console-error", "errors first");
    assert_eq!(Verdict::of(&f[..1]), Verdict::Passed);
    assert!(parse_findings("{}").is_err());
    assert!(parse_findings(r#"[{"rule":"x","severity":"fatal"}]"#).is_err());
    let long = format!(
        r#"[{{"rule":"x","severity":"info","evidence":"{}"}}]"#,
        "é".repeat(500)
    );
    assert!(
        parse_findings(&long).unwrap()[0].evidence.chars().count()
            <= neil_narro::findings::MAX_RAW_EVIDENCE + 1
    );
}

#[test]
fn check_shot_keeps_only_pngs_inside_the_run_dir() {
    let d = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let ok = d.path().join("shot-1.png");
    std::fs::write(&ok, fake::DEMO_PNG_FOR_TESTS).unwrap();
    assert!(check_shot(d.path(), &ok).is_ok());
    let txt = d.path().join("shot-2.png");
    std::fs::write(&txt, b"not a png").unwrap();
    assert!(check_shot(d.path(), &txt).is_err());
    let name = d.path().join("evil.png");
    std::fs::write(&name, fake::DEMO_PNG_FOR_TESTS).unwrap();
    assert!(check_shot(d.path(), &name).is_err());
    let outside = other.path().join("shot-1.png");
    std::fs::write(&outside, fake::DEMO_PNG_FOR_TESTS).unwrap();
    assert!(check_shot(d.path(), &outside).is_err());
    #[cfg(unix)]
    {
        let link = d.path().join("shot-3.png");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        assert!(check_shot(d.path(), &link).is_err(), "links are refused");
    }
    assert!(check_shot(d.path(), &d.path().join("shot-9.png")).is_err());
}

#[cfg(unix)]
#[test]
fn check_shot_refuses_a_fifo_without_opening_it() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("shot-4.png");
    let st = std::process::Command::new("mkfifo")
        .arg(&p)
        .status()
        .unwrap();
    assert!(st.success());
    // Would block forever if it were opened.
    assert!(check_shot(d.path(), &p).is_err());
}

mod fake {
    pub const DEMO_PNG_FOR_TESTS: &[u8] = neil_narro::DEMO_PNG;
}

#[tokio::test]
async fn fake_writes_a_png_and_scripts_findings() {
    let d = tempfile::tempdir().unwrap();
    let f = FakeNarro::new([FakeStep::Ok(vec![Finding {
        rule: "page-error".into(),
        severity: Severity::Error,
        step: 0,
        url: "https://a/".into(),
        evidence: "x".into(),
    }])]);
    let job = Job {
        kind: CheckKind::UiTest,
        url: TargetUrl::new("https://app.example.com/", &hosts()).unwrap(),
        viewport: Viewport::default(),
        full_page: false,
        work_dir: d.path().to_path_buf(),
    };
    let o = f.run(&job).await.unwrap();
    assert_eq!(o.findings.len(), 1);
    assert!(check_shot(d.path(), &o.shots[0]).is_ok());
    assert_eq!(f.seen().len(), 1);
}

#[test]
fn numeric_last_label_is_refused() {
    let allowed = vec!["*.0.10".to_string(), "127.0.0.1".to_string()];
    assert!(TargetUrl::new("https://1.0.10/", &allowed).is_err());
    assert!(TargetUrl::new("http://127.0.0.1:8080/", &allowed).is_ok());
}

#[test]
fn query_is_dropped_for_display_and_off_allowlist_hosts_are_found() {
    let u = TargetUrl::new("https://app.example.com/a?code=s3cret#x", &hosts()).unwrap();
    assert_eq!(u.without_query(), "https://app.example.com/a");
    let f = |url: &str| Finding {
        rule: "request-failed".into(),
        severity: Severity::Warning,
        step: 1,
        url: url.into(),
        evidence: String::new(),
    };
    let found = off_allowlist(
        &[
            f("https://app.example.com/x"),
            f("https://evil.test/steal"),
            f("http://169.254.169.254/latest"),
            f("https://u@EVIL.test./y"),
            f("about:blank"),
            f(""),
        ],
        &hosts(),
    );
    assert_eq!(found, ["169.254.169.254", "evil.test"]);
}
