//! Diary view, learnings, memory overlay and the Sessions additions (hub plan 3 S8).
mod common;
use common::*;
use neil_core::diary::{Data, Entry, Learning, Topic};
use neil_ui::registry::ViewId;
use neil_ui::views::diary::{self, Act, DiaryCmd, memory::MemoryUi};
use neil_ui::views::ledger;
use neil_ui::views::screen;
use neil_ui::{Action, Cmd, Keymap, Mode, ReduceCtx, UiState, reduce};

const SID: &str = "11111111-1111-4111-8111-111111111111";

fn entry(id: &str, title: &str, at: i64) -> Entry {
    Entry {
        id: id.into(),
        title: title.into(),
        repo: Some("acme/api".into()),
        created_at: at,
        updated_at: at + 7800,
        outcome: "merged #482".into(),
        cost: "~$3.10".into(),
        cost_usd: Some(3.1),
        ..Default::default()
    }
}

fn state() -> UiState {
    let mut st = UiState::default();
    let mut a = entry(SID, "Retry webhooks", 1_796_256_000);
    a.topic = Some(2);
    a.note = Some("follow up on dead-letter queue".into());
    a.pr_titles = vec!["Cap backoff".into()];
    let mut b = entry(
        "22222222-2222-4222-8222-222222222222",
        "Fix flaky test",
        1_796_170_000,
    );
    b.archived = true;
    b.outcome = String::new();
    st.hub.data.diary = Data {
        entries: vec![a, b],
        topics: vec![
            Topic {
                id: 1,
                parent: None,
                title: "payments".into(),
                archived: false,
            },
            Topic {
                id: 2,
                parent: Some(1),
                title: "retries".into(),
                archived: false,
            },
        ],
        learnings: vec![Learning {
            id: 9,
            topic_id: Some(2),
            kind: "rule".into(),
            text: "integration tests need REDIS_URL".into(),
            status: "proposed".into(),
            origin: "user".into(),
            ..Default::default()
        }],
        offset: 0,
        today: "2026-12-03".into(),
    };
    st
}

fn run(st: &mut UiState, view: ViewId, a: Action) -> Vec<Cmd> {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: 0,
    };
    st.view = view;
    reduce(st, a, &ctx)
}

fn type_filter(st: &mut UiState, q: &str) {
    st.hub.diary.list.filter = neil_ui::lineedit::LineEdit::with_text(q, false);
}

#[test]
fn timeline_lists_weeks_and_days_and_includes_archived() {
    let st = state();
    let rows = diary::rows(&st);
    assert!(rows.iter().any(|r| r.header && r.text.starts_with("WEEK")));
    let days: Vec<_> = rows.iter().filter(|r| !r.header).collect();
    assert_eq!(days.len(), 2, "{rows:?}");
}

#[test]
fn topics_mode_nests_and_lists_no_topic_by_repo() {
    let mut st = state();
    st.hub.diary.list.mode = 1;
    let rows = diary::rows(&st);
    let texts: Vec<_> = rows.iter().map(|r| r.text.as_str()).collect();
    assert_eq!(texts, ["payments", "retries", "No topic", "acme/api"]);
    assert_eq!(rows[1].group.as_deref(), Some("a:1"));
}

#[test]
fn search_finds_note_pr_title_topic_and_archived() {
    let mut st = state();
    for q in ["dead-letter", "cap backoff", "retries", "flaky"] {
        type_filter(&mut st, q);
        assert_eq!(diary::rows(&st).len(), 1, "{q}");
    }
    type_filter(&mut st, "flaky");
    assert!(diary::rows(&st)[0].session.is_some());
}

#[test]
fn acting_keys_need_a_picked_session_then_open_the_prompt() {
    let mut st = state();
    st.hub.diary.list.mode = 1;
    // Group rows are headers: nothing picked yet.
    run(&mut st, ViewId::Diary, Action::Diary(Act::Topic));
    assert!(matches!(st.mode, Mode::Normal));
    assert!(st.toast.is_some());
    // retries → l moves into the detail → shift+t opens the prompt with the current path.
    run(&mut st, ViewId::Diary, Action::SelectDown);
    run(&mut st, ViewId::Diary, Action::UnfoldTree);
    assert!(st.hub.diary.focus);
    run(&mut st, ViewId::Diary, Action::Diary(Act::Topic));
    match &st.mode {
        Mode::Diary { buf, id, .. } => {
            assert_eq!(buf, "payments / retries");
            assert_eq!(id.as_ref().unwrap().as_str(), SID);
        }
        m => panic!("{m:?}"),
    }
    // The hub views draw this prompt in their center pane (it was missing: typing was blind).
    let p = neil_ui::view::prompt_view(&st, &neil_core::config::Config::default()).unwrap();
    assert!(p.label.starts_with("topic for") && p.buf == "payments / retries");
}

