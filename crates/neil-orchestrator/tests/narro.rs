//! Browser checks end to end through the orchestrator with the fake Narro adapter.
mod common;
use common::*;
use neil_board::Surface;
use neil_narro::{CheckKind, FakeNarro, FakeStep, Finding, NarroError, Severity, Verdict};
use neil_orchestrator::{
    OrchError,
    narro::{EV_REQUESTED, EV_RESULT},
};
use std::sync::Arc;

fn on() -> neil_core::config::Config {
    let mut c = cfg();
    let n = c.integrations.narro.as_mut().unwrap();
    n.enabled = true;
    n.allowed_hosts = vec!["localhost".into(), "*.preview.dev".into()];
    c
}

fn err(rule: &str) -> Finding {
    Finding {
        rule: rule.into(),
        severity: Severity::Error,
        step: 0,
        url: "http://localhost:5173/".into(),
        evidence: "TypeError: token ghp_abcdefghijklmnopqrstuvwxyz0123456789 is undefined".into(),
    }
}

async fn session(h: &H) -> neil_core::SessionId {
    h.o.spawn(req("build the settings page")).await.unwrap()
}

fn kinds(h: &H, id: &neil_core::SessionId) -> Vec<(String, serde_json::Value)> {
    h.db.events_since(id, 0)
        .unwrap()
        .into_iter()
        .filter(|e| e.kind.starts_with("narro."))
        .map(|e| (e.kind, e.data))
        .collect()
}

#[tokio::test]
async fn ui_test_stores_result_event_and_screenshot_file() {
    let h = harness(on(), vec![]);
    let dir = tempfile::tempdir().unwrap();
    let fake = Arc::new(FakeNarro::new([FakeStep::Ok(vec![err("console-error")])]));
    h.o.set_narro(fake.clone(), dir.path().to_path_buf());
    let id = session(&h).await;

    let r =
        h.o.narro_check(
            &id,
            CheckKind::UiTest,
            "http://localhost:5173/",
            Surface::Local,
        )
        .await
        .unwrap();
    assert_eq!(r.verdict, Verdict::Failed);
    assert_eq!(r.summary.errors, 1);
    assert_eq!(r.shots.len(), 1);
    assert!(r.shots[0].starts_with(dir.path().canonicalize().unwrap()));
    assert!(r.shots[0].is_file());

    let ev = kinds(&h, &id);
    assert_eq!(ev.len(), 2);
    assert_eq!(ev[0].0, EV_REQUESTED);
    assert_eq!(ev[1].0, EV_RESULT);
    let d = &ev[1].1;
    assert_eq!(d["verdict"], "failed");
    assert_eq!(d["kind"], "ui_test");
    assert_eq!(
        d["shots"].as_array().unwrap().len(),
        1,
        "paths only in the DB"
    );
    let ev_text = d.to_string();
    assert!(
        !ev_text.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "evidence redacted"
    );
    assert!(!ev_text.contains("iVBOR"), "no image bytes in the DB");
    assert_eq!(
        fake.seen(),
        [(CheckKind::UiTest, "http://localhost:5173/".into())]
    );
}

#[tokio::test]
async fn screenshot_passes_and_is_kept() {
    let h = harness(on(), vec![]);
    let dir = tempfile::tempdir().unwrap();
    h.o.set_narro(Arc::new(FakeNarro::default()), dir.path().to_path_buf());
    let id = session(&h).await;
    let r =
        h.o.narro_check(
            &id,
            CheckKind::Screenshot,
            "https://pr-7.preview.dev/",
            Surface::Local,
        )
        .await
        .unwrap();
    assert_eq!(r.verdict, Verdict::Passed);
    assert_eq!(r.shots.len(), 1);
}

#[tokio::test]
async fn refused_without_running_anything() {
    let dir = tempfile::tempdir().unwrap();
    // Off in config (the shipped example).
    let h = harness(cfg(), vec![]);
    let fake = Arc::new(FakeNarro::default());
    h.o.set_narro(fake.clone(), dir.path().to_path_buf());
    let id = session(&h).await;
    assert!(matches!(
        h.o.narro_check(
            &id,
            CheckKind::Screenshot,
            "http://localhost/",
            Surface::Local
        )
        .await,
        Err(OrchError::Denied(_))
    ));
    assert!(!h.o.narro_enabled());

    // On, but: no adapter installed.
    let h = harness(on(), vec![]);
    let id = session(&h).await;
    assert!(matches!(
        h.o.narro_check(
            &id,
            CheckKind::Screenshot,
            "http://localhost/",
            Surface::Local
        )
        .await,
        Err(OrchError::Denied(_))
    ));

    let fake = Arc::new(FakeNarro::default());
    h.o.set_narro(fake.clone(), dir.path().to_path_buf());
    for via in [Surface::Web, Surface::Remote] {
        assert!(matches!(
            h.o.narro_check(&id, CheckKind::UiTest, "http://localhost/", via)
                .await,
            Err(OrchError::Denied(_))
        ));
    }
    for url in [
        "https://evil.com/",
        "http://pr-1.preview.dev/", // plain http off loopback
        "file:///etc/passwd",
        "https://user:pw@pr-1.preview.dev/",
        "--headed",
    ] {
        assert!(
            matches!(
                h.o.narro_check(&id, CheckKind::UiTest, url, Surface::Local)
                    .await,
                Err(OrchError::Narro(NarroError::Target(_)))
            ),
            "{url}"
        );
    }
    let ghost = neil_core::SessionId::new();
    assert!(
        h.o.narro_check(
            &ghost,
            CheckKind::UiTest,
            "http://localhost/",
            Surface::Local
        )
        .await
        .is_err()
    );
    assert!(fake.seen().is_empty(), "nothing ran");
    assert!(kinds(&h, &id).is_empty(), "nothing written");
}

#[tokio::test]
async fn adapter_failure_and_escaping_paths_end_as_error_results() {
    let h = harness(on(), vec![]);
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(outside.path(), neil_narro::DEMO_PNG).unwrap();
    let fake = Arc::new(FakeNarro::new([
        FakeStep::Err(NarroError::Spawn("narro: not found".into())),
        FakeStep::EscapingShot(outside.path().to_path_buf()),
    ]));
    h.o.set_narro(fake, dir.path().to_path_buf());
    let id = session(&h).await;
    for _ in 0..2 {
        let r =
            h.o.narro_check(&id, CheckKind::UiTest, "http://localhost/", Surface::Local)
                .await
                .unwrap();
        assert_eq!(r.verdict, Verdict::Error);
        assert!(r.shots.is_empty());
        assert!(r.error.is_some());
    }
    let ev = kinds(&h, &id);
    assert_eq!(ev.iter().filter(|(k, _)| k == EV_RESULT).count(), 2);
    let leaked = outside.path().display().to_string();
    assert!(
        ev.iter()
            .all(|(_, d)| !d["shots"].to_string().contains(&leaked)),
        "never stored"
    );
    // The busy mark was released after each run.
    assert!(
        h.o.narro_check(
            &id,
            CheckKind::Screenshot,
            "http://localhost/",
            Surface::Local
        )
        .await
        .is_ok()
    );
}
