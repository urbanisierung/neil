use crate::bridge::*;
use async_trait::async_trait;
use neil_core::config::Slack as SlackCfg;
use neil_runner::Redactor;
use serde_json::{Value, json};
use tokio::sync::mpsc;

#[async_trait]
pub trait SlackTransport: Send + Sync {
    async fn post_webhook(&self, payload: &Value) -> Result<(), BridgeError>;
    async fn socket_events(&self) -> Result<mpsc::Receiver<Value>, BridgeError>;
}

pub struct SlackBridge<T: SlackTransport> {
    enabled: bool,
    socket: bool,
    channel: String,
    allowed_users: Vec<String>,
    transport: T,
    redactor: Redactor,
}

impl<T: SlackTransport> SlackBridge<T> {
    pub fn new(cfg: &SlackCfg, transport: T, redactor: Redactor) -> Self {
        Self {
            enabled: cfg.enabled,
            socket: cfg.mode == "socket",
            channel: cfg.channel.clone(),
            allowed_users: cfg.allowed_user_ids.clone(),
            transport,
            redactor,
        }
    }

    /// Pure Block Kit payload. Title and text are escaped for mrkdwn (session output is
    /// untrusted: `<!channel>` or `<https://x|label>` must stay text).
    pub fn payload(m: &Outbound) -> Value {
        let (title, text) = (mrkdwn_escape(&m.title), mrkdwn_escape(&m.text));
        let head = format!("{} *{}*", glyph(m), title);
        let mut blocks = vec![
            json!({"type":"section","text":{"type":"mrkdwn","text":head}}),
            json!({"type":"section","text":{"type":"mrkdwn","text":text}}),
            json!({"type":"context","elements":[{"type":"mrkdwn","text":format!("session `{}`", m.session_id)}]}),
        ];
        if m.light == neil_core::Light::Red {
            blocks.push(json!({"type":"actions","elements":[
                {"type":"button","action_id":"neil_answer","text":{"type":"plain_text","text":"Yes"},"value":"yes"},
                {"type":"button","action_id":"neil_answer","text":{"type":"plain_text","text":"No"},"value":"no"}
            ]}));
        }
        let mut v = json!({"text": format!("{title}: {text}"), "blocks": blocks});
        if let Some(t) = &m.thread {
            v["thread_ts"] = json!(t);
        }
        v
    }

    /// Text escaped for mrkdwn (see [`Self::payload`]).
    pub fn mrkdwn_escape(s: &str) -> String {
        mrkdwn_escape(s)
    }

    /// Whether `url` may be used as the incoming-webhook URL: `https://hooks.slack.com/…`,
    /// no user info, no port.
    pub fn webhook_url_ok(url: &str) -> bool {
        webhook_url_ok(url)
    }

    /// Slack user id of whoever produced a socket-mode envelope.
    pub fn sender(v: &Value) -> Option<&str> {
        let p = v.get("payload")?;
        match v.get("type")?.as_str()? {
            "interactive" => p.get("user")?.get("id")?.as_str(),
            "events_api" => p.get("event")?.get("user")?.as_str(),
            _ => None,
        }
    }

    /// Parse only if the sender is on `allowed_users` (empty ⇒ deny all).
    pub fn parse_authorized(allowed: &[String], v: &Value) -> Option<Inbound> {
        let who = Self::sender(v)?;
        if !allowed.iter().any(|a| a == who) {
            return None;
        }
        Self::parse_socket_event(v)
    }

    /// Socket-mode envelope → inbound. Anything unrecognised → `None`.
    pub fn parse_socket_event(v: &Value) -> Option<Inbound> {
        let p = v.get("payload")?;
        match v.get("type")?.as_str()? {
            "interactive" => {
                if p.get("type")?.as_str()? != "block_actions" {
                    return None;
                }
                let a = p.get("actions")?.as_array()?.first()?;
                if a.get("action_id")?.as_str()? != "neil_answer" {
                    return None;
                }
                let m = p.get("message")?;
                let thread = m.get("thread_ts").or_else(|| m.get("ts"))?.as_str()?;
                Some(Inbound::Answer {
                    thread: thread.into(),
                    answer: a.get("value")?.as_str()?.into(),
                })
            }
            "events_api" => {
                let e = p.get("event")?;
                if e.get("type")?.as_str()? != "message"
                    || e.get("bot_id").is_some()
                    || e.get("subtype").is_some()
                {
                    return None;
                }
                let thread: String = e.get("thread_ts")?.as_str()?.into();
                let text = e.get("text")?.as_str()?.trim();
                Some(if text.eq_ignore_ascii_case("read") {
                    Inbound::Read { thread }
                } else {
                    Inbound::Line {
                        thread,
                        text: text.into(),
                    }
                })
            }
            _ => None,
        }
    }
}

/// Slack's control characters in message text: `&` → `&amp;`, `<` → `&lt;`, `>` → `&gt;`.
fn mrkdwn_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            c => o.push(c),
        }
    }
    o
}

/// Host every incoming-webhook URL must point at.
const WEBHOOK_HOST: &str = "hooks.slack.com";

