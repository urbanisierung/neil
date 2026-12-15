//! Poller core for the PRs view (hub plan 3 §3.3): the open PRs the signed-in user authored
//! or must review, read with `gh search prs` through compiled shapes and kept in `ext_prs`.
//! Titles pass the redactor before storage. Read-only: no write shape is used.
use neil_core::RepoSlug;
use neil_runner::{Exec, PrSearchRole, Redactor, Runner, RunnerError, Shape};
use neil_storage::{Db, ExtPrRow};
use serde::Deserialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

/// `ui_kv`: Unix time until which no search runs (rate limit); `""` when not paused.
pub const KV_PAUSED: &str = "prs.paused_until";
/// `ui_kv`: `"1"` while `gh` is missing or signed out; `""` otherwise.
pub const KV_SIGNED_OUT: &str = "prs.gh_signed_out";
/// How long a rate limit pauses the poller.
pub const PAUSE_SECS: i64 = 15 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Both searches answered (or one failed in a way that keeps its old rows).
    Updated,
    /// Rate-limited: nothing runs until `until`. Old rows stay.
    Paused { until: i64 },
    /// `gh` is missing or not signed in. Old rows stay.
    SignedOut,
}

#[derive(Deserialize)]
struct Hit {
    #[serde(default)]
    number: u64,
    repository: Option<Repo>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    url: String,
    author: Option<Author>,
    #[serde(default)]
    state: String,
    #[serde(default, rename = "isDraft")]
    is_draft: bool,
    #[serde(default, rename = "updatedAt")]
    updated_at: String,
}
#[derive(Deserialize)]
struct Repo {
    #[serde(rename = "nameWithOwner")]
    name_with_owner: String,
}
#[derive(Deserialize)]
struct Author {
    #[serde(default)]
    login: String,
}

fn role_name(r: PrSearchRole) -> &'static str {
    match r {
        PrSearchRole::Author => "author",
        PrSearchRole::ReviewRequested => "review",
    }
}

/// Rows of one search answer. Rows that are not a GitHub PR address are dropped; `None`
/// when the answer is not the expected JSON.
pub fn parse_search(json: &str, role: &str, now: i64, red: &Redactor) -> Option<Vec<ExtPrRow>> {
    let hits: Vec<Hit> = serde_json::from_str(json).ok()?;
    Some(
        hits.into_iter()
            .filter_map(|h| {
                let repo = h.repository?.name_with_owner;
                let slug: RepoSlug = repo.parse().ok()?;
                let ok_repo = !slug.as_str().split('/').any(|p| p.starts_with(['-', '.']));
                let url_ok = h.url == format!("https://github.com/{slug}/pull/{}", h.number);
                if h.number == 0 || !ok_repo || !url_ok {
                    return None;
                }
                let updated = OffsetDateTime::parse(&h.updated_at, &Rfc3339)
                    .map_or(now, OffsetDateTime::unix_timestamp);
                let clean: String = h
                    .title
                    .chars()
                    .filter(|c| !c.is_control() && !neil_core::text::is_invisible(*c))
                    .collect();
                Some(ExtPrRow {
                    repo: slug.to_string(),
                    number: h.number,
                    role: role.into(),
                    title: red.redact(&clean),
                    url: h.url,
                    author: h.author.map(|a| a.login).unwrap_or_default(),
                    state: h.state,
                    draft: h.is_draft,
                    updated_at: updated,
                    fetched_at: now,
                })
            })
            .collect(),
    )
}

enum Failure {
    RateLimit,
    SignedOut,
    Other,
}

fn classify(e: &RunnerError) -> Failure {
    match e {
        // The binary is not there.
        RunnerError::Io(_) => Failure::SignedOut,
        RunnerError::Exit { stderr, .. } => {
            let s = stderr.to_lowercase();
            if s.contains("rate limit") {
                Failure::RateLimit
            } else if s.contains("gh auth login")
                || s.contains("not logged in")
                || s.contains("authentication")
            {
                Failure::SignedOut
            } else {
                Failure::Other
            }
        }
        _ => Failure::Other,
    }
}

/// A failed state write only costs the next load a stale hint.
fn kv(db: &Db, key: &str, v: &str) {
    let _ = db.ui_kv_set(key, v);
}

/// The time until which polling is paused, if it still is at `now`.
pub fn paused_until(db: &Db, now: i64) -> Option<i64> {
    db.ui_kv_get(KV_PAUSED)
        .ok()
        .flatten()
        .and_then(|s| s.parse::<i64>().ok())
        .filter(|u| *u > now)
}

/// One poll: both searches, upsert, prune what is no longer open. A rate limit pauses
/// polling and keeps every old row; so does a missing or signed-out `gh`.
pub async fn poll<E: Exec>(db: &Db, runner: &Runner<E>, red: &Redactor, now: i64) -> Outcome {
    if let Some(until) = paused_until(db, now) {
        return Outcome::Paused { until };
    }
    for role in [PrSearchRole::Author, PrSearchRole::ReviewRequested] {
        let name = role_name(role);
        match runner.run(Shape::GhSearchPrs { role }).await {
            Ok(o) => {
                // Not the JSON we asked for: keep what we have.
                let Some(rows) = parse_search(&o.stdout, name, now, red) else {
                    continue;
                };
                let mut stored = true;
                for r in &rows {
                    stored &= db.upsert_ext_pr(r).is_ok();
                }
                if stored {
                    let _ = db.prune_ext_prs(name, now);
                }
            }
            Err(e) => match classify(&e) {
                Failure::RateLimit => {
                    let until = now + PAUSE_SECS;
                    kv(db, KV_PAUSED, &until.to_string());
                    return Outcome::Paused { until };
                }
                Failure::SignedOut => {
                    kv(db, KV_SIGNED_OUT, "1");
                    return Outcome::SignedOut;
                }
                Failure::Other => {}
            },
        }
    }
    kv(db, KV_PAUSED, "");
    kv(db, KV_SIGNED_OUT, "");
    Outcome::Updated
}
