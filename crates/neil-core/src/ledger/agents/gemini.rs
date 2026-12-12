//! Gemini CLI session files (`v0.73.0`, `packages/core`; checked against the source, not run
//! against a login).
//!
//! Layout: `<gemini dir>/tmp/<projectId>/chats/session-<YYYY-MM-DDTHH-MM>-<first 8 of the
//! session id>.jsonl` (`chatRecordingService.ts`; older versions wrote one `.json` object,
//! also read). `<gemini dir>` is `<$GEMINI_CLI_HOME or the user's home>/.gemini`
//! (`utils/paths.ts` `homedir`, `config/storage.ts`). Sub-agent sessions live in
//! `chats/<parentSessionId>/` and are never read.
//!
//! `<projectId>` is the short id of `<gemini dir>/projects.json`
//! (`{"projects": {"<absolute project path>": "<id>"}}`, `config/projectRegistry.ts`; the
//! key is `path.resolve(projectRoot)`, lower-cased on Windows). Fallbacks: the folder whose
//! `.project_root` file holds the path, then the legacy folder named by the SHA-256 hex of
//! the path (`config/storage.ts`).
//!
//! JSONL (`chatRecordingTypes.ts`, `chatRecordingService.ts` `loadConversationRecord`):
//! the first line is metadata `{sessionId, projectHash, startTime, lastUpdated, kind,
//! directories?}`; then message records `{id, type, timestamp, tokens?}` with `type`
//! `"user" | "gemini" | "info" | "error" | …`, and update records: `{"$set": {…}}` (metadata,
//! or `messages` to set), `{"$rewindTo": "<message id>"}` (drops that message and every later
//! one; an id not found drops all), `{"$patch": {…}}` (only `removeIds` matters here; the
//! other patch fields change content, not tokens). A message id seen twice keeps its place
//! and its last record wins. Ignored: `$set` fields other than `messages`.
//!
//! Usage = the sum over the kept `gemini` messages of `tokens` = `{input, output, cached,
//! thoughts?, tool?, total}`. `input` repeats the whole context on each call, so this is
//! the **billed** tokens (the same way Claude's reader sums), not the conversation size.
//! `tool` tokens are in `total` only. A file over 64 MiB is read from its last 16 MiB.
use super::*;
use serde_json::Value;
use std::collections::BTreeMap;

/// `<gemini home or user home>/.gemini`.
pub fn home(env: Option<&Path>, home: &Path) -> PathBuf {
    match env {
        Some(d) if !d.as_os_str().is_empty() => d.join(".gemini"),
        _ => home.join(".gemini"),
    }
}

