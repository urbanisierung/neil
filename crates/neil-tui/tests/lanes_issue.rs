//! The issue kind (`tui10-issue`, docs/design/tui/12-activities-r3-plan.md §2.2): rows never
//! need you, a new comment marks `•` until the row is seen, `s` opens the brief form and
//! nothing is sent before `Ctrl+S`, a row without `gh` shows `…` and says what to run, the
//! add flow skips the repository step for one repository, and a review-requested PR needs
//! you. Demo data only. Snapshots: `tests/snapshots/lanes_issue/`.
use neil_core::kind::{ItemState, State};
use neil_core::project::{ActivityKind as K, NewActivity};
use neil_storage::{ActivityScope, Db, PrMatch, PrSubRow};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::{Msg as H, store::Store};
use neil_tui::views::lanes::kinds::{self, KindView, issue, poll::Polled};
use neil_tui::views::lanes::{Msg as L, Op};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use std::sync::Arc;

/// The app with the Db behind it; ops are kept (`ops`) and then run inline.
struct P(App, Arc<Db>, Vec<Op>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            self.2.push(op.clone());
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
        }
    }
    fn view(&self) -> Node<Msg> {
        self.0.view()
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, f)
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

fn act(kind: K, key: &str, title: &str, parent: Option<(K, &str)>) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: parent.map(|(k, p)| (k, p.into())),
    }
}

fn state(s: State, comments: u64) -> ItemState {
    ItemState {
        state: s,
        text: format!("{comments} comments"),
        facts: vec![
            ("labels".into(), "bug".into()),
            ("comments".into(), comments.to_string()),
            ("body".into(), "Login waits 30 s, then fails.".into()),
        ],
        read_at: 1_000,
        ..Default::default()
    }
}

/// Project "Widgets" (repository `acme/widgets`) with issues #12 (open, a session filed
/// under it), #9 (done), #7 (not planned), #15 (not read), and a PR whose review is wanted.
fn db() -> Db {
    let db = Db::open_in_memory().unwrap();
    db.activities_sync(
        &[
            act(K::Issue, "acme/widgets#12", "#12 Login times out", None),
            act(
                K::Local,
                "demo-issue-local",
                "Fix the login timeout",
                Some((K::Issue, "acme/widgets#12")),
            ),
            act(K::Issue, "acme/widgets#9", "#9 Dark mode toggle", None),
            act(K::Issue, "acme/widgets#7", "#7 Port to the old API", None),
            act(K::Issue, "acme/widgets#15", "#15 Not read yet", None),
            act(K::WatchPr, "acme/widgets#21", "Review: new cache", None),
        ],
        1_000,
    )
    .unwrap();
    let p = (db.project_create("Widgets", "", None, &["acme/widgets".into()], 1_000)).unwrap();
    let all = db.activities(ActivityScope::All).unwrap();
    for a in all.iter().filter(|a| a.parent_id.is_none()) {
        db.activity_file(a.id, Some(p), 1_000).unwrap();
    }
    let id = |key: &str| all.iter().find(|a| a.key == key).unwrap().id;
    db.activity_state_put(id("acme/widgets#12"), &state(State::Open, 3))
        .unwrap();
    db.activity_state_put(id("acme/widgets#9"), &state(State::Done, 0))
        .unwrap();
    db.activity_state_put(id("acme/widgets#7"), &state(State::Closed, 0))
        .unwrap();
    let sub = PrSubRow {
        project_id: p,
        repo: "acme/widgets".into(),
        condition: "review".into(),
        ..Default::default()
    };
    let sid = db.pr_sub_put(&sub, 1_000).unwrap();
    let m = [PrMatch {
        number: 21,
        title: "new cache".into(),
        ready: true,
        reasons: String::new(),
    }];
    db.pr_sub_polled(sid, 1_000, "", &m, &[21]).unwrap();
    db
}

fn at(c: u16, r: u16) -> TestLoop<P> {
    let db = Arc::new(db());
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db, vec![]), c, r);
    t.msg(Msg::Home(H::Reload));
    t.press("tab");
    t
}

fn app(t: &TestLoop<P>) -> &App {
    &t.core.app.0
}

fn row<'a>(a: &'a App, key: &str) -> &'a neil_storage::ActivityRow {
    (a.home.snap.acts.iter()).find(|x| x.key == key).unwrap()
}

fn line(s: &str, needle: &str) -> String {
    (s.lines().find(|l| l.contains(needle)))
        .unwrap_or_else(|| panic!("{needle}:\n{s}"))
        .to_string()
}

#[test]
fn rows_show_issue_states_and_never_need_you() {
    use neil_tui::views::lanes::rows::columns;
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let t = at(c, r);
        let s = t.render();
        assert!(line(&s, "#12 Login").contains('○'), "{s}");
        assert!(line(&s, "#9 Dark").contains('●'), "{s}");
        assert!(line(&s, "#7 Port").contains('⊘'), "{s}");
        assert!(line(&s, "#15 Not read").contains('…'), "{s}");
        assert!(line(&s, "Review: new").contains('!'), "{s}");
        // Issue → session is one tree: the session follows its issue.
        assert!(s.find("#12 Login").unwrap() < s.find("Fix the login").unwrap());
        for x in (app(&t).home.snap.acts.iter()).filter(|x| x.kind == K::Issue) {
            let b = kinds::view_of(x.kind).badge(app(&t), x);
            assert!(!b.needs && b.glyphs().starts_with(' '), "{}", x.key);
        }
        for l in s.lines() {
            let Some(a) = l.find('┃') else { continue };
            let rest = &l[a + '┃'.len_utf8()..];
            let Some(b) = rest.find('┃') else { continue };
            assert!(columns(&rest[..b]) <= 2, "{c}x{r}: {:?}", &rest[..b]);
        }
        t.snapshot("lanes_issue", &format!("activities_{c}x{r}"));
    }
}

