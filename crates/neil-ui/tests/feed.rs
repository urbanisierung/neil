//! The Feed view (hub plan 3 §3.4): unread watermark, list modes, plain-text events.
mod common;
use common::*;
use neil_ui::registry::ViewId;
use neil_ui::views::feed::{self, Act, Data, Event, SubInfo};
use neil_ui::{Action, Cmd, Keymap, Mode, ReduceCtx, UiState, reduce};

const NOW: i64 = 1_700_000_000; // 2023-11-14 22:13:20 UTC

fn ev(id: i64, ts: i64, sub: &str, title: &str) -> Event {
    Event {
        id,
        ts,
        kind: "gh.review".into(),
        sub: sub.into(),
        title: title.into(),
        repo: Some("acme/api".into()),
        number: Some(480 + id as u64),
        ..Event::default()
    }
}

/// Five events, ids 1..=5, newest first as loaded.
fn data(read_upto: i64) -> Data {
    Data {
        events: vec![
            ev(5, NOW - 60, "api-prs", "review #485"),
            ev(4, NOW - 600, "api-prs", "ci failed"),
            ev(3, NOW - 86_400, "web", "merged #483"),
            ev(2, NOW - 86_400 * 3, "web", "comment #482"),
            ev(1, NOW - 86_400 * 4, "api-prs", "label #481"),
        ],
        subs: vec![
            SubInfo {
                id: "api-prs".into(),
                kind: "github".into(),
                last_run: Some(NOW - 30),
                runs_today: 12,
                runs_max: Some(48),
                spend_cents: Some(42),
                ..SubInfo::default()
            },
            SubInfo {
                id: "web".into(),
                kind: "github".into(),
                paused: true,
                last_error: "rate limited".into(),
                ..SubInfo::default()
            },
        ],
        read_upto,
        now: NOW,
        utc_offset: 0,
        charts: vec![],
        ..Default::default()
    }
}

fn ui(d: Data) -> UiState {
    let mut st = UiState {
        view: ViewId::Feed,
        ..UiState::default()
    };
    st.hub.data.feed = d;
    st
}

/// `Cmd` has no `PartialEq`: commands are compared by their `Debug` text.
fn dbg(c: &[Cmd]) -> String {
    format!("{c:?}")
}

fn run(st: &mut UiState, a: Action) -> Vec<Cmd> {
    let c = cfg();
    let ctx = ReduceCtx {
        cfg: &c,
        guard: &|_| None,
        has_decision: &|_| false,
        view: &|_| None,
        screen: &|_| None,
        now: NOW,
    };
    reduce(st, a, &ctx)
}

/// Move the selection onto the row of event `id`.
fn select(st: &mut UiState, id: i64) {
    let i = feed::rows(st)
        .iter()
        .position(|r| r.key == format!("e{id}"))
        .expect("row");
    st.hub.feed.list.sel = i;
}

fn event_keys(st: &UiState) -> Vec<String> {
    feed::rows(st)
        .into_iter()
        .filter(|r| !r.header)
        .map(|r| r.key)
        .collect()
}

#[test]
fn watermark_at_the_second_event_leaves_three_unread() {
    let st = ui(data(2));
    assert_eq!(feed::unread(&st), 3);
    assert_eq!(feed::badge(&st).as_deref(), Some("3"));
}

#[test]
fn space_marks_the_row_and_older_read() {
    let mut st = ui(data(2));
    select(&mut st, 4);
    let cmds = run(&mut st, Action::Feed(Act::MarkRead));
    assert_eq!(feed::watermark(&st), 4);
    assert_eq!(feed::unread(&st), 1);
    assert_eq!(
        dbg(&cmds),
        dbg(&[Cmd::HubKv(feed::READ_KEY.into(), "4".into())])
    );
    // The watermark never moves back.
    select(&mut st, 3);
    assert!(run(&mut st, Action::Feed(Act::MarkRead)).is_empty());
    assert_eq!(feed::watermark(&st), 4);
}

#[test]
fn shift_space_marks_everything_read() {
    let mut st = ui(data(2));
    let cmds = run(&mut st, Action::Feed(Act::MarkAllRead));
    assert_eq!(feed::unread(&st), 0);
    assert_eq!(feed::badge(&st), None);
    assert_eq!(
        dbg(&cmds),
        dbg(&[Cmd::HubKv(feed::READ_KEY.into(), "5".into())])
    );
}

