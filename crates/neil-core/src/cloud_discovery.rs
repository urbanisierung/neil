//! Find cloud sessions Neil did not start (docs/design/cloud-discovery.md). Pure parsing and
//! grouping; the polling lives in `neil-desktop`'s `CloudDiscoverySource`.
//!
//! A cloud session pushes a `claude/<name>` branch and each of its commits ends with
//! `Claude-Session: https://claude.ai/code/session_<id>`. Branch + trailer is the identity.

use serde_json::Value;
use std::collections::BTreeMap;

/// Last commit younger than this: `cloud_active`.
pub const ACTIVE_SECS: i64 = 15 * 60;
/// Last commit younger than this (and not active): `cloud_quiet`; older: `cloud_stale`.
pub const QUIET_SECS: i64 = 24 * 60 * 60;
/// Branches every cloud session pushes to.
pub const CLAUDE_PREFIX: &str = "claude/";
/// Branch prefix of the retired status hook; leftovers are cleaned up, never read.
pub const BRANCH_PREFIX: &str = "claude/neil-status/";

/// `prompt_sha` of a session Neil adopted (never one Neil started): marks it as discovered.
/// A branch without trailers stores its `branch:<repo>#<branch>` key there instead.
pub const ADOPTED_MARK: &str = "discovered";

/// True for a row [`ADOPTED_MARK`] or a branch key was stored on.
pub fn is_adopted(prompt_sha: &str) -> bool {
    prompt_sha == ADOPTED_MARK || prompt_sha.starts_with("branch:")
}

/// The id part of a session id (`cse_X` / `session_X` → `X`), used by leftover status refs.
pub fn ref_id(cloud_session_id: &str) -> Option<&str> {
    if !crate::claude_ai::valid_session_id(cloud_session_id) {
        return None;
    }
    cloud_session_id
        .strip_prefix("cse_")
        .or_else(|| cloud_session_id.strip_prefix("session_"))
}

/// The remote branch of a leftover status branch (`id` from [`ref_id`]).
pub fn status_branch(id: &str) -> String {
    format!("{BRANCH_PREFIX}{id}")
}

/// `id` of a leftover `claude/neil-status/<id>` branch name.
pub fn status_branch_id(branch: &str) -> Option<&str> {
    let id = branch.strip_prefix(BRANCH_PREFIX)?;
    (!id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
    .then_some(id)
}

/// Activity state from the last commit time: `cloud_active` (< 15 min), `cloud_quiet` (< 24 h),
/// `cloud_stale`. Push activity, not busy/idle of the turn.
pub fn activity_state(last_commit_at: i64, now: i64) -> &'static str {
    let age = now - last_commit_at;
    if age < ACTIVE_SECS {
        "cloud_active"
    } else if age < QUIET_SECS {
        "cloud_quiet"
    } else {
        "cloud_stale"
    }
}

/// Value of header `name` (case-insensitive) in the raw output of `gh api -i`: status line,
/// headers, blank line, body. `None` when the header is absent.
pub fn http_header(raw: &str, name: &str) -> Option<String> {
    raw.lines()
        .take_while(|l| !l.trim().is_empty())
        .skip(1)
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.trim()
                .eq_ignore_ascii_case(name)
                .then(|| v.trim().to_string())
        })
}

/// The scopes of a classic token (`x-oauth-scopes` of a `gh api -i` reply). `None`: the
/// header is absent (fine-grained and app tokens do not report scopes).
pub fn oauth_scopes(raw: &str) -> Option<Vec<String>> {
    http_header(raw, "x-oauth-scopes").map(|v| {
        v.split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect()
    })
}

/// Login of a `gh api user` reply.
pub fn parse_user_login(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    let l = v.get("login")?.as_str()?;
    (!l.is_empty()).then(|| l.to_string())
}

/// A `claude/*` branch the user pushed or created, from their event feed.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PushedRef {
    pub repo: String,
    pub branch: String,
}

