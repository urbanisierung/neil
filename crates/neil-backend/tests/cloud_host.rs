#![cfg(unix)]
//! `cloud_host` against a stub `claude` (a shell script): no real CLI, no login.
use neil_backend::*;
use neil_core::cloud_api::Unavailable;
use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Mutex, MutexGuard},
    time::Duration,
};

/// Tests that write an executable stub and spawn it run one at a time. Linux refuses to exec a
/// file while any process holds it open for writing, and a child forked by a concurrent test in
/// the window between our `write` and its `exec` inherits that descriptor: the spawn then fails
/// with ETXTBSY ("executable file busy"). Same fix as `neil-narro`'s `FORKS`.
static FORKS: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    FORKS.lock().unwrap_or_else(|e| e.into_inner())
}

const A: &str = "session_01AAAAAAAAAAAAAAAAAAAAAA";
const B: &str = "session_01BBBBBBBBBBBBBBBBBBBBBB";
const NOW: i64 = 1_796_382_000; // 2026-12-04T11:00:00Z
const DAY: i64 = 86_400;

/// A stub that answers each request line with `reply` (a shell fragment; `$id` is the request
/// id, `$n` the request number, `$line` the request) and logs its arguments and environment.
fn stub(dir: &Path, reply: &str) -> CloudHostSpec {
    let bin = dir.join("claude");
    let script = format!(
        "#!/bin/sh\necho \"$@\" > \"{d}/args\"\nenv > \"{d}/env\"\npwd > \"{d}/cwd\"\n\
         echo '{{\"type\":\"system\",\"subtype\":\"init\"}}'\nn=0\n\
         while IFS= read -r line; do\n  n=$((n+1))\n  printf '%s\\n' \"$line\" >> \"{d}/requests\"\n  \
         id=$(printf '%s' \"$line\" | sed 's/.*\"request_id\":\"\\([^\"]*\\)\".*/\\1/')\n  {reply}\ndone\n",
        d = dir.display()
    );
    std::fs::write(&bin, script).unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cwd = dir.join("scratch");
    std::fs::create_dir(&cwd).unwrap();
    CloudHostSpec {
        program: bin.to_string_lossy().into_owned(),
        profile_env: vec![("CLAUDE_CONFIG_DIR".into(), "/profiles/work".into())],
        cwd,
        timeout: Duration::from_secs(10),
    }
}

fn ok(body: &str) -> String {
    format!(
        r#"printf '%s\n' "{{\"type\":\"control_response\",\"response\":{{\"subtype\":\"success\",\"request_id\":\"$id\",\"response\":{}}}}}""#,
        body.replace('"', "\\\"")
    )
}

#[test]
fn command_is_headless_and_carries_only_the_profile_env() {
    let _serial = serial();
    let spec = CloudHostSpec {
        program: "claude".into(),
        profile_env: vec![("CLAUDE_CONFIG_DIR".into(), "/p".into())],
        cwd: "/tmp".into(),
        timeout: Duration::from_secs(1),
    };
    let c = cloud_host_command(
        &spec,
        [
            ("PATH".to_string(), "/usr/bin".to_string()),
            ("ANTHROPIC_API_KEY".to_string(), "SECRET".to_string()),
            ("CLAUDE_CODE_OAUTH_TOKEN".to_string(), "SECRET".to_string()),
        ],
    );
    assert_eq!(
        c.args,
        [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            "--verbose"
        ]
    );
    assert!(
        c.env
            .contains(&("CLAUDE_CONFIG_DIR".to_string(), "/p".to_string()))
    );
    assert!(c.env.iter().any(|(k, _)| k == "PATH"));
    assert!(!format!("{c:?}").contains("SECRET"));
}