#[test]
fn opening_the_view_and_moving_mark_nothing() {
    let mut st = ui(data(2));
    st.view = ViewId::Sessions;
    assert!(run(&mut st, Action::GoView(ViewId::Feed)).is_empty());
    for a in [Action::SelectDown, Action::SelectDown, Action::SelectUp] {
        assert!(run(&mut st, a).is_empty());
    }
    assert_eq!(feed::watermark(&st), 2);
    assert_eq!(feed::unread(&st), 3);
    assert_eq!(st.hub.feed.read_upto, None);
}

#[test]
fn a_loaded_watermark_ahead_of_the_local_one_wins() {
    let mut st = ui(data(2));
    select(&mut st, 3);
    run(&mut st, Action::Feed(Act::MarkRead));
    st.hub.set(neil_ui::views::ViewData::Feed(data(5)));
    assert_eq!(feed::unread(&st), 0);
}

#[test]
fn unread_only_lists_the_unread_rows() {
    let mut st = ui(data(2));
    st.hub.feed.list.mode = 2;
    assert_eq!(event_keys(&st), ["e5", "e4", "e3"]);
    run(&mut st, Action::Feed(Act::MarkAllRead));
    assert!(event_keys(&st).is_empty());
    let km = Keymap::defaults();
    assert!(feed::empty(&st, &km).body.contains("Nothing unread"));
}

#[test]
fn by_time_groups_under_day_headers() {
    let st = ui(data(0));
    let h: Vec<String> = feed::rows(&st)
        .into_iter()
        .filter(|r| r.header)
        .map(|r| r.text)
        .collect();
    assert_eq!(h, ["TODAY", "YESTERDAY", "2023-11-11", "2023-11-10"]);
}

#[test]
fn by_subscription_groups_and_shows_the_error() {
    let mut st = ui(data(0));
    run(&mut st, Action::ListMode);
    assert_eq!(st.hub.feed.list.mode, 1);
    let rows = feed::rows(&st);
    let heads: Vec<_> = rows.iter().filter(|r| r.header).collect();
    assert_eq!(heads.len(), 2);
    assert_eq!(heads[0].text, "api-prs (3)");
    assert_eq!(heads[1].detail, "error: rate limited");
    assert_eq!(feed::error(&st).as_deref(), Some("web: rate limited"));
}

#[test]
fn enter_and_o_open_only_the_events_own_source() {
    let mut d = data(0);
    d.events[0].detail = "see https://evil.example/x [click](https://evil.example/y) <a href=\"https://evil.example/z\">go</a>\x1b[31m".into();
    d.events[0].title = "review <b>#485</b>".into();
    let mut st = ui(d);
    select(&mut st, 5);
    let want = neil_ui::PrLink::new("acme/api", 485).unwrap();
    for a in [Action::AnswerEnter, Action::OpenPr] {
        assert_eq!(dbg(&run(&mut st, a)), dbg(&[Cmd::OpenPr(want.clone())]));
    }
    // The text is shown as written, plain, without escapes.
    let lines = feed::detail(&st);
    assert!(lines.iter().any(|l| l.contains("https://evil.example/x")));
    assert!(lines.iter().all(|l| !l.contains('\x1b')));
    assert!(
        lines
            .iter()
            .any(|l| l.ends_with("github.com/acme/api/pull/485"))
    );
}

#[test]
fn an_event_without_a_source_opens_nothing() {
    let mut d = data(0);
    d.events[0].repo = None;
    d.events[0].number = None;
    d.events[0].detail = "https://evil.example/x".into();
    let mut st = ui(d);
    select(&mut st, 5);
    assert!(run(&mut st, Action::OpenPr).is_empty());
    assert!(run(&mut st, Action::AnswerEnter).is_empty());
    // A header does not open anything either.
    st.hub.feed.list.sel = 0;
    assert!(run(&mut st, Action::OpenPr).is_empty());
}

