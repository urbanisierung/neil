//! Follow Slack threads where Claude (the Claude Slack app, "Claude Tag") is mentioned or
//! replying. Polls the Slack Web API (`conversations.replies`, `conversations.history`,
//! `chat.postMessage`) with a user or bot token; no public webhook. Rate limits and errors
//! back off per thread, and globally on `429`/auth failures (fail closed: an auth error
//! stops polling until the token is fixed). Message text is untrusted data; previews are
//! redacted and clipped before they reach sqlite.
use async_trait::async_trait;
use neil_core::config::SlackThreads;
use neil_runner::{Redactor, Secret};
use neil_storage::{Db, SlackThreadRow, SlackThreadUpdate};
use serde_json::{Value, json};
use std::{collections::HashMap, sync::Arc, time::Duration};

/// A thread: channel id + root message ts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRef {
    pub channel: String,
    pub ts: String,
}

fn is_id(s: &str) -> bool {
    s.len() >= 2
        && s.len() <= 32
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
}

/// `1700000000.000200`: digits, one dot, six digits.
pub fn is_ts(s: &str) -> bool {
    match s.split_once('.') {
        Some((a, b)) => {
            !a.is_empty()
                && a.len() <= 12
                && b.len() == 6
                && a.chars().chain(b.chars()).all(|c| c.is_ascii_digit())
        }
        None => false,
    }
}

/// Orders Slack timestamps numerically; `""` sorts first.
pub fn ts_key(s: &str) -> (u64, u32) {
    let (a, b) = s.split_once('.').unwrap_or((s, "0"));
    (a.parse().unwrap_or(0), b.parse().unwrap_or(0))
}

fn slack_host(h: &str) -> bool {
    let h = h.to_ascii_lowercase();
    (h == "slack.com" || h.ends_with(".slack.com"))
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
}

/// Parse a Slack message link (`Copy link` in Slack):
/// `https://acme.slack.com/archives/C0123/p1700000000000200[?thread_ts=1700000000.000100&cid=C0123]`.
/// A link to a reply resolves to its thread root. Only `https` Slack hosts are accepted.
pub fn parse_thread_link(link: &str) -> Option<ThreadRef> {
    let link = link.trim();
    // The link is stored and printed as is: no controls, bidi marks or inner spaces.
    if link.chars().any(|c| c.is_whitespace() || is_unsafe_char(c)) {
        return None;
    }
    let rest = link.strip_prefix("https://")?;
    let (host, rest) = rest.split_once('/')?;
    if !slack_host(host) {
        return None;
    }
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut parts = path.trim_end_matches('/').split('/');
    if parts.next()? != "archives" {
        return None;
    }
    let channel = parts.next()?;
    let p = parts.next()?.strip_prefix('p')?;
    if parts.next().is_some() || !is_id(channel) || p.len() < 7 {
        return None;
    }
    let (a, b) = p.split_at(p.len() - 6);
    let mut ts = format!("{a}.{b}");
    for kv in query.split('&') {
        if let Some(t) = kv.strip_prefix("thread_ts=") {
            ts = t.to_string();
        }
    }
    is_ts(&ts).then(|| ThreadRef {
        channel: channel.into(),
        ts,
    })
}

/// A browser link to a thread root; `host` falls back to `slack.com`.
pub fn web_link(host: &str, r: &ThreadRef) -> String {
    let host = if host.is_empty() || !slack_host(host) {
        "slack.com"
    } else {
        host
    };
    format!(
        "https://{host}/archives/{}/p{}",
        r.channel,
        r.ts.replace('.', "")
    )
}

/// The one Slack message shape we read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SlackMsg {
    pub ts: String,
    pub thread_ts: Option<String>,
    pub user: Option<String>,
    pub bot_id: Option<String>,
    pub text: String,
    pub reply_count: u32,
    pub reply_users: Vec<String>,
}