#[test]
fn lists_one_page_and_sends_no_user_message() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let body = format!(
        r#"{{"status":"ok","truncated":false,"sessions":[{{"id":"{A}","title":"one","lifecycle_status":"active","worker_status":"running","last_event_at":"2026-12-04T10:59:00Z","repository":"acme/app","current_branch":"claude/x"}},{{"id":"{B}","parent_session_id":"{A}","lifecycle_status":"active","worker_status":"idle","last_event_at":"2026-12-04T10:00:00Z"}}]}}"#
    );
    let spec = stub(d.path(), &ok(&body));
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!((l.pages, l.partial, l.sessions.len()), (1, false, 2));
    assert_eq!(l.sessions[0].state(), "cloud_busy");
    assert_eq!(l.sessions[0].repo.as_deref(), Some("acme/app"));
    assert_eq!(l.sessions[1].parent.as_deref(), Some(A));
    let requests = std::fs::read_to_string(d.path().join("requests")).unwrap();
    assert_eq!(requests.lines().count(), 1);
    assert!(requests.contains(r#""subtype":"list_cloud_sessions""#));
    assert!(!requests.contains(r#""type":"user""#));
    let env = std::fs::read_to_string(d.path().join("env")).unwrap();
    assert!(env.contains("CLAUDE_CONFIG_DIR=/profiles/work"));
    let cwd = std::fs::read_to_string(d.path().join("cwd")).unwrap();
    assert!(cwd.trim().ends_with("scratch"));
}

#[test]
fn follows_the_cursor_and_stops_at_an_old_page() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    // page 1: fresh, cursor c1. page 2: archived only, cursor c2 → stop, partial.
    let p1 = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{A}","lifecycle_status":"active","last_event_at":"2026-12-04T10:59:00Z"}}],"next_cursor":"c1"}}"#
    );
    let p2 = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{B}","lifecycle_status":"archived","last_event_at":"2026-12-04T10:59:00Z"}}],"next_cursor":"c2"}}"#
    );
    let reply = format!("if [ $n -eq 1 ]; then {}; else {}; fi", ok(&p1), ok(&p2));
    let spec = stub(d.path(), &reply);
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!((l.pages, l.partial, l.sessions.len()), (2, true, 2));
    let requests = std::fs::read_to_string(d.path().join("requests")).unwrap();
    let second = requests.lines().nth(1).unwrap();
    assert!(second.contains(r#""cursor":"c1""#));
    assert_eq!(requests.lines().count(), 2);
}

#[test]
fn page_cap_and_repeated_cursor_end_the_poll() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let p = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{A}","lifecycle_status":"active","last_event_at":"2026-12-04T10:59:00Z"}}],"next_cursor":"c$n"}}"#
    );
    let spec = stub(d.path(), &ok(&p));
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!(
        (l.pages, l.partial, l.sessions.len()),
        (neil_core::cloud_api::MAX_PAGES, true, 1)
    );

    let d = tempfile::tempdir().unwrap();
    let same = p.replace("c$n", "same");
    let spec = stub(d.path(), &ok(&same));
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!((l.pages, l.partial), (2, true));
}

#[test]
fn unavailable_no_answer_and_missing_binary() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let spec = stub(
        d.path(),
        &ok(r#"{"status":"unavailable","reason":"policy"}"#),
    );
    assert_eq!(
        list_cloud_sessions(&spec, NOW, DAY),
        Err(CloudHostError::Unavailable(Unavailable::Policy))
    );

    // an old CLI: reads the request, answers nothing
    let d = tempfile::tempdir().unwrap();
    let mut spec = stub(d.path(), ":");
    spec.timeout = Duration::from_millis(300);
    assert_eq!(
        list_cloud_sessions(&spec, NOW, DAY),
        Err(CloudHostError::NoAnswer)
    );

    // a CLI that exits at once
    let d = tempfile::tempdir().unwrap();
    let spec = stub(d.path(), "exit 1");
    assert_eq!(
        list_cloud_sessions(&spec, NOW, DAY),
        Err(CloudHostError::NoAnswer)
    );

    let d = tempfile::tempdir().unwrap();
    let mut spec = stub(d.path(), ":");
    spec.program = d.path().join("absent").to_string_lossy().into_owned();
    assert!(matches!(
        list_cloud_sessions(&spec, NOW, DAY),
        Err(CloudHostError::Spawn(_))
    ));
}
