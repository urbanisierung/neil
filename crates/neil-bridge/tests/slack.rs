use async_trait::async_trait;
use neil_bridge::*;
use neil_core::{Light, SessionId, config::Slack as Cfg};
use neil_runner::Redactor;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Clone, Default)]
struct T {
    posted: Arc<Mutex<Vec<Value>>>,
    events: Arc<Mutex<Option<mpsc::Receiver<Value>>>>,
}
#[async_trait]
impl SlackTransport for T {
    async fn post_webhook(&self, p: &Value) -> Result<(), BridgeError> {
        self.posted.lock().unwrap().push(p.clone());
        Ok(())
    }
    async fn socket_events(&self) -> Result<mpsc::Receiver<Value>, BridgeError> {
        self.events
            .lock()
            .unwrap()
            .take()
            .ok_or(BridgeError::NotSupported("none"))
    }
}

fn msg(text: &str, light: Light) -> Outbound {
    Outbound {
        session_id: "s1".parse().unwrap(),
        title: "api fix".into(),
        text: text.into(),
        light,
        thread: None,
        detail: None,
    }
}
fn cfg(mode: &str, enabled: bool) -> Cfg {
    Cfg {
        enabled,
        mode: mode.into(),
        channel: "#neil".into(),
        allowed_user_ids: vec!["U1".into()],
    }
}

