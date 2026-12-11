//! Find across all projects (`/`) and the needs-you jump (`g`): docs/FIND.md, decisions E3
//! and V1 of docs/design/tui/10-eval-r2.md. Demo data only (acme/*).
//! Snapshots: `tests/snapshots/lanes_find/`.
use neil_core::pr_status::{Ci, PrStatus};
use neil_core::project::{ActivityId, ActivityKind as K, NewActivity, ProjectId};
use neil_storage::{Db, PrMatch};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{BranchLine, PrRef, Store};
use neil_tui::views::lanes::find::{self, Filter, Target};
use neil_tui::views::lanes::{self, Lane, Msg as L, rows::ASel};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The app over an in-memory Db; reloads run inline and are counted.
struct P(App, Arc<Db>, Cell<usize>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        match m {
            Msg::Home(H::Reload) => {
                self.2.set(self.2.get() + 1);
                let s = Msg::Home(H::Loaded(self.1.snapshot().map(Arc::new)));
                views::update(&mut self.0, s, fx)
            }
            m => views::update(&mut self.0, m, fx),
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

fn act(kind: K, key: &str, title: &str, repo: &str) -> NewActivity {
    NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some(repo.into()),
        account: None,
        parent: None,
    }
}

fn pr(n: u64, title: &str, state: &str) -> PrRef {
    PrRef {
        pr: PrMatch {
            number: n,
            title: title.into(),
            ..Default::default()
        },
        state: state.into(),
    }
}

fn br(name: &str, prs: Vec<PrRef>) -> BranchLine {
    BranchLine {
        name: name.into(),
        repo: Some("acme/widgets".into()),
        sync: "pushed".into(),
        prs,
    }
}

struct Ids {
    widgets: ProjectId,
    docs: ProjectId,
    billing: ProjectId,
    a: BTreeMap<&'static str, ActivityId>,
}

/// Widgets (acme/widgets) with the sub-project Docs, and Billing (acme/billing). Three
/// watched PRs fail CI: they need the user.
fn rig(c: u16, r: u16) -> (TestLoop<P>, Ids) {
    let db = Db::open_in_memory().unwrap();
    let w = "acme/widgets";
    let items = [
        ("c1", act(K::Cloud, "c1", "Speed up the parser", w)),
        ("l1", act(K::Local, "l1", "Fix the widget layout", w)),
        (
            "pr12",
            act(K::WatchPr, "acme/widgets#12", "Fix the cache", w),
        ),
        ("build", act(K::WatchCmd, "build", "cargo build", w)),
        (
            "l2",
            act(K::Local, "l2", "Tidy the docs index", "acme/docs"),
        ),
        (
            "pr23",
            act(
                K::WatchPr,
                "acme/docs#23",
                "Rewrite the install page",
                "acme/docs",
            ),
        ),
        (
            "c3",
            act(K::Cloud, "c3", "Replay webhook failures", "acme/billing"),
        ),
        (
            "pr5",
            act(
                K::WatchPr,
                "acme/billing#5",
                "Retry failed charges",
                "acme/billing",
            ),
        ),
    ];
    let new: Vec<NewActivity> = (items.iter())
        .map(|(_, x)| act(x.kind, &x.key, &x.title, x.repo.as_deref().unwrap_or("")))
        .collect();
    db.activities_sync(&new, 1_000).unwrap();
    let widgets = (db.project_create("Widgets", "", None, &[w.into()], 1_000)).unwrap();
    let billing = db
        .project_create("Billing", "invoices", None, &["acme/billing".into()], 1_000)
        .unwrap();
    let docs = db
        .project_create_under("Docs", Some(widgets), 1_000)
        .unwrap();
    let mut a = BTreeMap::new();
    for (name, x) in &items {
        let id = db.activity_by_key(x.kind, &x.key).unwrap().unwrap().id;
        let p = match *name {
            "l2" | "pr23" => docs,
            "c3" | "pr5" => billing,
            _ => widgets,
        };
        db.activity_file(id, Some(p), 1_000).unwrap();
        a.insert(*name, id);
    }
    let db = Arc::new(db);
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(db.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, db, Cell::new(0)), c, r);
    t.msg(Msg::Home(H::Reload));
    let fail = Some(PrStatus {
        updated: "2026-01-01T00:00:00Z".into(),
        ci: Ci::Fail,
        ..Default::default()
    });
    for k in ["acme/widgets#12", "acme/docs#23", "acme/billing#5"] {
        t.msg(Msg::Lanes(L::PrStatus(k.into(), fail.clone())));
    }
    t.msg(Msg::Lanes(L::Refs(
        a["c1"],
        0,
        Ok(vec![br(
            "claude/speed-parser",
            vec![pr(41, "Speed up the parser", "open")],
        )]),
    )));
    t.msg(Msg::Lanes(L::Refs(
        a["l1"],
        0,
        Ok(vec![
            br("fix/layout", vec![pr(38, "Layout grid", "draft")]),
            br("main", vec![]),
        ]),
    )));
    (
        t,
        Ids {
            widgets,
            docs,
            billing,
            a,
        },
    )
}

