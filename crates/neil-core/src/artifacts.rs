//! Artifacts (claude.ai pages) that a session published or linked, found in transcript rows.
//! Pure: no I/O. Design: docs/design/artifacts.md.
//!
//! A link is accepted only in the exact forms `https://claude.ai/artifact/<id>`,
//! `https://claude.ai/code/artifact/<id>` and the same with host `preview.claude.ai`; the URL is
//! rebuilt from host, form and id, never copied.
use crate::cloud_api::clean_text;
use serde_json::Value;
use std::collections::HashMap;

/// Most links taken from one text.
pub const MAX_LINKS_PER_TEXT: usize = 20;
/// Longest stored title, in characters.
pub const MAX_TITLE: usize = 200;
/// Most `Artifact` tool calls waiting for their result.
const MAX_PENDING: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub id: String,
    /// Rebuilt, canonical URL.
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rel {
    Published,
    Linked,
}

impl Rel {
    pub fn as_str(self) -> &'static str {
        match self {
            Rel::Published => "published",
            Rel::Linked => "linked",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    pub rel: Rel,
    /// Unix seconds.
    pub at: Option<i64>,
    /// Absolute source file of a published artifact, when the call named one.
    pub local_file: Option<String>,
}

fn id_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
}

/// Parse a link at the start of `s`; returns it and the bytes consumed. `None` for any other
/// host, scheme, form or id.
fn parse_prefix(s: &str) -> Option<(Link, usize)> {
    let rest = s.strip_prefix("https://")?;
    let (host, rest) = if let Some(r) = rest.strip_prefix("claude.ai/") {
        ("claude.ai", r)
    } else {
        (
            "preview.claude.ai",
            rest.strip_prefix("preview.claude.ai/")?,
        )
    };
    let (form, rest) = if let Some(r) = rest.strip_prefix("code/artifact/") {
        ("/code/artifact/", r)
    } else {
        ("/artifact/", rest.strip_prefix("artifact/")?)
    };
    let end = rest.bytes().position(|b| !id_byte(b)).unwrap_or(rest.len());
    let id = &rest[..end];
    if !(8..=64).contains(&id.len()) {
        return None;
    }
    let consumed = s.len() - rest.len() + end;
    Some((
        Link {
            id: id.to_string(),
            url: format!("https://{host}{form}{id}"),
        },
        consumed,
    ))
}

/// `s` (trimmed) is exactly one artifact link; a trailing `/`, query or fragment is allowed.
pub fn parse_link(s: &str) -> Option<Link> {
    let s = s.trim();
    let (l, n) = parse_prefix(s)?;
    let after = &s[n..];
    (after.is_empty() || after.starts_with(['/', '?', '#'])).then_some(l)
}

/// Every distinct artifact link in `text`, in order, at most [`MAX_LINKS_PER_TEXT`].
pub fn links_in(text: &str) -> Vec<Link> {
    let mut out: Vec<Link> = Vec::new();
    let mut from = 0;
    while let Some(i) = text[from..].find("https://") {
        let at = from + i;
        let ok_start = at == 0 || !text.as_bytes()[at - 1].is_ascii_alphanumeric();
        if ok_start
            && let Some((l, _)) = parse_prefix(&text[at..])
            && !out.iter().any(|o| o.id == l.id)
        {
            out.push(l);
            if out.len() >= MAX_LINKS_PER_TEXT {
                break;
            }
        }
        from = at + "https://".len();
    }
    out
}

fn time_of(v: &Value) -> Option<i64> {
    match v {
        Value::String(s) => {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
                .ok()
                .map(time::OffsetDateTime::unix_timestamp)
        }
        Value::Number(n) => {
            let n = n.as_i64()?;
            (n > 0).then_some(if n > 100_000_000_000 { n / 1000 } else { n })
        }
        _ => None,
    }
}

fn title_of(s: &str) -> Option<String> {
    let t = clean_text(s, MAX_TITLE);
    (!t.is_empty()).then_some(t)
}

/// Stateful reader over the rows of ONE transcript, in order: it pairs an `Artifact` tool call
/// with its later result.
#[derive(Default)]
pub struct Scanner {
    pending: HashMap<String, (Option<String>, Option<String>)>,
    order: Vec<String>,
}

