//! Plan 3.2: the PRs lens and the pull-request pane over the reducer of `neil-ui`, on demo
//! data. Snapshots: `tests/snapshots/lens/prs-*`, `tests/snapshots/stage/pr-*`.

use neil_core::config::load_str;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::lens::host::Host;
use neil_ui::Cmd;
use neil_ui::stage::{LensId, ObjectRef, pr_pane};
use neil_ui::views::prs::{Data, RepoPolicy, Watched};
use std::sync::Arc;

const NOW: i64 = 1_700_000_000;
const OTHER: &str = "acme/api#301";
const MINE: &str = "acme/api#302";
const NOT_READY: &str = "acme/web#88";

fn watched(repo: &str, number: u64, mine: bool, ready: bool) -> Watched {
    Watched {
        repo: repo.into(),
        number,
        title: format!("Demo change {number}"),
        author: if mine { "me" } else { "alice" }.into(),
        mine,
        ready,
        reasons: if ready {
            vec![]
        } else {
            vec!["1 required check failing".into()]
        },
        head_sha: pr_pane::demo_detail(repo, number).head_sha,
        url: String::new(),
        label: "team".into(),
    }
}

fn data() -> Data {
    Data {
        watched: vec![
            watched("acme/api", 301, false, true),
            watched("acme/api", 302, true, true),
            watched("acme/web", 88, false, false),
        ],
        policies: ["acme/api", "acme/web"]
            .map(|r| RepoPolicy {
                repo: r.into(),
                approve_allowed: true,
                auto_merge_allowed: true,
            })
            .to_vec(),
        now: NOW,
        ..Default::default()
    }
}

fn app() -> App {
    let mut a = App::with_fleet(Fleet::demo(5));
    let cfg = load_str(include_str!("../../../examples/neil.toml")).unwrap();
    a.host = Host::new(Arc::new(cfg));
    a.host.feed_views(vec![], NOW);
    a.host.set_prs(data());
    a
}

fn lens(cols: u16, rows: u16) -> TestLoop<App> {
    let mut t = TestLoop::new(app(), cols, rows);
    t.press("alt+r");
    t
}

/// The pane of `id`, its detail read (demo data).
fn pane(id: &str, cols: u16, rows: u16) -> TestLoop<App> {
    let mut t = TestLoop::new(app(), cols, rows);
    t.core.app.host.open_pr(id);
    let (repo, n) = pr_pane::split_id(id).unwrap();
    t.core
        .app
        .host
        .set_pr_detail(id, Ok(pr_pane::demo_detail(repo, n)), NOW);
    t.resize(cols, rows);
    t
}

#[test]
fn lens_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = lens(c, r);
        assert_eq!(t.core.app.host.lens(), Some(LensId::PullRequests));
        let s = t.render();
        assert!(s.contains("Pull requests"), "{c}x{r}:\n{s}");
        assert!(s.contains("Demo change 301"), "{c}x{r}:\n{s}");
        t.snapshot("lens", &format!("prs-{c}x{r}"));
    }
}

#[test]
fn pane_snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = pane(OTHER, c, r);
        let s = t.render();
        assert!(s.contains("Demo change 301"), "{c}x{r}:\n{s}");
        assert!(s.contains("Description"), "{c}x{r}:\n{s}");
        t.snapshot("stage", &format!("pr-{c}x{r}"));
    }
}

#[test]
fn pane_diff_and_confirm_snapshots() {
    let mut t = pane(OTHER, 120, 40);
    t.press("d");
    assert!(t.render().contains("file 1 of"), "{}", t.render());
    t.snapshot("stage", "pr-diff-120x40");
    let mut t = pane(OTHER, 120, 40);
    t.press("shift+a");
    let s = t.render();
    assert!(s.contains("Approve"), "{s}");
    assert!(s.contains("You opened 0 of"), "{s}");
    t.snapshot("stage", "pr-confirm-120x40");
}

#[test]
fn pane_refused_card_snapshot() {
    let mut t = pane(MINE, 120, 40);
    t.press("shift+a");
    assert!(t.render().contains("Not approved"), "{}", t.render());
    t.snapshot("stage", "pr-refused-120x40");
}

#[test]
fn enter_on_a_row_opens_the_pane_and_esc_goes_back() {
    let mut t = lens(120, 40);
    t.press("enter");
    assert!(t.core.app.host.pr_id().is_some(), "{}", t.render());
    assert!(t.render().contains("Demo change"), "{}", t.render());
    t.press("esc");
    assert_eq!(t.core.app.host.lens(), Some(LensId::PullRequests));
}

#[test]
fn own_pr_is_never_approvable() {
    // The pane: no confirm, the refused card, nothing sent.
    let mut t = pane(MINE, 120, 40);
    t.press("shift+a");
    let host = &t.core.app.host;
    assert!(!host.confirm_open(), "{}", t.render());
    t.press("ctrl+enter");
    let host = &t.core.app.host;
    assert!(host.unrun.is_empty(), "{:?}", host.unrun);
    assert!(
        t.render().contains("Your own pull request"),
        "{}",
        t.render()
    );
    // The lens: the same gate, marked or not.
    let mut t = lens(120, 40);
    for _ in 0..8 {
        let on_mine = t.core.app.host.selected_pr().as_deref() == Some(MINE);
        if on_mine {
            break;
        }
        t.press("j");
    }
    assert_eq!(t.core.app.host.selected_pr().as_deref(), Some(MINE));
    t.press("shift+a");
    assert!(!t.core.app.host.confirm_open(), "{}", t.render());
    t.press("ctrl+enter");
    assert!(t.core.app.host.unrun.is_empty());
}

