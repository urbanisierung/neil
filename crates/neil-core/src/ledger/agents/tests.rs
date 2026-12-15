//! Synthetic fixtures built from the shapes in the agents' source (see the module docs).
use super::*;
use crate::agents::Usage;
use serde_json::json;
use std::fs;
use std::time::Duration;

fn write(p: &Path, lines: &[String]) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, lines.join("\n") + "\n").unwrap();
}

fn tu(i: u64, c: u64, o: u64, r: u64, t: u64) -> serde_json::Value {
    json!({"input_tokens": i, "cached_input_tokens": c, "cache_write_input_tokens": 0,
           "output_tokens": o, "reasoning_output_tokens": r, "total_tokens": t})
}

fn l(v: serde_json::Value) -> String {
    v.to_string()
}

const ID: &str = "0195cda5-433d-7f9a-9d7b-a9f15b60c2e2";

fn meta(id: &str, cwd: &str, ts: &str) -> String {
    l(json!({"timestamp": ts, "type": "session_meta",
        "payload": {"session_id": id, "id": id, "timestamp": ts, "cwd": cwd,
                    "originator": "codex_cli", "cli_version": "0.177.3",
                    "source": "cli", "model_provider": "acme"}}))
}

fn count(info: serde_json::Value) -> String {
    l(
        json!({"timestamp": "2026-12-12T10:01:00Z", "type": "event_msg",
             "payload": {"type": "token_count", "info": info, "rate_limits": null}}),
    )
}

fn at(secs: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs as u64)
}

// 2026-12-12T10:00:00Z
const T0: i64 = 1_797_069_600;

fn codex_file(home: &Path, name: &str, lines: &[String]) -> PathBuf {
    let p = home.join("sessions/2026/12/12").join(name);
    write(&p, lines);
    p
}

#[test]
fn homes_follow_the_override() {
    let h = Path::new("/h");
    assert_eq!(codex::home(None, h), Path::new("/h/.codex"));
    assert_eq!(codex::home(Some(Path::new("")), h), Path::new("/h/.codex"));
    assert_eq!(codex::home(Some(Path::new("/c")), h), Path::new("/c"));
    assert_eq!(gemini::home(None, h), Path::new("/h/.gemini"));
    assert_eq!(
        gemini::home(Some(Path::new("/g")), h),
        Path::new("/g/.gemini")
    );
    assert_eq!(home_var(Usage::Codex), Some("CODEX_HOME"));
    assert_eq!(home_var(Usage::Claude), None);
}

#[test]
fn safe_ids() {
    assert!(safe_id(ID) && safe_id("ses_1.a-b"));
    for bad in ["", "-r", "a b", "a;b", "a\n", &"x".repeat(129)] {
        assert!(!safe_id(bad), "{bad:?}");
    }
}

#[test]
fn codex_usage_is_the_last_cumulative_total_not_a_sum() {
    let d = tempfile::tempdir().unwrap();
    let p = codex_file(
        d.path(),
        &format!("rollout-2026-12-12T10-00-00-{ID}.jsonl"),
        &[
            meta(ID, "/work/acme", "2026-12-12T10:00:01Z"),
            l(
                json!({"type": "turn_context", "payload": {"cwd": "/work/acme", "model": "gpt-acme"}}),
            ),
            count(json!(null)),
            count(
                json!({"total_token_usage": tu(100, 40, 20, 5, 120), "last_token_usage": tu(100, 40, 20, 5, 120)}),
            ),
            "not json token_count".into(),
            l(
                json!({"type": "response_item", "payload": {"type": "message", "text": "token_count"}}),
            ),
            count(
                json!({"total_token_usage": tu(300, 90, 70, 9, 370), "last_token_usage": tu(200, 50, 50, 4, 250), "model_context_window": 1000}),
            ),
            count(json!(null)),
        ],
    );
    let u = read_usage(Usage::Codex, &p).unwrap();
    assert_eq!(
        (u.input, u.output, u.cached, u.reasoning, u.total),
        (300, 70, 90, 9, 370)
    );
    assert_eq!(u.session_id.as_deref(), Some(ID));
    assert_eq!(u.cwd.as_deref(), Some("/work/acme"));
    assert_eq!(u.model.as_deref(), Some("gpt-acme"));
    assert_eq!(u.skipped, 1);
    assert_eq!(u.io(), 370);
}