/// `PushEvent` / `CreateEvent` (branch) events whose ref is under `claude/` (the ref is
/// `refs/heads/claude/x` or `claude/x`). Deduplicated, in feed order.
pub fn parse_user_events(json: &str) -> Vec<PushedRef> {
    let Ok(Value::Array(evs)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let mut out: Vec<PushedRef> = vec![];
    for e in &evs {
        let ty = e["type"].as_str().unwrap_or_default();
        if ty != "PushEvent" && ty != "CreateEvent" {
            continue;
        }
        let p = &e["payload"];
        if ty == "CreateEvent" && p["ref_type"].as_str().is_some_and(|t| t != "branch") {
            continue;
        }
        let Some(r) = p["ref"].as_str() else { continue };
        let branch = r.strip_prefix("refs/heads/").unwrap_or(r);
        let Some(repo) = e["repo"]["name"].as_str() else {
            continue;
        };
        if !branch.starts_with(CLAUDE_PREFIX) || !valid_repo(repo) {
            continue;
        }
        let item = PushedRef {
            repo: repo.to_string(),
            branch: branch.to_string(),
        };
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

/// A `claude/*` push seen in the event feed, with the feed's own `public` flag (`None` when the
/// feed does not say). Used by the in-app guide to mark private repositories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushedRepo {
    pub repo: String,
    pub branch: String,
    pub public: Option<bool>,
}

/// Like [`parse_user_events`], with the `public` flag of the first event that names each branch.
pub fn parse_user_events_vis(json: &str) -> Vec<PushedRepo> {
    let Ok(Value::Array(evs)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let mut out: Vec<PushedRepo> = vec![];
    for e in &evs {
        let one = serde_json::to_string(&[e]).unwrap_or_default();
        for p in parse_user_events(&one) {
            if out.iter().any(|o| o.repo == p.repo && o.branch == p.branch) {
                continue;
            }
            out.push(PushedRepo {
                repo: p.repo,
                branch: p.branch,
                public: e["public"].as_bool(),
            });
        }
    }
    out
}

/// What `gh api -i user` says about the login, reduced: the login and whether the token
/// carries the `repo` scope (`None`: the `x-oauth-scopes` header is absent, as for
/// fine-grained tokens). Never the token, never other headers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GhLogin {
    pub login: Option<String>,
    pub repo_scope: Option<bool>,
}

/// Reduce the raw output of `gh api -i user` (status line, headers, blank line, body).
pub fn parse_gh_login(raw: &str) -> GhLogin {
    let (head, body) = raw
        .split_once("\r\n\r\n")
        .or_else(|| raw.split_once("\n\n"))
        .unwrap_or((raw, ""));
    let repo_scope = head.lines().find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.trim()
            .eq_ignore_ascii_case("x-oauth-scopes")
            .then(|| v.split(',').any(|s| s.trim() == "repo"))
    });
    GhLogin {
        login: parse_user_login(body),
        repo_scope,
    }
}

/// The session branches of a `matching-refs/heads/claude/` reply that are status branches
/// (`claude/neil-status/<id>`), as ids.
pub fn status_ids(refs_json: &str) -> Vec<String> {
    parse_refs(refs_json)
        .into_iter()
        .filter_map(|(b, _)| status_branch_id(&b).map(str::to_string))
        .collect()
}

fn valid_repo(s: &str) -> bool {
    let ok = |p: &str| {
        !p.is_empty()
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    };
    s.split_once('/').is_some_and(|(o, n)| {
        ok(o) && ok(n) && !o.starts_with(['-', '.']) && !n.starts_with(['-', '.'])
    })
}

/// `(branch, sha)` of every ref in a `matching-refs/heads/claude/` reply (`refs/heads/` stripped).
pub fn parse_refs(json: &str) -> Vec<(String, String)> {
    let Ok(Value::Array(refs)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    refs.iter()
        .filter_map(|r| {
            let name = r["ref"].as_str()?.strip_prefix("refs/heads/")?;
            let sha = r["object"]["sha"].as_str()?;
            (name.starts_with(CLAUDE_PREFIX) && !sha.is_empty())
                .then(|| (name.to_string(), sha.to_string()))
        })
        .collect()
}

/// `(branch, newest timestamp)` of the `claude/*` branches `login` pushed or created, from a
/// `repos/<r>/activity?actor=<login>` reply. Deletions are ignored; other actors are dropped.
pub fn parse_repo_activity(json: &str, login: &str) -> Vec<(String, i64)> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let mut by: BTreeMap<String, i64> = BTreeMap::new();
    for a in &items {
        let Some(b) = a["ref"]
            .as_str()
            .and_then(|r| r.strip_prefix("refs/heads/"))
            .filter(|b| b.starts_with(CLAUDE_PREFIX))
        else {
            continue;
        };
        let who = a["actor"]["login"].as_str().unwrap_or_default();
        if a["activity_type"].as_str() == Some("branch_deletion")
            || !who.eq_ignore_ascii_case(login)
        {
            continue;
        }
        let Some(t) = a["timestamp"].as_str().and_then(parse_time) else {
            continue;
        };
        let e = by.entry(b.to_string()).or_insert(t);
        *e = (*e).max(t);
    }
    by.into_iter().collect()
}

