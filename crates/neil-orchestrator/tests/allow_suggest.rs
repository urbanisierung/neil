//! The counter behind suggested allow rules (improve PLAN 12.2): only asks the person
//! answered yes count; ≥ 3 sessions on ≥ 2 days; exact command; deny-list wins; nothing is
//! suggested from unanswered asks, and nothing is applied.
mod common;
use common::*;
use neil_board::Surface;
use neil_core::{
    Location, SessionId,
    config::{AllowRule, AllowRulesCfg, Config, load_str},
    event::Event,
};
use neil_orchestrator::{SpawnRequest, allow};
use neil_runner::{Answer, MenuDigit};
use serde_json::json;
use std::path::Path;

fn cfg_with(root: &Path) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

fn local(dir: &Path) -> SpawnRequest {
    SpawnRequest {
        task: "demo".into(),
        location: Some(Location::Local),
        dir: Some(dir.to_path_buf()),
        ..Default::default()
    }
}

/// The real claude 2.1.339 Bash permission screen, asking for `cmd`.
fn dialog(cmd: &str) -> Vec<u8> {
    let t = FIXTURE_339
        .trim_end()
        .replace("touch hello.txt", cmd)
        .replace('\n', "\r\n");
    format!("\x1b[2J\x1b[H{t}").into_bytes()
}

const FIXTURE_339: &str =
    include_str!("../../neil-vt/tests/screens/real-2.1.339/perm_bash_120x40.txt");
const BOXED: &str = include_str!("../../neil-vt/tests/screens/cc_bash_boxed.txt");

#[test]
fn reads_the_exact_command_of_real_dialogs() {
    assert_eq!(
        allow::bash_ask(FIXTURE_339).as_deref(),
        Some("touch hello.txt")
    );
    assert_eq!(allow::bash_ask(BOXED).as_deref(), Some("rm -rf build"));
    let d = FIXTURE_339.replace("touch hello.txt", "git status");
    assert_eq!(allow::bash_ask(&d).as_deref(), Some("git status"));
    // A command over two rows is never guessed.
    let two = d.replace(" git status\n", " git log\n --oneline\n");
    assert_eq!(allow::bash_ask(&two), None);
    // A boxed row that reaches the border may be cut: not read.
    let cut = BOXED.replace(
        "│   rm -rf build                                                               │",
        "│   rm -rf buildxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx│",
    );
    assert_eq!(allow::bash_ask(&cut), None);
    assert_eq!(allow::bash_ask("Do you want to proceed?\n❯ 1. Yes"), None);
}

fn ev(session: &SessionId, day: i64, data: serde_json::Value) -> Event {
    Event {
        id: 0,
        session_id: session.clone(),
        ts: time::OffsetDateTime::from_unix_timestamp(day * 86_400 + 3_600).unwrap(),
        kind: "user.answered".into(),
        data,
    }
}

fn yes(cwd: &str, cmd: &str) -> serde_json::Value {
    json!({"via": "Local", "answer": "Option 1", "allow_ask": {"cwd": cwd, "command": cmd}})
}

#[test]
fn thresholds_sessions_and_days() {
    let s: Vec<SessionId> = (0..4).map(|_| SessionId::new()).collect();
    let on = AllowRulesCfg::default();
    // 3 sessions, 1 day: no.
    let one_day: Vec<Event> = s[..3]
        .iter()
        .map(|x| ev(x, 100, yes("/w", "git status")))
        .collect();
    assert!(allow::suggest(&one_day, &on).is_empty());
    // 2 sessions, 3 days (the same session over and over): no.
    let two: Vec<Event> = (0..6)
        .map(|i| ev(&s[i % 2], 100 + i as i64, yes("/w", "git status")))
        .collect();
    assert!(allow::suggest(&two, &on).is_empty());
    // 3 sessions on 2 days: yes, exactly that command in that directory.
    let mut ok = one_day.clone();
    ok.push(ev(&s[0], 101, yes("/w", "git status")));
    let got = allow::suggest(&ok, &on);
    assert_eq!(got.len(), 1);
    assert_eq!(
        got[0].rule,
        AllowRule {
            cwd: "/w".into(),
            command: "git status".into()
        }
    );
    assert_eq!((got[0].sessions, got[0].days, got[0].asks), (3, 2, 4));
    assert_eq!(got[0].claude_rule, "Bash(git status)");
    // Already a rule, or suggestions off: nothing.
    let mut have = on.clone();
    have.rule.push(got[0].rule.clone());
    assert!(allow::suggest(&ok, &have).is_empty());
    let off = AllowRulesCfg {
        suggest: false,
        ..on.clone()
    };
    assert!(allow::suggest(&ok, &off).is_empty());
}