fn app(t: &TestLoop<P>) -> &App {
    &t.core.app.0
}

fn find(t: &mut TestLoop<P>, q: &str) {
    t.press("/");
    t.type_text(q);
}

/// The top hit of `q` as the bar ranks it (needs you first among equals); the bar stays
/// open with empty text.
fn top(t: &mut TestLoop<P>, q: &str) -> Option<Target> {
    if app(t).lanes.find.is_none() {
        t.press("/");
    }
    t.type_text(q);
    let h = app(t).lanes.find.as_ref()?.hits.first().copied();
    t.press("esc");
    h
}

/// What a jump to `t` must select: (project, row).
fn want(ids: &Ids, t: Target, a: &App) -> (ProjectId, Option<ASel>) {
    let proj_of = |x: ActivityId| {
        (a.home.snap.acts.iter())
            .find(|y| y.id == x)
            .and_then(|y| y.project_id)
            .unwrap()
    };
    let _ = ids;
    match t {
        Target::Project(p) => (p, None),
        Target::Act(x) => (proj_of(x), Some(ASel::Act(x))),
        Target::Branch(x, b) => (proj_of(x), Some(ASel::Branch(x, b))),
        Target::Pr(x, b, p) => (proj_of(x), Some(ASel::Pr(x, b, p))),
    }
}