/// Non-archived repositories (`full_name`) pushed at or after `since`, newest first, from an
/// `orgs/<o>/repos` / `users/<u>/repos` reply.
pub fn parse_owner_repos(json: &str, since: i64) -> Vec<String> {
    let Ok(Value::Array(items)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    let mut v: Vec<(i64, String)> = items
        .iter()
        .filter(|r| r["archived"].as_bool() != Some(true))
        .filter_map(|r| {
            let name = r["full_name"].as_str().filter(|n| valid_repo(n))?;
            let at = parse_time(r["pushed_at"].as_str()?)?;
            (at >= since).then(|| (at, name.to_string()))
        })
        .collect();
    crate::sort::by(&mut *v, |a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    v.into_iter().map(|(_, n)| n).collect()
}

/// `owner/*` or `owner/name`, with a leading `!` to exclude it (a `cloud_scope` or
/// profile `repos` entry). `!` alone and `!!a/b` are not patterns.
pub fn valid_scope(pattern: &str) -> bool {
    let pattern = pattern.strip_prefix('!').unwrap_or(pattern);
    match pattern.strip_suffix("/*") {
        Some(o) => valid_repo(&format!("{o}/x")),
        None => valid_repo(pattern),
    }
}

/// An exclude entry: `!owner/*` or `!owner/name`.
pub fn is_exclude(pattern: &str) -> bool {
    pattern.starts_with('!')
}

/// A concrete `owner/name` entry (not an exclude, not `owner/*`): a repository to watch.
pub fn is_exact_repo(pattern: &str) -> bool {
    !is_exclude(pattern) && !pattern.ends_with("/*")
}

/// Does `repo` (`owner/name`) match the body of the scope `pattern` (a leading `!` is not
/// looked at: the same patterns exclude and include)? Case-insensitive.
pub fn scope_matches(pattern: &str, repo: &str) -> bool {
    let pattern = pattern.strip_prefix('!').unwrap_or(pattern);
    match pattern.strip_suffix("/*") {
        Some(o) => repo
            .split_once('/')
            .is_some_and(|(ro, _)| ro.eq_ignore_ascii_case(o)),
        None => pattern.eq_ignore_ascii_case(repo),
    }
}

/// Does a scope list let `repo` in? An exclude that matches always wins; a list of only
/// excludes means everything else; an empty list means everything.
pub fn scope_allows<S: AsRef<str>>(patterns: &[S], repo: &str) -> bool {
    let hit = |excl: bool| {
        patterns
            .iter()
            .map(AsRef::as_ref)
            .filter(|p| is_exclude(p) == excl)
            .any(|p| scope_matches(p, repo))
    };
    if hit(true) {
        return false;
    }
    patterns.iter().all(|p| is_exclude(p.as_ref())) || hit(false)
}

/// The profile a discovered session of `repo` goes to: the first profile whose `cloud_scope`
/// matches; else `default_profile` when it has no scope (or is not listed); else `None`.
pub fn route(
    profiles: &[(String, Option<Vec<String>>)],
    default_profile: &str,
    repo: &str,
) -> Option<String> {
    let hit = profiles.iter().find(|(_, sc)| {
        sc.as_deref()
            .is_some_and(|v| !v.is_empty() && scope_allows(v, repo))
    });
    if let Some((n, _)) = hit {
        return Some(n.clone());
    }
    let default_scoped = profiles
        .iter()
        .any(|(n, sc)| n == default_profile && sc.is_some());
    (!default_scoped).then(|| default_profile.to_string())
}

/// What one session left on one branch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionSummary {
    /// Identity: the claude.ai session id, or `branch:<repo>#<branch>` for a branch whose
    /// commits carry no trailer.
    pub key: String,
    /// The claude.ai session id; `None` for the trailer-less pseudo session.
    pub session_id: Option<String>,
    pub first_commit_at: i64,
    pub last_commit_at: i64,
    pub commits: u32,
    pub last_subject: String,
}

/// Key of the pseudo session of a branch without trailers.
pub fn branch_key(repo: &str, branch: &str) -> String {
    format!("branch:{repo}#{branch}")
}

/// The session id in the LAST `Claude-Session:` trailer line of a commit message.
pub fn trailer_session(message: &str) -> Option<String> {
    let line = message
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| l.starts_with("Claude-Session:"))?;
    let id = line
        .strip_prefix("Claude-Session:")?
        .trim()
        .strip_prefix("https://claude.ai/code/")?;
    crate::claude_ai::valid_session_id(id).then(|| id.to_string())
}

/// Unix seconds of an RFC 3339 timestamp (GitHub's `…Z`).
pub fn parse_time(s: &str) -> Option<i64> {
    time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
        .ok()
        .map(|t| t.unix_timestamp())
}