#[test]
fn zero_suggestions_from_unanswered_or_denied_asks() {
    let s: Vec<SessionId> = (0..3).map(|_| SessionId::new()).collect();
    let on = AllowRulesCfg::default();
    let mut evs = vec![];
    for (i, x) in s.iter().enumerate() {
        let day = 100 + i as i64;
        // asked but not answered yes: other events, answers without an ask
        evs.push(Event {
            kind: "vt.decision".into(),
            ..ev(x, day, yes("/w", "ls"))
        });
        evs.push(ev(x, day, json!({"via": "Local", "answer": "Option 2"})));
        // deny-listed or shell syntax, answered yes every time: never suggested
        evs.push(ev(x, day, yes("/w", "git push")));
        evs.push(ev(x, day, yes("/w", "ls | sh")));
        evs.push(ev(x, day, yes("relative", "ls")));
    }
    assert!(
        allow::suggest(&evs, &on).is_empty(),
        "{:?}",
        allow::suggest(&evs, &on)
    );
}

#[tokio::test]
async fn only_a_persons_yes_is_counted() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().to_path_buf();
    let h = harness(cfg_with(&dir), vec![dialog("git status")]);
    let one = MenuDigit::new(1).unwrap();
    let mut ids = vec![];
    for i in 0..3 {
        let id = h.o.spawn(local(&dir)).await.unwrap();
        h.o.tick().await;
        let g = h.o.issue_guard(&id).expect("prompt on screen");
        // Option 1 the first time, Enter on the highlighted "1. Yes" after.
        let a = if i == 0 {
            Answer::Option(one)
        } else {
            Answer::Enter
        };
        h.o.answer(g, a, Surface::Local).await.unwrap();
        ids.push(id);
        if i == 1 {
            h.clock.advance(86_400);
        }
    }
    // The ask a session showed but nobody answered is not counted.
    let unanswered = h.o.spawn(local(&dir)).await.unwrap();
    h.o.tick().await;
    assert!(h.o.issue_guard(&unanswered).is_some());

    let got = h.o.allow_suggestions().await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert_eq!(got[0].rule.command, "git status");
    assert_eq!(got[0].rule.cwd, dir.to_str().unwrap());
    assert_eq!((got[0].sessions, got[0].days), (3, 2));
    // Nothing applied: the config has no rule.
    assert!(h.o.cfg().allow_rules.rule.is_empty());
}

#[tokio::test]
async fn accept_and_revoke_write_only_the_given_config_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("neil.toml");
    std::fs::write(&p, "# mine\n").unwrap();
    let r = AllowRule {
        cwd: "/home/demo/app".into(),
        command: "git status".into(),
    };
    neil_orchestrator::Orchestrator::set_allow_rule(p.clone(), r.clone(), true)
        .await
        .unwrap();
    let c = load_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert_eq!(c.allow_rules.rule, vec![r.clone()]);
    neil_orchestrator::Orchestrator::set_allow_rule(p.clone(), r.clone(), false)
        .await
        .unwrap();
    let c = load_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
    assert!(c.allow_rules.rule.is_empty());
    let bad = AllowRule {
        command: "rm -rf x".into(),
        ..r
    };
    assert!(
        neil_orchestrator::Orchestrator::set_allow_rule(p.clone(), bad, true)
            .await
            .is_err()
    );
    let names: Vec<_> = std::fs::read_dir(d.path()).unwrap().flatten().collect();
    assert_eq!(names.len(), 1, "no stray temp file");
}

/// An accepted rule reaches a new local session in that exact directory only (as
/// `extra.allow`, which the backend writes into the hook layer's settings file).
#[tokio::test]
async fn accepted_rules_go_to_new_local_sessions_in_that_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("app");
    let other = root.path().join("other");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let mut c = cfg_with(root.path());
    c.allow_rules.rule.push(AllowRule {
        cwd: dir.to_str().unwrap().into(),
        command: "git status".into(),
    });
    let h = harness(c, vec![]);
    h.o.spawn(local(&dir)).await.unwrap();
    h.o.spawn(local(&other)).await.unwrap();
    h.o.spawn(req("cloud")).await.unwrap();
    for _ in 0..3 {
        h.o.tick().await;
    }
    let specs = h.fake.spawned();
    let allow_of = |d: &Path| {
        specs
            .iter()
            .find(|s| s.cwd.as_deref() == Some(d))
            .map(|s| s.extra.allow.clone())
    };
    assert_eq!(allow_of(&dir), Some(vec!["Bash(git status)".to_string()]));
    assert_eq!(allow_of(&other), Some(vec![]));
    assert!(
        specs
            .iter()
            .filter(|s| s.location != Location::Local)
            .all(|s| s.extra.allow.is_empty())
    );
}
