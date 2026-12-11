//! Subscriptions view (docs/design/tui/05-lanes.md L13): a guided PR subscription
//! (repository, label, filters), the list with the cached poll result, pause and delete.
//! A demo store over an in-memory Db; jobs run inline. Snapshots: `tests/snapshots/lanes_subs/`.
use neil_core::project::{ActivityId, ProjectId};
use neil_storage::{Db, PrMatch};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{ConfigSubLine, RepoCand, RepoKind, Snapshot, Store};
use neil_tui::views::lanes::{Msg as L, subs};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::Arc;

/// Demo data only (acme/*).
struct Demo {
    db: Db,
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.db.snapshot()
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn local_repos(&self, _p: ProjectId) -> Vec<RepoCand> {
        vec![RepoCand::new("acme/widgets", RepoKind::Checkout)]
    }
    fn gh_repos(&self) -> Option<Vec<String>> {
        Some(vec!["acme/docs".into()])
    }
    fn repo_labels(&self, repo: &str) -> Result<Vec<String>, String> {
        match repo {
            "acme/widgets" => Ok(vec!["bug".into(), "merge-ready".into()]),
            _ => Err("no labels found".into()),
        }
    }
    fn config_subs(&self) -> Vec<ConfigSubLine> {
        vec![ConfigSubLine {
            id: "gh1".into(),
            kind: "github".into(),
            what: "acme/api".into(),
            enabled: true,
        }]
    }
    fn pr_subs(&self) -> Result<Vec<neil_storage::PrSubRow>, String> {
        Store::pr_subs(&self.db)
    }
    fn pr_sub_save(&self, s: &neil_storage::PrSubRow) -> Result<i64, String> {
        self.db.pr_sub_save(s)
    }
    fn pr_sub_remove(&self, id: i64) -> Result<(), String> {
        Store::pr_sub_remove(&self.db, id)
    }
    fn pr_sub_pause(&self, id: i64, p: bool) -> Result<(), String> {
        self.db.pr_sub_pause(id, p)
    }
}

struct P(App, Arc<Demo>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &Demo| Msg::Home(H::Loaded(s.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
        }
        let jobs = (self.0.lanes.subs.as_mut()).map(|s| std::mem::take(&mut s.pending));
        for j in jobs.unwrap_or_default() {
            let out = std::sync::Mutex::new(vec![]);
            subs::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(subs::wrap(m), fx);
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

fn at(c: u16, r: u16) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    db.project_create_under("Widgets", None, 1_000).unwrap();
    let s = Arc::new(Demo { db });
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, s.clone()), c, r);
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

#[test]
fn create_a_ready_to_merge_subscription() {
    let (mut t, s) = at(120, 40);
    t.press("shift+s");
    let out = t.render();
    assert!(
        out.contains("Subscriptions") && out.contains("gh1 · github"),
        "{out}"
    );
    t.snapshot("lanes_subs", "list_empty_120x40");
    t.press("n");
    t.snapshot("lanes_subs", "repo_120x40");
    t.type_text("wid").press("enter");
    t.snapshot("lanes_subs", "label_120x40");
    t.type_text("merge").press("down").press("enter");
    t.type_text("alice");
    t.snapshot("lanes_subs", "fields_120x40");
    t.press("enter");
    let v = s.db.pr_subs().unwrap();
    assert_eq!(v.len(), 1, "{}", t.render());
    let r = &v[0];
    assert_eq!(
        (
            r.repo.as_str(),
            r.label.as_str(),
            r.author.as_str(),
            r.condition.as_str()
        ),
        ("acme/widgets", "merge-ready", "alice", "ready")
    );
    assert!(r.notify && r.draft == "exclude");
    let out = t.render();
    assert!(out.contains("Subscribed: acme/widgets"), "{out}");
    assert!(out.contains("not checked yet"), "{out}");
}

#[test]
fn list_shows_the_cached_result_then_pause_and_delete() {
    let (mut t, s) = at(80, 24);
    let p = s.db.snapshot().unwrap().projects[0].id;
    let id =
        s.db.pr_sub_put(
            &neil_storage::PrSubRow {
                project_id: p,
                repo: "acme/widgets".into(),
                label: "merge-ready".into(),
                ..Default::default()
            },
            1,
        )
        .unwrap();
    let m = |number, ready, reasons: &str| PrMatch {
        number,
        title: format!("Widget fix {number}"),
        ready,
        reasons: reasons.into(),
    };
    let ms = [m(12, true, ""), m(31, false, "checks pending")];
    s.db.pr_sub_polled(id, 2, "", &ms, &[12]).unwrap();
    t.msg(Msg::Lanes(L::Subs(subs::Msg::Open(Some(p)))));
    let out = t.render();
    assert!(
        out.contains("1 ready") && out.contains("#12 Widget fix 12"),
        "{out}"
    );
    t.snapshot("lanes_subs", "list_80x24");
    t.press("p");
    assert!(s.db.pr_subs().unwrap()[0].paused);
    t.press("d");
    assert!(t.render().contains("Delete this subscription?"));
    t.press("y");
    assert!(s.db.pr_subs().unwrap().is_empty());
    t.press("esc");
    assert!(t.core.app.0.lanes.subs.is_none());
}

#[test]
fn reachable_from_ctrl_k_and_the_project_menu() {
    let (mut t, _) = at(120, 40);
    let mut fx = Fx::default();
    assert!(neil_tui::views::lanes::open_cmd(
        &mut t.core.app.0,
        "lanes_subs",
        &mut fx
    ));
    assert!(t.core.app.0.lanes.subs.is_some());
    t.press("esc");
    assert!(t.core.app.0.lanes.subs.is_none());
    t.press(".");
    assert!(t.render().contains("Subscriptions…"), "{}", t.render());
    t.press("shift+s");
    assert!(t.core.app.0.lanes.subs.is_some());
}