/// Sessions on one branch from a `commits?sha=<branch>` reply: split by trailer. Commits
/// without a trailer are ignored; with no trailer at all the branch is one pseudo session.
/// Sorted by `first_commit_at`, then key.
pub fn parse_commits(json: &str, repo: &str, branch: &str) -> Vec<SessionSummary> {
    let Ok(Value::Array(commits)) = serde_json::from_str::<Value>(json) else {
        return vec![];
    };
    summarize(&commits, repo, branch)
}

/// Sessions of the commits a branch is ahead of its base, from a `compare/<base>...<branch>`
/// reply (`{"commits": [...]}`); same split as [`parse_commits`]. Nothing ahead: no sessions.
pub fn parse_compare(json: &str, repo: &str, branch: &str) -> Vec<SessionSummary> {
    parse_compare_pages(&[json], repo, branch)
}

/// Like [`parse_compare`] over several pages of one compare: the union of their commits.
pub fn parse_compare_pages(pages: &[&str], repo: &str, branch: &str) -> Vec<SessionSummary> {
    let mut all: Vec<Value> = vec![];
    for json in pages {
        if let Ok(v) = serde_json::from_str::<Value>(json)
            && let Some(c) = v["commits"].as_array()
        {
            all.extend(c.iter().cloned());
        }
    }
    summarize(&all, repo, branch)
}

/// `total_commits` of a compare reply: how many commits the branch is ahead (the reply lists
/// the oldest first, 50 per page).
pub fn parse_compare_total(json: &str) -> Option<u64> {
    serde_json::from_str::<Value>(json).ok()?["total_commits"].as_u64()
}

/// Number of commits in a compare page.
pub fn compare_page_len(json: &str) -> usize {
    serde_json::from_str::<Value>(json)
        .ok()
        .and_then(|v| v["commits"].as_array().map(Vec::len))
        .unwrap_or(0)
}

/// The `default_branch` of a `repos/{r}` reply.
pub fn parse_default_branch(json: &str) -> Option<String> {
    if let Ok(v) = serde_json::from_str::<Value>(json) {
        return v["default_branch"].as_str().map(str::to_string);
    }
    // A redacted reply may not parse as JSON any more: read the one field as text.
    let rest = &json[json.find("\"default_branch\"")? + 16..];
    let rest = rest.trim_start().strip_prefix(':')?.trim_start();
    let name = rest.strip_prefix('"')?.split('"').next()?;
    (!name.is_empty()).then(|| name.to_string())
}