#[test]
fn own_pr_never_passes_the_auto_merge_gate_of_others() {
    // Auto-merge is only for own PRs: another's is refused, own is offered.
    let mut t = pane(OTHER, 120, 40);
    t.press("shift+m");
    assert!(!t.core.app.host.confirm_open(), "{}", t.render());
    assert!(t.render().contains("only for your own"), "{}", t.render());
    let mut t = pane(MINE, 120, 40);
    t.press("shift+m");
    assert!(t.core.app.host.confirm_open(), "{}", t.render());
    t.press("ctrl+enter");
    assert!(
        matches!(&t.core.app.host.unrun[..], [Cmd::AutoMergePr(x)] if x.number == 302),
        "{:?}",
        t.core.app.host.unrun
    );
}

#[test]
fn approve_is_pinned_to_the_head_commit() {
    let mut t = pane(OTHER, 120, 40);
    let head = pr_pane::demo_detail("acme/api", 301).head_sha;
    t.press("shift+a");
    assert!(t.core.app.host.confirm_open());
    t.press("ctrl+enter");
    let host = &t.core.app.host;
    assert!(
        matches!(&host.unrun[..], [Cmd::ApprovePrs(v, _)] if v.len() == 1 && v[0].head == head),
        "{:?}",
        host.unrun
    );
}

#[test]
fn a_moved_head_refuses_and_sends_nothing() {
    let mut t = pane(OTHER, 120, 40);
    let old = pr_pane::demo_detail("acme/api", 301).head_sha;
    t.press("shift+a");
    assert!(t.core.app.host.confirm_open());
    // A reload while the confirm is open: the head moved.
    let mut d = data();
    d.watched[0].head_sha = format!("9c1e4aa{}", "0".repeat(33));
    t.core.app.host.set_prs(d);
    t.press("ctrl+enter");
    let host = &t.core.app.host;
    assert!(host.unrun.is_empty(), "nothing sent: {:?}", host.unrun);
    let s = t.render();
    assert!(s.contains("the head moved"), "{s}");
    assert!(s.contains(&old[..7]) && s.contains("9c1e4aa"), "{s}");
    assert!(s.contains("Nothing"), "{s}");
    t.snapshot("stage", "pr-moved-120x40");
    // Shift+A again confirms at the head now.
    t.press("shift+a");
    assert!(t.core.app.host.confirm_open(), "{}", t.render());
    t.press("ctrl+enter");
    assert!(
        matches!(&t.core.app.host.unrun[..], [Cmd::ApprovePrs(v, _)] if v[0].head.starts_with("9c1e4aa")),
        "{:?}",
        t.core.app.host.unrun
    );
}

#[test]
fn a_click_never_approves() {
    let mut t = pane(OTHER, 120, 40);
    t.press("shift+a");
    assert!(t.core.app.host.confirm_open());
    for y in 0..40 {
        for x in (0..120).step_by(7) {
            t.click(x, y);
        }
    }
    assert!(
        t.core.app.host.unrun.is_empty(),
        "{:?}",
        t.core.app.host.unrun
    );
    let mut t = lens(120, 40);
    for y in 0..40 {
        t.click(30, y);
    }
    assert!(t.core.app.host.unrun.is_empty());
}

#[test]
fn keys_work_without_the_kitty_protocol() {
    let mut t = TestLoop::new(app(), 120, 40);
    t.proto = Proto::Legacy;
    t.press("alt+r");
    assert_eq!(t.core.app.host.lens(), Some(LensId::PullRequests));
    t.press("enter");
    let id = t.core.app.host.pr_id().expect("pane opened");
    let (repo, n) = pr_pane::split_id(&id).unwrap();
    t.core
        .app
        .host
        .set_pr_detail(&id, Ok(pr_pane::demo_detail(repo, n)), NOW);
    t.press("pagedown").press("pageup").press("d").press("d");
    // Without kitty Ctrl+Enter is Enter: the bar names Ctrl+S (E1), which commits; Ctrl+J
    // stays a silent alias.
    t.press("shift+a");
    assert!(t.core.app.host.confirm_open(), "{}", t.render());
    assert!(t.render().contains("Ctrl+S"), "{}", t.render());
    t.press("ctrl+s");
    assert!(matches!(&t.core.app.host.unrun[..], [Cmd::ApprovePrs(..)]));
    t.core.app.host.unrun.clear();
    t.press("enter");
    assert!(t.core.app.host.unrun.is_empty(), "Enter only closes");
    t.press("shift+a");
    t.press("ctrl+j");
    assert!(matches!(&t.core.app.host.unrun[..], [Cmd::ApprovePrs(..)]));
    t.press("esc");
}

#[test]
fn the_pane_object_is_the_pull_request() {
    let t = pane(OTHER, 120, 40);
    let st = &t.core.app.host.st;
    assert_eq!(
        st.stage_vm.pane().map(|p| &p.object),
        Some(&ObjectRef::Pr(OTHER.into()))
    );
    let _ = NOT_READY;
}

#[test]
fn marks_show_and_approve_all_skips_own_and_not_ready() {
    let mut t = lens(120, 40);
    t.press("space");
    assert!(t.render().contains("[x]"), "{}", t.render());
    // Marked rows: own and not-ready ones cannot be marked; only #301 is approved.
    t.press("j").press("space").press("j").press("space");
    t.press("alt+a");
    assert!(t.core.app.host.prs.confirm.is_some(), "{}", t.render());
    t.press("ctrl+enter");
    match &t.core.app.host.unrun[..] {
        [Cmd::ApprovePrs(v, _)] => assert!(v.iter().all(|x| x.number == 301), "{v:?}"),
        o => panic!("{o:?}"),
    }
}
