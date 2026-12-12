//! Watches (docs/WATCHES.md, lane `tui12-watch`): a service's output becomes row state
//! through a parser; a bad state needs you once (`service.needs`). Fake `kubectl` and
//! `docker` scripts print recorded demo output (namespace `demo`, pods `widgets-*`).
#![cfg(unix)]

use neil_core::kind::State;
use neil_orchestrator::service::{Host, Mode, Spec};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const FIX: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../neil-core/tests/fixtures/watch"
);

fn until(max: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + max;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    f()
}

/// A fake program `name` in `bin` that prints fixture `file` line by line (`pause` between
/// lines), then waits `hold` seconds and exits with `code`.
fn fake(bin: &Path, name: &str, file: &str, pause: &str, hold: u32, code: i32) -> PathBuf {
    let p = bin.join(name);
    std::fs::write(
        &p,
        format!(
            "#!/bin/sh\nwhile IFS= read -r l; do printf '%s\\n' \"$l\"; sleep {pause}; done < {FIX}/{file}\nsleep {hold}\nexit {code}\n"
        ),
    )
    .unwrap();
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
    p
}

fn host(bin: &Path) -> Host {
    Host::with_env(
        None,
        vec![("PATH".into(), format!("{}:/usr/bin:/bin", bin.display()))],
    )
}

#[test]
fn kubectl_watch_goes_bad_and_needs_you() {
    let bin = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    fake(bin.path(), "kubectl", "kubectl_pods_w.txt", "0.05", 30, 0);
    let h = host(bin.path());
    let spec = Spec {
        argv: ["kubectl", "get", "pods", "-n", "demo", "-w"]
            .map(String::from)
            .to_vec(),
        name: Some("pods".into()),
        ..Default::default()
    };
    h.start(1, spec, dir.path()).unwrap();
    assert!(
        until(Duration::from_secs(10), || h
            .view(1)
            .and_then(|v| v.watch)
            .is_some_and(
                |w| w.state == State::Failed && w.text.contains("CrashLoop")
            )),
        "{:?}",
        h.view(1).and_then(|v| v.watch)
    );
    let v = h.view(1).unwrap();
    assert!(v.running() && v.needs());
    let w = v.watch.unwrap();
    assert_eq!(w.text, "3 pods · 2 ready · 1 CrashLoopBackOff · 1 restart");
    assert_eq!(w.rows.len(), 3);
    assert_eq!(v.name.as_deref(), Some("pods"));
    // Stopped: no longer needs you, the last reading stays for Details.
    h.stop(1);
    let v = h.view(1).unwrap();
    assert!(!v.needs());
    assert!(v.watch.is_some());
}

#[test]
fn needs_is_announced_once_per_bad_turn() {
    let bin = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    fake(bin.path(), "kubectl", "kubectl_pods_w.txt", "0.02", 30, 0);
    let bus = neil_core::EventBus::new(256);
    let mut rx = bus.subscribe();
    let h = Host::with_env(
        Some(bus.clone()),
        vec![(
            "PATH".into(),
            format!("{}:/usr/bin:/bin", bin.path().display()),
        )],
    );
    let spec = Spec {
        argv: ["kubectl", "get", "pods", "-w"].map(String::from).to_vec(),
        ..Default::default()
    };
    h.start(7, spec, dir.path()).unwrap();
    assert!(until(Duration::from_secs(10), || h
        .view(7)
        .is_some_and(|v| v.needs())));
    std::thread::sleep(Duration::from_millis(300));
    let mut needs = 0;
    while let Ok(e) = rx.try_recv() {
        if e.kind == "service.needs" {
            assert_eq!(e.data["activity"], 7);
            needs += 1;
        }
    }
    assert_eq!(needs, 1);
}

#[test]
fn once_rollout_ok_and_compose_bad() {
    let bin = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    fake(bin.path(), "kubectl", "kubectl_rollout_ok.txt", "0", 0, 0);
    fake(bin.path(), "docker", "docker_compose_ps.txt", "0", 0, 0);
    let h = host(bin.path());
    let roll = Spec {
        argv: [
            "kubectl",
            "rollout",
            "status",
            "deploy/widgets-api",
            "-n",
            "demo",
        ]
        .map(String::from)
        .to_vec(),
        mode: Mode::Once,
        ..Default::default()
    };
    h.start(1, roll, dir.path()).unwrap();
    let compose = Spec {
        argv: ["docker", "compose", "ps"].map(String::from).to_vec(),
        mode: Mode::Once,
        ..Default::default()
    };
    h.start(2, compose, dir.path()).unwrap();
    assert!(until(Duration::from_secs(10), || {
        [1, 2]
            .iter()
            .all(|i| h.view(*i).is_some_and(|v| !v.running()))
    }));
    let r = h.view(1).unwrap();
    assert_eq!(r.watch.as_ref().unwrap().state, State::Ok);
    assert!(!r.needs());
    let c = h.view(2).unwrap();
    let w = c.watch.as_ref().unwrap();
    assert_eq!(w.text, "3 containers · 1 up · 2 bad (unhealthy)");
    assert!(c.needs(), "exit 0, but the containers are bad");
}

#[test]
fn rules_on_a_plain_command() {
    let bin = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let h = host(bin.path());
    let spec = Spec {
        argv: [
            "sh",
            "-c",
            "echo 'widgets: listening on :8080'; sleep 0.2; echo 'widgets: ERROR db down'; sleep 30",
        ]
        .map(String::from)
        .to_vec(),
        fail: vec!["ERROR".into()],
        ok: vec!["listening on".into()],
        ..Default::default()
    };
    h.start(3, spec, dir.path()).unwrap();
    assert!(until(Duration::from_secs(10), || h
        .view(3)
        .is_some_and(|v| v.needs())));
    assert_eq!(
        h.view(3).unwrap().watch.unwrap().text,
        "widgets: ERROR db down"
    );
}

#[test]
fn spec_round_trips_with_the_watch_fields() {
    let c = neil_core::commands::Command {
        name: "logs".into(),
        argv: vec!["kubectl".into(), "logs".into(), "-f".into()],
        project: None,
        cwd: Some("~/src/widgets".into()),
        mode: neil_core::commands::Mode::Watch,
        parser: Some("rules".into()),
        ok: vec![],
        fail: vec!["(?i)panic".into()],
        source: neil_core::commands::Source::User,
    };
    let s = Spec::of_command(&c, Some("acme/widgets".into()));
    let back = Spec::parse(&s.to_json()).unwrap();
    assert_eq!(back, s);
    assert_eq!(back.parser(), neil_core::watch::Parser::Rules);
    neil_core::plan::check_item_spec(&s.to_json()).unwrap();
}