/// Whether `url` is an incoming-webhook URL Neil may post to: `https`, host exactly
/// [`WEBHOOK_HOST`], no user info, no explicit port. Checked on the raw text as well as on
/// the parsed URL, so a parser quirk cannot move the request to another host.
fn webhook_url_ok(url: &str) -> bool {
    let prefix = format!("https://{WEBHOOK_HOST}/");
    if !url.starts_with(&prefix) || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && u.username().is_empty()
            && u.password().is_none()
            && u.port().is_none()
            && u.host_str() == Some(WEBHOOK_HOST)
    })
}

fn glyph(m: &Outbound) -> &'static str {
    use neil_core::Light::*;
    match m.light {
        Red => ":red_circle:",
        Blue => ":large_blue_circle:",
        Yellow => ":large_yellow_circle:",
        Green => ":large_green_circle:",
        _ => ":white_circle:",
    }
}

#[async_trait]
impl<T: SlackTransport> CommBridge for SlackBridge<T> {
    fn name(&self) -> &'static str {
        "slack"
    }
    async fn notify(&self, m: &Outbound) -> Result<Option<String>, BridgeError> {
        if !self.enabled {
            return Ok(None);
        }
        let mut m = m.clone();
        m.title = self.redactor.redact(&m.title);
        m.text = self.redactor.redact(&m.text);
        let mut p = Self::payload(&m);
        if !self.channel.is_empty() {
            p["channel"] = json!(self.channel);
        }
        self.transport.post_webhook(&p).await?;
        Ok(None)
    }
    async fn inbound(&self) -> Option<mpsc::Receiver<Inbound>> {
        if !self.enabled || !self.socket {
            return None;
        }
        let mut raw = self.transport.socket_events().await.ok()?;
        let (tx, rx) = mpsc::channel(64);
        let allowed = self.allowed_users.clone();
        tokio::spawn(async move {
            while let Some(v) = raw.recv().await {
                if let Some(i) = Self::parse_authorized(&allowed, &v)
                    && tx.send(i).await.is_err()
                {
                    break;
                }
            }
        });
        Some(rx)
    }
}

#[cfg(feature = "slack-net")]
pub use net::HttpSlackTransport;

#[cfg(feature = "slack-net")]
mod net {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use neil_runner::Secret;

    /// Webhook URL / app-level token stay in `Secret`s; never logged.
    pub struct HttpSlackTransport {
        webhook: Secret,
        app_token: Option<Secret>,
        http: reqwest::Client,
    }

    /// Every request (webhook post, socket open) gives up after this.
    const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

    impl HttpSlackTransport {
        /// Refused unless the webhook URL passes [`webhook_url_ok`] (never echoed).
        pub fn new(webhook: Secret, app_token: Option<Secret>) -> Result<Self, BridgeError> {
            if !webhook_url_ok(webhook.expose()) {
                return Err(BridgeError::Transport(format!(
                    "webhook url must be https://{WEBHOOK_HOST}/…"
                )));
            }
            let http = reqwest::Client::builder()
                .timeout(TIMEOUT)
                .connect_timeout(TIMEOUT)
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(te)?;
            Ok(Self {
                webhook,
                app_token,
                http,
            })
        }
    }

    fn te<E: std::fmt::Display>(_: E) -> BridgeError {
        BridgeError::Transport("request failed".into()) // never echo urls/tokens
    }

    #[async_trait]
    impl SlackTransport for HttpSlackTransport {
        async fn post_webhook(&self, payload: &Value) -> Result<(), BridgeError> {
            let r = self
                .http
                .post(self.webhook.expose())
                .json(payload)
                .send()
                .await
                .map_err(te)?;
            r.error_for_status().map(|_| ()).map_err(te)
        }
        async fn socket_events(&self) -> Result<mpsc::Receiver<Value>, BridgeError> {
            let tok = self
                .app_token
                .as_ref()
                .ok_or(BridgeError::NotSupported("no app token"))?;
            let open: Value = self
                .http
                .post("https://slack.com/api/apps.connections.open")
                .bearer_auth(tok.expose())
                .send()
                .await
                .map_err(te)?
                .json()
                .await
                .map_err(te)?;
            let url = open
                .get("url")
                .and_then(Value::as_str)
                .ok_or_else(|| BridgeError::Transport("no socket url".into()))?
                .to_string();
            let (ws, _) = tokio_tungstenite::connect_async(url).await.map_err(te)?;
            let (mut w, mut r) = ws.split();
            let (tx, rx) = mpsc::channel(64);
            tokio::spawn(async move {
                use tokio_tungstenite::tungstenite::Message;
                while let Some(Ok(Message::Text(t))) = r.next().await {
                    let Ok(v) = serde_json::from_str::<Value>(t.as_str()) else {
                        continue;
                    };
                    if let Some(id) = v.get("envelope_id").and_then(Value::as_str) {
                        let ack = json!({"envelope_id": id}).to_string();
                        if w.send(Message::text(ack)).await.is_err() {
                            break;
                        }
                    }
                    if tx.send(v).await.is_err() {
                        break;
                    }
                }
            });
            Ok(rx)
        }
    }
}