impl Scanner {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn feed(&mut self, row: &Value) -> Vec<Found> {
        let inner = ["data", "entry", "event"]
            .iter()
            .find_map(|k| row.get(*k).filter(|v| v.is_object()))
            .filter(|v| v.get("message").is_some() || v.get("type").is_some())
            .unwrap_or(row);
        let at = ["timestamp", "created_at", "at"]
            .iter()
            .find_map(|k| inner.get(*k).or_else(|| row.get(*k)).and_then(time_of));
        let mut out = Vec::new();
        let ty = inner
            .get("type")
            .or_else(|| row.get("type"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if ty == "system" {
            if inner.get("subtype").and_then(Value::as_str) == Some("session_metadata") {
                metadata(inner, at, &mut out);
            }
            return out;
        }
        let msg = inner.get("message").unwrap_or(inner);
        match msg.get("content") {
            Some(Value::String(t)) => push_linked(t, at, &mut out),
            Some(Value::Array(blocks)) => {
                for b in blocks {
                    match b {
                        Value::String(t) => push_linked(t, at, &mut out),
                        Value::Object(_) => self.block(b, at, &mut out),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn block(&mut self, b: &Value, at: Option<i64>, out: &mut Vec<Found>) {
        match b.get("type").and_then(Value::as_str) {
            Some("text") => {
                if let Some(t) = b.get("text").and_then(Value::as_str) {
                    push_linked(t, at, out);
                }
            }
            Some("tool_use") => self.tool_use(b),
            Some("tool_result") => {
                let text = match b.get("content") {
                    Some(Value::String(s)) => s.clone(),
                    Some(Value::Array(a)) => a
                        .iter()
                        .filter(|x| x.get("type").and_then(Value::as_str) == Some("text"))
                        .filter_map(|x| x.get("text").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join("\n"),
                    _ => return,
                };
                let pend = b.get("tool_use_id").and_then(Value::as_str).and_then(|id| {
                    self.order.retain(|o| o != id);
                    self.pending.remove(id)
                });
                match pend {
                    Some((title, local_file)) => {
                        for l in links_in(&text) {
                            out.push(Found {
                                id: l.id,
                                url: l.url,
                                title: title.clone(),
                                rel: Rel::Published,
                                at,
                                local_file: local_file.clone(),
                            });
                        }
                    }
                    None => push_linked(&text, at, out),
                }
            }
            _ => {}
        }
    }

    fn tool_use(&mut self, b: &Value) {
        let name = b.get("name").and_then(Value::as_str).unwrap_or("");
        if name != "Artifact" && !name.ends_with("__Artifact") {
            return;
        }
        let Some(id) = b.get("id").and_then(Value::as_str) else {
            return;
        };
        let input = b.get("input").unwrap_or(&Value::Null);
        if !matches!(
            input.get("action").and_then(Value::as_str),
            None | Some("publish")
        ) {
            return;
        }
        let file = input
            .get("file_path")
            .and_then(Value::as_str)
            .filter(|p| !p.is_empty() && p.len() <= 4096);
        let title = input
            .get("title")
            .and_then(Value::as_str)
            .and_then(title_of)
            .or_else(|| {
                file.and_then(|f| {
                    std::path::Path::new(f)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .and_then(title_of)
                })
            });
        let local = file
            .filter(|f| std::path::Path::new(f).is_absolute())
            .map(str::to_string);
        if self.pending.len() >= MAX_PENDING && !self.order.is_empty() {
            let old = self.order.remove(0);
            self.pending.remove(&old);
        }
        if self
            .pending
            .insert(id.to_string(), (title, local))
            .is_none()
        {
            self.order.push(id.to_string());
        }
    }
}

fn metadata(inner: &Value, at: Option<i64>, out: &mut Vec<Found>) {
    let list = inner
        .get("metadata")
        .and_then(|m| m.get("artifacts"))
        .and_then(Value::as_array);
    for a in list.into_iter().flatten().take(MAX_LINKS_PER_TEXT) {
        let Some(l) = a.get("url").and_then(Value::as_str).and_then(parse_link) else {
            continue;
        };
        out.push(Found {
            id: l.id,
            url: l.url,
            title: a.get("title").and_then(Value::as_str).and_then(title_of),
            rel: Rel::Published,
            at: a.get("updated_at").and_then(time_of).or(at),
            local_file: None,
        });
    }
}

fn push_linked(text: &str, at: Option<i64>, out: &mut Vec<Found>) {
    for l in links_in(text) {
        out.push(Found {
            id: l.id,
            url: l.url,
            title: None,
            rel: Rel::Linked,
            at,
            local_file: None,
        });
    }
}

/// `old` and `new` are the same artifact: Published beats Linked, the newest `at` wins, a
/// missing title / file is kept from the other. A published side's title / file is preferred.
pub fn merge(old: &Found, new: &Found) -> Found {
    let rel = if old.rel == Rel::Published || new.rel == Rel::Published {
        Rel::Published
    } else {
        Rel::Linked
    };
    let at = match (old.at, new.at) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    // preference order: published first, then the newer
    let new_first = match (new.rel, old.rel) {
        (Rel::Published, Rel::Linked) => true,
        (Rel::Linked, Rel::Published) => false,
        _ => new.at >= old.at,
    };
    let (first, second) = if new_first { (new, old) } else { (old, new) };
    Found {
        id: new.id.clone(),
        url: first.url.clone(),
        title: first.title.clone().or_else(|| second.title.clone()),
        rel,
        at,
        local_file: first
            .local_file
            .clone()
            .or_else(|| second.local_file.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "abcDEF12_-xy";

    #[test]
    fn links() {
        let u = format!("https://claude.ai/code/artifact/{ID}");
        assert_eq!(parse_link(&u).unwrap().url, u);
        assert_eq!(parse_link(&u).unwrap().id, ID);
        let p = format!("https://preview.claude.ai/artifact/{ID}?x=1");
        assert_eq!(
            parse_link(&p).unwrap().url,
            format!("https://preview.claude.ai/artifact/{ID}")
        );
        for bad in [
            format!("http://claude.ai/artifact/{ID}"),
            format!("https://evil.com/artifact/{ID}"),
            format!("https://user@claude.ai/artifact/{ID}"),
            format!("https://claude.ai:8080/artifact/{ID}"),
            format!("https://claude.ai.evil.com/artifact/{ID}"),
            "https://claude.ai/artifact/short".to_string(),
            format!("https://claude.ai/artifact/{ID}.evil"),
            format!("https://claude.ai/artifact/{}", "a".repeat(65)),
        ] {
            assert!(parse_link(&bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn links_in_text() {
        let t = format!(
            "see https://claude.ai/artifact/{ID}, and (https://claude.ai/artifact/{ID}) \
             and xhttps://claude.ai/artifact/zzzzzzzzzz plus https://claude.ai/code/artifact/other_id_01."
        );
        let l = links_in(&t);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].id, "other_id_01");
        let many: String = (0..40)
            .map(|i| format!("https://claude.ai/artifact/idnumber{i:04} "))
            .collect();
        assert_eq!(links_in(&many).len(), MAX_LINKS_PER_TEXT);
    }

    #[test]
    fn pairing_and_metadata() {
        let mut s = Scanner::new();
        let call = json!({"type":"assistant","timestamp":"2026-01-02T03:04:05Z","message":{"content":[
            {"type":"tool_use","id":"t1","name":"mcp__x__Artifact","input":{"file_path":"/tmp/Release notes.md"}},
            {"type":"tool_use","id":"t2","name":"Artifact","input":{"action":"read","url":"x"}}]}});
        assert!(s.feed(&call).is_empty());
        let res = json!({"type":"user","timestamp":"2026-01-02T03:05:00Z","message":{"content":[
            {"type":"tool_result","tool_use_id":"t1","content":[{"type":"text","text":format!("Published https://claude.ai/code/artifact/{ID}")}]},
            {"type":"tool_result","tool_use_id":"t2","content":"https://claude.ai/artifact/readonly_id1"}]}});
        let f = s.feed(&res);
        assert_eq!(f.len(), 2);
        assert_eq!(f[0].rel, Rel::Published);
        assert_eq!(f[0].title.as_deref(), Some("Release notes"));
        assert_eq!(f[0].local_file.as_deref(), Some("/tmp/Release notes.md"));
        assert_eq!(f[0].at, Some(1_767_323_100));
        assert_eq!(f[1].rel, Rel::Linked);
        let meta = json!({"type":"x","data":{"type":"system","subtype":"session_metadata","metadata":{"artifacts":[
            {"url":format!("https://claude.ai/artifact/{ID}"),"title":"T\n1","updated_at":"2026-01-02T00:00:00Z"},
            {"url":"https://evil.com/artifact/abcdefgh12"}]}}});
        let f = s.feed(&meta);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].title.as_deref(), Some("T 1"));
        assert_eq!(f[0].rel, Rel::Published);
    }

    #[test]
    fn lenient_and_capped() {
        let mut s = Scanner::new();
        for v in [
            json!(null),
            json!(5),
            json!({"message":5}),
            json!({"type":"user","message":{"content":[1,null,{"type":"tool_result"}]}}),
        ] {
            assert!(s.feed(&v).is_empty());
        }
        for i in 0..400 {
            s.feed(&json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":format!("i{i}"),"name":"Artifact","input":{}}]}}));
        }
        assert!(s.pending.len() <= MAX_PENDING && s.order.len() <= MAX_PENDING);
        let f = s.feed(
            &json!({"type":"assistant","message":{"content":"link https://claude.ai/artifact/abcdefgh12"}}),
        );
        assert_eq!(f[0].rel, Rel::Linked);
    }

    #[test]
    fn merging() {
        let a = Found {
            id: "i".into(),
            url: "u".into(),
            title: Some("A".into()),
            rel: Rel::Linked,
            at: Some(5),
            local_file: None,
        };
        let b = Found {
            title: None,
            rel: Rel::Published,
            at: Some(3),
            local_file: Some("/f.md".into()),
            ..a.clone()
        };
        let m = merge(&a, &b);
        assert_eq!(m.rel, Rel::Published);
        assert_eq!(m.at, Some(5));
        assert_eq!(m.title.as_deref(), Some("A"));
        assert_eq!(m.local_file.as_deref(), Some("/f.md"));
        assert_eq!(Rel::Linked.as_str(), "linked");
    }
}