#[cfg(test)]
mod default_branch_tests {
    #[test]
    fn default_branch_from_json_or_a_masked_body() {
        use super::parse_default_branch as p;
        assert_eq!(p(r#"{"default_branch":"main"}"#).as_deref(), Some("main"));
        let masked = r#"{"a": [REDACTED], "default_branch": "trunk", "b": 1}"#;
        assert_eq!(p(masked).as_deref(), Some("trunk"));
        assert_eq!(p("{}"), None);
        assert_eq!(p("nope"), None);
    }
}

/// Whether session `i` of a branch group is superseded: another session committed later.
pub fn superseded(group: &[SessionSummary], i: usize) -> bool {
    group
        .iter()
        .any(|g| g.last_commit_at > group[i].last_commit_at)
}

/// Activity state of session `i` of a branch group: a superseded session is `cloud_stale`
/// whatever its age.
pub fn group_state(group: &[SessionSummary], i: usize, now: i64) -> &'static str {
    if superseded(group, i) {
        "cloud_stale"
    } else {
        activity_state(group[i].last_commit_at, now)
    }
}

fn summarize(commits: &[Value], repo: &str, branch: &str) -> Vec<SessionSummary> {
    // (session id, time, subject) per readable commit, newest first as GitHub sends them
    let rows: Vec<(Option<String>, i64, String)> = commits
        .iter()
        .filter_map(|c| {
            let msg = c["commit"]["message"].as_str()?;
            let at = parse_time(
                c["commit"]["committer"]["date"]
                    .as_str()
                    .or_else(|| c["commit"]["author"]["date"].as_str())?,
            )?;
            let subject = msg.lines().next().unwrap_or_default().trim().to_string();
            Some((trailer_session(msg), at, subject))
        })
        .collect();
    let mut by: BTreeMap<String, SessionSummary> = BTreeMap::new();
    let any = rows.iter().any(|(id, ..)| id.is_some());
    for (id, at, subject) in rows {
        let (key, session_id) = match id {
            Some(i) => (i.clone(), Some(i)),
            None if !any => (branch_key(repo, branch), None),
            None => continue,
        };
        let s = by.entry(key.clone()).or_insert(SessionSummary {
            key,
            session_id,
            first_commit_at: at,
            last_commit_at: i64::MIN,
            commits: 0,
            last_subject: String::new(),
        });
        s.commits += 1;
        s.first_commit_at = s.first_commit_at.min(at);
        if at > s.last_commit_at {
            s.last_commit_at = at;
            s.last_subject = subject;
        }
    }
    let mut v: Vec<_> = by.into_values().collect();
    crate::sort::by(&mut *v, |a, b| {
        (a.first_commit_at, &a.key).cmp(&(b.first_commit_at, &b.key))
    });
    v
}

/// Index of the root of a branch group: a session already known to Neil wins (oldest first
/// among those), else the oldest `first_commit_at`. The others are its children.
pub fn root_index(
    group: &[SessionSummary],
    is_known: impl Fn(&SessionSummary) -> bool,
) -> Option<usize> {
    let best = |known_only: bool| {
        group
            .iter()
            .enumerate()
            .filter(|(_, s)| !known_only || is_known(s))
            .min_by(|(_, a), (_, b)| (a.first_commit_at, &a.key).cmp(&(b.first_commit_at, &b.key)))
            .map(|(i, _)| i)
    };
    best(true).or_else(|| best(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const A: &str = "session_01AbCdEfGhIjKlMn";
    const B: &str = "session_01ZzYyXxWwVvUuTt";

    fn msg(subject: &str, id: &str) -> String {
        format!(
            "{subject}\n\nbody\n\nCo-Authored-By: Claude <noreply@anthropic.com>\nClaude-Session: https://claude.ai/code/{id}"
        )
    }
    fn commit(message: &str, date: &str) -> Value {
        json!({"sha":"a","commit":{"message":message,"committer":{"date":date},"author":{"date":"2000-01-01T00:00:00Z"}}})
    }

    #[test]
    fn http_header_is_case_insensitive_and_stops_at_the_body() {
        let raw = "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: repo, read:org\r\nEtag: \"a\"\r\n\r\nx-oauth-scopes: body";
        assert_eq!(
            http_header(raw, "x-oauth-scopes").as_deref(),
            Some("repo, read:org")
        );
        assert_eq!(http_header(raw, "x-github-sso"), None);
        assert_eq!(
            oauth_scopes(raw),
            Some(vec!["repo".to_string(), "read:org".to_string()])
        );
        assert_eq!(oauth_scopes("HTTP/2 200\n\n{}"), None);
        assert_eq!(
            oauth_scopes("HTTP/2 200\nX-OAuth-Scopes: \n\n{}"),
            Some(vec![])
        );
    }

    #[test]
    fn activity_thresholds() {
        assert_eq!(activity_state(1000, 1000), "cloud_active");
        assert_eq!(activity_state(1000, 1000 + 899), "cloud_active");
        assert_eq!(activity_state(1000, 1000 + 900), "cloud_quiet");
        assert_eq!(activity_state(1000, 1000 + 86_399), "cloud_quiet");
        assert_eq!(activity_state(1000, 1000 + 86_400), "cloud_stale");
        assert_eq!(activity_state(2000, 1000), "cloud_active"); // clock skew
    }

    #[test]
    fn user_events_keep_only_claude_pushes_and_creates() {
        let j = json!([
            {"type":"PushEvent","repo":{"name":"acme/api"},"payload":{"ref":"refs/heads/claude/x"}},
            {"type":"PushEvent","repo":{"name":"acme/api"},"payload":{"ref":"refs/heads/claude/x"}},
            {"type":"CreateEvent","repo":{"name":"me/phone"},"payload":{"ref":"claude/y","ref_type":"branch"}},
            {"type":"CreateEvent","repo":{"name":"me/t"},"payload":{"ref":"claude/tag","ref_type":"tag"}},
            {"type":"PushEvent","repo":{"name":"acme/api"},"payload":{"ref":"refs/heads/main"}},
            {"type":"WatchEvent","repo":{"name":"acme/w"},"payload":{"ref":"claude/z"}},
            {"type":"PushEvent","repo":{"name":"bad repo"},"payload":{"ref":"claude/z"}},
            {"type":"PushEvent","payload":{"ref":"claude/z"}},
        ])
        .to_string();
        let got = parse_user_events(&j);
        let want = |r: &str, b: &str| PushedRef {
            repo: r.into(),
            branch: b.into(),
        };
        assert_eq!(
            got,
            vec![want("acme/api", "claude/x"), want("me/phone", "claude/y")]
        );
        assert!(parse_user_events("nope").is_empty());
    }

    #[test]
    fn refs_and_login() {
        let j = json!([
            {"ref":"refs/heads/claude/a","object":{"sha":"1"}},
            {"ref":"refs/heads/claude/neil-status/x","object":{"sha":"2"}},
            {"ref":"refs/heads/other","object":{"sha":"3"}},
            {"ref":"refs/heads/claude/nosha"},
        ])
        .to_string();
        assert_eq!(
            parse_refs(&j),
            vec![
                ("claude/a".to_string(), "1".to_string()),
                ("claude/neil-status/x".to_string(), "2".to_string())
            ]
        );
        assert_eq!(
            parse_user_login(r#"{"login":"octo"}"#).as_deref(),
            Some("octo")
        );
        assert_eq!(parse_user_login("{}"), None);
        assert_eq!(
            status_branch_id("claude/neil-status/01Ab_c-d"),
            Some("01Ab_c-d")
        );
        assert_eq!(status_branch_id("claude/neil-status/"), None);
        assert_eq!(status_branch_id("claude/neil-status/a/b"), None);
        assert_eq!(status_branch_id("claude/x"), None);
    }

    #[test]
    fn trailer_is_the_last_valid_line() {
        assert_eq!(trailer_session(&msg("s", A)).as_deref(), Some(A));
        let two = format!(
            "s\n\nClaude-Session: https://claude.ai/code/{A}\nClaude-Session: https://claude.ai/code/{B}\n"
        );
        assert_eq!(trailer_session(&two).as_deref(), Some(B));
        // the last trailer line decides, an invalid one does not fall back
        let bad = format!(
            "s\n\nClaude-Session: https://claude.ai/code/{A}\nClaude-Session: https://claude.ai/code/x"
        );
        assert_eq!(trailer_session(&bad), None);
        for m in [
            "s",
            "Claude-Session: https://evil.example/code/session_01AbCdEfGhIj",
            "Claude-Session: https://claude.ai.evil/code/session_01AbCdEfGhIj",
            "Claude-Session: session_01AbCdEfGhIj",
            "Claude-Session: https://claude.ai/code/session_01AbCdEfGhIj?x=1",
            "Claude-Session: https://claude.ai/code/../../x",
        ] {
            assert_eq!(trailer_session(m), None, "{m}");
        }
    }

    #[test]
    fn commits_split_by_session() {
        let j = json!([
            commit(&msg("third", A), "2026-12-04T12:00:00Z"),
            commit("no trailer", "2026-12-04T11:30:00Z"),
            commit(&msg("second", B), "2026-12-04T11:00:00Z"),
            commit(&msg("first", A), "2026-12-04T10:00:00Z"),
        ])
        .to_string();
        let v = parse_commits(&j, "acme/api", "claude/x");
        assert_eq!(v.len(), 2);
        let a = v.iter().find(|s| s.key == A).unwrap();
        assert_eq!(a.session_id.as_deref(), Some(A));
        assert_eq!((a.commits, a.last_subject.as_str()), (2, "third"));
        assert_eq!(a.last_commit_at - a.first_commit_at, 2 * 3600);
        // oldest first
        assert_eq!(v[0].key, A);
        assert_eq!(v[1].key, B);
        assert_eq!(v[1].first_commit_at, v[1].last_commit_at);
    }

    #[test]
    fn trailerless_branch_is_one_pseudo_session() {
        let j = json!([
            commit("two", "2026-12-04T12:00:00Z"),
            commit("one", "2026-12-04T10:00:00Z"),
        ])
        .to_string();
        let v = parse_commits(&j, "acme/api", "claude/x");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].key, "branch:acme/api#claude/x");
        assert_eq!(v[0].session_id, None);
        assert_eq!((v[0].commits, v[0].last_subject.as_str()), (2, "two"));
        assert!(parse_commits("[]", "a/b", "claude/x").is_empty());
        assert!(parse_commits("{}", "a/b", "claude/x").is_empty());
    }

    #[test]
    fn compare_reads_the_commits_array_and_default_branch() {
        let j = json!({"ahead_by": 1, "commits": [commit(&msg("own", A), "2026-12-04T12:00:00Z")]})
            .to_string();
        let v = parse_compare(&j, "acme/api", "claude/x");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].key, A);
        assert!(parse_compare(r#"{"commits":[]}"#, "a/b", "claude/x").is_empty());
        assert!(parse_compare("[]", "a/b", "claude/x").is_empty());
        assert_eq!(
            parse_default_branch(r#"{"default_branch":"main"}"#).as_deref(),
            Some("main")
        );
        assert_eq!(parse_default_branch("{}"), None);
    }

    #[test]
    fn only_the_newest_session_of_a_group_is_not_stale() {
        let mut older = s("a", 0);
        older.last_commit_at = 1000;
        let mut newer = s("b", 0);
        newer.last_commit_at = 1100;
        let g = [older, newer];
        assert_eq!(group_state(&g, 0, 1200), "cloud_stale");
        assert_eq!(group_state(&g, 1, 1200), "cloud_active");
        // a tie supersedes nobody
        let mut tie = s("c", 0);
        tie.last_commit_at = 1100;
        let g = [g[1].clone(), tie];
        assert_eq!(group_state(&g, 0, 1200), "cloud_active");
    }

    #[test]
    fn invalid_ids_and_dates_are_ignored() {
        let j = json!([
            commit(&msg("bad id", "session_x"), "2026-12-04T12:00:00Z"),
            commit(&msg("bad date", A), "yesterday"),
        ])
        .to_string();
        // the bad-id commit has a trailer line but no valid id: counts as trailer-less
        let v = parse_commits(&j, "a/b", "claude/x");
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].session_id, None);
    }

    fn s(key: &str, first: i64) -> SessionSummary {
        SessionSummary {
            key: key.into(),
            session_id: Some(key.into()),
            first_commit_at: first,
            last_commit_at: first,
            commits: 1,
            last_subject: String::new(),
        }
    }

    #[test]
    fn scope_excludes_win_and_a_list_of_only_excludes_means_the_rest() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let s = l(&["acme/*", "!acme/secret"]);
        assert!(scope_allows(&s, "acme/api") && !scope_allows(&s, "acme/secret"));
        assert!(!scope_allows(&s, "other/api"));
        let s = l(&["!acme/*"]);
        assert!(!scope_allows(&s, "ACME/api") && scope_allows(&s, "other/api"));
        // an exclude wins over an include of the same repository
        let s = l(&["!acme/*", "acme/api"]);
        assert!(!scope_allows(&s, "acme/api") && !scope_allows(&s, "other/x"));
        assert!(scope_allows::<String>(&[], "any/thing"));
        for ok in ["!acme/*", "!acme/api", "acme/*"] {
            assert!(valid_scope(ok), "{ok}");
        }
        for bad in ["!", "!!a/b", "!a", "!*/x", "!/*"] {
            assert!(!valid_scope(bad), "{bad}");
        }
        // routing: an excluded repository goes to no scoped profile
        let ps = vec![("a".to_string(), Some(l(&["!acme/secret"])))];
        assert_eq!(route(&ps, "d", "acme/api").as_deref(), Some("a"));
        assert_eq!(route(&ps, "d", "acme/secret").as_deref(), Some("d"));
        assert!(is_exact_repo("a/b") && !is_exact_repo("a/*") && !is_exact_repo("!a/b"));
    }

