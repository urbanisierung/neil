//! The review view (`R`, S3, `docs/REVIEW.md`): a local session's changes against the merge
//! base, file by file; hunks, marks, notes and the one note prompt; `Δn` on the row; a
//! cloud session's PR or why not. The reads run real read-only `git` on a fixture
//! repository (demo data only); jobs run inline. Snapshots: `tests/snapshots/lanes_review/`.
use neil_core::SessionId;
use neil_core::project::{ActivityKind, NewActivity};
use neil_runner::PtyGuard;
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::Store;
use neil_tui::views::lanes::review::{self, Job};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

const LOCAL: &str = "demo-s1";

/// The app, its Db, and the prompts the review sent (in place of the orchestrator).
struct P(App, Arc<Db>, Arc<Mutex<Vec<String>>>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |db: &Db| Msg::Home(H::Loaded(db.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for j in std::mem::take(&mut self.0.lanes.reviews.pending) {
            let out = Mutex::new(vec![]);
            match j {
                Job::Send { line, notes, .. } => {
                    self.2.lock().unwrap().push(line);
                    out.lock().unwrap().push(review::Msg::Sent(Ok(notes)));
                }
                j => review::run(j, &|m| out.lock().unwrap().push(m)),
            }
            for m in out.into_inner().unwrap() {
                self.update(review::wrap(m), fx);
            }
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
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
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

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn write(dir: &Path, p: &str, body: &[u8]) {
    let f = dir.join(p);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, body).unwrap();
}

/// A repository of acme/widgets: `main`, then a branch with two hunks in one file, a new
/// doc, a binary file, an uncommitted edit and an untracked file.
fn fixture() -> Option<tempfile::TempDir> {
    if Command::new("git").arg("--version").output().is_err() {
        eprintln!("git not found: review tests skipped");
        return None;
    }
    let t = tempfile::tempdir().unwrap();
    let d = t.path();
    git(d, &["init", "-q", "-b", "main"]);
    git(d, &["config", "user.name", "demo"]);
    git(d, &["config", "user.email", "demo@example.com"]);
    let body: String = (1..=40).map(|i| format!("line {i}\n")).collect();
    write(d, "src/invoice.rs", body.as_bytes());
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "base"]);
    git(d, &["checkout", "-qb", "work"]);
    let changed = body
        .replace("line 3\n", "line 3 total\n")
        .replace("line 30\n", "line 30\nline 30b tax\n");
    write(d, "src/invoice.rs", changed.as_bytes());
    write(d, "docs/widgets.md", b"# Widgets\n\nacme/widgets docs\n");
    write(d, "assets/logo.png", &[0, 159, 146, 150, 0, 1, 2]);
    git(d, &["add", "."]);
    git(d, &["commit", "-qm", "work"]);
    write(
        d,
        "docs/widgets.md",
        b"# Widgets\n\nacme/widgets docs\nmore\n",
    );
    write(d, "notes.txt", b"todo\n");
    Some(t)
}

fn session_view(dir: &str) -> neil_board::SessionView {
    use neil_core::{Light, Location};
    use neil_rules::SessionFacts;
    neil_board::SessionView {
        facts: SessionFacts {
            id: LOCAL.parse().unwrap(),
            repo: Some("acme/widgets".into()),
            status: "running".into(),
            state: "running".into(),
            light: Light::Green,
            age_secs: 60,
            unread: 0,
            context: None,
            blocked_children: 0,
        },
        parent: None,
        title: "Move invoices to the ledger".into(),
        overlay: Default::default(),
        prs: vec![],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Location::Local,
        agent: Default::default(),
        discovered: true,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: Some(dir.into()),
        checkout: None,
        clone_plan: None,
    }
}

type Sent = Arc<Mutex<Vec<String>>>;

fn at(c: u16, r: u16, dir: Option<&Path>) -> (TestLoop<P>, Sent) {
    let db = Db::open_in_memory().unwrap();
    let p = db.project_create_under("Billing", None, 1_000).unwrap();
    let acts = [
        (ActivityKind::Local, LOCAL, "Move invoices to the ledger"),
        (ActivityKind::Cloud, "demo-c1", "cloud review"),
    ];
    let new: Vec<NewActivity> = acts
        .iter()
        .map(|(kind, key, title)| NewActivity {
            kind: *kind,
            key: (*key).into(),
            title: (*title).into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&new, 2_000).unwrap();
    let ids: Vec<_> = db.snapshot().unwrap().acts.iter().map(|a| a.id).collect();
    db.assign(&ids, p).unwrap();
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    if let Some(d) = dir {
        app.host.views = Arc::new(vec![session_view(d.to_str().unwrap())]);
    }
    app.src.guard = Arc::new(|id: &SessionId, _: &str| {
        Some(PtyGuard {
            session_id: id.clone(),
            pid: 1,
            state: "running".into(),
            generation: 0,
            fingerprint: None,
            issued_at: std::time::Instant::now(),
        })
    });
    let sent: Sent = Arc::default();
    let mut t = TestLoop::new(P(app, db, sent.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, sent)
}

fn st(t: &TestLoop<P>) -> &review::State {
    t.core.app.0.lanes.review.as_ref().expect("review open")
}

/// Focus Activities, select the row titled `title`, press `R`.
fn review_of(t: &mut TestLoop<P>, title: &str) {
    t.press("tab");
    for _ in 0..4 {
        let app = &t.core.app.0;
        if let Some(views::lanes::rows::ASel::Act(a)) = views::lanes::selected(app)
            && app
                .home
                .snap
                .acts
                .iter()
                .any(|x| x.id == a && x.title == title)
        {
            t.press("shift+r");
            return;
        }
        t.press("j");
    }
    panic!("no row {title}");
}

#[test]
fn r_lists_changed_files_and_shows_the_first_diff() {
    let Some(fx) = fixture() else { return };
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, _) = at(c, r, Some(fx.path()));
        review_of(&mut t, "Move invoices to the ledger");
        let s = st(&t);
        let files: Vec<&str> = s.r.files().iter().map(|f| f.path.as_str()).collect();
        assert_eq!(
            files,
            [
                "assets/logo.png",
                "docs/widgets.md",
                "src/invoice.rs",
                "notes.txt"
            ]
        );
        assert!(s.r.files()[0].binary && s.r.files()[3].untracked);
        assert_eq!(s.r.set.as_ref().unwrap().base_name, "main");
        t.snapshot("lanes_review", &format!("open_{c}x{r}"));
    }
}

#[test]
fn hunks_marks_and_notes_go_as_one_prompt() {
    let Some(fx) = fixture() else { return };
    let (mut t, sent) = at(120, 40, Some(fx.path()));
    review_of(&mut t, "Move invoices to the ledger");
    t.press("j").press("j");
    assert_eq!(st(&t).r.current().unwrap().path, "src/invoice.rs");
    assert!(t.render().contains("line 3 total"), "{}", t.render());
    t.press("shift+j").press("space");
    assert!(st(&t).r.marked.contains(&("src/invoice.rs".into(), 1)));
    t.press("c").type_text("why tax? x.?q 1jk/");
    t.snapshot("lanes_review", "note_120x40");
    t.press("enter");
    t.press("shift+k")
        .press("c")
        .type_text("rename total")
        .press("enter");
    assert_eq!(st(&t).r.notes.len(), 2);
    t.snapshot("lanes_review", "notes_120x40");
    t.press("ctrl+s");
    let s = sent.lock().unwrap().clone();
    assert_eq!(
        s,
        ["Review notes: src/invoice.rs:31 why tax? x.?q 1jk/; src/invoice.rs:3 rename total"]
    );
    assert!(st(&t).r.notes.is_empty(), "cleared after a good send");
    // No key wrote to the repository: the working tree is as the fixture left it.
    let out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(fx.path())
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        " M docs/widgets.md\n?? notes.txt\n"
    );
    t.press("esc");
    assert!(t.core.app.0.lanes.review.is_none());
}