/// The `chats` folders of the project at `cwd` that exist.
fn chat_dirs(gh: &Path, cwd: &str) -> Vec<PathBuf> {
    let tmp = gh.join("tmp");
    let mut ids: Vec<String> = vec![];
    if let Some(Value::Object(m)) = std::fs::read_to_string(gh.join("projects.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.get("projects").cloned())
    {
        let eq = |a: &str| {
            if cfg!(windows) {
                same_dir(&a.to_lowercase(), &cwd.to_lowercase())
            } else {
                same_dir(a, cwd)
            }
        };
        ids.extend(
            m.iter()
                .filter(|(k, _)| eq(k))
                .filter_map(|(_, v)| v.as_str().map(str::to_string)),
        );
    }
    if ids.is_empty() {
        for e in std::fs::read_dir(&tmp)
            .into_iter()
            .flatten()
            .flatten()
            .take(300)
        {
            if let Ok(s) = std::fs::read_to_string(e.path().join(".project_root"))
                && same_dir(s.trim(), cwd)
                && let Some(n) = e.file_name().to_str()
            {
                ids.push(n.to_string());
            }
        }
    }
    use sha2::{Digest, Sha256};
    ids.push(hex::encode(Sha256::digest(
        cwd.trim_end_matches(['/', '\\']).as_bytes(),
    )));
    ids.retain(|i| !i.is_empty() && i.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    ids.dedup();
    ids.into_iter()
        .map(|i| tmp.join(i).join("chats"))
        .filter(|d| d.is_dir())
        .collect()
}

fn sessions(chats: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(chats)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().is_some_and(|e| e == "jsonl" || e == "json")
                && (p.file_name().and_then(|n| n.to_str()))
                    .is_some_and(|n| n.starts_with("session-"))
        })
        .collect();
    v.sort();
    v.reverse();
    v
}

struct Meta {
    id: String,
    started: Option<i64>,
    sub: bool,
}

fn meta_of(v: &Value) -> Option<Meta> {
    Some(Meta {
        id: v.get("sessionId")?.as_str()?.to_string(),
        started: v.get("startTime").and_then(Value::as_str).and_then(unix_of),
        sub: v.get("kind").and_then(Value::as_str) == Some("subagent"),
    })
}

fn meta_of_file(p: &Path) -> Option<Meta> {
    if p.extension().is_some_and(|e| e == "json") {
        let len = std::fs::metadata(p).ok()?.len();
        if len > 16 << 20 {
            return None;
        }
        return meta_of(&serde_json::from_slice(&std::fs::read(p).ok()?).ok()?);
    }
    meta_of(&serde_json::from_str(&first_line(p)?).ok()?)
}

/// The session created in `q.cwd` at or after `q.since`.
pub(super) fn find(gh: &Path, q: &Query) -> Lookup {
    let since = secs(q.since) - SLACK.as_secs() as i64;
    let (mut seen, mut hits) = (0usize, vec![]);
    for dir in chat_dirs(gh, q.cwd) {
        for p in sessions(&dir) {
            seen += 1;
            if seen > MAX_FILES {
                return pick(hits);
            }
            if !fresh(&p, q.since) {
                continue;
            }
            let Some(m) = meta_of_file(&p) else { continue };
            if m.sub
                || q.exclude.contains(&m.id)
                || !safe_id(&m.id)
                || !m.started.is_some_and(|t| t >= since)
            {
                continue;
            }
            hits.push(SessionFile {
                path: p,
                id: m.id,
                started: m.started,
            });
        }
    }
    pick(hits)
}

/// The file of session `id` in the project of `cwd`.
pub(super) fn find_id(gh: &Path, cwd: &str, id: &str) -> Option<PathBuf> {
    let short: String = id.chars().take(8).collect();
    for dir in chat_dirs(gh, cwd) {
        for p in sessions(&dir).into_iter().take(MAX_FILES) {
            let named =
                (p.file_name().and_then(|n| n.to_str())).is_some_and(|n| n.contains(&short));
            if named && meta_of_file(&p).is_some_and(|m| m.id == id) {
                return Some(p);
            }
        }
    }
    None
}

fn num(v: &Value, k: &str) -> u64 {
    v.get(k)
        .and_then(|x| x.as_u64().or_else(|| x.as_f64().map(|f| f.max(0.0) as u64)))
        .unwrap_or(0)
}

#[derive(Clone, Default)]
struct Msg {
    tokens: Option<[u64; 5]>,
    model: Option<String>,
}

/// The kept messages in order, with `$rewindTo` and `removeIds` applied.
#[derive(Default)]
struct Replay {
    next: u64,
    order: BTreeMap<u64, Msg>,
    at: std::collections::HashMap<String, u64>,
}

impl Replay {
    fn set(&mut self, m: &Value) {
        let Some(id) = m.get("id").and_then(Value::as_str) else {
            return;
        };
        let tokens = (m.get("type").and_then(Value::as_str) == Some("gemini"))
            .then(|| m.get("tokens").filter(|t| t.is_object()))
            .flatten()
            .map(|t| {
                let (i, o) = (num(t, "input"), num(t, "output"));
                let total = match num(t, "total") {
                    0 => i.saturating_add(o),
                    n => n,
                };
                [i, o, num(t, "cached"), num(t, "thoughts"), total]
            });
        let msg = Msg {
            tokens,
            model: m.get("model").and_then(Value::as_str).map(str::to_string),
        };
        match self.at.get(id) {
            Some(s) => {
                self.order.insert(*s, msg);
            }
            None => {
                self.next += 1;
                self.at.insert(id.to_string(), self.next);
                self.order.insert(self.next, msg);
            }
        }
    }
    fn rewind(&mut self, id: &str) {
        match self.at.get(id).copied() {
            Some(s) => {
                self.order.split_off(&s);
                self.at.retain(|_, v| *v < s);
            }
            None => {
                self.order.clear();
                self.at.clear();
            }
        }
    }
    fn remove(&mut self, id: &str) {
        if let Some(s) = self.at.remove(id) {
            self.order.remove(&s);
        }
    }
    fn record(&mut self, v: &Value) {
        if let Some(id) = v.get("$rewindTo").and_then(Value::as_str) {
            self.rewind(id);
        } else if let Some(p) = v.get("$patch") {
            for id in p
                .get("removeIds")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(id) = id.as_str() {
                    self.remove(id);
                }
            }
        } else if let Some(s) = v.get("$set") {
            for m in s
                .get("messages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                self.set(m);
            }
        } else if v.get("id").is_some_and(Value::is_string) {
            self.set(v);
        } else {
            for m in v
                .get("messages")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                self.set(m);
            }
        }
    }
    fn usage(self, mut u: AgentUsage) -> AgentUsage {
        for m in self.order.values() {
            if let Some([i, o, c, th, t]) = m.tokens {
                u.input = u.input.saturating_add(i);
                u.output = u.output.saturating_add(o);
                u.cached = u.cached.saturating_add(c);
                u.reasoning = u.reasoning.saturating_add(th);
                u.total = u.total.saturating_add(t);
                u.records += 1;
            }
            if m.model.is_some() {
                u.model.clone_from(&m.model);
            }
        }
        u
    }
}

/// Read a session file (see the module comment for what is summed).
pub(super) fn read(path: &Path) -> Option<AgentUsage> {
    let mut u = AgentUsage::default();
    let mut r = Replay::default();
    if path.extension().is_some_and(|e| e == "json") {
        if std::fs::metadata(path).ok()?.len() > 16 << 20 {
            return None;
        }
        let v: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        u.session_id = v
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_string);
        r.record(&v);
        return Some(r.usage(u));
    }
    lines_of(path, |l| {
        if l.is_empty() {
            return;
        }
        match serde_json::from_str::<Value>(l) {
            Ok(v) => {
                if u.session_id.is_none() {
                    u.session_id = v
                        .get("sessionId")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                }
                r.record(&v);
            }
            Err(_) => u.skipped += 1,
        }
    })?;
    Some(r.usage(u))
}
