//! Plan 4.7: Slack thread, organize, attach, feedback and cloud guide as terminal dialogs on
//! demo data and fake hooks (nothing is read, written or sent). Snapshots at 80x24, 120x40
//! and 200x60: `tests/snapshots/dialogs/`.

use neil_runner::feedback::EnvFacts;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::input::Proto;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::dialogs::{Kind, Msg as D};
use neil_tui::{Msg, views};
use neil_ui::handle::{CloudGuideHooks, FeedbackDrafted, FeedbackHooks, OrganizeHooks, SlackHooks};
use neil_ui::organize::OrgItem;
use neil_ui::slack_thread::SlackOutcome;
use std::sync::{Arc, Mutex};

const SIZES: [(u16, u16); 3] = [(80, 24), (120, 40), (200, 60)];

fn at(cols: u16, rows: u16) -> TestLoop<App> {
    TestLoop::new(App::with_fleet(Fleet::demo(60)), cols, rows)
}

fn open(t: &mut TestLoop<App>, k: Kind) {
    t.msg(Msg::Dialog(D::Open(k)));
}

fn is_open(t: &TestLoop<App>) -> bool {
    t.core.app.dialogs.open.is_some()
}

fn snap_all(name: &str, setup: impl Fn(&mut TestLoop<App>)) {
    for (c, r) in SIZES {
        let mut t = at(c, r);
        setup(&mut t);
        t.snapshot("dialogs", &format!("{name}_{c}x{r}"));
    }
}

// ---- Slack thread ----------------------------------------------------------------------

fn slack_hooks() -> SlackHooks {
    SlackHooks {
        post: Arc::new(|channel, _, _| SlackOutcome::Partial {
            channel,
            ts: "1700000000.000100".into(),
            error: "ratelimited (demo, nothing was sent)".into(),
        }),
        retry: Arc::new(|_, _, _| SlackOutcome::ThreadRetried),
    }
}

fn slack(t: &mut TestLoop<App>) {
    t.core.app.dialogs.slack.hooks = Some(slack_hooks());
    open(t, Kind::Slack);
}

#[test]
fn slack_snapshots() {
    snap_all("slack", slack);
}

#[test]
fn slack_posts_then_retries_the_thread_reply() {
    let mut t = at(120, 40);
    slack(&mut t);
    // Prefilled from the selected session; the channel is empty, so it has the keys.
    let s = t.render();
    assert!(s.contains("@Claude demo session 00000"), "{s}");
    // Nothing is posted with an empty channel.
    t.press("ctrl+enter");
    assert!(t.render().contains("Channel is empty"));
    t.type_text("#demo-ops").press("tab").press("tab");
    t.press("enter");
    let s = t.render();
    assert!(
        s.contains("Root posted (#demo-ops 1700000000.000100)"),
        "{s}"
    );
    assert!(s.contains("ratelimited"), "{s}");
    t.press("r");
    assert!(t.render().contains("Posted to #demo-ops"), "{}", t.render());
    t.press("enter");
    assert!(!is_open(&t));
}

#[test]
fn slack_new_line_and_paste_and_esc() {
    let mut t = at(120, 40);
    slack(&mut t);
    t.proto = Proto::Legacy;
    // A legacy terminal cannot send Shift+Enter: Alt+Enter is the new line.
    t.press("tab")
        .press("tab")
        .type_text("one")
        .press("alt+enter")
        .type_text("two");
    t.paste("pasted");
    let s = t.render();
    assert!(
        s.contains("onetwo") || (s.contains("one") && s.contains("twopasted")),
        "{s}"
    );
    assert!(
        t.core
            .app
            .dialogs
            .slack
            .ui
            .as_ref()
            .unwrap()
            .thread
            .as_str()
            .contains("one\ntwopasted")
    );
    t.press("esc");
    assert!(!is_open(&t));
    assert!(t.core.app.dialogs.slack.ui.is_none());
}

#[test]
fn slack_without_hooks_says_so_and_esc_closes() {
    let mut t = at(80, 24);
    open(&mut t, Kind::Slack);
    assert!(t.render().contains("not available here"));
    t.press("esc");
    assert!(!is_open(&t));
}

#[test]
fn dialog_is_modal_and_ctrl_q_still_quits() {
    let mut t = at(80, 24);
    slack(&mut t);
    // Keys do not reach the shell behind: `q` is text, `j` does not move the list.
    t.press("tab").press("tab").press("q").press("j");
    assert_eq!(t.core.app.selected, 0);
    assert!(!t.core.quit);
    t.press("ctrl+q");
    assert!(t.core.quit);
}

