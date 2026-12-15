#![cfg(unix)]
//! Session grants end to end (TUI round 3, E9; `docs/GRANTS.md`): a fake hook client
//! (`grants::hook_client`, what `neil hook-grant` runs) against a running orchestrator.
//! A matching call is allowed; a call that differs in one pinned value, comes from another
//! session or nonce, or comes after expiry or revoke gets no answer (the normal prompt).
mod common;
use common::*;
use neil_board::Surface;
use neil_core::{
    Location, SessionId,
    config::{Config, load_str},
};
use neil_orchestrator::{
    SpawnRequest,
    grants::{self, PRE_ALLOW, Pin, Spec},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use tokio_util::sync::CancellationToken;

const TOOL: &str = "mcp__demo__post";
const TOKEN: &str = "ghp_0123456789abcdefghij0123456789abcdef";
/// Claude Code 2.1.345's MCP permission prompt, as read in a real terminal.
const PROMPT: &str = "\x1b[2J\x1b[H Tool use\r\n demo \u{2014} Post Tool: (MCP)\r\n\r\n channel: \"C123\"\r\n text: \"secret plan\"\r\n\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. Yes, and don't ask again for demo \u{2014} Post commands in /work\r\n   3. No\r\n\r\n tab to amend · ctrl+x r to report unwanted prompt · esc to cancel";

fn cfg_with(root: &Path, extra: &str) -> Config {
    let src = format!(
        "{}\n[profiles.work]\nwork_dirs = [{:?}]\n{extra}",
        include_str!("../../../examples/neil.toml").replace(
            "default_environment = \"default\"",
            "default_environment = \"default\"\ndefault_profile = \"work\""
        ),
        root.to_str().unwrap()
    );
    load_str(&src).unwrap()
}

async fn wait_for(what: &str, ms: u64, mut f: impl FnMut() -> bool) {
    let t = Instant::now();
    while !f() {
        assert!(
            t.elapsed() < Duration::from_millis(ms),
            "timed out waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

struct Run {
    h: H,
    id: SessionId,
    nonce: String,
    gsock: PathBuf,
    work: PathBuf,
    stop: CancellationToken,
    _dirs: tempfile::TempDir,
}

async fn running(extra: &str) -> Run {
    let d = tempfile::tempdir().unwrap();
    let (data, work) = (d.path().join("data"), d.path().join("work"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&work).unwrap();
    let h = harness(cfg_with(d.path(), extra), vec![b"working".to_vec()]);
    h.o.enable_hooks(&data, "/opt/demo/neil".into());
    let stop = CancellationToken::new();
    tokio::spawn(h.o.clone().run(stop.clone()));
    let gsock = data.join("hooks").join(grants::SOCK_NAME);
    wait_for("the grant socket", 5000, || gsock.exists()).await;
    let id =
        h.o.spawn(SpawnRequest {
            task: "demo".into(),
            location: Some(Location::Local),
            dir: Some(work.clone()),
            ..Default::default()
        })
        .await
        .unwrap();
    let layer = h.fake.spawned()[0].extra.hooks.clone().expect("hook layer");
    wait_for("running", 8000, || h.o.screen_text(&id).is_some()).await;
    Run {
        nonce: layer.nonce.to_string(),
        h,
        id,
        gsock,
        work,
        stop,
        _dirs: d,
    }
}

fn hook(event: &str, tool: &str, input: Value) -> Value {
    json!({"session_id": "claude-side-id", "hook_event_name": event, "tool_name": tool,
        "tool_input": input})
}

impl Run {
    /// What the helper prints for `hook`, as session `id` with `nonce`.
    async fn ask_as(&self, id: &str, nonce: &str, hook: &Value) -> Option<&'static str> {
        let (id, nonce, sock) = (id.to_string(), nonce.to_string(), self.gsock.clone());
        let body = hook.to_string();
        tokio::task::spawn_blocking(move || {
            grants::hook_client(&id, &nonce, &sock, &mut body.as_bytes())
        })
        .await
        .unwrap()
    }
    async fn ask(&self, hook: &Value) -> Option<&'static str> {
        self.ask_as(self.id.as_str(), &self.nonce, hook).await
    }
    async fn pre(&self, input: Value) -> Option<&'static str> {
        self.ask(&hook("PreToolUse", TOOL, input)).await
    }
    /// The session shows the MCP prompt and its hook reported the call.
    async fn waiting(&self, input: Value) {
        self.h
            .fake
            .push_output(&self.id, PROMPT.as_bytes())
            .unwrap();
        assert_eq!(
            self.ask(&hook("PermissionRequest", TOOL, input)).await,
            None
        );
        wait_for("the pending call", 2000, || {
            self.h.o.grant_pending(&self.id).is_some()
        })
        .await;
        // The hook report and the pty bytes travel separately: `create_grant` also needs the
        // whole prompt (down to its footer) parsed on the screen.
        wait_for("the prompt on screen", 5000, || {
            self.h
                .o
                .screen_text(&self.id)
                .is_some_and(|t| t.contains("esc to cancel"))
        })
        .await;
        // And the session's rule state must have followed it (the guard `create_grant` takes
        // to answer the prompt compares that state; a clock jump leaves it `stalled`).
        wait_for("the session to need the person", 5000, || {
            self.h
                .db
                .get_session(&self.id)
                .is_ok_and(|s| matches!(s.state.as_str(), "needs_me" | "stalled"))
        })
        .await;
    }
    fn spec(&self, pins: Vec<(&str, Value)>) -> Spec {
        Spec {
            session: self.id.clone(),
            tool: TOOL.into(),
            pins: pins
                .into_iter()
                .map(|(p, v)| Pin {
                    pointer: p.into(),
                    value: v,
                })
                .collect(),
            minutes: Some(60),
            max_uses: None,
        }
    }
    fn kinds(&self) -> Vec<String> {
        self.h
            .db
            .events_since(&self.id, 0)
            .unwrap()
            .into_iter()
            .map(|e| e.kind)
            .filter(|k| k.starts_with("grant."))
            .collect()
    }
}

fn call(channel: &str) -> Value {
    json!({"channel": channel, "text": "secret plan"})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn matching_call_is_allowed_everything_else_gets_the_prompt() {
    let r = running("").await;
    // No grant yet: nothing printed.
    assert_eq!(r.pre(call("C123")).await, None);
    r.waiting(call("C123")).await;
    let p = r.h.o.grant_pending(&r.id).unwrap();
    assert_eq!(p.tool, TOOL);
    let line =
        r.h.o
            .create_grant(r.spec(vec![("/channel", json!("C123"))]), Surface::Local)
            .await
            .unwrap();
    assert!(
        line.starts_with("Granted demo · post with channel C123"),
        "{line}"
    );
    assert!(!line.contains("yourself"), "{line}");
    // The waiting prompt was answered "Yes" once: the digit 1, nothing else.
    wait_for("the answer", 2000, || {
        r.h.fake.inputs(&r.id).iter().any(|b| b.as_slice() == b"1")
    })
    .await;
    assert!(r.h.fake.inputs(&r.id).iter().all(|b| b.as_slice() != b"2"));

    assert_eq!(r.pre(call("C123")).await, Some(PRE_ALLOW));
    assert_eq!(
        r.pre(json!({"channel": "C123", "text": "other"})).await,
        Some(PRE_ALLOW),
        "unpinned text is free"
    );
    // One pinned value differs, a different type, missing, another tool.
    assert_eq!(r.pre(call("C124")).await, None);
    assert_eq!(r.pre(json!({"channel": 123})).await, None);
    assert_eq!(r.pre(json!({"text": "x"})).await, None);
    assert_eq!(
        r.ask(&hook("PreToolUse", "mcp__demo__delete", call("C123")))
            .await,
        None
    );
    // A PermissionRequest is never answered, even when a grant matches.
    assert_eq!(
        r.ask(&hook("PermissionRequest", TOOL, call("C123"))).await,
        None
    );
    // Another session, a wrong nonce.
    let other = SessionId::new();
    let h = hook("PreToolUse", TOOL, call("C123"));
    assert_eq!(r.ask_as(other.as_str(), &r.nonce, &h).await, None);
    assert_eq!(
        r.ask_as(r.id.as_str(), "00000000000000000000000000000000", &h)
            .await,
        None
    );
    // Revoked: the normal prompt again.
    let g = r.h.o.live_grants();
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].uses, 2);
    assert!(r.h.o.revoke_grant(&g[0].id).await);
    assert_eq!(r.pre(call("C123")).await, None);
    wait_for("events", 2000, || r.kinds().len() >= 4).await;
    assert_eq!(
        r.kinds(),
        ["grant.created", "grant.used", "grant.used", "grant.revoked"]
    );
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stale_or_spoofed_call_makes_no_grant_and_types_nothing() {
    let r = running("").await;
    r.waiting(call("C123")).await;
    // The session's own process reports another channel (it has the nonce in its env).
    assert_eq!(
        r.ask(&hook("PermissionRequest", TOOL, call("C_OTHER")))
            .await,
        None
    );
    let s = r.spec(vec![("/channel", json!("C_OTHER"))]);
    assert!(r.h.o.create_grant(s, Surface::Local).await.is_err());
    // The MCP prompt was answered; a Bash prompt waits now, the old call is still pending.
    r.waiting(call("C123")).await;
    let bash = "\x1b[2J\x1b[H demo \u{2014} Post Tool: (MCP)\r\n channel: \"C123\"\r\n\u{2500}\u{2500}\u{2500}\u{2500}\r\n Bash command\r\n rm -rf build\r\n\r\n Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. Yes, and don't ask again for rm commands in /work\r\n   3. No\r\n\r\n tab to amend \u{b7} ctrl+x r to report unwanted prompt \u{b7} esc to cancel";
    r.h.fake.push_output(&r.id, bash.as_bytes()).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let s = r.spec(vec![("/channel", json!("C123"))]);
    let e = r.h.o.create_grant(s, Surface::Local).await.unwrap_err();
    assert!(e.contains("not this call"), "{e}");
    assert!(r.h.o.live_grants().is_empty());
    assert!(r.h.fake.inputs(&r.id).iter().all(|b| b.as_slice() != b"1"));
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn expiry_and_use_limit_end_a_grant() {
    let r = running("").await;
    r.waiting(call("C123")).await;
    let mut s = r.spec(vec![("/channel", json!("C123"))]);
    s.minutes = Some(15);
    r.h.o.create_grant(s, Surface::Local).await.unwrap();
    assert_eq!(r.pre(call("C123")).await, Some(PRE_ALLOW));
    r.h.clock.advance(15 * 60);
    assert_eq!(r.pre(call("C123")).await, None, "expired");
    r.waiting(call("C123")).await;
    let mut s = r.spec(vec![("/channel", json!("C123"))]);
    s.max_uses = Some(1);
    r.h.o.create_grant(s, Surface::Local).await.unwrap();
    assert_eq!(r.pre(call("C123")).await, Some(PRE_ALLOW));
    assert_eq!(r.pre(call("C123")).await, None, "used up");
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creation_is_refused_out_of_scope() {
    let r = running("").await;
    let s = |pins| r.spec(pins);
    // No prompt waiting.
    assert!(
        r.h.o
            .create_grant(s(vec![("/channel", json!("C123"))]), Surface::Local)
            .await
            .is_err()
    );
    r.waiting(json!({"channel": "C123", "text": "secret plan", "token": TOKEN}))
        .await;
    // The token-shaped value is not kept, even in memory.
    let p = r.h.o.grant_pending(&r.id).unwrap();
    let tok = p.args.iter().find(|a| a.pin.pointer == "/token").unwrap();
    assert!(!tok.ok && tok.pin.value.is_null());
    for (spec, via) in [
        (s(vec![("/channel", json!("C123"))]), Surface::Web),
        (s(vec![("/channel", json!("C123"))]), Surface::Remote),
        (s(vec![]), Surface::Local),
        (s(vec![("/channel", json!("C999"))]), Surface::Local),
        (s(vec![("/token", json!(TOKEN))]), Surface::Local),
        (
            Spec {
                tool: "mcp__demo__*".into(),
                ..s(vec![("/channel", json!("C123"))])
            },
            Surface::Local,
        ),
        (
            Spec {
                minutes: Some(481),
                ..s(vec![("/channel", json!("C123"))])
            },
            Surface::Local,
        ),
    ] {
        assert!(
            r.h.o.create_grant(spec.clone(), via).await.is_err(),
            "{spec:?} via {via:?}"
        );
    }
    assert!(r.h.o.live_grants().is_empty());
    assert!(r.kinds().is_empty());
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn config_can_only_lower_the_cap_and_can_switch_grants_off() {
    let r = running("[grants]\nmax_minutes = 30\n").await;
    r.waiting(call("C123")).await;
    let mut s = r.spec(vec![("/channel", json!("C123"))]);
    s.minutes = Some(60);
    assert!(r.h.o.create_grant(s.clone(), Surface::Local).await.is_err());
    s.minutes = None;
    r.h.o.create_grant(s, Surface::Local).await.unwrap();
    let g = &r.h.o.live_grants()[0];
    assert_eq!(g.expires_ms - g.created_ms, 30 * 60_000);
    r.stop.cancel();

    let r = running("[grants]\nenabled = false\n").await;
    // Off: the waiting call is not even kept, and nothing can be made.
    r.h.fake.push_output(&r.id, PROMPT.as_bytes()).unwrap();
    assert_eq!(
        r.ask(&hook("PermissionRequest", TOOL, call("C123"))).await,
        None
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(r.h.o.grant_pending(&r.id).is_none());
    let s = r.spec(vec![("/channel", json!("C123"))]);
    assert!(r.h.o.create_grant(s, Surface::Local).await.is_err());
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_grant_ends_with_its_session_and_stores_no_unpinned_value() {
    let r = running("").await;
    r.waiting(call("C123")).await;
    r.h.o
        .create_grant(r.spec(vec![("/channel", json!("C123"))]), Surface::Local)
        .await
        .unwrap();
    assert_eq!(r.pre(call("C123")).await, Some(PRE_ALLOW));
    let rows = r.h.db.grants().unwrap();
    assert_eq!(rows.len(), 1);
    let stored = format!("{rows:?}");
    let events: Vec<String> =
        r.h.db
            .events_since(&r.id, 0)
            .unwrap()
            .into_iter()
            .filter(|e| e.kind.starts_with("grant."))
            .map(|e| e.data.to_string())
            .collect();
    for text in std::iter::once(&stored).chain(&events) {
        assert!(text.contains("C123"));
        assert!(!text.contains("secret plan"), "unpinned value in {text}");
    }
    r.h.fake.exit(&r.id, 0).unwrap();
    wait_for("the grant to end", 15_000, || {
        r.h.o.live_grants().is_empty()
    })
    .await;
    wait_for("the row to go", 5000, || {
        r.h.db.grants().unwrap().is_empty()
    })
    .await;
    assert_eq!(r.pre(call("C123")).await, None);
    // Nothing was written into the working folder.
    assert_eq!(std::fs::read_dir(&r.work).unwrap().count(), 0);
    r.stop.cancel();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn helper_is_silent_when_neil_is_down_slow_or_odd() {
    let d = tempfile::tempdir().unwrap();
    let h = hook("PreToolUse", TOOL, call("C123"));
    let body = h.to_string();
    let ask = |sock: PathBuf, body: String| {
        std::thread::spawn(move || {
            let t = Instant::now();
            let out = grants::hook_client("s-1", "n", &sock, &mut body.as_bytes());
            (out, t.elapsed())
        })
        .join()
        .unwrap()
    };
    // No socket.
    assert_eq!(ask(d.path().join("none.sock"), body.clone()).0, None);
    // A listener that never answers: silent within the budget.
    let slow = d.path().join("slow.sock");
    let _l = std::os::unix::net::UnixListener::bind(&slow).unwrap();
    let (out, took) = ask(slow.clone(), body.clone());
    assert_eq!(out, None);
    assert!(took < Duration::from_millis(600), "{took:?}");
    // A listener that answers too late.
    let late = d.path().join("late.sock");
    let l = std::os::unix::net::UnixListener::bind(&late).unwrap();
    std::thread::spawn(move || {
        use std::io::Write;
        if let Ok((mut s, _)) = l.accept() {
            std::thread::sleep(Duration::from_millis(500));
            let _ = s.write_all(b"allow\n");
        }
    });
    assert_eq!(ask(late, body.clone()).0, None);
    // A fast "allow" for a PermissionRequest is still not printed; odd replies are not either.
    for (event, reply) in [
        ("PermissionRequest", &b"allow\n"[..]),
        ("PreToolUse", b"allow"),
        ("PreToolUse", b"yes\n"),
        ("PreToolUse", b"allow\nallow\n"),
    ] {
        let p = d.path().join(format!("{}.sock", reply.len() + event.len()));
        let l = std::os::unix::net::UnixListener::bind(&p).unwrap();
        let sent = reply.to_vec();
        std::thread::spawn(move || {
            use std::io::{BufRead, Write};
            if let Ok((s, _)) = l.accept() {
                let mut line = String::new();
                let mut r = std::io::BufReader::new(&s);
                let _ = r.read_line(&mut line);
                let _ = (&s).write_all(&sent);
            }
        });
        let b = hook(event, TOOL, call("C123")).to_string();
        assert_eq!(ask(p, b).0, None, "{event} {reply:?}");
    }
    // Not an MCP tool, not JSON.
    for b in [
        hook("PreToolUse", "Bash", json!({"command": "ls"})).to_string(),
        "not json".to_string(),
    ] {
        assert_eq!(ask(d.path().join("none.sock"), b).0, None);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn idle_connections_do_not_hold_other_hooks() {
    let r = running("").await;
    r.waiting(call("C123")).await;
    r.h.o
        .create_grant(r.spec(vec![("/channel", json!("C123"))]), Surface::Local)
        .await
        .unwrap();
    // Clients that connect and say nothing (another process with the session's env).
    let idle: Vec<_> = (0..8)
        .map(|_| std::os::unix::net::UnixStream::connect(&r.gsock).unwrap())
        .collect();
    let t = Instant::now();
    assert_eq!(r.pre(call("C123")).await, Some(PRE_ALLOW));
    assert!(
        t.elapsed() < Duration::from_millis(250),
        "{:?}",
        t.elapsed()
    );
    drop(idle);
    r.stop.cancel();
}
