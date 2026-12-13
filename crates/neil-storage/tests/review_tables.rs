//! Tables of the review loop contract (migrations 0033 to 0036): shape, keys, cascade.
use neil_storage::migrate;
use rusqlite::Connection;

fn db() -> Connection {
    let mut c = Connection::open_in_memory().unwrap();
    migrate(&mut c).unwrap();
    c.pragma_update(None, "foreign_keys", true).unwrap();
    c
}

fn cols(c: &Connection, t: &str) -> Vec<String> {
    let mut st = c.prepare(&format!("PRAGMA table_info({t})")).unwrap();
    st.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

#[test]
fn columns_match_the_plan() {
    let c = db();
    assert_eq!(
        cols(&c, "review_loop"),
        "id repo pr session_id head_sha state round slack_channel slack_ts findings last_error updated_at"
            .split(' ')
            .collect::<Vec<_>>()
    );
    assert_eq!(
        cols(&c, "loop_step"),
        ["repo", "pr", "head_sha", "step", "at"]
    );
    assert_eq!(
        cols(&c, "thread_watch"),
        [
            "channel",
            "ts",
            "cursor",
            "next_look",
            "looks_today",
            "day",
            "state",
            "last_error"
        ]
    );
    assert_eq!(
        cols(&c, "mention"),
        [
            "channel",
            "ts",
            "thread_ts",
            "author",
            "excerpt",
            "state",
            "verified",
            "seen_at"
        ]
    );
    assert_eq!(
        cols(&c, "row_overlay"),
        ["activity_id", "snooze_until", "remind_at", "remind_text"]
    );
}

#[test]
fn keys_are_unique() {
    let c = db();
    let ins = "INSERT INTO review_loop(repo,pr,state,updated_at) VALUES ('acme/widgets',7,'copilot_wait',1)";
    c.execute(ins, []).unwrap();
    assert!(c.execute(ins, []).is_err(), "UNIQUE(repo, pr)");
    let step = "INSERT INTO loop_step VALUES ('acme/widgets',7,'abc1234','brief',1)";
    c.execute(step, []).unwrap();
    assert!(c.execute(step, []).is_err(), "a step is taken once");
    c.execute(
        "INSERT INTO loop_step VALUES ('acme/widgets',7,'def5678','brief',2)",
        [],
    )
    .unwrap();
    let m = "INSERT INTO mention(channel,ts,seen_at) VALUES ('C1','1.1',1)";
    c.execute(m, []).unwrap();
    assert!(
        c.execute(m, []).is_err(),
        "a duplicate (channel, ts) is one row"
    );
    let (state, verified): (String, i64) = c
        .query_row("SELECT state, verified FROM mention", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap();
    assert_eq!((state.as_str(), verified), ("new", 0));
    let w = "INSERT INTO thread_watch(channel,ts,state) VALUES ('C1','1.1','watching')";
    c.execute(w, []).unwrap();
    assert!(c.execute(w, []).is_err());
}

#[test]
fn row_overlay_goes_with_its_activity() {
    let c = db();
    c.execute(
        "INSERT INTO activity(kind,key,created_at,updated_at) VALUES ('pr','acme/widgets#7',1,1)",
        [],
    )
    .unwrap();
    let id: i64 = c
        .query_row("SELECT id FROM activity", [], |r| r.get(0))
        .unwrap();
    c.execute(
        "INSERT INTO row_overlay(activity_id, remind_at) VALUES (?1, 5)",
        [id],
    )
    .unwrap();
    c.execute("DELETE FROM activity WHERE id = ?1", [id])
        .unwrap();
    let n: i64 = c
        .query_row("SELECT COUNT(*) FROM row_overlay", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "ON DELETE CASCADE");
}