#[test]
fn unseen_files_show_on_the_row_until_seen() {
    let Some(fx) = fixture() else { return };
    let (mut t, _) = at(120, 40, Some(fx.path()));
    review_of(&mut t, "Move invoices to the ledger");
    let id: SessionId = LOCAL.parse().unwrap();
    // The first file's diff was shown: one seen, three left.
    assert_eq!(t.core.app.0.lanes.reviews.unseen(&id), 3);
    t.press("esc");
    t.snapshot("lanes_review", "row_120x40");
    assert!(t.render().contains("Δ3"), "{}", t.render());
    t.press("shift+r").press("j").press("j").press("j");
    assert_eq!(t.core.app.0.lanes.reviews.unseen(&id), 0);
    t.press("esc");
    assert!(!t.render().contains('Δ'));
}

#[test]
fn without_a_folder_or_on_a_cloud_session_a_toast_says_why() {
    let (mut t, _) = at(120, 40, None);
    review_of(&mut t, "Move invoices to the ledger");
    assert!(t.core.app.0.lanes.review.is_none());
    assert!(
        t.render().contains("folder is not known here"),
        "{}",
        t.render()
    );
    let (mut t, _) = at(120, 40, None);
    review_of(&mut t, "cloud review");
    assert!(
        t.render()
            .contains("No pull request for this cloud session")
    );
    t.snapshot("lanes_review", "cloud_120x40");
}

#[test]
fn ctrl_s_with_no_notes_sends_nothing() {
    let Some(fx) = fixture() else { return };
    let (mut t, sent) = at(120, 40, Some(fx.path()));
    review_of(&mut t, "Move invoices to the ledger");
    t.press("ctrl+s");
    assert!(sent.lock().unwrap().is_empty());
    assert!(t.render().contains("No notes yet"));
}