#[test]
fn a_new_comment_shows_a_dot_until_the_row_is_seen() {
    let mut t = at(120, 40);
    let x = row(app(&t), "acme/widgets#12").clone();
    // The first count is the baseline.
    assert!(!issue::unread(app(&t), &x));
    t.msg(Msg::Lanes(L::Polled(
        x.id,
        x.key.clone(),
        Polled::Item(Some(state(State::Open, 4))),
    )));
    assert!(issue::unread(app(&t), &x));
    assert!(line(&t.render(), "#12 Login").contains('•'));
    // Its Details are drawn: seen.
    issue::VIEW.details(app(&t), &x, &mut vec![]);
    assert!(!issue::unread(app(&t), &x));
}

#[test]
fn without_gh_the_row_says_what_to_run() {
    let t = at(120, 40);
    let x = row(app(&t), "acme/widgets#15");
    let b = issue::VIEW.badge(app(&t), x);
    assert_eq!(b.glyphs(), " …");
    assert!(b.facts.iter().any(|(_, v)| v.contains("gh auth login")));
}

#[test]
fn details_list_the_facts_and_the_body() {
    let t = at(120, 40);
    let x = row(app(&t), "acme/widgets#12");
    let b = issue::VIEW.badge(app(&t), x);
    let f = |k: &str| {
        b.facts
            .iter()
            .find(|(l, _)| *l == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(f("Labels").as_deref(), Some("bug"));
    assert_eq!(f("Comments").as_deref(), Some("3"));
    assert!(matches!(
        issue::VIEW.target(app(&t), x),
        Ok(views::lanes::open::Target::Link(
            neil_ui::BrowserLink::Issue(_)
        ))
    ));
}

#[test]
fn s_opens_the_brief_and_nothing_is_sent_before_ctrl_s() {
    let mut t = at(120, 40);
    let x = row(app(&t), "acme/widgets#12").clone();
    let s = KeyEvent::new(KeyCode::Char('s'), KeyModifiers::NONE);
    let m = issue::VIEW
        .key(app(&t), &x, &s)
        .expect("s is the issue's key");
    t.msg(m);
    // The test runs the form's read (the app hands it to a job).
    let jobs = std::mem::take(&mut t.core.app.0.lanes.brief.as_mut().unwrap().pending);
    assert_eq!(jobs.len(), 1, "the brief is read first");
    for (load, key) in jobs {
        let r = load(t.core.app.1.as_ref(), &key);
        t.msg(kinds::brief::wrap(kinds::brief::Msg::Loaded(key, r)));
    }
    let b = app(&t).lanes.brief.as_ref().expect("the form is open");
    // The plain Db store cannot read the issue: the form says so and stays usable.
    assert!(
        b.error
            .as_deref()
            .unwrap_or_default()
            .contains("Could not read")
    );
    t.type_text("Fix the timeout");
    t.press("ctrl+t");
    assert!(app(&t).lanes.brief.as_ref().unwrap().cloud);
    assert!(t.core.app.2.is_empty(), "nothing sent yet");
    t.snapshot("lanes_issue", "brief_120x40");
    t.press("ctrl+s");
    assert!(app(&t).lanes.brief.is_none());
    match t.core.app.2.as_slice() {
        [
            Op::StartUnder {
                parent,
                prompt,
                cloud,
                ..
            },
        ] => {
            assert_eq!(*parent, x.id);
            assert_eq!(prompt, "Fix the timeout");
            assert!(*cloud);
        }
        v => panic!("{v:?}"),
    }
}

#[test]
fn a_i_skips_the_repository_for_one_and_takes_a_typed_issue() {
    let mut t = at(120, 40);
    t.press("a").press("i");
    let l = app(&t).lanes.local.as_ref().expect("the issue flow");
    assert_eq!(format!("{:?}", l.step), "Pr");
    assert_eq!(l.repo, "acme/widgets");
    t.snapshot("lanes_issue", "add_120x40");
    t.type_text("acme/widgets#31").press("enter");
    match t.core.app.2.as_slice() {
        [Op::Add(_, neil_core::plan::Step::AddItem { item, key, .. })] => {
            assert_eq!((item.as_str(), key.as_str()), ("issue", "acme/widgets#31"));
        }
        v => panic!("{v:?}"),
    }
}

#[test]
fn a_review_requested_pr_needs_you_until_the_review() {
    let t = at(120, 40);
    assert_eq!(app(&t).home.snap.review, ["acme/widgets#21"]);
    let x = row(app(&t), "acme/widgets#21");
    let b = kinds::view_of(x.kind).badge(app(&t), x);
    assert!(b.needs);
    assert!(b.facts.iter().any(|(k, _)| *k == "Review"));
    // The next poll after the review finds nothing: the snapshot forgets it.
    let db = t.core.app.1.clone();
    let sub = db.pr_subs().unwrap().remove(0);
    db.pr_sub_polled(sub.id, 2_000, "", &[], &[]).unwrap();
    assert!(db.snapshot().unwrap().review.is_empty());
}