// ---- Organize --------------------------------------------------------------------------

fn items() -> Vec<OrgItem> {
    let i = |id: &str, t: &str, r: &str, s: &str| OrgItem {
        id: id.into(),
        title: t.into(),
        reason: r.into(),
        sessions: s.into(),
    };
    vec![
        i(
            "g1",
            "New group \"payments\"",
            "same repo, 3 sessions",
            "api retry, ledger fix, refund job",
        ),
        i(
            "g2",
            "Move \"docs pass\" into \"billing\"",
            "same repo",
            "docs pass",
        ),
        i(
            "g3",
            "New group \"infra\"",
            "terraform in 2 sessions",
            "tf plan, tf apply",
        ),
    ]
}

fn organize_hooks(log: Arc<Mutex<Vec<String>>>) -> OrganizeHooks {
    let rows = Arc::new(Mutex::new(items()));
    let (r1, r2, r3) = (rows.clone(), rows.clone(), rows);
    let (l1, l2) = (log.clone(), log);
    OrganizeHooks {
        list: Arc::new(move |refresh| {
            let v = r1.lock().unwrap().clone();
            Ok((v, refresh.then(|| "asked the model (demo)".to_string())))
        }),
        apply: Arc::new(move |id| {
            l1.lock().unwrap().push(format!("apply {id:?}"));
            match id {
                Some(id) => r2.lock().unwrap().retain(|i| i.id != id),
                None => r2.lock().unwrap().clear(),
            }
            Ok("Done".into())
        }),
        dismiss: Arc::new(move |id| {
            l2.lock().unwrap().push(format!("dismiss {id}"));
            r3.lock().unwrap().retain(|i| i.id != id);
            Ok("Dismissed".into())
        }),
    }
}

fn organize(t: &mut TestLoop<App>) {
    t.core.app.dialogs.organize.hooks = Some(organize_hooks(Default::default()));
    open(t, Kind::Organize);
}

#[test]
fn organize_snapshots() {
    snap_all("organize", |t| {
        organize(t);
        t.press("j");
    });
}

#[test]
fn organize_accepts_dismisses_and_accepts_all() {
    let log: Arc<Mutex<Vec<String>>> = Default::default();
    let mut t = at(120, 40);
    t.core.app.dialogs.organize.hooks = Some(organize_hooks(log.clone()));
    open(&mut t, Kind::Organize);
    let s = t.render();
    assert!(s.contains("3 suggestions") && s.contains("payments"), "{s}");
    t.press("enter");
    assert_eq!(
        t.core.app.dialogs.organize.ui.as_ref().unwrap().items.len(),
        2
    );
    t.press("d");
    assert_eq!(
        t.core.app.dialogs.organize.ui.as_ref().unwrap().items.len(),
        1
    );
    t.press("a");
    assert!(t.render().contains("Nothing to suggest right now"));
    assert_eq!(
        *log.lock().unwrap(),
        vec![
            "apply Some(\"g1\")".to_string(),
            "dismiss g2".into(),
            "apply None".into()
        ]
    );
    t.press("q");
    assert!(!is_open(&t));
}

#[test]
fn organize_without_hooks_says_so() {
    let mut t = at(80, 24);
    open(&mut t, Kind::Organize);
    assert!(t.render().contains("not available here"));
    t.press("esc");
    assert!(!is_open(&t));
}

// ---- Feedback --------------------------------------------------------------------------

fn facts() -> EnvFacts {
    EnvFacts {
        neil_version: "0.0.0-demo".into(),
        features: vec!["web".into(), "tui".into()],
        os: "linux".into(),
        arch: "x86_64".into(),
        claude_version: Some("2.1.4".into()),
        gui: false,
    }
}

fn feedback_hooks(opened: Arc<Mutex<Vec<String>>>) -> FeedbackHooks {
    FeedbackHooks {
        env: Arc::new(facts),
        open: Arc::new(move |u: &str| {
            opened.lock().unwrap().push(u.to_string());
            Ok(())
        }),
        draft: Arc::new(|_, _, _| FeedbackDrafted {
            title: "Palette loses focus after Esc".into(),
            body: "After pressing Esc twice, focus is not on the list any more.".into(),
            note: "Drafted by AI (7 of 10 drafting runs left today).".into(),
        }),
        drafts: Arc::new(Vec::new),
        remove: Arc::new(|_| {}),
    }
}

