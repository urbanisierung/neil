//! 06-setup: the first-run scope wizard on a fake machine (demo data only: `acme`, `demo`).
//! Snapshots: `tests/snapshots/layers/scope_*.snap` (`UPDATE_SNAPSHOTS=1` rewrites them).

use neil_core::config::{Config, GuardCeiling, ValidateCtx, load_str, profile, validate};
use neil_core::onboard::write::{Mode, render};
use neil_core::onboard::{Detected, Probe, State as Saved};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::scope::model::{Key, Model, Source, Step};
use neil_tui::views::layers::scope::{self, should_open};
use neil_tui::views::layers::{Layer, setup};
use neil_tui::{Msg as RootMsg, rt::RtMsg};
use neil_ui::handle::{ConfigStatus, SetupHooks};
use neil_ui::setup::Validator;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake {
    env: Vec<(&'static str, &'static str)>,
}

impl Probe for Fake {
    fn env(&self, k: &str) -> Option<String> {
        self.env
            .iter()
            .find(|(n, _)| *n == k)
            .map(|(_, v)| (*v).to_string())
    }
    fn is_file(&self, _: &Path) -> bool {
        false
    }
    fn is_dir(&self, _: &Path) -> bool {
        false
    }
    fn read_dir_names(&self, _: &Path, _: usize) -> Vec<String> {
        vec![]
    }
    fn which(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn run(&self, _: &Path, _: &[&str], _: Duration) -> Option<(i32, String)> {
        None
    }
}

const CEIL: GuardCeiling = GuardCeiling {
    verbs: &["answer", "approve", "pin"],
    shapes: &["gh_pr_comment", "gh_pr_auto_merge"],
    fields: &["title", "light", "state", "repo", "pr"],
    overlay: &["pin", "mute", "note", "snooze"],
};

fn validator() -> Validator {
    Validator::new(|c| {
        validate(
            c,
            &ValidateCtx {
                ceiling: &CEIL,
                compile_expr: &|_| Ok(()),
            },
        )
    })
}

const GH: [&str; 4] = ["acme/web", "acme/docs", "demo/tools", "demo/site"];

struct Rig {
    t: TestLoop<App>,
    queue: Arc<Mutex<Vec<setup::Msg>>>,
    file: PathBuf,
    dir: PathBuf,
    writes: Arc<Mutex<Vec<String>>>,
    fail: Arc<Mutex<Option<String>>>,
}

impl Rig {
    /// `text`: the user's config file before; `gh`: what `gh repo list` answers.
    fn new(name: &str, cols: u16, rows: u16, text: Option<&str>, gh: Option<Vec<String>>) -> Self {
        let dir =
            std::env::temp_dir().join(format!("neil-tui-scope-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("neil.toml");
        if let Some(t) = text {
            std::fs::write(&file, t).unwrap();
        }
        let shown = PathBuf::from("/home/u/.config/neil/neil.toml");
        let writes = Arc::new(Mutex::new(Vec::new()));
        let fail: Arc<Mutex<Option<String>>> = Arc::default();
        let (f, f2, w, fl, sh) = (
            file.clone(),
            file.clone(),
            writes.clone(),
            fail.clone(),
            shown.clone(),
        );
        let hooks = SetupHooks {
            status: Arc::new(|| ConfigStatus {
                defaults: true,
                ..Default::default()
            }),
            detect: Arc::new(Detected::fixture_all_found),
            check: Arc::new(|_, _| neil_core::onboard::FieldCheck::Ok),
            validator: validator(),
            target: Some(shown.clone()),
            write_config: Arc::new(move |t| {
                if let Some(e) = fl.lock().unwrap().clone() {
                    return Err(e);
                }
                w.lock().unwrap().push(t.to_string());
                neil_core::onboard::write::write(&f, t).map_err(|e| e.to_string())
            }),
            open_file: Arc::new(|_, _| Ok(())),
            check_config: Arc::new(|| Ok(())),
            test_notify: Arc::new(|| Ok(())),
            state_dir: Some(dir.clone()),
            no_setup: false,
            paths: vec![],
            complete: Arc::new(|_| vec![]),
            gh_repos: Arc::new(move || gh.clone()),
            pick_folder: Arc::new(|| Err("none".into())),
            read_config: Arc::new(move || {
                std::fs::read_to_string(&f2).ok().map(|t| (sh.clone(), t))
            }),
            probe: Arc::new(Fake { env: vec![] }),
            home: Some(PathBuf::from("/home/u")),
            find_checkout: Arc::new(|_| None),
        };
        let queue: Arc<Mutex<Vec<setup::Msg>>> = Arc::default();
        let q = queue.clone();
        // Jobs run at once and their answers wait in the queue until the test delivers them.
        let env = setup::Env::new(
            hooks,
            move |job| {
                if let Some(m) = job() {
                    q.lock().unwrap().push(m);
                }
            },
            |_, _| {},
            |_| {},
        );
        let mut app = App::with_fleet(Fleet::demo(20));
        setup::install(&mut app, env);
        Rig {
            t: TestLoop::new(app, cols, rows),
            queue,
            file,
            dir,
            writes,
            fail,
        }
    }

    /// Delivers the oldest waiting answer; false when none is left.
    fn deliver_one(&mut self) -> bool {
        let m = {
            let mut q = self.queue.lock().unwrap();
            if q.is_empty() {
                return false;
            }
            q.remove(0)
        };
        self.t.msg(setup::wrap(m));
        true
    }

    fn pump(&mut self) {
        while self.deliver_one() {}
    }

    fn open(&mut self) {
        self.t.msg(RootMsg::Rt(RtMsg::OpenLayer(Layer::Scope)));
    }

    fn open_loaded(&mut self) {
        self.open();
        self.pump();
    }

    fn press(&mut self, c: &str) -> &mut Self {
        self.t.press(c);
        self.pump();
        self
    }

    fn typed(&mut self, s: &str) -> &mut Self {
        self.t.type_text(s);
        self.pump();
        self
    }

    fn model(&self) -> &Model {
        &self.t.core.app.lu.scope.model
    }

    fn layers(&self) -> Vec<Layer> {
        self.t.core.app.layers.clone()
    }
}

fn demo_rig(name: &str, cols: u16, rows: u16) -> Rig {
    Rig::new(
        name,
        cols,
        rows,
        None,
        Some(GH.iter().map(|s| (*s).to_string()).collect()),
    )
}

// ---------------------------------------------------------------- loading

#[test]
fn candidates_fill_in_as_the_jobs_answer_and_a_line_says_it_is_loading() {
    let mut r = demo_rig("incremental", 120, 40);
    r.open();
    // Nothing answered yet: no rows, both loads pending.
    assert!(r.model().cands.is_empty());
    let s = r.t.render();
    assert!(s.contains("loading local checkouts"), "{s}");
    assert!(s.contains("loading GitHub"), "{s}");
    // The local answer: three checkouts, GitHub still loading.
    assert!(r.deliver_one());
    assert_eq!(r.model().cands.len(), 3);
    assert!(r.model().cands.iter().all(|c| c.source == Source::Local));
    let s = r.t.render();
    assert!(
        s.contains("acme/api") && s.contains("loading GitHub"),
        "{s}"
    );
    assert!(!s.contains("loading local"), "{s}");
    // GitHub: three new ones, `acme/web` was known and stays local.
    assert!(r.deliver_one());
    assert_eq!(r.model().cands.len(), 6);
    assert!(!r.t.render().contains("loading"), "{}", r.t.render());
    assert_eq!(
        r.model()
            .cands
            .iter()
            .find(|c| c.slug == "acme/web")
            .unwrap()
            .source,
        Source::Local
    );
}

#[test]
fn gh_missing_is_just_no_gh_rows() {
    let mut r = Rig::new("nogh", 120, 40, None, None);
    r.open_loaded();
    assert_eq!(r.model().cands.len(), 3);
    assert!(r.model().gh_missing && !r.model().loading_gh);
    assert!(r.t.render().contains("no list"), "{}", r.t.render());
}

// ---------------------------------------------------------------- key flows

#[test]
fn toggle_free_pattern_and_back() {
    let mut r = demo_rig("keys", 120, 40);
    r.open_loaded();
    r.press(" ");
    assert!(r.model().cands[0].allow);
    r.press("down").press("down").press(" ");
    assert!(r.model().cands[2].allow);
    r.typed("/demo/*").press("enter");
    assert_eq!(r.model().allow_free, ["demo/*"]);
    // A bad pattern says why under the box and keeps it open.
    r.typed("nonsense").press("enter");
    assert!(r.model().typing);
    assert!(r.t.render().contains("is not owner/*"), "{}", r.t.render());
    r.press("esc");
    assert_eq!(r.layers(), vec![Layer::Scope], "Esc closed the box only");
    r.press("enter");
    assert_eq!(r.model().step, Step::Deny);
    r.press("backspace");
    assert_eq!(r.model().step, Step::Allow);
    r.press("left");
    assert_eq!(r.model().step, Step::Allow);
}

#[test]
fn skip_closes_remembers_it_and_writes_nothing() {
    let mut r = demo_rig("skip", 120, 40);
    r.open_loaded();
    r.press("s");
    assert!(r.layers().is_empty());
    assert!(r.writes.lock().unwrap().is_empty() && !r.file.exists());
    assert!(Saved::load(&r.dir).scope_skipped);
    // Esc is "for now" too.
    let mut e = demo_rig("skip-esc", 120, 40);
    e.open_loaded();
    e.press("esc");
    assert!(e.layers().is_empty());
    assert!(Saved::load(&e.dir).scope_skipped);
}

const OLD: &str = "# my own notes\n[global]\ndefault_profile = \"work\"\nmax_concurrent_sessions = 3 # keep\n\n[profiles.work]\nlabel = \"Work\"\n";

#[test]
fn review_writes_through_the_hooks_keeps_the_file_and_closes() {
    let mut r = Rig::new(
        "write",
        120,
        40,
        Some(OLD),
        Some(GH.iter().map(|s| (*s).to_string()).collect()),
    );
    r.open_loaded();
    r.press(" "); // acme/api
    r.typed("/!acme/old").press("enter");
    for _ in 0..3 {
        r.press("enter");
    }
    assert_eq!(r.model().step, Step::Review);
    let s = r.t.render();
    assert!(s.contains("acme/api") && s.contains("acme/old"), "{s}");
    assert!(r.writes.lock().unwrap().is_empty(), "nothing before Enter");
    r.press("enter");
    let w = r.writes.lock().unwrap().clone();
    assert_eq!(w.len(), 1);
    assert!(
        w[0].contains("# my own notes") && w[0].contains("# keep"),
        "{}",
        w[0]
    );
    assert!(r.layers().is_empty(), "closed");
    let toast =
        r.t.core
            .app
            .host
            .st
            .toast
            .as_ref()
            .expect("a toast")
            .text
            .clone();
    assert!(
        toast.starts_with("Saved: ") && toast.contains("neil.toml"),
        "{toast}"
    );
    let cfg = load_str(&std::fs::read_to_string(&r.file).unwrap()).unwrap();
    let p = profile(&cfg, "work").unwrap();
    assert!(p.allows_repo("acme/api") && !p.allows_repo("acme/web"));
    assert!(!p.allows_repo("acme/old"));
    assert_eq!(p.label, "Work");
}

#[test]
fn a_failed_write_keeps_the_layer_with_the_error() {
    let mut r = demo_rig("fail", 120, 40);
    r.open_loaded();
    r.press(" ");
    *r.fail.lock().unwrap() = Some("disk is full".into());
    r.press("ctrl+s");
    assert_eq!(r.layers(), vec![Layer::Scope]);
    assert_eq!(r.model().step, Step::Review);
    assert_eq!(r.model().write_error.as_deref(), Some("disk is full"));
    assert!(r.t.render().contains("disk is full"));
    // The error clears on the next key and a retry writes.
    *r.fail.lock().unwrap() = None;
    r.press("enter");
    assert!(r.layers().is_empty());
    assert!(r.file.exists());
}

#[test]
fn nothing_selected_confirms_as_skip() {
    let mut r = demo_rig("empty", 120, 40);
    r.open_loaded();
    r.press("ctrl+s");
    assert!(r.layers().is_empty());
    assert!(r.writes.lock().unwrap().is_empty());
}

// ---------------------------------------------------------------- the file

fn written(m: &Model, existing: Option<&str>) -> Config {
    let profile = scope::profile_of(existing);
    let mode = if existing.is_some() {
        Mode::Edit
    } else {
        Mode::New
    };
    let v = validator();
    let text = render(existing, &m.edits(&profile), mode, &|c| v.check(c)).unwrap();
    load_str(&text).unwrap()
}

fn picked() -> Model {
    let mut m = Model::loading();
    m.add_cands(
        ["acme/api", "acme/web", "demo/tools"].map(String::from),
        Source::Local,
    );
    m
}

#[test]
fn rendered_allow_list_decides_allows_repo() {
    let mut m = picked();
    m.key(Key::Space); // acme/api
    for k in "/demo/*".chars() {
        m.key(Key::Char(k));
    }
    m.key(Key::Enter);
    m.step = Step::Deny;
    for k in "/demo/tools".chars() {
        m.key(Key::Char(k));
    }
    m.key(Key::Enter);
    let cfg = written(&m, None);
    let p = profile(&cfg, "default").unwrap();
    assert!(p.allows_repo("acme/api"));
    assert!(p.allows_repo("demo/site"));
    assert!(!p.allows_repo("demo/tools"), "an exclude wins");
    assert!(!p.allows_repo("acme/web"));
    assert_eq!(p.cloud_scope, p.repos);
}

#[test]
fn only_denies_means_everything_else() {
    let mut m = picked();
    m.step = Step::Deny;
    m.key(Key::Space);
    let cfg = written(&m, None);
    let p = profile(&cfg, "default").unwrap();
    assert_eq!(p.repos.as_deref(), Some(&["!acme/api".to_string()][..]));
    assert!(!p.allows_repo("acme/api") && p.allows_repo("acme/web"));
}

#[test]
fn work_dirs_are_written_and_empty_selection_adds_no_keys() {
    let mut m = picked();
    m.add_dirs(["~/src".to_string()]);
    m.step = Step::WorkDirs;
    m.key(Key::Space);
    let cfg = written(&m, None);
    let p = profile(&cfg, "default").unwrap();
    assert_eq!(p.work_dirs, ["~/src".to_string()]);
    assert!(p.repos.is_none() && p.cloud_scope.is_none());
}

#[test]
fn comments_and_other_keys_survive() {
    let mut m = picked();
    m.key(Key::Space);
    let cfg = written(&m, Some(OLD));
    assert_eq!(cfg.global.max_concurrent_sessions, 3);
    let v = validator();
    let text = render(Some(OLD), &m.edits("work"), Mode::Edit, &|c| v.check(c)).unwrap();
    assert!(
        text.contains("# my own notes") && text.contains("# keep"),
        "{text}"
    );
    assert!(text.contains("label = \"Work\""), "{text}");
}

// ---------------------------------------------------------------- start

#[test]
fn should_open_table() {
    let none = Fake { env: vec![] };
    let off = Fake {
        env: vec![("NEIL_NO_SETUP", "1")],
    };
    let cfg = Config::default();
    let st = Saved::default();
    assert!(should_open(&cfg, &st, true, &none));
    assert!(
        !should_open(&cfg, &st, false, &none),
        "a database with sessions"
    );
    assert!(!should_open(&cfg, &st, true, &off), "NEIL_NO_SETUP=1");
    let mut skipped = Saved::default();
    skipped.scope_skipped = true;
    assert!(!should_open(&cfg, &skipped, true, &none));
    let with = |t: &str| load_str(t).unwrap();
    for t in [
        "[profiles.default]\nrepos = [\"acme/*\"]\n",
        "[profiles.default]\ncloud_scope = [\"!acme/old\"]\n",
        "[[repos]]\nslug = \"acme/api\"\n",
    ] {
        assert!(!should_open(&with(t), &st, true, &none), "{t}");
    }
    // A profile without scope keys does not count.
    assert!(should_open(
        &with("[profiles.default]\nlabel = \"x\"\n"),
        &st,
        true,
        &none
    ));
}

fn boot(r: &mut Rig, empty: bool) {
    scope::boot_with(
        &mut r.t.core.app,
        Arc::new(Config::default()),
        Arc::new(move || empty),
    );
}

#[test]
fn boot_opens_the_wizard_before_the_plan_and_the_plan_follows() {
    let mut r = demo_rig("boot", 120, 40);
    boot(&mut r, true);
    r.t.msg(setup::wrap(setup::Msg::Boot));
    r.pump();
    // The wizard is on top alone; the plan (a first run on defaults) waits behind it.
    assert_eq!(r.layers(), vec![Layer::Scope]);
    r.press("s");
    r.pump();
    // 09-config-sync: config sync is offered once on top, then the plan.
    assert_eq!(
        r.layers(),
        vec![Layer::Setup, Layer::Sync],
        "the plan opens after"
    );
    r.press("s");
    assert_eq!(r.layers(), vec![Layer::Setup]);
    r.press("esc");
    assert!(r.layers().is_empty());
}

#[test]
fn boot_declines_and_the_plan_opens_alone() {
    let mut r = demo_rig("boot-no", 120, 40);
    boot(&mut r, false);
    r.t.msg(setup::wrap(setup::Msg::Boot));
    r.pump();
    assert_eq!(r.layers(), vec![Layer::Setup]);
}

#[test]
fn a_skipped_wizard_does_not_open_again() {
    let mut r = demo_rig("boot-skipped", 120, 40);
    r.open_loaded();
    r.press("s");
    boot(&mut r, true);
    r.pump();
    assert!(r.layers().is_empty());
}

#[test]
fn the_palette_action_opens_the_layer() {
    let mut r = demo_rig("action", 120, 40);
    r.t.msg(RootMsg::Layer(neil_tui::views::layers::Msg::Run(
        neil_ui::keymap::Action::OpenScopeSetup,
    )));
    assert_eq!(r.layers(), vec![Layer::Scope]);
}

// ---------------------------------------------------------------- snapshots

fn shot(name: &str, prep: impl Fn(&mut Rig)) {
    for (c, rows) in [(80, 24), (120, 40)] {
        let mut r = demo_rig(&format!("snap-{name}-{c}"), c, rows);
        r.open_loaded();
        prep(&mut r);
        r.t.snapshot("layers", &format!("scope_{name}_{c}x{rows}"));
    }
}

#[test]
fn snapshots_of_every_step() {
    shot("allow", |r| {
        r.press(" ").press("down").press(" ");
    });
    shot("deny", |r| {
        r.press("enter").press("down").press("down").press(" ");
        r.typed("/demo/old").press("enter");
    });
    shot("workdirs", |r| {
        r.press("enter").press("enter").press(" ");
    });
    shot("review", |r| {
        r.press(" ").typed("/demo/*").press("enter");
        r.press("enter").press("down").press(" ");
        r.press("enter").press(" ").press("enter");
    });
    shot("pattern_error", |r| {
        r.typed("/acme/").press("enter");
    });
    shot("write_error", |r| {
        r.press(" ");
        *r.fail.lock().unwrap() = Some("could not write ~/.config/neil/neil.toml".into());
        r.press("ctrl+s");
    });
}

#[test]
fn snapshot_while_loading() {
    for (c, rows) in [(80, 24), (120, 40)] {
        let mut r = demo_rig(&format!("snap-loading-{c}"), c, rows);
        r.open();
        assert!(r.deliver_one());
        r.t.snapshot("layers", &format!("scope_loading_{c}x{rows}"));
    }
}