#[test]
fn m_toggles_the_rows_subscription_through_the_existing_command() {
    let mut st = ui(data(0));
    select(&mut st, 3); // web, paused
    let cmds = run(&mut st, Action::Feed(Act::TogglePause));
    assert_eq!(
        dbg(&cmds),
        dbg(&[
            Cmd::SubPause("web".into(), false),
            Cmd::ReloadView(ViewId::Feed)
        ])
    );
    select(&mut st, 5); // api-prs, running
    assert_eq!(
        dbg(&run(&mut st, Action::Feed(Act::TogglePause))[..1]),
        dbg(&[Cmd::SubPause("api-prs".into(), true)])
    );
}

#[test]
fn a_adds_a_subscription_in_settings() {
    let mut st = ui(data(0));
    run(&mut st, Action::Feed(Act::AddSub));
    assert_eq!(st.view, ViewId::Settings);
}

#[test]
fn s_starts_the_spawn_wizard_on_the_events_repository() {
    let mut st = ui(data(0));
    select(&mut st, 5);
    assert!(run(&mut st, Action::Feed(Act::StartSession)).is_empty());
    assert!(matches!(st.mode, Mode::Wizard));
    let w = st.wizard.as_ref().expect("wizard");
    assert_eq!(w.answers.get("repo").map(String::as_str), Some("acme/api"));
}

#[test]
fn s_on_a_repo_the_wizard_does_not_list_says_so() {
    let mut d = data(0);
    d.events[0].repo = Some("nobody/nothing".into());
    let mut st = ui(d);
    select(&mut st, 5);
    assert!(run(&mut st, Action::Feed(Act::StartSession)).is_empty());
    assert!(!matches!(st.mode, Mode::Wizard));
    assert!(st.toast.is_some());
}

#[test]
fn empty_states_and_inspector() {
    let km = Keymap::defaults();
    let st = ui(Data::default());
    assert_eq!(
        feed::empty(&st, &km).body,
        "No subscriptions. `a` adds one."
    );
    let mut d = Data {
        subs: data(0).subs,
        now: NOW,
        ..Data::default()
    };
    d.subs[0].last_run = Some(NOW - 30);
    let st = ui(d);
    assert_eq!(
        feed::empty(&st, &km).body,
        "No events yet. Last check 22:12."
    );

    let mut st = ui(data(0));
    select(&mut st, 5);
    let i = feed::inspector(&st);
    let get = |k: &str| i.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str());
    assert_eq!(get("SUB"), Some("api-prs"));
    assert_eq!(get("state"), Some("running"));
    assert_eq!(get("runs"), Some("12 / 48 today"));
    assert_eq!(get("spend"), Some("$0.42 today"));
    assert_eq!(get("last"), Some("22:12 ok"));
}

#[test]
fn feed_keys_resolve_in_the_feed_only() {
    let km = Keymap::defaults();
    let st = ui(data(0));
    let k = |s: &str| s.parse::<neil_ui::KeyChord>().unwrap();
    let go = |c: &str| km.resolve_for(&k(c), &Mode::Normal, ViewId::Feed);
    assert_eq!(go("m"), Some(Action::Feed(Act::TogglePause)));
    assert_eq!(go("s"), Some(Action::Feed(Act::StartSession)));
    assert_eq!(go("a"), Some(Action::Feed(Act::AddSub)));
    assert_eq!(go("space"), Some(Action::Feed(Act::MarkRead)));
    assert_eq!(go("shift+space"), Some(Action::Feed(Act::MarkAllRead)));
    assert_ne!(
        km.resolve_for(&k("m"), &Mode::Normal, ViewId::Sessions),
        Some(Action::Feed(Act::TogglePause))
    );
    // What the window sends for the Space key (shift kept).
    let c = neil_ui::KeyChord::from_key_name("Space", false, true, false);
    assert_eq!(
        km.resolve_in(&c, &st, false),
        Some(Action::Feed(Act::MarkAllRead))
    );
}

#[test]
fn the_detail_names_the_event_and_the_subscription_in_words() {
    let mut d = data(0);
    d.events[0].kind = "sub.recovered".into();
    let mut st = ui(d);
    select(&mut st, 5);
    let lines = feed::detail(&st);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("Event  subscription recovered")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.starts_with("Subscription  ")),
        "{lines:?}"
    );
}
