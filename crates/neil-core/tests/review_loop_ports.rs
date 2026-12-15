//! Review loop contract types and mocks: names round trip, mocks record and never block.
use neil_core::review_loop::*;

#[test]
fn state_names_round_trip() {
    let names: Vec<_> = LoopState::ALL.iter().map(|s| s.as_str()).collect();
    assert_eq!(
        names,
        [
            "copilot_wait",
            "copilot_findings",
            "fixing",
            "copilot_clean",
            "slack_posted",
            "slack_wait",
            "slack_findings",
            "slack_replied",
            "done",
            "capped",
            "unknown"
        ]
    );
    for s in LoopState::ALL {
        assert_eq!(LoopState::parse(s.as_str()), Some(s));
        assert_eq!(s.to_string(), s.as_str());
    }
    assert_eq!(LoopState::parse("Done"), None);
    assert_eq!(LoopState::parse(""), None);
    assert!(LoopState::Done.is_final() && LoopState::Capped.is_final());
    assert!(!LoopState::Fixing.is_final());
    for s in Step::ALL {
        assert_eq!(Step::parse(s.as_str()), Some(s));
    }
}

fn finding(text: &str) -> Finding {
    Finding {
        source: FindingSource::Slack,
        author: "dana".into(),
        path: "src/lib.rs".into(),
        line: 12,
        text: text.into(),
    }
}

#[test]
fn thread_mock_records_and_scripts() {
    let t = MockThread::new();
    let th = t.post_root("#reviews", "please review").unwrap();
    assert_eq!(th, ThreadRef::new("#reviews", "1700000000.000001"));
    t.push_look(Ok(Looked {
        findings: vec![finding("1. rename x")],
        cursor: "1700000001.000001".into(),
    }));
    let l = t.look(&th, "").unwrap();
    assert_eq!(l.findings.len(), 1);
    // Queue empty: nothing new, cursor kept.
    let l = t.look(&th, &l.cursor).unwrap();
    assert!(l.findings.is_empty());
    assert_eq!(l.cursor, "1700000001.000001");
    t.fail_next(PortError::Failed("down".into()));
    assert_eq!(
        t.reply(&th, "fixed").unwrap_err(),
        PortError::Failed("down".into())
    );
    t.reply(&th, "fixed").unwrap();
    let calls = t.calls();
    assert_eq!(calls.len(), 5);
    assert!(matches!(&calls[0], MockCall::PostRoot { channel, .. } if channel == "#reviews"));
    assert!(matches!(&calls[4], MockCall::Reply { text, .. } if text == "fixed"));
}

#[test]
fn session_mock_records_and_fails() {
    let s = MockSession::default();
    assert_eq!(s.is_idle("s1"), None);
    s.set_idle(Some(true));
    assert_eq!(s.is_idle("s1"), Some(true));
    s.send_brief("s1", "fix these").unwrap();
    s.set_fail(Some(PortError::Capped("rate".into())));
    assert!(s.send_brief("s1", "again").is_err());
    assert_eq!(s.calls().len(), 2);
    assert_eq!(PortError::Capped("rate".into()).to_string(), "rate");
}

#[test]
fn ports_are_object_safe_and_send() {
    fn takes(_: &dyn ThreadPort, _: &dyn SessionPort) {}
    takes(&MockThread::new(), &MockSession::idle());
    fn is_send<T: Send + Sync>() {}
    is_send::<MockThread>();
    is_send::<MockSession>();
}