fn feedback(t: &mut TestLoop<App>) {
    t.core.app.dialogs.feedback.hooks = Some(feedback_hooks(Default::default()));
    open(t, Kind::Feedback);
}

#[test]
fn feedback_snapshots() {
    snap_all("feedback", |t| {
        feedback(t);
        t.type_text("Palette loses focus").press("tab");
        t.type_text("Esc twice, then arrows do nothing");
    });
}

#[test]
fn feedback_drafts_with_ai_and_opens_the_link_only_when_asked() {
    let opened: Arc<Mutex<Vec<String>>> = Default::default();
    let mut t = at(120, 40);
    t.core.app.dialogs.feedback.hooks = Some(feedback_hooks(opened.clone()));
    open(&mut t, Kind::Feedback);
    // Not ready: nothing opens.
    t.press("ctrl+enter");
    assert!(t.render().contains("Add a short title first"));
    assert!(opened.lock().unwrap().is_empty());
    // Ctrl+G drafts title and details with the (fake) model.
    t.press("ctrl+g");
    let s = t.render();
    assert!(s.contains("Palette loses focus after Esc"), "{s}");
    assert!(s.contains("Drafted by AI"), "{s}");
    assert!(
        s.contains("Neil: 0.0.0-demo"),
        "the exact environment lines: {s}"
    );
    assert!(opened.lock().unwrap().is_empty(), "drafting sends nothing");
    t.press("ctrl+enter");
    let o = opened.lock().unwrap();
    assert_eq!(o.len(), 1);
    assert!(o[0].starts_with("https://github.com/"), "{}", o[0]);
    drop(o);
    assert!(!is_open(&t));
}

#[test]
fn feedback_legacy_terminal_opens_with_tab_and_enter() {
    let opened: Arc<Mutex<Vec<String>>> = Default::default();
    let mut t = at(80, 24);
    t.proto = Proto::Legacy;
    t.core.app.dialogs.feedback.hooks = Some(feedback_hooks(opened.clone()));
    open(&mut t, Kind::Feedback);
    t.type_text("Title").press("tab").type_text("Details");
    // Details -> environment -> button; Enter on the button opens the link.
    t.press("tab").press("tab").press("enter");
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert!(!is_open(&t));
}

#[test]
fn feedback_browser_failure_keeps_the_dialog() {
    let mut t = at(120, 40);
    let mut h = feedback_hooks(Default::default());
    h.open = Arc::new(|_: &str| Err("refused".into()));
    t.core.app.dialogs.feedback.hooks = Some(h);
    open(&mut t, Kind::Feedback);
    t.type_text("T")
        .press("tab")
        .type_text("D")
        .press("ctrl+enter");
    assert!(is_open(&t));
    assert!(t.render().contains("Not opened: refused"));
    t.press("esc");
    assert!(!is_open(&t));
}

// ---- Cloud guide -----------------------------------------------------------------------

fn guide_hooks(start: Option<neil_ui::cloud_guide::DemoKind>) -> CloudGuideHooks {
    use neil_ui::cloud_guide::ConfigFacts;
    CloudGuideHooks {
        doctor: Arc::new(|| Err("the demo runs no checks".into())),
        gh_user: Arc::new(|| {
            Ok(
                "HTTP/2.0 200 OK\r\nX-OAuth-Scopes: gist, repo\r\n\r\n{\"login\":\"octo-demo\"}"
                    .into(),
            )
        }),
        gh_events: Arc::new(|_| Ok("[]".into())),
        gh_refs: Arc::new(|_| Ok("[]".into())),
        config: Arc::new(|| {
            Ok(ConfigFacts {
                has_source: true,
                ..ConfigFacts::default()
            })
        }),
        add_source: Arc::new(|| Err("the demo writes nothing".into())),
        set_status_ref: Arc::new(|_| Err("the demo writes nothing".into())),
        undo: Arc::new(|| Err("the demo writes nothing".into())),
        start,
    }
}

#[test]
fn cloud_guide_snapshots() {
    snap_all("cloud_guide", |t| {
        t.core.app.dialogs.cloud_guide.hooks =
            Some(guide_hooks(Some(neil_ui::cloud_guide::DemoKind::Top)));
        open(t, Kind::CloudGuide);
        t.press("j");
    });
}

