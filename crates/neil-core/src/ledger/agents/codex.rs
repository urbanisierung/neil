//! Codex CLI session files (`rust-v0.177.3`, `codex-rs`; checked against the source, not run
//! against a login).
//!
//! Layout: `<home>/sessions/YYYY/MM/DD/rollout-YYYY-MM-DDTHH-MM-SS-<thread-uuid>.jsonl`
//! (`codex-rs/rollout`; a revert writes `…-<thread-uuid>_<rollout-uuid>.jsonl`). `<home>` is
//! `$CODEX_HOME`, else `~/.codex`. A compressed sibling (`.jsonl.zst`) is **not read**.
//! `archived_sessions/` is not searched (a live session is not archived).
//!
//! Each line is `{"timestamp", "type", "payload"}` (`codex-rs/history`, `RolloutLine`,
//! `RolloutItemWire`). Read here:
//! - `session_meta`: `payload.id` (the thread id, what `codex resume <id>` takes),
//!   `payload.cwd`, `payload.timestamp`; `parent_thread_id` or a `subagent` source marks a
//!   sub-agent thread, which is never the session of a folder.
//! - `turn_context`: `payload.model`.
//! - `event_msg` with `payload.type == "token_count"`: `payload.info` is `null` (old files
//!   and the first event of a turn) or `{total_token_usage, last_token_usage, ..}`.
//! - `token_usage_record` (newer): `payload.model`, `payload.thread_token_usage`.
//! - `compacted`: `payload.latest_token_usage_record.thread_token_usage` (a snapshot).
//!
//! Usage is the **latest cumulative total** (the last such line), never a sum: every
//! `total_token_usage` and `thread_token_usage` already counts the whole thread.
//! `TokenUsage` = `{input_tokens, cached_input_tokens, cache_write_input_tokens (default 0),
//! output_tokens, reasoning_output_tokens, total_tokens}` (`codex-rs/protocol`).
//!
//! Old files: the first line may be a bare meta `{id, timestamp, instructions}` with no
//! `type` and no `cwd`; it gives an id but cannot be matched to a folder.
//! Paginated history (`history_mode = "paginated"`, `codex migrate-rollouts`) keeps the
//! rollout file name and place per the source; whether its pages carry token lines in the
//! same file was not found in the source, so such a file reads as "no usage" if it has none.
use super::*;
use serde_json::Value;

/// `$CODEX_HOME` when set and not empty, else `<home>/.codex`.
pub fn home(env: Option<&Path>, home: &Path) -> PathBuf {
    match env {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => home.join(".codex"),
    }
}

struct Meta {
    id: String,
    cwd: Option<String>,
    started: Option<i64>,
    sub: bool,
}

fn meta_of(line: &str) -> Option<Meta> {
    let v: Value = serde_json::from_str(line).ok()?;
    let kind = v.get("type").and_then(Value::as_str);
    let p = match kind {
        Some("session_meta") => v.get("payload")?,
        None => &v, // the bare legacy meta line
        _ => return None,
    };
    let id = p.get("id")?.as_str()?.to_string();
    let started = p
        .get("timestamp")
        .or_else(|| v.get("timestamp"))
        .and_then(Value::as_str)
        .and_then(unix_of);
    let sub = p.get("parent_thread_id").is_some_and(|x| !x.is_null())
        || p.get("source").is_some_and(|s| s.get("subagent").is_some());
    Some(Meta {
        id,
        cwd: p.get("cwd").and_then(Value::as_str).map(str::to_string),
        started,
        sub,
    })
}

/// `YYYY/MM/DD` folders under `sessions`, newest first, down to the day before `from`.
fn day_dirs(sessions: &Path, from: SystemTime) -> Vec<PathBuf> {
    let floor = time::OffsetDateTime::from_unix_timestamp(secs(from) - 86_400)
        .map_or((0, 0, 0), |t| (t.year(), u8::from(t.month()), t.day()));
    let nums = |dir: &Path| -> Vec<(u32, PathBuf)> {
        let mut v: Vec<(u32, PathBuf)> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let n = e.file_name().to_str()?.parse::<u32>().ok()?;
                Some((n, e.path()))
            })
            .collect();
        v.sort_by_key(|b| std::cmp::Reverse(b.0));
        v
    };
    let mut out = vec![];
    for (y, yp) in nums(sessions) {
        for (m, mp) in nums(&yp) {
            for (d, dp) in nums(&mp) {
                if (y as i32, m as u8, d as u8) < floor {
                    return out;
                }
                out.push(dp);
                if out.len() >= MAX_DAYS {
                    return out;
                }
            }
        }
    }
    out
}