#[test]
fn payload_golden() {
    let p = SlackBridge::<T>::payload(&msg("needs a decision", Light::Red));
    assert_eq!(p["text"], "api fix: needs a decision");
    let b = p["blocks"].as_array().unwrap();
    assert_eq!(b.len(), 4);
    assert_eq!(b[0]["text"]["text"], ":red_circle: *api fix*");
    assert_eq!(b[2]["elements"][0]["text"], "session `s1`");
    assert_eq!(b[3]["elements"][0]["value"], "yes");
    // non-red: no buttons
    assert_eq!(
        SlackBridge::<T>::payload(&msg("x", Light::Green))["blocks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn secret_redacted_and_channel_set() {
    let t = T::default();
    let b = SlackBridge::new(&cfg("webhook", true), t.clone(), Redactor::default());
    assert_eq!(
        b.notify(&msg("token=abc123supersecret", Light::Red))
            .await
            .unwrap(),
        None
    );
    let sent = t.posted.lock().unwrap()[0].to_string();
    assert!(!sent.contains("abc123supersecret"), "{sent}");
    assert!(sent.contains("#neil"));
}

#[tokio::test]
async fn disabled_posts_nothing_and_webhook_has_no_inbound() {
    let t = T::default();
    let b = SlackBridge::new(&cfg("webhook", false), t.clone(), Redactor::default());
    b.notify(&msg("x", Light::Red)).await.unwrap();
    assert!(t.posted.lock().unwrap().is_empty());
    let b = SlackBridge::new(&cfg("webhook", true), t, Redactor::default());
    assert!(b.inbound().await.is_none());
}

#[test]
fn parse_events() {
    let p = SlackBridge::<T>::parse_socket_event;
    let act = json!({"type":"interactive","payload":{"type":"block_actions",
        "actions":[{"action_id":"neil_answer","value":"yes"}],"message":{"ts":"1.1"}}});
    assert_eq!(
        p(&act),
        Some(Inbound::Answer {
            thread: "1.1".into(),
            answer: "yes".into()
        })
    );
    let line = json!({"type":"events_api","payload":{"event":{"type":"message","thread_ts":"1.1","text":" go on "}}});
    assert_eq!(
        p(&line),
        Some(Inbound::Line {
            thread: "1.1".into(),
            text: "go on".into()
        })
    );
    let read = json!({"type":"events_api","payload":{"event":{"type":"message","thread_ts":"1.1","text":"read"}}});
    assert_eq!(
        p(&read),
        Some(Inbound::Read {
            thread: "1.1".into()
        })
    );
    let bot = json!({"type":"events_api","payload":{"event":{"type":"message","thread_ts":"1.1","text":"x","bot_id":"B"}}});
    assert_eq!(p(&bot), None);
    for g in [
        json!(null),
        json!("x"),
        json!({"type":1}),
        json!({"type":"interactive","payload":{}}),
    ] {
        assert_eq!(p(&g), None);
    }
}

#[tokio::test]
async fn socket_mode_forwards_inbound() {
    let (tx, rx) = mpsc::channel(4);
    let t = T::default();
    *t.events.lock().unwrap() = Some(rx);
    let b = SlackBridge::new(&cfg("socket", true), t, Redactor::default());
    let mut inb = b.inbound().await.unwrap();
    tx.send(json!("garbage")).await.unwrap();
    tx.send(json!({"type":"events_api","payload":{"event":{"type":"message","thread_ts":"9","text":"hi","user":"U1"}}})).await.unwrap();
    assert_eq!(
        inb.recv().await,
        Some(Inbound::Line {
            thread: "9".into(),
            text: "hi".into()
        })
    );
}

#[tokio::test]
async fn mock_bridge_records_and_injects() {
    let m = MockBridge::new("slack");
    assert_eq!(
        m.notify(&msg("a", Light::Red)).await.unwrap().as_deref(),
        Some("mock-1")
    );
    assert_eq!(m.sent().len(), 1);
    let mut rx = m.inbound().await.unwrap();
    m.injector()
        .send(Inbound::Read { thread: "t".into() })
        .await
        .unwrap();
    assert_eq!(rx.recv().await, Some(Inbound::Read { thread: "t".into() }));
    assert!(m.inbound().await.is_none());
    let _ = SessionId::new();
}

#[tokio::test]
async fn socket_mode_drops_unlisted_senders() {
    let (tx, rx) = mpsc::channel(8);
    let t = T::default();
    *t.events.lock().unwrap() = Some(rx);
    let b = SlackBridge::new(&cfg("socket", true), t, Redactor::default());
    let mut inb = b.inbound().await.unwrap();
    let ev = |u: Option<&str>, txt: &str| {
        let mut e = json!({"type":"message","thread_ts":"9","text":txt});
        if let Some(u) = u {
            e["user"] = json!(u);
        }
        json!({"type":"events_api","payload":{"event":e}})
    };
    tx.send(ev(Some("U2"), "intruder")).await.unwrap();
    tx.send(ev(None, "anon")).await.unwrap();
    tx.send(
        json!({"type":"interactive","payload":{"type":"block_actions","user":{"id":"U2"},
        "actions":[{"action_id":"neil_answer","value":"yes"}],"message":{"ts":"9"}}}),
    )
    .await
    .unwrap();
    tx.send(
        json!({"type":"interactive","payload":{"type":"block_actions","user":{"id":"U1"},
        "actions":[{"action_id":"neil_answer","value":"no"}],"message":{"ts":"9"}}}),
    )
    .await
    .unwrap();
    assert_eq!(
        inb.recv().await,
        Some(Inbound::Answer {
            thread: "9".into(),
            answer: "no".into()
        })
    );
}

#[tokio::test]
async fn empty_allowlist_denies_all_inbound() {
    let (tx, rx) = mpsc::channel(8);
    let t = T::default();
    *t.events.lock().unwrap() = Some(rx);
    let mut c = cfg("socket", true);
    c.allowed_user_ids.clear();
    let b = SlackBridge::new(&c, t, Redactor::default());
    let mut inb = b.inbound().await.unwrap();
    tx.send(json!({"type":"events_api","payload":{"event":{"type":"message","thread_ts":"9","text":"hi","user":"U1"}}})).await.unwrap();
    drop(tx);
    assert_eq!(inb.recv().await, None);
}

#[test]
fn slack_is_remote_and_never_carries_the_detail() {
    let plain = SlackBridge::<T>::payload(&msg("needs a decision", Light::Red));
    let mut m = msg("needs a decision", Light::Red);
    m.detail = Some("Run `rm -rf build`?".into());
    assert_eq!(SlackBridge::<T>::payload(&m), plain);
    assert!(!plain.to_string().contains("rm -rf"));
    let b = SlackBridge::new(&cfg("webhook", true), T::default(), Redactor::default());
    assert!(!b.local());
    assert!(OsNotifyBridge::default().local());
}

/// H-01: untrusted title / text cannot ping a channel or render a link.
#[test]
fn outbound_text_is_mrkdwn_escaped() {
    let mut m = msg(
        "<!channel> see <https://evil.example|docs> & go",
        Light::Red,
    );
    m.title = "<@U123> fix".into();
    let p = SlackBridge::<T>::payload(&m);
    let b = p["blocks"].as_array().unwrap();
    assert_eq!(b[0]["text"]["text"], ":red_circle: *&lt;@U123&gt; fix*");
    assert_eq!(
        b[1]["text"]["text"],
        "&lt;!channel&gt; see &lt;https://evil.example|docs&gt; &amp; go"
    );
    let all = p.to_string();
    assert!(!all.contains('<') && !all.contains('>'), "{all}");
    assert_eq!(SlackBridge::<T>::mrkdwn_escape("a&<b>"), "a&amp;&lt;b&gt;");
}

/// H-01: the webhook URL must be https on hooks.slack.com, without user info or port.
#[test]
fn webhook_url_must_be_https_hooks_slack_com() {
    let ok = |u: &str| SlackBridge::<T>::webhook_url_ok(u);
    assert!(ok("https://hooks.slack.com/services/T0/B0/xyz"));
    for bad in [
        "http://hooks.slack.com/services/T0/B0/xyz",
        "https://hooks.slack.com.evil.example/services/x",
        "https://evil.example/hooks.slack.com/",
        "https://user:pw@hooks.slack.com/services/x",
        "https://hooks.slack.com@evil.example/services/x",
        "https://hooks.slack.com:8443/services/x",
        "https://hooks.slack.com\\@evil.example/x",
        "https://hooks.slack.com/services/x y",
        "ftp://hooks.slack.com/services/x",
        "hooks.slack.com/services/x",
        "",
    ] {
        assert!(!ok(bad), "{bad}");
    }
}