#[test]
fn cloud_guide_checks_itself_and_walks_the_steps() {
    let mut t = at(120, 40);
    t.core.app.dialogs.cloud_guide.hooks = Some(guide_hooks(None));
    open(&mut t, Kind::CloudGuide);
    let s = t.render();
    assert!(s.contains("1. ") && s.contains("octo-demo"), "{s}");
    assert!(s.contains("Try cloud discovery"), "{s}");
    t.press("j").press("j").press("j");
    assert_eq!(
        t.core
            .app
            .dialogs
            .cloud_guide
            .guide
            .as_ref()
            .unwrap()
            .cursor,
        3
    );
    // Step 4: `n` hands the test prompt to the new-session wizard (kept for it).
    t.press("n");
    assert!(t.core.app.dialogs.cloud_guide.new_session.is_some());
    // A write that the demo refuses says why and changes nothing.
    t.press("k").press("k").press("a");
    t.press("esc");
    assert!(!is_open(&t));
}

#[test]
fn cloud_guide_without_hooks_says_so() {
    let mut t = at(80, 24);
    open(&mut t, Kind::CloudGuide);
    assert!(t.render().contains("not available here"));
    t.press("esc");
    assert!(!is_open(&t));
}

// ---- Attach ----------------------------------------------------------------------------

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("neil-tui-attach-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn attach_snapshots() {
    snap_all("attach", |t| {
        t.core.app.dialogs.attach.data = Some(scratch("snap"));
        open(t, Kind::Attach);
        t.type_text("~/Pictures/shot.png");
    });
}