    #[test]
    fn repo_activity_keeps_own_claude_branches_newest_first_wins() {
        let j = json!([
            {"ref":"refs/heads/claude/x","activity_type":"push","timestamp":"2026-12-04T10:00:00Z","actor":{"login":"Octo"}},
            {"ref":"refs/heads/claude/x","activity_type":"force_push","timestamp":"2026-12-04T12:00:00Z","actor":{"login":"octo"}},
            {"ref":"refs/heads/claude/y","activity_type":"branch_deletion","timestamp":"2026-12-04T12:00:00Z","actor":{"login":"octo"}},
            {"ref":"refs/heads/claude/z","activity_type":"push","timestamp":"2026-12-04T12:00:00Z","actor":{"login":"other"}},
            {"ref":"refs/heads/main","activity_type":"push","timestamp":"2026-12-04T12:00:00Z","actor":{"login":"octo"}},
            {"ref":"refs/heads/claude/w","activity_type":"branch_creation","timestamp":"bad","actor":{"login":"octo"}},
        ])
        .to_string();
        assert_eq!(
            parse_repo_activity(&j, "octo"),
            vec![(
                "claude/x".to_string(),
                parse_time("2026-12-04T12:00:00Z").unwrap()
            )]
        );
        assert!(parse_repo_activity("{}", "octo").is_empty());
    }