fn rollouts(day: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(day)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.extension().is_some_and(|e| e == "jsonl")
                && p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("rollout-"))
        })
        .collect();
    v.sort();
    v.reverse();
    v
}

/// The rollout created in `q.cwd` at or after `q.since`.
pub(super) fn find(codex_home: &Path, q: &Query) -> Lookup {
    let since = secs(q.since) - SLACK.as_secs() as i64;
    let (mut seen, mut hits) = (0usize, vec![]);
    for day in day_dirs(&codex_home.join("sessions"), q.since) {
        for p in rollouts(&day) {
            seen += 1;
            if seen > MAX_FILES {
                return pick(hits);
            }
            if !fresh(&p, q.since) {
                continue;
            }
            let Some(m) = first_line(&p).as_deref().and_then(meta_of) else {
                continue;
            };
            if m.sub
                || q.exclude.contains(&m.id)
                || !safe_id(&m.id)
                || !m.cwd.as_deref().is_some_and(|c| same_dir(c, q.cwd))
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

/// The rollout whose name carries `id` (a thread uuid), created at or after `from`.
pub(super) fn find_id(codex_home: &Path, id: &str, from: SystemTime) -> Option<PathBuf> {
    let mut seen = 0;
    for day in day_dirs(&codex_home.join("sessions"), from) {
        for p in rollouts(&day) {
            seen += 1;
            if seen > MAX_FILES {
                return None;
            }
            if (p.file_name().and_then(|n| n.to_str())).is_some_and(|n| n.contains(id)) {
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

fn counts(t: &Value, u: &mut AgentUsage) {
    u.input = num(t, "input_tokens");
    u.output = num(t, "output_tokens");
    u.cached = num(t, "cached_input_tokens");
    u.reasoning = num(t, "reasoning_output_tokens");
    u.total = match num(t, "total_tokens") {
        0 => u.input.saturating_add(u.output),
        n => n,
    };
    u.records = 1;
}

/// Read a rollout: the session id and folder from its first line, the model from the last
/// `turn_context` or record, the counters from the **last** cumulative total.
/// `skipped` counts lines that looked like usage or context but did not parse. A file over
/// 64 MiB is read from its last 16 MiB.
pub(super) fn read(path: &Path) -> Option<AgentUsage> {
    let mut u = AgentUsage::default();
    if let Some(m) = first_line(path).as_deref().and_then(meta_of) {
        u.session_id = Some(m.id);
        u.cwd = m.cwd;
    }
    lines_of(path, |l| {
        if !(l.contains("token_count")
            || l.contains("token_usage")
            || l.contains("\"turn_context\""))
        {
            return;
        }
        let Ok(v) = serde_json::from_str::<Value>(l) else {
            u.skipped += 1;
            return;
        };
        let (Some(kind), Some(p)) = (v.get("type").and_then(Value::as_str), v.get("payload"))
        else {
            return;
        };
        let model = |p: &Value, u: &mut AgentUsage| {
            if let Some(m) = p
                .get("model")
                .and_then(Value::as_str)
                .filter(|m| !m.is_empty())
            {
                u.model = Some(m.to_string());
            }
        };
        match kind {
            "turn_context" => model(p, &mut u),
            "token_usage_record" => {
                model(p, &mut u);
                if let Some(t) = p.get("thread_token_usage") {
                    counts(t, &mut u);
                }
            }
            "compacted" => {
                if let Some(t) = p
                    .get("latest_token_usage_record")
                    .and_then(|r| r.get("thread_token_usage"))
                {
                    counts(t, &mut u);
                }
            }
            "event_msg" if p.get("type").and_then(Value::as_str) == Some("token_count") => {
                // `info: null` carries no total: the earlier one stays.
                if let Some(t) = p.get("info").and_then(|i| i.get("total_token_usage")) {
                    counts(t, &mut u);
                }
            }
            _ => {}
        }
    })?;
    Some(u)
}
