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
    // the list, then the usage of the login, then the runs of its scheduled tasks
    assert_eq!(requests.lines().count(), 3);
    assert!(
        requests
            .lines()
            .nth(2)
            .unwrap()
            .contains(r#""only_runs":true"#)
    );
    // the stub answers the plain list to the runs request: not taken for runs
    assert_eq!(
        l.runs,
        Some(neil_core::cloud_routines::RunsAnswer::Unsupported)
    );
    assert!(requests.contains(r#""subtype":"list_cloud_sessions""#));
    assert!(
        requests
            .lines()
            .nth(1)
            .unwrap()
            .contains(r#""subtype":"get_usage""#)
    );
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
    assert_eq!(requests.lines().count(), 4); // two pages, usage, runs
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

#[test]
fn usage_and_rate_limit_events_ride_along() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let list = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{A}","lifecycle_status":"active","last_event_at":"2026-12-04T10:59:00Z"}}]}}"#
    );
    let usage = r#"{"rate_limits_available":true,"subscription_type":"enterprise","rate_limits":{"five_hour":null,"spend":{"percent":42.5,"used":{"amount_minor":4250,"exponent":2,"currency":"USD"},"limit":{"amount_minor":10000,"exponent":2}}}}"#;
    let event = r#"printf '%s\n' '{"type":"rate_limit_event","rate_limit_info":{"status":"allowed_warning","rateLimitType":"overage","resetsAt":1796385600}}'"#;
    let reply = format!(
        "if [ $n -eq 1 ]; then {event}; {}; else {}; fi",
        ok(&list),
        ok(usage)
    );
    let spec = stub(d.path(), &reply);
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!(l.sessions.len(), 1);
    let u = neil_core::limits::usage_from_value(l.usage.as_ref().unwrap());
    assert_eq!(u.spend.unwrap().percent, Some(42.5));
    assert_eq!(l.live.len(), 1);
    assert_eq!(l.live[0].limit_type.as_deref(), Some("overage"));
    assert_eq!(l.live[0].resets_at, Some(1_796_385_600));
}

#[test]
fn a_cli_without_get_usage_still_lists() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let list = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{A}","lifecycle_status":"active","last_event_at":"2026-12-04T10:59:00Z"}}]}}"#
    );
    // answers the list, an error envelope to the usage request
    let err = r#"printf '%s\n' "{\"type\":\"control_response\",\"response\":{\"subtype\":\"error\",\"request_id\":\"$id\",\"error\":\"unknown\"}}""#;
    let reply = format!("if [ $n -eq 1 ]; then {}; else {err}; fi", ok(&list));
    let spec = stub(d.path(), &reply);
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert_eq!((l.sessions.len(), l.usage.is_none()), (1, true));

    // never answers the usage request: the list comes back within the short usage wait
    let d = tempfile::tempdir().unwrap();
    let reply = format!("if [ $n -eq 1 ]; then {}; fi", ok(&list));
    let mut spec = stub(d.path(), &reply);
    spec.timeout = Duration::from_millis(400);
    let t = std::time::Instant::now();
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    assert!(l.usage.is_none() && t.elapsed() < Duration::from_secs(5));
}

#[test]
fn runs_of_scheduled_tasks_ride_along() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let list = format!(
        r#"{{"status":"ok","sessions":[{{"id":"{A}","lifecycle_status":"active","last_event_at":"2026-12-04T10:59:00Z"}}]}}"#
    );
    let runs = format!(
        r#"{{"status":"ok","only_runs":true,"sessions":[{{"id":"{B}","title":"Nightly","trigger_id":"trig_01ABCDEFGH","worker_status":"idle","created_at":"2026-12-04T02:00:00Z","summary":{{"status_category":"failed"}}}}]}}"#
    );
    let reply = format!(
        "case $n in 1) {};; 2) {};; *) {};; esac",
        ok(&list),
        ok("{}"),
        ok(&runs)
    );
    let spec = stub(d.path(), &reply);
    let l = list_cloud_sessions(&spec, NOW, 3 * DAY).unwrap();
    let Some(neil_core::cloud_routines::RunsAnswer::Ok(r)) = l.runs else {
        panic!("{:?}", l.runs)
    };
    assert_eq!(r.len(), 1);
    assert_eq!(neil_core::cloud_routines::verdict(&r[0]), "failed");
    // the list itself is not mixed with the runs
    assert_eq!(l.sessions.len(), 1);
}

#[test]
fn transcript_reads_one_page() {
    let _serial = serial();
    let d = tempfile::tempdir().unwrap();
    let body = r#"{"entries":[{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"run npm login"}]}}],"next_cursor":"c1"}"#;
    let spec = stub(d.path(), &ok(body));
    let p = cloud_transcript(&spec, A, 50).unwrap();
    assert_eq!(p.last_assistant().unwrap().text, "run npm login");
    let requests = std::fs::read_to_string(d.path().join("requests")).unwrap();
    assert_eq!(requests.lines().count(), 1);
    assert!(requests.contains(r#""subtype":"get_cloud_session_transcript""#));
    assert!(requests.contains(&format!(r#""session_id":"{A}""#)));
    assert!(!requests.contains(r#""type":"user""#));

    // a bad id starts no process
    let d = tempfile::tempdir().unwrap();
    let spec = stub(d.path(), &ok(body));
    assert!(cloud_transcript(&spec, "../x", 50).is_err());
    assert!(!d.path().join("args").exists());
}

/// Track B (enterprise PLAN B2): a CLI that exits before its `init` line (old flags) is an
/// unsupported version, not a silent failure.
#[test]
fn helper_exit_before_initialize_is_unsupported() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("claude");
    std::fs::write(
        &bin,
        "#!/bin/sh\necho 'error: unknown option' >&2\nexit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    let spec = CloudHostSpec {
        program: bin.to_string_lossy().into_owned(),
        profile_env: vec![],
        cwd: dir.path().to_path_buf(),
        timeout: Duration::from_secs(10),
    };
    assert_eq!(
        list_cloud_sessions(&spec, NOW, DAY),
        Err(CloudHostError::Unavailable(Unavailable::Unsupported))
    );
}