    #[test]
    fn owner_repos_skip_archived_and_old_newest_first() {
        let j = json!([
            {"full_name":"acme/old","pushed_at":"2026-11-01T00:00:00Z","archived":false},
            {"full_name":"acme/a","pushed_at":"2026-12-03T00:00:00Z","archived":false},
            {"full_name":"acme/arch","pushed_at":"2026-12-04T00:00:00Z","archived":true},
            {"full_name":"acme/b","pushed_at":"2026-12-04T00:00:00Z"},
            {"full_name":"bad name","pushed_at":"2026-12-04T00:00:00Z"},
        ])
        .to_string();
        let since = parse_time("2026-12-01T00:00:00Z").unwrap();
        assert_eq!(parse_owner_repos(&j, since), ["acme/b", "acme/a"]);
    }

    #[test]
    fn scope_patterns_and_routing() {
        assert!(valid_scope("camunda/*") && valid_scope("me/neil"));
        for bad in ["*", "a/*/b", "/*", "a", "a b/*", "*/x", "a/b/c"] {
            assert!(!valid_scope(bad), "{bad}");
        }
        assert!(scope_matches("Camunda/*", "camunda/zeebe"));
        assert!(scope_matches("me/Neil", "ME/neil"));
        assert!(!scope_matches("me/neil", "me/neil2"));
        assert!(!scope_matches("camunda/*", "camundax/a"));
        let p = |n: &str, s: Option<&[&str]>| {
            (
                n.to_string(),
                s.map(|s| s.iter().map(|x| x.to_string()).collect::<Vec<_>>()),
            )
        };
        let list = vec![
            p("personal", None),
            p("work", Some(&["camunda/*", "me/tools"])),
        ];
        let r = |repo| route(&list, "personal", repo);
        assert_eq!(r("camunda/zeebe").as_deref(), Some("work"));
        assert_eq!(r("me/tools").as_deref(), Some("work"));
        assert_eq!(r("me/other").as_deref(), Some("personal"));
        // a scoped default adopts only its scope
        let list = vec![p("work", Some(&["camunda/*"]))];
        assert_eq!(route(&list, "work", "camunda/x").as_deref(), Some("work"));
        assert_eq!(route(&list, "work", "me/x"), None);
        assert_eq!(route(&[], "default", "me/x").as_deref(), Some("default"));
    }