impl SlackMsg {
    pub fn from_json(v: &Value) -> Option<Self> {
        let s = |k: &str| v.get(k).and_then(Value::as_str).map(String::from);
        Some(Self {
            ts: s("ts").filter(|t| is_ts(t))?,
            thread_ts: s("thread_ts"),
            user: s("user"),
            bot_id: s("bot_id"),
            text: s("text").unwrap_or_default(),
            reply_count: v.get("reply_count").and_then(Value::as_u64).unwrap_or(0) as u32,
            reply_users: v
                .get("reply_users")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default(),
        })
    }
    pub fn author(&self) -> &str {
        self.user
            .as_deref()
            .or(self.bot_id.as_deref())
            .unwrap_or("")
    }
    pub fn mentions(&self, uid: &str) -> bool {
        !uid.is_empty() && self.text.contains(&format!("<@{uid}>"))
    }
    /// Claude wrote it, was mentioned in it, or replied under it.
    pub fn involves(&self, uid: &str) -> bool {
        !uid.is_empty()
            && (self.user.as_deref() == Some(uid)
                || self.mentions(uid)
                || self.reply_users.iter().any(|u| u == uid))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SlackApiError {
    #[error("slack rate limit; retry in {0}s")]
    RateLimited(u64),
    /// Token missing, revoked or lacking a scope. Polling stops until fixed.
    #[error("slack auth failed ({0})")]
    Auth(String),
    #[error("slack error ({0})")]
    Api(String),
    /// Never carries the url, token or body.
    #[error("slack request failed")]
    Transport,
}

#[async_trait]
pub trait SlackApi: Send + Sync {
    /// `auth.test` → the token's own user id.
    async fn whoami(&self) -> Result<String, SlackApiError>;
    /// `conversations.replies`: root first, then replies newer than `oldest` (all pages).
    async fn replies(
        &self,
        channel: &str,
        ts: &str,
        oldest: Option<&str>,
    ) -> Result<Vec<SlackMsg>, SlackApiError>;
    /// `conversations.history`: top-level messages newer than `oldest`.
    async fn history(&self, channel: &str, oldest: &str) -> Result<Vec<SlackMsg>, SlackApiError>;
    /// `chat.postMessage` into a thread → the new message ts.
    async fn post(
        &self,
        channel: &str,
        thread_ts: &str,
        text: &str,
    ) -> Result<String, SlackApiError>;
    /// `chat.getPermalink`.
    async fn permalink(&self, channel: &str, ts: &str) -> Result<String, SlackApiError>;
}

fn parse_base(base: &str) -> Option<reqwest::Url> {
    let u = reqwest::Url::parse(base).ok()?;
    let clean = u.username().is_empty()
        && u.password().is_none()
        && u.query().is_none()
        && u.fragment().is_none();
    clean.then_some(u)
}

fn loopback(u: &reqwest::Url) -> bool {
    // The URL parser lowercases domains and normalises IP literals (`127.1`, `[0::1]`).
    matches!(u.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
        && matches!(u.scheme(), "http" | "https")
}

/// `https://slack.com[:443]/…` or a loopback mock; anything else could leak the token.
fn base_allowed(base: &str) -> bool {
    parse_base(base).is_some_and(|u| {
        let slack = u.scheme() == "https"
            && u.host_str() == Some("slack.com")
            && u.port_or_known_default() == Some(443);
        slack || loopback(&u)
    })
}

/// What `auth.test` says about a token (see [`HttpSlackApi::auth_info`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AuthInfo {
    pub user_id: String,
    pub user: String,
    pub team: String,
    /// `acme.slack.com`; empty when Slack did not say.
    pub host: String,
}

/// Slack Web API over HTTPS. The token stays in a [`Secret`]; errors never echo it.
pub struct HttpSlackApi {
    base: String,
    token: Secret,
    http: reqwest::Client,
}

const MAX_PAGES: usize = 10;

impl HttpSlackApi {
    pub const BASE: &'static str = "https://slack.com/api";

    pub fn new(token: Secret) -> Self {
        Self::build(Self::BASE.into(), token)
    }

    /// Another API base. The token is sent to it, so only two kinds are accepted (parsed,
    /// never prefix-matched): `https://slack.com/…`, or a loopback host (`127.0.0.1`,
    /// `[::1]`, `localhost`) over `http`/`https` for tests and local mocks. No user info,
    /// query or fragment.
    pub fn with_base(base: &str, token: Secret) -> Result<Self, SlackApiError> {
        if !base_allowed(base) {
            return Err(SlackApiError::Api("base_url_not_allowed".into()));
        }
        Ok(Self::build(base.trim_end_matches('/').into(), token))
    }

    /// `auth.test` with the details setup shows: who the token belongs to and the workspace
    /// host (`acme.slack.com`) for "open in Slack" links. Values are sanitised; the token is
    /// never part of an error.
    pub async fn auth_info(&self) -> Result<AuthInfo, SlackApiError> {
        let v = self.call("auth.test", &[], None).await?;
        let s = |k: &str| sanitize_line(v.get(k).and_then(Value::as_str).unwrap_or(""));
        let host = reqwest::Url::parse(&s("url"))
            .ok()
            .and_then(|u| u.host_str().map(str::to_string))
            .filter(|h| h.ends_with(".slack.com"))
            .unwrap_or_default();
        let user_id = s("user_id");
        if user_id.is_empty() {
            return Err(SlackApiError::Api("no_user_id".into()));
        }
        Ok(AuthInfo {
            user_id,
            user: s("user"),
            team: s("team"),
            host,
        })
    }

    /// Whether `base` is a loopback API base (a mock); see [`with_base`](Self::with_base).
    pub fn is_loopback_base(base: &str) -> bool {
        parse_base(base).is_some_and(|u| loopback(&u))
    }

    fn build(base: String, token: Secret) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        Self { base, token, http }
    }

    async fn call(
        &self,
        method: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> Result<Value, SlackApiError> {
        let url = format!("{}/{method}", self.base);
        let req = match body {
            Some(b) => self.http.post(url).json(&b),
            None => self.http.get(url).query(query),
        };
        let r = req
            .bearer_auth(self.token.expose())
            .send()
            .await
            .map_err(|_| SlackApiError::Transport)?;
        if r.status().as_u16() == 429 {
            let s = r
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(30);
            return Err(SlackApiError::RateLimited(s));
        }
        if !r.status().is_success() {
            return Err(SlackApiError::Api(format!("http_{}", r.status().as_u16())));
        }
        let v: Value = r.json().await.map_err(|_| SlackApiError::Transport)?;
        if v.get("ok").and_then(Value::as_bool) == Some(true) {
            return Ok(v);
        }
        let code: String = v
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .chars()
            .filter(|c| c.is_ascii_lowercase() || *c == '_')
            .take(64)
            .collect();
        Err(match code.as_str() {
            "ratelimited" => SlackApiError::RateLimited(30),
            "not_authed" | "invalid_auth" | "token_revoked" | "token_expired"
            | "account_inactive" | "missing_scope" | "no_permission" => SlackApiError::Auth(code),
            _ => SlackApiError::Api(code),
        })
    }

    async fn paged(
        &self,
        method: &str,
        base: &[(&str, &str)],
    ) -> Result<Vec<SlackMsg>, SlackApiError> {
        let mut out = vec![];
        let mut cursor = String::new();
        for _ in 0..MAX_PAGES {
            let mut q = base.to_vec();
            q.push(("limit", "200"));
            if !cursor.is_empty() {
                q.push(("cursor", &cursor));
            }
            let v = self.call(method, &q, None).await?;
            out.extend(
                v.get("messages")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(SlackMsg::from_json),
            );
            cursor = v
                .pointer("/response_metadata/next_cursor")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if cursor.is_empty() {
                break;
            }
        }
        Ok(out)
    }
}

#[async_trait]
impl SlackApi for HttpSlackApi {
    async fn whoami(&self) -> Result<String, SlackApiError> {
        let v = self.call("auth.test", &[], None).await?;
        v.get("user_id")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or(SlackApiError::Api("no_user_id".into()))
    }
    async fn replies(
        &self,
        channel: &str,
        ts: &str,
        oldest: Option<&str>,
    ) -> Result<Vec<SlackMsg>, SlackApiError> {
        let mut q = vec![("channel", channel), ("ts", ts)];
        if let Some(o) = oldest.filter(|o| !o.is_empty()) {
            q.push(("oldest", o));
        }
        self.paged("conversations.replies", &q).await
    }
    async fn history(&self, channel: &str, oldest: &str) -> Result<Vec<SlackMsg>, SlackApiError> {
        self.paged(
            "conversations.history",
            &[("channel", channel), ("oldest", oldest)],
        )
        .await
    }
    async fn post(
        &self,
        channel: &str,
        thread_ts: &str,
        text: &str,
    ) -> Result<String, SlackApiError> {
        let body = json!({"channel": channel, "thread_ts": thread_ts, "text": text,
            "unfurl_links": false, "unfurl_media": false});
        let v = self.call("chat.postMessage", &[], Some(body)).await?;
        v.get("ts")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or(SlackApiError::Api("no_ts".into()))
    }
    async fn permalink(&self, channel: &str, ts: &str) -> Result<String, SlackApiError> {
        let v = self
            .call(
                "chat.getPermalink",
                &[("channel", channel), ("message_ts", ts)],
                None,
            )
            .await?;
        v.get("permalink")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or(SlackApiError::Api("no_permalink".into()))
    }
}

/// When a poll may run again. Rate limits honour `Retry-After`; other errors back off
/// exponentially (15 s doubling, capped at 15 min); auth errors wait the cap.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Backoff {
    pub failures: u32,
    pub until: i64,
}

impl Backoff {
    pub const BASE: i64 = 15;
    pub const CAP: i64 = 900;
    pub fn ready(&self, now: i64) -> bool {
        now >= self.until
    }
    /// Success: next regular poll after `every` seconds.
    pub fn ok(&mut self, now: i64, every: i64) {
        *self = Self {
            failures: 0,
            until: now + every,
        };
    }
    pub fn fail(&mut self, now: i64, e: &SlackApiError) {
        self.failures = self.failures.saturating_add(1);
        let wait = match e {
            SlackApiError::RateLimited(s) => (*s as i64).clamp(1, Self::CAP),
            SlackApiError::Auth(_) => Self::CAP,
            _ => (Self::BASE << (self.failures - 1).min(10)).min(Self::CAP),
        };
        self.until = now + wait;
    }
}

#[derive(Debug, thiserror::Error)]
pub enum FollowError {
    #[error("not a Slack thread link (https://<workspace>.slack.com/archives/<channel>/p<ts>)")]
    BadLink,
    #[error("no such followed thread")]
    NotFound,
    #[error("reply text is empty")]
    EmptyText,
    #[error("bridges.slack_threads.claude_user_id is not set; cannot mention Claude")]
    NoClaudeUser,
    #[error(transparent)]
    Api(#[from] SlackApiError),
    #[error("storage: {0}")]
    Storage(String),
}

impl From<neil_storage::StorageError> for FollowError {
    fn from(e: neil_storage::StorageError) -> Self {
        match e {
            neil_storage::StorageError::NotFound => Self::NotFound,
            e => Self::Storage(e.to_string()),
        }
    }
}

const PREVIEW: usize = 140;

/// Characters that must never reach a terminal or UI from Slack text: C0/DEL/C1 controls
/// (escape sequences, OSC 52 clipboard writes, bells) and Unicode bidi / zero-width
/// format characters that can make a line read differently than it is.
pub fn is_unsafe_char(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{FEFF}')
}

/// `s` with every [`is_unsafe_char`] replaced by a space and whitespace collapsed to
/// single spaces: one printable line.
pub fn sanitize_line(s: &str) -> String {
    s.chars()
        .map(|c| if is_unsafe_char(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// One redacted line without control or bidi characters, clipped. Slack markup stays (it
/// is plain text to neil).
pub fn preview(r: &Redactor, text: &str) -> String {
    let one = sanitize_line(&r.redact(text));
    if one.chars().count() <= PREVIEW {
        one
    } else {
        let mut s: String = one.chars().take(PREVIEW - 1).collect();
        s.push('…');
        s
    }
}

/// Follow a pasted thread link. Fetches the thread first, so a link the token cannot
/// read is refused instead of stored. Existing replies count as read.
pub async fn follow_link(
    api: &dyn SlackApi,
    db: &Db,
    profile: &str,
    claude_uid: &str,
    redactor: &Redactor,
    link: &str,
) -> Result<SlackThreadRow, FollowError> {
    let r = parse_thread_link(link).ok_or(FollowError::BadLink)?;
    let msgs = api.replies(&r.channel, &r.ts, None).await?;
    let row = db.subscribe_slack_thread(profile, &r.channel, &r.ts, link.trim(), "", "link")?;
    let u = summarize(&row, &msgs, claude_uid, "", redactor);
    db.record_slack_poll(row.id, &u)?;
    db.mark_slack_read(row.id)?;
    Ok(db.slack_thread(row.id)?)
}

/// What a `conversations.replies` result means for a followed thread. Replies by `me`
/// never count as unread.
pub fn summarize(
    row: &SlackThreadRow,
    msgs: &[SlackMsg],
    claude_uid: &str,
    me: &str,
    redactor: &Redactor,
) -> SlackThreadUpdate {
    let root = msgs.iter().find(|m| m.ts == row.thread_ts);
    let seen = ts_key(&row.latest_ts);
    let new: Vec<&SlackMsg> = msgs
        .iter()
        .filter(|m| m.ts != row.thread_ts && ts_key(&m.ts) > seen)
        .collect();
    let last = new.iter().max_by_key(|m| ts_key(&m.ts));
    let claude_active = row.claude_active || msgs.iter().any(|m| m.involves(claude_uid));
    SlackThreadUpdate {
        latest_ts: last.map_or(row.latest_ts.clone(), |m| m.ts.clone()),
        new_unread: new
            .iter()
            .filter(|m| me.is_empty() || m.author() != me)
            .count() as u32,
        reply_count: root.map_or(row.reply_count + new.len() as u32, |r| {
            r.reply_count.max(row.reply_count + new.len() as u32)
        }),
        claude_active,
        last_author: last.map_or(row.last_author.clone(), |m| {
            sanitize_line(m.author()).chars().take(64).collect()
        }),
        last_text: last.map_or(row.last_text.clone(), |m| preview(redactor, &m.text)),
        title: root
            .filter(|_| row.title.is_empty())
            .map(|r| preview(redactor, &r.text)),
    }
}

/// Post a follow-up into a followed thread, optionally `@`-mentioning Claude so it picks
/// the thread back up. Text is redacted before it leaves the machine.
pub async fn send_reply(
    api: &dyn SlackApi,
    db: &Db,
    claude_uid: &str,
    redactor: &Redactor,
    id: i64,
    text: &str,
    mention_claude: bool,
) -> Result<String, FollowError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(FollowError::EmptyText);
    }
    let row = db.slack_thread(id)?;
    if row.dismissed {
        return Err(FollowError::NotFound);
    }
    let mut body = redactor.redact(text);
    if mention_claude {
        if claude_uid.is_empty() {
            return Err(FollowError::NoClaudeUser);
        }
        if !body.contains(&format!("<@{claude_uid}>")) {
            body = format!("<@{claude_uid}> {body}");
        }
    }
    let ts = api.post(&row.channel, &row.thread_ts, &body).await?;
    db.mark_slack_read(id)?;
    Ok(ts)
}

/// What one [`ThreadPoller::tick`] did.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TickReport {
    pub discovered: usize,
    pub polled: usize,
    pub new_unread: u32,
    /// Last error seen (codes only, never tokens).
    pub error: Option<SlackApiError>,
}

/// Discovers and polls followed threads for one profile. Call [`tick`](Self::tick) on a
/// timer; it only does work that is due.
pub struct ThreadPoller {
    api: Arc<dyn SlackApi>,
    db: Db,
    cfg: SlackThreads,
    profile: String,
    redactor: Redactor,
    me: Option<String>,
    global: Backoff,
    discover: Backoff,
    per: HashMap<i64, Backoff>,
}

/// At most this many thread polls per tick, oldest-due first.
const MAX_POLLS_PER_TICK: usize = 20;

impl ThreadPoller {
    pub fn new(
        api: Arc<dyn SlackApi>,
        db: Db,
        cfg: SlackThreads,
        profile: &str,
        redactor: Redactor,
    ) -> Self {
        Self {
            api,
            db,
            cfg,
            profile: profile.into(),
            redactor,
            me: None,
            global: Backoff::default(),
            discover: Backoff::default(),
            per: HashMap::new(),
        }
    }