#[test]
fn codex_new_records_and_snapshots_and_missing_total() {
    let d = tempfile::tempdir().unwrap();
    let rec = |model: &str, t: serde_json::Value| {
        l(json!({"type": "token_usage_record", "payload": {
            "thread_id": ID, "turn_id": "t1", "session_id": ID, "root_turn_id": "t1",
            "response_id": "r", "model": model, "usage": t, "turn_token_usage": t,
            "thread_token_usage": t}}))
    };
    let p = codex_file(
        d.path(),
        "rollout-2026-12-12T10-00-00-x.jsonl",
        &[
            meta(ID, "/work/acme", "2026-12-12T10:00:01Z"),
            rec("gpt-a", tu(10, 2, 3, 1, 13)),
            l(json!({"type": "compacted", "payload": {"message": "",
                "latest_token_usage_record": {"thread_token_usage": tu(50, 0, 10, 0, 0)}}})),
            rec("gpt-b", tu(60, 5, 12, 2, 0)),
        ],
    );
    let u = read_usage(Usage::Codex, &p).unwrap();
    // total_tokens 0 falls back to input + output
    assert_eq!(
        (u.input, u.output, u.total, u.model.as_deref()),
        (60, 12, 72, Some("gpt-b"))
    );
    let c = codex_file(
        d.path(),
        "rollout-2026-12-12T10-00-00-y.jsonl",
        &[l(
            json!({"type": "compacted", "payload": {"latest_token_usage_record": {"thread_token_usage": tu(7, 0, 1, 0, 8)}}}),
        )],
    );
    assert_eq!(read_usage(Usage::Codex, &c).unwrap().total, 8);
}

#[test]
fn codex_legacy_bare_meta_has_an_id_but_no_folder_and_no_usage() {
    let d = tempfile::tempdir().unwrap();
    let p = codex_file(
        d.path(),
        &format!("rollout-2026-12-12T10-00-00-{ID}.jsonl"),
        &[
            l(json!({"id": ID, "timestamp": "2026-12-12T10:00:01Z", "instructions": "x"})),
            count(json!(null)),
        ],
    );
    let u = read_usage(Usage::Codex, &p).unwrap();
    assert_eq!(
        (u.session_id.as_deref(), u.cwd.is_none(), u.total),
        (Some(ID), true, 0)
    );
    let q = Query {
        cwd: "/work/acme",
        since: at(T0),
        exclude: &[],
    };
    assert_eq!(locate(Usage::Codex, d.path(), &q), Lookup::NotFound);
}