    #[test]
    fn root_is_oldest_unless_one_is_known() {
        let g = vec![s("a", 10), s("b", 20), s("c", 30)];
        assert_eq!(root_index(&g, |_| false), Some(0));
        assert_eq!(root_index(&g, |x| x.key == "c"), Some(2));
        assert_eq!(root_index(&g, |x| x.key != "a"), Some(1));
        assert_eq!(root_index(&[], |_| false), None);
    }
}

#[cfg(test)]
mod guide_tests {
    use super::*;

    #[test]
    fn events_keep_the_public_flag() {
        let j = r#"[
          {"type":"PushEvent","public":false,"repo":{"name":"me/priv"},"payload":{"ref":"refs/heads/claude/a"}},
          {"type":"PushEvent","public":true,"repo":{"name":"me/pub"},"payload":{"ref":"refs/heads/claude/b"}},
          {"type":"PushEvent","repo":{"name":"me/unk"},"payload":{"ref":"refs/heads/claude/c"}},
          {"type":"PushEvent","public":true,"repo":{"name":"me/x"},"payload":{"ref":"refs/heads/main"}}]"#;
        let v = parse_user_events_vis(j);
        let got: Vec<_> = v.iter().map(|p| (p.repo.as_str(), p.public)).collect();
        assert_eq!(
            got,
            [
                ("me/priv", Some(false)),
                ("me/pub", Some(true)),
                ("me/unk", None)
            ]
        );
    }

    #[test]
    fn gh_login_reduces_headers_and_body() {
        let raw = "HTTP/2.0 200 OK\r\nX-Oauth-Scopes: gist, read:org, repo\r\nAuthorization: token ghp_SECRET\r\n\r\n{\"login\":\"octo\"}";
        let g = parse_gh_login(raw);
        assert_eq!(g.login.as_deref(), Some("octo"));
        assert_eq!(g.repo_scope, Some(true));
        let no = parse_gh_login("HTTP/2.0 200 OK\nx-oauth-scopes: gist\n\n{\"login\":\"o\"}");
        assert_eq!(no.repo_scope, Some(false));
        let fine = parse_gh_login("HTTP/2.0 200 OK\netag: x\n\n{\"login\":\"o\"}");
        assert_eq!(fine.repo_scope, None);
        assert!(!format!("{g:?}").contains("SECRET"));
    }

    #[test]
    fn status_ids_pick_only_status_branches() {
        let j = r#"[{"ref":"refs/heads/claude/neil-status/cse_1","object":{"sha":"a"}},
                    {"ref":"refs/heads/claude/work","object":{"sha":"b"}}]"#;
        assert_eq!(status_ids(j), ["cse_1"]);
    }
}
