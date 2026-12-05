//! HTTP client for the anu API. The host is fixed to `https://api.anu.network`; the only
//! other base ever used is a loopback test server (`NEIL_ANU_API=http://127.0.0.1:<port>`).
//! Redirects are not followed, so the key is only ever sent to that one origin.
use crate::draft::Confirmed;
use async_trait::async_trait;
use serde_json::Value;
use std::time::Duration;

/// Where requests go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base(String);

impl Base {
    pub fn prod() -> Self {
        Self(crate::API_BASE.into())
    }

    /// `http://127.0.0.1:<port>` / `http://localhost:<port>` only (test servers).
    pub fn loopback(s: &str) -> Option<Self> {
        let rest = s
            .strip_prefix("http://127.0.0.1:")
            .or_else(|| s.strip_prefix("http://localhost:"))?;
        let port = rest.trim_end_matches('/');
        (!port.is_empty() && port.len() <= 5 && port.bytes().all(|b| b.is_ascii_digit()))
            .then(|| Self(s.trim_end_matches('/').into()))
    }

    /// Production unless `NEIL_ANU_API` names a loopback server (debug builds only). In a
    /// release build a set variable is an error: a steered session could otherwise point
    /// the Bearer key at a listener it opened. Any other value is also an error (fail closed).
    pub fn from_env() -> Result<Self, String> {
        Self::resolve(
            std::env::var("NEIL_ANU_API").ok().as_deref(),
            cfg!(debug_assertions),
        )
    }

    fn resolve(var: Option<&str>, debug: bool) -> Result<Self, String> {
        match var {
            None => Ok(Self::prod()),
            Some(_) if !debug => {
                Err("NEIL_ANU_API is only honoured in debug builds; unset it".into())
            }
            Some(v) => Self::loopback(v).ok_or_else(|| {
                format!("NEIL_ANU_API={v:?}: only http://127.0.0.1:<port> is allowed")
            }),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_prod(&self) -> bool {
        self.0 == crate::API_BASE
    }

    /// Link shown after a post: the record on the API host (`/v1/records/<id>`).
    pub fn record_link(&self, id: &str) -> Option<String> {
        valid_record_id(id).then(|| format!("{}/v1/records/{id}", self.0))
    }
}

/// ULID: 26 Crockford base32 characters.
pub fn valid_record_id(id: &str) -> bool {
    id.len() == 26
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ApiError {
    #[error("anu {status}: {code}{}{}", if .message.is_empty() { "" } else { ": " }, .message)]
    Http {
        status: u16,
        code: String,
        message: String,
        retry_after: Option<u64>,
    },
    #[error("anu: {0}")]
    Transport(String),
}

/// `GET /v1/me` as returned (trust, quotas, tier).
#[derive(Clone, Debug, PartialEq)]
pub struct Me(pub Value);

impl Me {
    /// One line: `identity · trust 0.35 · tier giver`, whichever fields exist.
    pub fn summary(&self) -> String {
        let v = &self.0;
        let pick = |ks: &[&str]| {
            ks.iter()
                .find_map(|k| v.get(*k).filter(|x| !x.is_null()))
                .map(|x| match x {
                    Value::String(s) => clean(s, 80),
                    o => clean(&o.to_string(), 80),
                })
        };
        let mut parts = vec![];
        if let Some(i) = pick(&["identity", "domain", "handle", "id"]) {
            parts.push(i);
        }
        if let Some(t) = pick(&["trust", "trust_score"]) {
            parts.push(format!("trust {t}"));
        }
        if let Some(t) = pick(&["tier"]) {
            parts.push(format!("tier {t}"));
        }
        if parts.is_empty() {
            "ok".into()
        } else {
            parts.join(" · ")
        }
    }
}

/// A published record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Posted {
    pub id: Option<String>,
    pub link: Option<String>,
}

/// Server text is untrusted: one line, no control characters, capped.
pub fn clean(s: &str, max: usize) -> String {
    let one: String = s
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    if one.chars().count() > max {
        one.chars().take(max).chain(['…']).collect()
    } else {
        one
    }
}

#[async_trait]
pub trait AnuApi: Send + Sync {
    async fn me(&self, key: &str) -> Result<Me, ApiError>;
    /// Only a [`Confirmed`] preview can be published.
    async fn publish(&self, key: &str, post: &Confirmed) -> Result<Posted, ApiError>;
}

pub struct HttpApi {
    base: Base,
    http: reqwest::Client,
}

impl HttpApi {
    pub fn new(base: Base) -> Result<Self, ApiError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .user_agent(concat!("neil/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| ApiError::Transport(e.to_string()))?;
        Ok(Self { base, http })
    }

    pub fn base(&self) -> &Base {
        &self.base
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base.as_str())
    }

    pub fn client(&self) -> &reqwest::Client {
        &self.http
    }
}

/// Never include the request (it carries the key) in an error.
fn transport(e: reqwest::Error) -> ApiError {
    ApiError::Transport(clean(&e.without_url().to_string(), 200))
}

async fn json_or_error(r: reqwest::Response) -> Result<Value, ApiError> {
    let status = r.status().as_u16();
    let text = r.text().await.map_err(transport)?;
    let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    if (200..300).contains(&status) {
        return Ok(v);
    }
    Err(ApiError::Http {
        status,
        code: clean(v["error"].as_str().unwrap_or("error"), 64),
        message: clean(v["message"].as_str().unwrap_or(""), 200),
        retry_after: v["retry_after"].as_u64(),
    })
}

#[async_trait]
impl AnuApi for HttpApi {
    async fn me(&self, key: &str) -> Result<Me, ApiError> {
        let r = self
            .http
            .get(self.url("/v1/me"))
            .bearer_auth(key)
            .send()
            .await
            .map_err(transport)?;
        json_or_error(r).await.map(Me)
    }

    async fn publish(&self, key: &str, post: &Confirmed) -> Result<Posted, ApiError> {
        let r = self
            .http
            .post(self.url("/v1/records"))
            .bearer_auth(key)
            .header("Idempotency-Key", format!("neil-{}", post.code()))
            .json(post.body())
            .send()
            .await
            .map_err(transport)?;
        let v = json_or_error(r).await?;
        let id = v["id"]
            .as_str()
            .or_else(|| v["record"]["id"].as_str())
            .filter(|i| valid_record_id(i))
            .map(String::from);
        let link = id.as_deref().and_then(|i| self.base.record_link(i));
        Ok(Posted { id, link })
    }
}

#[cfg(test)]
mod base_tests {
    use super::Base;

    #[test]
    fn release_build_refuses_loopback_override() {
        let e = Base::resolve(Some("http://127.0.0.1:9"), false).unwrap_err();
        assert!(e.contains("debug builds"), "{e}");
        assert!(Base::resolve(None, false).unwrap().is_prod());
    }

    #[test]
    fn debug_build_accepts_only_loopback_override() {
        assert!(
            !Base::resolve(Some("http://127.0.0.1:9"), true)
                .unwrap()
                .is_prod()
        );
        assert!(Base::resolve(Some("https://evil.example"), true).is_err());
    }
}