#[test]
fn codex_find_matches_folder_and_time_and_never_guesses() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    let q = |cwd: &'static str, since: i64| Query {
        cwd,
        since: at(since),
        exclude: &[],
    };
    // before the spawn, other folder, sub-agent, compressed: all ignored
    codex_file(
        h,
        "rollout-2026-12-12T09-00-00-a.jsonl",
        &[meta("a", "/work/acme", "2026-12-12T09:00:00Z")],
    );
    codex_file(
        h,
        "rollout-2026-12-12T10-00-00-b.jsonl",
        &[meta("b", "/work/other", "2026-12-12T10:00:05Z")],
    );
    codex_file(
        h,
        "rollout-2026-12-12T10-00-00-c.jsonl",
        &[l(
            json!({"type": "session_meta", "payload": {"id": "c", "cwd": "/work/acme",
            "timestamp": "2026-12-12T10:00:05Z", "parent_thread_id": "a"}}),
        )],
    );
    codex_file(
        h,
        "rollout-2026-12-12T10-00-00-d.jsonl.zst",
        &[meta("d", "/work/acme", "2026-12-12T10:00:05Z")],
    );
    codex_file(
        h,
        "notes.jsonl",
        &[meta("e", "/work/acme", "2026-12-12T10:00:05Z")],
    );
    assert_eq!(
        locate(Usage::Codex, h, &q("/work/acme", T0)),
        Lookup::NotFound
    );
    // one match; a trailing slash on the folder is fine; revert-style name works
    let f = format!("rollout-2026-12-12T10-00-06-{ID}_{ID}.jsonl");
    let p = codex_file(h, &f, &[meta(ID, "/work/acme", "2026-12-12T10:00:06Z")]);
    match locate(Usage::Codex, h, &q("/work/acme/", T0)) {
        Lookup::One(s) => assert_eq!((s.path, s.id.as_str(), s.started), (p, ID, Some(T0 + 6))),
        o => panic!("{o:?}"),
    }
    // a second session of the same folder in the window: ambiguous, unless one is excluded
    codex_file(
        h,
        "rollout-2026-12-12T10-00-09-f.jsonl",
        &[meta("f", "/work/acme", "2026-12-12T10:00:09Z")],
    );
    assert_eq!(
        locate(Usage::Codex, h, &q("/work/acme", T0)),
        Lookup::Ambiguous(2)
    );
    let ex = [ID.to_string()];
    let q2 = Query {
        cwd: "/work/acme",
        since: at(T0),
        exclude: &ex,
    };
    assert!(matches!(locate(Usage::Codex, h, &q2), Lookup::One(s) if s.id == "f"));
    // a later spawn only sees later files
    assert!(
        matches!(locate(Usage::Codex, h, &q("/work/acme", T0 + 9)), Lookup::One(s) if s.id == "f")
    );
    // by id
    assert!(locate_id(Usage::Codex, h, "/work/acme", ID, at(T0)).is_some());
    assert!(locate_id(Usage::Codex, h, "/work/acme", "-x", at(T0)).is_none());
    assert!(locate_id(Usage::Codex, h, "/work/acme", "nope", at(T0)).is_none());
}

#[test]
fn codex_empty_and_missing_dirs() {
    let d = tempfile::tempdir().unwrap();
    let q = Query {
        cwd: "/w",
        since: at(T0),
        exclude: &[],
    };
    assert_eq!(locate(Usage::Codex, d.path(), &q), Lookup::NotFound);
    assert_eq!(
        locate(Usage::Codex, &d.path().join("none"), &q),
        Lookup::NotFound
    );
    assert!(read_usage(Usage::Codex, &d.path().join("none.jsonl")).is_none());
    let e = d.path().join("empty.jsonl");
    fs::write(&e, "").unwrap();
    let u = read_usage(Usage::Codex, &e).unwrap();
    assert_eq!((u.session_id, u.total, u.records), (None, 0, 0));
    assert!(read_usage(Usage::Claude, &e).is_none());
}

const SID: &str = "5b2f9c1e-0a4d-4c7e-9a31-6d8e2f0b7c11";

fn gem_meta(id: &str, start: &str, kind: &str) -> String {
    l(
        json!({"sessionId": id, "projectHash": "h", "startTime": start,
             "lastUpdated": start, "kind": kind}),
    )
}

fn gem_msg(id: &str, ty: &str, tokens: Option<[u64; 5]>) -> String {
    let mut v = json!({"id": id, "type": ty, "timestamp": "2026-12-12T10:00:10Z", "content": "hi"});
    if let Some([i, o, c, th, t]) = tokens {
        v["tokens"] =
            json!({"input": i, "output": o, "cached": c, "thoughts": th, "tool": 0, "total": t});
        v["model"] = json!("gemini-acme");
    }
    l(v)
}

fn gem_home(h: &Path) {
    fs::create_dir_all(h.join("tmp/acme-widgets")).unwrap();
    fs::write(
        h.join("projects.json"),
        json!({"projects": {"/work/acme": "acme-widgets", "/work/other": "other"}}).to_string(),
    )
    .unwrap();
}