#[test]
fn slash_and_four_chars_and_enter_reach_every_row() {
    let (mut t0, ids) = rig(120, 40);
    let a = app(&t0);
    let refs = find::ref_entries(a);
    let targets: Vec<(Target, String)> = (a.home.snap.find.rows.iter().chain(refs.iter()))
        .map(|e| (e.target, e.hay.replace('\u{1}', " ")))
        .collect();
    assert!(targets.len() >= 3 + 8 + 5, "{}", targets.len());
    let mut fails = vec![];
    for (target, hay) in targets {
        let chars: Vec<char> = hay.chars().collect();
        let q = (1..=4)
            .flat_map(|n| chars.windows(n).map(|w| w.iter().collect::<String>()))
            .filter(|q| !q.trim().is_empty() && q.trim() == q)
            .find(|q| top(&mut t0, q) == Some(target));
        let Some(q) = q else {
            fails.push(format!("{target:?}: no query of 4 characters ({hay})"));
            continue;
        };
        let (mut t, _) = rig(120, 40);
        find(&mut t, &q);
        t.press("enter");
        let a = app(&t);
        let (p, row) = want(&ids, target, a);
        let got = (lanes::project(a), row.map(|_| lanes::selected(a)));
        if got != (Some(p), row.map(Some)) || a.lanes.find.is_some() {
            fails.push(format!("{target:?} by {q:?}: got {got:?}"));
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

#[test]
fn words_in_any_order_pr_numbers_and_repositories() {
    let (t, ids) = rig(120, 40);
    let hits = |q: &str| {
        let a = app(&t);
        let refs = find::ref_entries(a);
        let f = Filter {
            scope: None,
            archived: false,
            needs: &|_| false,
        };
        let rows = a.home.snap.find.rows.iter().chain(refs.iter());
        find::scan(rows, &find::words(q), &f).0
    };
    let c1 = ids.a["c1"];
    assert!(hits("parser speed").contains(&Target::Act(c1)));
    assert!(hits("speed parser").contains(&Target::Act(c1)));
    assert_eq!(hits("#41").first(), Some(&Target::Pr(c1, 0, 0)));
    assert_eq!(hits("41").first(), Some(&Target::Pr(c1, 0, 0)));
    let b = hits("acme/billing");
    for x in [
        Target::Project(ids.billing),
        Target::Act(ids.a["c3"]),
        Target::Act(ids.a["pr5"]),
    ] {
        assert!(b.contains(&x), "{x:?} not in {b:?}");
    }
    assert!(!b.contains(&Target::Act(c1)));
    // A PR activity by its number.
    assert_eq!(hits("#23").first(), Some(&Target::Act(ids.a["pr23"])));
}

#[test]
fn jump_unfolds_a_folded_sub_project_and_crosses_projects() {
    let (mut t, ids) = rig(120, 40);
    // Billing selected; Widgets folded in Projects (Docs is hidden).
    t.core.app.0.lanes.folded.insert(ids.widgets);
    t.core.app.0.lanes.proj = Some(ids.billing);
    let l2 = ids.a["l2"];
    // And the parent activity of a branch row folded.
    t.core.app.0.lanes.folded_acts.insert(ids.a["l1"]);
    find(&mut t, "tidy");
    t.press("enter");
    let a = app(&t);
    assert_eq!(lanes::project(a), Some(ids.docs));
    assert_eq!(lanes::selected(a), Some(ASel::Act(l2)));
    assert!(!a.lanes.folded.contains(&ids.widgets));
    assert_eq!(a.lanes.focus, Lane::Activities);
    find(&mut t, "fix/layout");
    t.press("enter");
    let a = app(&t);
    assert_eq!(lanes::project(a), Some(ids.widgets));
    assert_eq!(lanes::selected(a), Some(ASel::Branch(ids.a["l1"], 0)));
}

#[test]
fn esc_clears_then_closes_and_restores_exactly() {
    let (mut t, ids) = rig(120, 40);
    t.core.app.0.lanes.folded.insert(ids.widgets);
    t.core.app.0.lanes.proj = Some(ids.billing);
    t.press("tab");
    t.press("j");
    let before = t.render();
    let state = |t: &TestLoop<P>| {
        let l = &app(t).lanes;
        (
            l.focus,
            l.proj,
            l.act,
            l.folded.clone(),
            l.folded_groups.clone(),
            l.folded_acts.clone(),
        )
    };
    let s0 = state(&t);
    find(&mut t, "fix");
    t.press("down").press("tab").press("alt+a");
    assert!(t.render().contains("Find"));
    t.press("esc");
    assert_eq!(
        app(&t).lanes.find.as_ref().map(|f| f.text.as_str()),
        Some("")
    );
    t.press("esc");
    assert!(app(&t).lanes.find.is_none());
    assert_eq!(state(&t), s0);
    assert_eq!(t.render(), before);
}

#[test]
fn slash_inside_the_field_is_text_and_nothing_reads_storage() {
    let (mut t, _) = rig(120, 40);
    let reloads = t.core.app.2.get();
    find(&mut t, "a/b?q g.x");
    assert_eq!(app(&t).lanes.find.as_ref().unwrap().text, "a/b?q g.x");
    t.paste("äé€");
    assert_eq!(app(&t).lanes.find.as_ref().unwrap().text, "a/b?q g.xäé€");
    for _ in 0.."a/b?q g.xäé€".chars().count() {
        t.press("backspace");
    }
    t.type_text("pars");
    t.press("enter");
    assert_eq!(t.core.app.2.get(), reloads, "find read the store");
}

#[test]
fn scope_this_project_and_archived() {
    let (mut t, ids) = rig(120, 40);
    t.core.app.0.lanes.proj = Some(ids.billing);
    find(&mut t, "fix");
    let n_all = app(&t).lanes.find.as_ref().unwrap().total;
    t.press("tab");
    let st = app(&t).lanes.find.as_ref().unwrap();
    assert!(st.this_project);
    assert!(st.total < n_all, "{} < {n_all}", st.total);
    assert!(t.render().contains("this project"));
}

#[test]
fn g_visits_needs_you_rows_of_all_projects_and_wraps() {
    let (mut t, ids) = rig(120, 40);
    t.core.app.0.lanes.proj = Some(ids.widgets);
    let mut seen = vec![];
    for _ in 0..4 {
        t.press("g");
        seen.push(lanes::selected(app(&t)));
    }
    let want = [ids.a["pr23"], ids.a["pr5"], ids.a["pr12"], ids.a["pr23"]];
    assert_eq!(
        seen,
        want.iter().map(|a| Some(ASel::Act(*a))).collect::<Vec<_>>()
    );
    assert_eq!(lanes::project(app(&t)), Some(ids.docs));
    // The roll-up: every project row counts what needs the user under it; the title the total.
    let s = t.render();
    assert!(s.contains("Projects ●3 (3)"), "{s}");
    assert!(s.contains("●2"), "{s}");
}

#[test]
fn snapshots() {
    for (c, r) in [(80, 24), (120, 40), (200, 60)] {
        let (mut t, _) = rig(c, r);
        find(&mut t, "fix");
        t.snapshot("lanes_find", &format!("hits_{c}x{r}"));
    }
    let (mut t, _) = rig(80, 24);
    t.press("/");
    t.snapshot("lanes_find", "empty_80x24");
    let (t, _) = rig(120, 40);
    t.snapshot("lanes_find", "rollup_120x40");
}
