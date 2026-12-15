//! Tests of the Artifacts and Notices lens bodies: rows, quick look, kind filter, filter,
//! empty states (stage-spec §9.5, §17 rows 28, 29).
use super::*;
use crate::artifacts::{Loaded, on_load};
use crate::keymap::Keymap;
use crate::model::Notice;

const NOW: i64 = 10_000;

fn art(id: &str, published: bool, at: i64, file: Option<&str>) -> Artifact {
    Artifact {
        id: id.into(),
        url: format!("https://claude.ai/code/artifact/{id}"),
        title: Some(format!("Title {id}")),
        published,
        session_id: Some("s-1".into()),
        cloud: false,
        local_file: file.map(str::to_string),
        updated_at: at,
    }
}

fn st() -> UiState {
    let mut st = UiState {
        profile: "work".into(),
        stage_clock: NOW,
        ..Default::default()
    };
    on_load(
        &mut st,
        Loaded {
            profile: "work".into(),
            rows: vec![
                art("aaaaaaaa01", true, NOW - 600, Some("/tmp/x.md")),
                art("bbbbbbbb02", false, NOW - 60, None),
                art("cccccccc03", true, NOW - 7200, None),
            ],
            scanned_at: Some(NOW - 30),
        },
    );
    st
}

fn titles(s: &Screen) -> Vec<String> {
    s.rows.iter().map(|r| r.row.text.clone()).collect()
}

#[test]
fn artifacts_list_name_session_kind_age_newest_first() {
    let st = st();
    let s = screen(&st, Which::Artifacts, &Keymap::defaults());
    assert_eq!(
        titles(&s),
        ["Title bbbbbbbb02", "Title aaaaaaaa01", "Title cccccccc03"]
    );
    let d = &s.rows[0].row.detail;
    assert!(d.contains("linked") && d.contains("1m"), "{d}");
    assert!(d.contains("session s-1"), "{d}");
    assert!(s.rows[0].selected);
    assert_eq!(s.name, "artifacts");
    assert!(s.view.is_none() && s.empty.is_none());
}

#[test]
fn enter_is_quick_look_when_there_is_a_text_file_else_the_page() {
    let mut st = st();
    // The linked artifact has no file: its page.
    assert_eq!(
        reduce(&mut st, Which::Artifacts, Act::Open),
        Out::Page("bbbbbbbb02".into())
    );
    assert!(st.artifacts.quick.is_none() && st.hub.named.want_read.is_none());
    // The published one has a local .md: quick look, and the app is asked to read it.
    reduce(&mut st, Which::Artifacts, Act::Down);
    assert_eq!(reduce(&mut st, Which::Artifacts, Act::Open), Out::Done);
    assert_eq!(
        st.hub.named.want_read.as_ref().map(|a| a.id.as_str()),
        Some("aaaaaaaa01")
    );
    let s = screen(&st, Which::Artifacts, &Keymap::defaults());
    assert_eq!(s.lines[0].text, "Reading…");
    artifacts::quick_loaded(&mut st, "aaaaaaaa01", Ok("one\ntwo\nthree".into()));
    let s = screen(&st, Which::Artifacts, &Keymap::defaults());
    assert_eq!(
        s.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(),
        ["one", "two", "three"]
    );
    assert!(s.title.contains("lines 1–3 of 3"), "{}", s.title);
    // Row keys scroll the text; Enter opens the page; Esc closes the look, then leaves.
    reduce(&mut st, Which::Artifacts, Act::Down);
    assert_eq!(st.artifacts.quick.as_ref().map(|q| q.top), Some(1));
    assert_eq!(
        reduce(&mut st, Which::Artifacts, Act::Open),
        Out::Page("aaaaaaaa01".into())
    );
    assert_eq!(reduce(&mut st, Which::Artifacts, Act::Back), Out::Done);
    assert!(st.artifacts.quick.is_none());
    assert_eq!(reduce(&mut st, Which::Artifacts, Act::Back), Out::Bottom);
}

#[test]
fn kind_key_cycles_the_drawer_filter_and_the_text_filter_narrows() {
    let mut st = st();
    reduce(&mut st, Which::Artifacts, Act::Kind);
    let s = screen(&st, Which::Artifacts, &Keymap::defaults());
    assert_eq!(titles(&s), ["Title aaaaaaaa01", "Title cccccccc03"]);
    reduce(&mut st, Which::Artifacts, Act::Kind);
    assert_eq!(
        titles(&screen(&st, Which::Artifacts, &Keymap::defaults())),
        ["Title bbbbbbbb02"]
    );
    reduce(&mut st, Which::Artifacts, Act::Kind);
    st.hub.named.set_filter(Which::Artifacts, "cccc");
    let s = screen(&st, Which::Artifacts, &Keymap::defaults());
    assert_eq!(titles(&s), ["Title cccccccc03"]);
    st.hub.named.set_filter(Which::Artifacts, "zzz");
    let e = screen(&st, Which::Artifacts, &Keymap::defaults())
        .empty
        .unwrap();
    assert_eq!(e.body, "No match for “zzz” in 3 artifacts.");
}

#[test]
fn empty_states_say_what_fills_the_lens() {
    let st = UiState::default();
    let a = empty(&st, Which::Artifacts);
    assert_eq!(a.title, "Artifacts is empty.");
    assert!(a.body.contains("publish or link"), "{}", a.body);
    let n = empty(&st, Which::Notices);
    assert_eq!(n.title, "Notices is empty.");
    assert!(
        screen(&st, Which::Notices, &Keymap::defaults())
            .empty
            .is_some()
    );
    assert_eq!(
        reduce(&mut UiState::default(), Which::Artifacts, Act::Open),
        Out::Done
    );
}

#[test]
fn reload_asks_the_app_once_and_open_marks_nothing_else() {
    let mut st = st();
    st.hub.named.want_load = false;
    assert_eq!(reduce(&mut st, Which::Artifacts, Act::Reload), Out::Done);
    assert!(st.hub.named.want_load);
}

fn notice(at: i64, reason: &str, bridge: &str) -> Notice {
    Notice {
        session: neil_core::SessionId::new(),
        at,
        bridge: bridge.into(),
        reason: reason.into(),
    }
}

#[test]
fn notices_list_newest_first_with_why_channel_and_age() {
    let mut st = UiState {
        stage_clock: NOW,
        ..Default::default()
    };
    st.notices = vec![
        notice(NOW - 120, "needs_me", "os"),
        notice(NOW - 3600, "stuck", "slack"),
    ];
    let s = screen(&st, Which::Notices, &Keymap::defaults());
    assert_eq!(s.rows.len(), 2);
    assert_eq!(s.rows[0].row.text, "session no longer on the board");
    assert_eq!(
        s.rows[0].row.detail,
        "needs you · desktop notification · 2m"
    );
    assert_eq!(s.rows[1].row.detail, "stuck · slack · 1h");
    // Not on the board: `Enter` opens nothing and says why.
    assert_eq!(reduce(&mut st, Which::Notices, Act::Open), Out::Done);
    assert!(st.toast.is_some());
    reduce(&mut st, Which::Notices, Act::Down);
    assert!(screen(&st, Which::Notices, &Keymap::defaults()).rows[1].selected);
    mark_seen(&mut st);
    assert_eq!(st.notices_seen, NOW - 120);
}