#[test]
fn gemini_sums_billed_tokens_and_honours_rewind_set_patch() {
    let d = tempfile::tempdir().unwrap();
    gem_home(d.path());
    let p = d.path().join(format!(
        "tmp/acme-widgets/chats/session-2026-12-12T10-00-{}.jsonl",
        &SID[..8]
    ));
    write(
        &p,
        &[
            gem_meta(SID, "2026-12-12T10:00:03Z", "main"),
            gem_msg("u1", "user", None),
            gem_msg("g1", "gemini", Some([100, 10, 40, 3, 113])),
            gem_msg("u2", "user", None),
            gem_msg("g2", "gemini", Some([150, 20, 60, 0, 170])),
            l(json!({"$set": {"lastUpdated": "2026-12-12T10:05:00Z"}})),
            "{broken".into(),
            // g2 updated in place: counted once, last record wins
            gem_msg("g2", "gemini", Some([160, 25, 60, 0, 185])),
            gem_msg("u3", "user", None),
            gem_msg("g3", "gemini", Some([200, 30, 80, 6, 236])),
            l(json!({"$patch": {"id": "g1", "content": "edited"}})),
        ],
    );
    let u = read_usage(Usage::Gemini, &p).unwrap();
    assert_eq!(
        (u.input, u.output, u.cached, u.reasoning, u.total),
        (460, 65, 180, 9, 534)
    );
    assert_eq!(
        (u.records, u.skipped, u.session_id.as_deref()),
        (3, 1, Some(SID))
    );
    assert_eq!(u.model.as_deref(), Some("gemini-acme"));
    // rewind to u3 drops u3 and g3; removeIds drops g1
    let mut more = fs::read_to_string(&p).unwrap();
    more += &(l(json!({"$rewindTo": "u3"})) + "\n");
    more += &(l(json!({"$patch": {"removeIds": ["g1"]}})) + "\n");
    fs::write(&p, &more).unwrap();
    let u = read_usage(Usage::Gemini, &p).unwrap();
    assert_eq!((u.input, u.output, u.records), (160, 25, 1));
    // an unknown rewind id drops everything (the CLI does the same)
    fs::write(&p, more + &l(json!({"$rewindTo": "zz"})) + "\n").unwrap();
    assert_eq!(read_usage(Usage::Gemini, &p).unwrap().records, 0);
}

#[test]
fn gemini_old_json_and_set_messages() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("session-2025-01-01T10-00-abcd1234.json");
    fs::write(
        &p,
        json!({"sessionId": "abcd1234-0000", "startTime": "2025-01-01T10:00:00Z", "messages": [
            {"id": "1", "type": "user", "content": "x"},
            {"id": "2", "type": "gemini", "tokens": {"input": 5, "output": 2, "cached": 0, "total": 7}}]})
        .to_string(),
    )
    .unwrap();
    let u = read_usage(Usage::Gemini, &p).unwrap();
    assert_eq!((u.input, u.output, u.total, u.records), (5, 2, 7, 1));
    let j = d.path().join("s.jsonl");
    write(
        &j,
        &[
            gem_meta(SID, "2026-12-12T10:00:03Z", "main"),
            l(
                json!({"$set": {"messages": [{"id": "a", "type": "gemini", "tokens": {"input": 9, "output": 1}}]}}),
            ),
        ],
    );
    let u = read_usage(Usage::Gemini, &j).unwrap();
    assert_eq!((u.input, u.total), (9, 10));
}