    /// The poller-wide backoff (rate limit / auth).
    pub fn global(&self) -> &Backoff {
        &self.global
    }

    fn every(&self) -> i64 {
        i64::from(self.cfg.poll_secs.max(15))
    }

    /// Rate limits and auth failures hold the whole poller (Slack limits per method
    /// and workspace); other errors only hold the thread they hit.
    fn fail(&mut self, now: i64, e: SlackApiError, rep: &mut TickReport) {
        if matches!(e, SlackApiError::RateLimited(_) | SlackApiError::Auth(_)) {
            self.global.fail(now, &e);
        }
        rep.error = Some(e);
    }

    pub async fn tick(&mut self, now: i64) -> TickReport {
        let mut rep = TickReport::default();
        if !self.cfg.enabled || !self.global.ready(now) {
            return rep;
        }
        if self.me.is_none() {
            match self.api.whoami().await {
                Ok(u) => self.me = Some(u),
                Err(e) => {
                    // No identity, no polling: everything waits behind the backoff.
                    self.global.fail(now, &e);
                    rep.error = Some(e);
                    return rep;
                }
            }
        }
        self.global = Backoff::default();
        if self.discover.ready(now) && !self.cfg.channels.is_empty() {
            match self.discover_all(now, &mut rep).await {
                Ok(()) => self.discover.ok(now, self.every()),
                Err(e) => {
                    self.discover.fail(now, &e);
                    self.fail(now, e, &mut rep);
                    return rep;
                }
            }
        }
        let rows = match self.db.slack_threads(Some(&self.profile)) {
            Ok(r) => r,
            Err(_) => return rep,
        };
        let mut due: Vec<SlackThreadRow> = rows
            .into_iter()
            .filter(|r| self.per.get(&r.id).is_none_or(|b| b.ready(now)))
            .collect();
        due.sort_by_key(|r| self.per.get(&r.id).map_or(0, |b| b.until));
        for row in due.into_iter().take(MAX_POLLS_PER_TICK) {
            let r = self
                .api
                .replies(&row.channel, &row.thread_ts, Some(&row.latest_ts))
                .await;
            rep.polled += 1;
            match r {
                Ok(msgs) => {
                    let me = self.me.clone().unwrap_or_default();
                    let u = summarize(&row, &msgs, &self.cfg.claude_user_id, &me, &self.redactor);
                    let changed = u.latest_ts != row.latest_ts
                        || u.claude_active != row.claude_active
                        || u.title.is_some()
                        || u.reply_count != row.reply_count;
                    if changed && self.db.record_slack_poll(row.id, &u).is_ok() {
                        rep.new_unread += u.new_unread;
                    }
                    let every = self.every();
                    self.per.entry(row.id).or_default().ok(now, every);
                }
                Err(e) => {
                    self.per.entry(row.id).or_default().fail(now, &e);
                    let stop = matches!(e, SlackApiError::RateLimited(_) | SlackApiError::Auth(_));
                    self.fail(now, e, &mut rep);
                    if stop {
                        break;
                    }
                }
            }
        }
        rep
    }