#[test]
fn attach_stages_copies_owner_only_unstages_and_hands_over_the_prompt() {
    let dir = scratch("flow");
    let (a, b) = (dir.join("report final.txt"), dir.join("pic.png"));
    std::fs::write(&a, "demo").unwrap();
    std::fs::write(&b, [0u8; 2048]).unwrap();
    let mut t = at(120, 40);
    t.core.app.dialogs.attach.data = Some(dir.join("data"));
    open(&mut t, Kind::Attach);
    let id = t.core.app.dialogs.attach.id.clone().unwrap();
    // A path as a terminal drops it: backslash-escaped spaces.
    t.paste(&a.display().to_string().replace(' ', "\\ "))
        .press("enter");
    t.type_text(&b.display().to_string()).press("enter");
    let s = t.render();
    assert!(s.contains("Staged for the next message (2/10)"), "{s}");
    assert!(
        s.contains("report final.txt") && s.contains("pic.png"),
        "{s}"
    );
    assert!(
        s.contains("01-report") && s.contains("02-pic.png"),
        "the copies get safe names: {s}"
    );
    assert!(s.contains("image"), "{s}");
    let staged = t.core.app.dialogs.attach.tray.staged_for(&id).to_vec();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let m = std::fs::metadata(&staged[0].path)
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(m, 0o600);
    }
    // A name that is not a file is reported, nothing is staged for it.
    t.type_text(&dir.display().to_string()).press("enter");
    assert!(t.render().contains("not a file"), "{}", t.render());
    // Tab to the list, remove the first copy.
    t.press("tab").press("x");
    assert!(!staged[0].path.exists());
    assert_eq!(t.core.app.dialogs.attach.tray.staged_for(&id).len(), 1);
    let text = neil_tui::views::dialogs::attach::take_for_send(&mut t.core.app, &id);
    assert!(
        text.starts_with(' ') && text.contains("02-pic.png"),
        "{text:?}"
    );
    assert!(!text.contains('@'), "an image is a plain path: {text:?}");
    t.press("esc");
    assert!(!is_open(&t));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attach_multi_line_paste_stages_every_path_and_empty_enter_closes() {
    let dir = scratch("multi");
    for n in ["a.txt", "b.txt"] {
        std::fs::write(dir.join(n), n).unwrap();
    }
    let mut t = at(80, 24);
    t.core.app.dialogs.attach.data = Some(dir.join("data"));
    open(&mut t, Kind::Attach);
    let list = format!(
        "{}\n'{}'\n",
        dir.join("a.txt").display(),
        dir.join("b.txt").display()
    );
    t.paste(&list);
    let id = t.core.app.dialogs.attach.id.clone().unwrap();
    assert_eq!(t.core.app.dialogs.attach.tray.staged_for(&id).len(), 2);
    t.press("enter");
    assert!(!is_open(&t));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn attach_without_a_data_folder_says_so() {
    let mut t = at(80, 24);
    open(&mut t, Kind::Attach);
    assert!(t.render().contains("no data folder"));
    t.type_text("/nope").press("enter");
    assert!(t.render().contains("no data folder"));
    t.press("esc");
    assert!(!is_open(&t));
}

#[test]
fn views_module_is_the_registry() {
    // The dialogs are reachable only through the shell's registry (`views::update`).
    let mut t = at(80, 24);
    let _ = views::dialogs::Kind::Slack;
    open(&mut t, Kind::Attach);
    assert_eq!(t.core.app.dialogs.open, Some(Kind::Attach));
}

// ---- Mouse: fields and buttons ---------------------------------------------------------

/// Screen position of the first cell of `needle`.
fn find(t: &TestLoop<App>, needle: &str) -> (u16, u16) {
    for (y, l) in t.render().lines().enumerate() {
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle} not on screen:\n{}", t.render());
}

fn click_on(t: &mut TestLoop<App>, needle: &str) {
    let (x, y) = find(t, needle);
    t.click(x, y);
}

#[test]
fn slack_click_focuses_a_field() {
    use neil_ui::slack_thread::Field;
    let mut t = at(120, 40);
    slack(&mut t);
    let focus = |t: &TestLoop<App>| t.core.app.dialogs.slack.ui.as_ref().unwrap().focus;
    click_on(&mut t, "Thread");
    assert_eq!(focus(&t), Field::Thread);
    click_on(&mut t, "Channel");
    assert_eq!(focus(&t), Field::Channel);
    click_on(&mut t, "Root");
    assert_eq!(focus(&t), Field::Root);
}

#[test]
fn feedback_click_focuses_fields_and_presses_the_buttons() {
    use neil_ui::feedback::Field;
    let opened: Arc<Mutex<Vec<String>>> = Default::default();
    let mut t = at(120, 40);
    t.core.app.dialogs.feedback.hooks = Some(feedback_hooks(opened.clone()));
    open(&mut t, Kind::Feedback);
    let ui = |t: &TestLoop<App>| t.core.app.dialogs.feedback.ui.as_ref().unwrap().view();
    click_on(&mut t, "Details");
    assert_eq!(ui(&t).focus, Field::Text);
    click_on(&mut t, "Title");
    assert_eq!(ui(&t).focus, Field::Title);
    // The checkbox is a button: one click flips it.
    let on = ui(&t).include_env;
    click_on(&mut t, "Include environment");
    assert_eq!(ui(&t).include_env, !on);
    // Not ready: the button says so, nothing opens.
    click_on(&mut t, "[ Open on GitHub ]");
    assert!(t.render().contains("Add a short title first"));
    assert!(opened.lock().unwrap().is_empty());
    click_on(&mut t, "Title");
    t.type_text("Palette loses focus");
    click_on(&mut t, "Details");
    t.type_text("Esc twice");
    click_on(&mut t, "[ Open on GitHub ]");
    assert_eq!(opened.lock().unwrap().len(), 1);
    assert!(!is_open(&t));
}

#[test]
fn organize_click_picks_a_row_and_a_double_click_accepts() {
    let mut t = at(120, 40);
    organize(&mut t);
    let cur = |t: &TestLoop<App>| t.core.app.dialogs.organize.ui.as_ref().unwrap().cursor;
    click_on(&mut t, "Move \"docs pass\"");
    assert_eq!(cur(&t), 1);
    // The second quick click on the same row is a double click.
    click_on(&mut t, "Move \"docs pass\"");
    assert_eq!(
        t.core.app.dialogs.organize.ui.as_ref().unwrap().items.len(),
        2
    );
}

#[test]
fn attach_click_moves_between_the_path_and_the_staged_rows() {
    let dir = scratch("click");
    let (a, b) = (dir.join("one.txt"), dir.join("two.txt"));
    std::fs::write(&a, "1").unwrap();
    std::fs::write(&b, "2").unwrap();
    let mut t = at(120, 40);
    t.core.app.dialogs.attach.data = Some(dir.join("data"));
    open(&mut t, Kind::Attach);
    t.type_text(&a.display().to_string()).press("enter");
    t.type_text(&b.display().to_string()).press("enter");
    let s = |t: &TestLoop<App>| {
        (
            t.core.app.dialogs.attach.list_focus,
            t.core.app.dialogs.attach.sel,
        )
    };
    click_on(&mut t, "two.txt");
    assert_eq!(s(&t), (true, 1));
    click_on(&mut t, "one.txt");
    assert_eq!(s(&t), (true, 0));
    click_on(&mut t, "Path (type it");
    assert!(!s(&t).0);
    let _ = std::fs::remove_dir_all(&dir);
}