#[test]
fn gemini_find_uses_the_registry_then_markers_then_the_legacy_hash() {
    let d = tempfile::tempdir().unwrap();
    let h = d.path();
    gem_home(h);
    let chats = h.join("tmp/acme-widgets/chats");
    let q = |cwd: &'static str, since: i64| Query {
        cwd,
        since: at(since),
        exclude: &[],
    };
    // sub-agent files (nested) and old sessions are ignored
    write(
        &chats.join("sub/x.jsonl"),
        &[gem_meta("sub", "2026-12-12T10:00:05Z", "subagent")],
    );
    write(
        &chats.join("session-2026-12-12T09-00-old00000.jsonl"),
        &[gem_meta("old00000-1", "2026-12-12T09:00:00Z", "main")],
    );
    write(
        &chats.join("session-2026-12-12T10-00-zzzzzzzz.jsonl"),
        &[gem_meta("zzzzzzzz-1", "2026-12-12T10:00:05Z", "subagent")],
    );
    assert_eq!(
        locate(Usage::Gemini, h, &q("/work/acme", T0)),
        Lookup::NotFound
    );
    let p = chats.join(format!("session-2026-12-12T10-00-{}.jsonl", &SID[..8]));
    write(&p, &[gem_meta(SID, "2026-12-12T10:00:06Z", "main")]);
    assert!(
        matches!(locate(Usage::Gemini, h, &q("/work/acme/", T0)), Lookup::One(s) if s.id == SID && s.path == p)
    );
    assert_eq!(
        locate(Usage::Gemini, h, &q("/work/other", T0)),
        Lookup::NotFound
    );
    // a second one in the same project: ambiguous
    write(
        &chats.join("session-2026-12-12T10-01-bbbbbbbb.jsonl"),
        &[gem_meta("bbbbbbbb-1", "2026-12-12T10:01:00Z", "main")],
    );
    assert_eq!(
        locate(Usage::Gemini, h, &q("/work/acme", T0)),
        Lookup::Ambiguous(2)
    );
    assert_eq!(
        locate_id(Usage::Gemini, h, "/work/acme", SID, at(T0)),
        Some(p)
    );
    assert_eq!(
        locate_id(Usage::Gemini, h, "/work/acme", "bbbbbbbb-2", at(T0)),
        None
    );
    // no registry entry: `.project_root` marker
    fs::write(h.join("projects.json"), "{ not json").unwrap();
    fs::write(h.join("tmp/acme-widgets/.project_root"), "/work/acme\n").unwrap();
    assert_eq!(
        locate(Usage::Gemini, h, &q("/work/acme", T0)),
        Lookup::Ambiguous(2)
    );
    // legacy folder named by the sha256 hex of the path
    use sha2::{Digest, Sha256};
    let hex = hex::encode(Sha256::digest(b"/work/legacy"));
    write(
        &h.join("tmp")
            .join(&hex)
            .join("chats/session-2026-12-12T10-00-cccccccc.jsonl"),
        &[gem_meta("cccccccc-1", "2026-12-12T10:00:07Z", "main")],
    );
    assert!(
        matches!(locate(Usage::Gemini, h, &q("/work/legacy", T0)), Lookup::One(s) if s.id == "cccccccc-1")
    );
}

#[test]
fn gemini_empty_cases() {
    let d = tempfile::tempdir().unwrap();
    let q = Query {
        cwd: "/w",
        since: at(T0),
        exclude: &[],
    };
    assert_eq!(locate(Usage::Gemini, d.path(), &q), Lookup::NotFound);
    let e = d.path().join("e.jsonl");
    fs::write(&e, "").unwrap();
    let u = read_usage(Usage::Gemini, &e).unwrap();
    assert_eq!((u.records, u.session_id), (0, None));
    assert!(read_usage(Usage::Gemini, &d.path().join("missing.jsonl")).is_none());
}

#[test]
fn cached_read_follows_the_file() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("c.jsonl");
    write(
        &p,
        &[
            meta(ID, "/w", "2026-12-12T10:00:01Z"),
            count(json!({"total_token_usage": tu(1, 0, 1, 0, 2)})),
        ],
    );
    assert_eq!(read_cached(Usage::Codex, &p).unwrap().total, 2);
    assert_eq!(read_cached(Usage::Codex, &p).unwrap().total, 2);
    let mut s = fs::read_to_string(&p).unwrap();
    s += &(count(json!({"total_token_usage": tu(5, 0, 5, 0, 10)})) + "\n");
    fs::write(&p, s).unwrap();
    assert_eq!(read_cached(Usage::Codex, &p).unwrap().total, 10);
}