    async fn discover_all(&mut self, now: i64, rep: &mut TickReport) -> Result<(), SlackApiError> {
        let uid = self.cfg.claude_user_id.clone();
        if uid.is_empty() {
            return Ok(());
        }
        let oldest = format!("{}.000000", now - i64::from(self.cfg.lookback_hours) * 3600);
        for ch in self.cfg.channels.clone() {
            let msgs = self.api.history(&ch, &oldest).await?;
            for m in msgs.iter().filter(|m| m.involves(&uid)) {
                let exists = self
                    .db
                    .slack_threads(Some(&self.profile))
                    .map(|v| v.iter().any(|r| r.channel == ch && r.thread_ts == m.ts))
                    .unwrap_or(true);
                if exists {
                    continue;
                }
                let r = ThreadRef {
                    channel: ch.clone(),
                    ts: m.ts.clone(),
                };
                let link = match self.api.permalink(&ch, &m.ts).await {
                    Ok(l) if parse_thread_link(&l).is_some() => l,
                    _ => web_link(&self.cfg.workspace_host, &r),
                };
                let title = preview(&self.redactor, &m.text);
                if let Ok(row) =
                    self.db
                        .subscribe_slack_thread(&self.profile, &ch, &m.ts, &link, &title, "auto")
                    && !row.dismissed
                {
                    rep.discovered += 1;
                }
            }
        }
        Ok(())
    }
}

/// Resolve `credential` (`keychain:<name>` / `env:<VAR>`) for a profile. A non-default
/// profile reads the keychain account `<profile>/<name>` (the same scheme as
/// `neil secret set --profile`) or the env var `<VAR>_<PROFILE>`, so each profile can carry
/// its own Slack login. `None` ⇒ not configured; callers fail closed.
pub fn resolve_credential(
    spec: &str,
    profile: &str,
    keychain: &dyn Fn(&str) -> Option<Secret>,
) -> Option<Secret> {
    let profile = if profile.is_empty() {
        neil_core::config::DEFAULT_PROFILE
    } else {
        profile
    };
    match spec.split_once(':')? {
        ("keychain", n) if !n.is_empty() => {
            keychain(&neil_core::config::profile::secret_account(profile, n))
        }
        ("env", v) if !v.is_empty() => {
            Secret::from_env(&neil_core::config::profile::profile_env_var(profile, v))
        }
        _ => None,
    }
}