#[test]
fn submitting_a_topic_or_learning_becomes_a_command_and_too_deep_is_refused() {
    let mut st = state();
    let id: neil_core::SessionId = SID.parse().unwrap();
    let cmds = diary::submit(
        &mut st,
        neil_ui::model::DiaryInput::Topic,
        "payments / retries".into(),
        Some(id.clone()),
    );
    assert!(
        matches!(cmds.as_slice(), [Cmd::Diary(DiaryCmd::AssignTopic { path, .. })] if path == "payments / retries"),
        "{cmds:?}"
    );
    let deep = diary::submit(
        &mut st,
        neil_ui::model::DiaryInput::Topic,
        "a / b / c".into(),
        Some(id.clone()),
    );
    assert!(deep.is_empty());
    assert!(matches!(st.mode, Mode::Diary { .. }), "the line stays");
    let l = diary::submit(
        &mut st,
        neil_ui::model::DiaryInput::Learning,
        "rule: x".into(),
        Some(id),
    );
    assert!(matches!(
        l.as_slice(),
        [Cmd::Diary(DiaryCmd::AddLearning { .. })]
    ));
}

#[test]
fn y_and_n_decide_a_proposed_topic_only() {
    let mut st = state();
    type_filter(&mut st, "retry");
    assert!(run(&mut st, ViewId::Diary, Action::Diary(Act::Accept)).is_empty());
    st.hub.data.diary.entries[0].topic_origin = Some("proposed".into());
    let c = run(&mut st, ViewId::Diary, Action::Diary(Act::Reject));
    assert!(matches!(
        c.as_slice(),
        [Cmd::Diary(DiaryCmd::RejectTopic(_))]
    ));
}

#[test]
fn the_inspector_shows_the_topic_and_its_learnings() {
    let mut st = state();
    type_filter(&mut st, "retry");
    let i = diary::inspector(&st);
    let get = |k: &str| i.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    assert_eq!(get("topic").as_deref(), Some("payments / retries"));
    assert_eq!(get("merged").as_deref(), Some("1 PRs"));
    assert_eq!(get("cost").as_deref(), Some("~$3.10"));
    assert!(
        i.iter()
            .any(|(k, v)| k.starts_with('?') && v.contains("REDIS_URL"))
    );
}

#[test]
fn the_same_learning_is_in_the_ledger_mode() {
    let mut st = state();
    st.hub.ledger.list.mode = ledger::LEARNINGS_MODE;
    let rows = ledger::rows(&st);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].text.contains("REDIS_URL"));
    let c = run(
        &mut st,
        ViewId::Ledger,
        Action::Ledger(ledger::Act::LearnAccept),
    );
    assert!(matches!(
        c.as_slice(),
        [Cmd::Diary(DiaryCmd::DecideLearning {
            id: 9,
            status: "accepted"
        })]
    ));
    let c = run(
        &mut st,
        ViewId::Ledger,
        Action::Ledger(ledger::Act::LearnCopy),
    );
    assert!(matches!(c.as_slice(), [Cmd::CopyText(t)] if t == "integration tests need REDIS_URL"));
    // The Diary view and the screen draw without panicking in each mode.
    let km = Keymap::defaults();
    let _ = screen(&st, ViewId::Ledger, &km);
    let _ = screen(&st, ViewId::Diary, &km);
}

#[test]
fn sessions_inspector_has_topic_and_cloud_has_no_cost() {
    let mut st = state();
    assert_eq!(
        diary::sessions::topic_line(&st, SID).as_deref(),
        Some("payments / retries")
    );
    st.hub
        .data
        .ledger
        .sessions
        .push(neil_ui::views::ledger::model::SessionMeta {
            id: SID.parse().unwrap(),
            title: "t".into(),
            repo: None,
            profile: "default".into(),
            location: "cloud".into(),
            agent: "claude".into(),
            created_day: "2026-12-03".into(),
            partial: false,
            result: Default::default(),
        });
    assert_eq!(
        diary::sessions::cost_line(&st, SID).as_deref(),
        Some("cost unknown (cloud)")
    );
}

#[test]
fn memory_overlay_lists_claude_md_and_md_files_redacted_and_writes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let repo = d.path().join("repo");
    let mem = d.path().join("mem");
    std::fs::create_dir_all(&repo).unwrap();
    std::fs::create_dir_all(&mem).unwrap();
    std::fs::write(repo.join("CLAUDE.md"), "x").unwrap();
    std::fs::write(
        mem.join("a.md"),
        "token ghp_abcdefghijklmnopqrstuvwxyz0123456789 end",
    )
    .unwrap();
    std::fs::write(mem.join("skip.txt"), "no").unwrap();
    let before = std::fs::read_dir(&mem).unwrap().count();
    let mut m = MemoryUi::new("acme/api", Some(&repo), Some(&mem));
    assert!(m.claude_md.is_some());
    assert_eq!(m.files.len(), 1);
    let k = |s: &str| neil_ui::KeyChord::plain(s);
    assert!(matches!(
        m.key(&k("enter")),
        diary::memory::MemEvent::OpenClaudeMd(_)
    ));
    m.key(&k("j"));
    let diary::memory::MemEvent::View(f) = m.key(&k("enter")) else {
        panic!()
    };
    m.show(&f);
    let text = &m.viewing.as_ref().unwrap().1;
    assert!(
        !text.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
        "{text}"
    );
    m.key(&k("esc"));
    assert!(m.viewing.is_none());
    let after = std::fs::read_dir(&mem).unwrap().count();
    assert_eq!(before, after);
    // No CLAUDE.md, no memory dir: the rows say so.
    let e = MemoryUi::new("x", Some(d.path()), None);
    assert!(e.lines()[0].1.contains("no CLAUDE.md"));
}
