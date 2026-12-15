//! Plan 4.4: setup and the safe-mode banner on a fake machine (demo data only). Snapshots:
//! `tests/snapshots/layers/setup_*.snap`.

use neil_core::config::{GuardCeiling, ValidateCtx, validate};
use neil_core::onboard::{Answers, Detected, Probe, status::Page};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::{Layer, setup};
use neil_tui::{Msg as RootMsg, rt::RtMsg};
use neil_ui::handle::{ConfigStatus, SetupHooks};
use neil_ui::setup::{Screen, Validator};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Fake;

impl Probe for Fake {
    fn env(&self, k: &str) -> Option<String> {
        (k == "HOME").then(|| "/home/u".into())
    }
    fn is_file(&self, _: &Path) -> bool {
        false
    }
    fn is_dir(&self, p: &Path) -> bool {
        ["/home/u/src", "/home/u/src/api", "/home/u/work"]
            .iter()
            .any(|d| Path::new(d) == p)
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

const BROKEN: &str = "[global]\nmax_concurrent_sessions = 3\nbogus = 1\n\n[profiles.work]\nlabel = \"Work\"\nwork_dirs = [\"~/src\"]\n";

/// Three more problems of other files and keys: the list shows every one with its place.
fn more(file: &Path) -> Vec<neil_core::Located> {
    use neil_core::{ConfigError, Located};
    let at = |line, err| Located {
        file: Some(file.to_path_buf()),
        line: Some(line),
        col: Some(1),
        err,
    };
    vec![
        at(
            2,
            ConfigError::invalid("global.max_concurrent_sessions", "must be at least 1"),
        ),
        at(
            6,
            ConfigError::invalid("profiles.work.environment", "no environment named \"nope\""),
        ),
        at(
            7,
            ConfigError::invalid("profiles.work.work_dirs", "is not a folder"),
        ),
    ]
}

struct Rig {
    t: TestLoop<App>,
    queue: Arc<Mutex<Vec<setup::Msg>>>,
    file: PathBuf,
    status: Arc<Mutex<ConfigStatus>>,
    writes: Arc<Mutex<Vec<String>>>,
}

impl Rig {
    fn new(name: &str, cols: u16, rows: u16, text: Option<&str>, safe: bool) -> Self {
        let dir =
            std::env::temp_dir().join(format!("neil-tui-setup-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("neil.toml");
        if let Some(t) = text {
            std::fs::write(&file, t).unwrap();
        }
        let shown = PathBuf::from("/home/u/.config/neil/neil.toml");
        let problems = text
            .map(|t| {
                neil_ui::setup::snapshot(
                    Some((&shown, t)),
                    &[],
                    &validator(),
                    &Detected::fixture_all_found(),
                    &Default::default(),
                    &Fake,
                    Some(Path::new("/home/u")),
                )
                .problems
            })
            .unwrap_or_default();
        let mut problems = problems;
        if text.is_some() {
            problems.extend(more(&shown));
        }
        let status = Arc::new(Mutex::new(ConfigStatus {
            safe,
            defaults: text.is_none(),
            problems,
            ..Default::default()
        }));
        let writes = Arc::new(Mutex::new(Vec::new()));
        let hooks = hooks(&file, &shown, &status, &writes, &dir);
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
        let mut r = Rig {
            t: TestLoop::new(app, cols, rows),
            queue,
            file,
            status,
            writes,
        };
        r.t.msg(setup::wrap(setup::Msg::Boot));
        r.pump();
        r
    }

    /// Delivers what the jobs answered, until nothing is left.
    fn pump(&mut self) {
        loop {
            let ms: Vec<_> = std::mem::take(&mut *self.queue.lock().unwrap());
            if ms.is_empty() {
                return;
            }
            for m in ms {
                self.t.msg(setup::wrap(m));
            }
        }
    }

    fn press(&mut self, c: &str) -> &mut Self {
        self.t.press(c);
        self.pump();
        self
    }

    fn open(&mut self) {
        self.t.msg(RootMsg::Rt(RtMsg::OpenLayer(Layer::Setup)));
        self.pump();
    }

    fn ui(&self) -> &neil_ui::setup::SetupUi {
        self.t.core.app.lu.setup.ui().expect("setup loaded")
    }
}

fn hooks(
    file: &Path,
    shown: &Path,
    status: &Arc<Mutex<ConfigStatus>>,
    writes: &Arc<Mutex<Vec<String>>>,
    dir: &Path,
) -> SetupHooks {
    let (f, w) = (file.to_path_buf(), writes.clone());
    let (f2, st, sh) = (file.to_path_buf(), status.clone(), shown.to_path_buf());
    SetupHooks {
        status: Arc::new(move || st.lock().unwrap().clone()),
        detect: Arc::new(Detected::fixture_all_found),
        check: Arc::new(|f, t| Answers::default().check(f, t, &Fake)),
        validator: validator(),
        target: Some(shown.to_path_buf()),
        write_config: Arc::new(move |t| {
            w.lock().unwrap().push(t.to_string());
            neil_core::onboard::write::write(&f, t).map_err(|e| e.to_string())
        }),
        open_file: Arc::new(|_, _| Ok(())),
        check_config: Arc::new(|| Ok(())),
        test_notify: Arc::new(|| Ok(())),
        state_dir: Some(dir.to_path_buf()),
        no_setup: false,
        paths: vec![],
        complete: Arc::new(|_| vec![]),
        gh_repos: Arc::new(|| None),
        pick_folder: Arc::new(|| Err("none".into())),
        read_config: Arc::new(move || std::fs::read_to_string(&f2).ok().map(|t| (sh.clone(), t))),
        probe: Arc::new(Fake),
        home: Some(PathBuf::from("/home/u")),
        find_checkout: Arc::new(|_| None),
    }
}

#[test]
fn no_config_start_opens_setup_with_the_first_page() {
    let mut r = Rig::new("first", 120, 40, None, false);
    // Booting decided on its own: a first run on defaults opens the plan.
    assert_eq!(r.t.core.app.layers, vec![Layer::Setup]);
    assert_eq!(r.ui().screen, Screen::Plan);
    let s = r.t.render();
    assert!(s.contains("Neil is ready. Here is what it found."), "{s}");
    assert!(s.contains("Setup"), "{s}");
    // Enter starts the pages: the first open page, with its rail.
    r.press("enter");
    assert!(
        matches!(r.ui().screen, Screen::Page(_)),
        "{:?}",
        r.ui().screen
    );
    assert!(r.t.render().contains("Setup ·"), "{}", r.t.render());
    assert!(!r.file.exists());
}

#[test]
fn invalid_config_lists_every_error_and_the_banner_stays() {
    let mut r = Rig::new("broken", 120, 40, Some(BROKEN), true);
    // Safe mode never opens setup by itself; the banner is there from the first frame.
    assert!(r.t.core.app.layers.is_empty());
    let n = r.status.lock().unwrap().problems.len();
    assert!(n >= 4, "{n} problems");
    r.status.lock().unwrap().data_dir_note = Some("data_dir of the broken file is not used".into());
    r.status.lock().unwrap().local_note = Some("./neil.toml: ignored global.claude_bin".into());
    r.status.lock().unwrap().restart_needed = false;
    let st = r.status.lock().unwrap().clone();
    r.t.msg(setup::wrap(setup::Msg::Status(Box::new(st.clone()))));
    let banner = setup::banner(&r.t.core.app).expect("banner in safe mode");
    drop(banner);
    r.open();
    let s = r.t.render();
    assert!(s.contains("Safe mode"), "{s}");
    for p in &st.problems {
        let line = p.line.expect("a line");
        // file:line of every error, and its words
        let loc = format!("{}:{line}", p.file.as_ref().unwrap().display());
        let tail = loc.rsplit('/').next().unwrap();
        assert!(s.contains(tail), "missing {tail}:\n{s}");
    }
    for key in [
        "bogus",
        "must be at least 1",
        "no environment named",
        "is not a folder",
    ] {
        assert!(s.contains(key), "missing {key}:\n{s}");
    }
    assert!(s.contains("data_dir of the broken file"), "{s}");
    assert!(s.contains("ignored global.claude_bin"), "{s}");
    assert!(s.contains("can still be viewed"), "{s}");
    assert_eq!(r.ui().screen, Screen::Page(Page::Config));
}

#[test]
fn safe_mode_banner_follows_the_status() {
    let mut r = Rig::new("banner", 120, 40, Some(BROKEN), true);
    // Boot read the status: the banner is up before anything is opened.
    assert!(setup::banner(&r.t.core.app).is_some());
    let _ = r.status.lock().unwrap().clone();
    r.t.msg(setup::wrap(setup::Msg::Status(Box::default())));
    assert!(setup::banner(&r.t.core.app).is_none());
}

#[test]
fn summary_shows_the_file_text_before_the_write_and_writes_only_on_enter() {
    let mut r = Rig::new("write", 120, 60, None, false);
    r.press("enter"); // start setup (plan -> first page)
    // Walk to a page that saves something: the work folders.
    r.t.msg(setup::wrap(setup::Msg::Ev(
        neil_ui::setup::SetupEvent::GoTo(Page::WorkDirs),
    )));
    r.pump();
    r.press(" "); // tick the highlighted folder
    let pending = r.ui().preview(Page::WorkDirs);
    assert!(!pending.is_empty(), "a folder is chosen");
    let s = r.t.render();
    assert!(
        s.contains("nothing is written until you press Enter"),
        "{s}"
    );
    assert!(s.contains("[profiles."), "the file text is on screen:\n{s}");
    // Nothing was written, no file exists.
    assert!(r.writes.lock().unwrap().is_empty());
    assert!(!r.file.exists());
    // Enter confirms: exactly the text that was shown is written.
    r.press("enter");
    let w = r.writes.lock().unwrap().clone();
    assert_eq!(w.len(), 1);
    assert!(s.contains(w[0].lines().next().unwrap()));
    assert_eq!(std::fs::read_to_string(&r.file).unwrap(), w[0]);
    // The undo is live: `u` puts the file back (it did not exist).
    assert!(r.t.render().contains("u undoes it"), "{}", r.t.render());
    r.press("u");
    assert!(!r.file.exists(), "undone");
}

#[test]
fn esc_closes_and_a_box_takes_esc_first() {
    let mut r = Rig::new("esc", 120, 40, None, false);
    assert_eq!(r.t.core.app.layers, vec![Layer::Setup]);
    r.press("esc");
    assert!(r.t.core.app.layers.is_empty());
    assert!(!r.file.exists());
    // Reopen on the work folders page, open the box with `a`: Esc closes the box, not setup.
    setup::request(&mut r.t.core.app, Page::WorkDirs);
    r.open();
    assert!(matches!(r.ui().screen, Screen::Page(Page::WorkDirs)));
    r.press("a");
    assert!(r.ui().field.is_some());
    r.t.type_text("/home/u/work");
    assert_eq!(r.ui().field.as_ref().unwrap().text, "/home/u/work");
    r.press("esc");
    assert!(r.ui().field.is_none());
    assert_eq!(r.t.core.app.layers, vec![Layer::Setup]);
}

#[test]
fn legacy_terminals_drive_setup() {
    let mut r = Rig::new("legacy", 120, 40, None, false);
    r.t.proto = neil_tui::rt::input::Proto::Legacy;
    r.press("enter").press("shift+tab").press("down");
    assert!(matches!(r.ui().screen, Screen::Page(_)));
}

#[test]
fn snapshots_at_three_sizes() {
    for (c, rows) in [(80, 24), (120, 40), (200, 60)] {
        let r = Rig::new(&format!("snap{c}"), c, rows, None, false);
        r.t.snapshot("layers", &format!("setup_{c}x{rows}"));
        let mut b = Rig::new(&format!("snapb{c}"), c, rows, Some(BROKEN), true);
        b.open();
        b.t.snapshot("layers", &format!("setup_safe_{c}x{rows}"));
    }
}

// ---------------------------------------------------------------- mouse (H7)

fn cell(r: &Rig, needle: &str, only_row: Option<usize>) -> (u16, u16) {
    for (y, l) in r.t.render().lines().enumerate() {
        if only_row.is_some_and(|o| o != y) {
            continue;
        }
        if let Some(b) = l.find(needle) {
            return (l[..b].chars().count() as u16, y as u16);
        }
    }
    panic!("{needle:?} not on screen:\n{}", r.t.render());
}

fn click(r: &mut Rig, needle: &str, only_row: Option<usize>) {
    let (x, y) = cell(r, needle, only_row);
    r.t.click(x + 1, y);
    r.pump();
}

#[test]
fn a_hint_click_is_its_key() {
    let mut a = Rig::new("hint-click", 120, 40, None, false);
    assert_eq!(a.ui().screen, Screen::Plan);
    click(&mut a, "Enter start setup", None);
    let mut b = Rig::new("hint-key", 120, 40, None, false);
    b.press("enter");
    assert!(matches!(a.ui().screen, Screen::Page(_)));
    assert_eq!(a.ui().screen, b.ui().screen);
}

#[test]
fn a_rail_click_opens_the_page() {
    let mut r = Rig::new("rail", 200, 40, None, false);
    r.press("enter");
    let rail = neil_ui::setup::rail(r.ui());
    let target = rail.iter().find(|i| !i.current).expect("another page");
    click(&mut r, &target.title, Some(2));
    assert_eq!(r.ui().screen, Screen::Page(target.page));
}

#[test]
fn a_row_click_is_space_and_writes_nothing() {
    let mut a = Rig::new("row-click", 120, 60, None, false);
    a.press("enter");
    a.t.msg(setup::wrap(setup::Msg::Ev(
        neil_ui::setup::SetupEvent::GoTo(Page::WorkDirs),
    )));
    a.pump();
    let mut b = Rig::new("row-key", 120, 60, None, false);
    b.press("enter");
    b.t.msg(setup::wrap(setup::Msg::Ev(
        neil_ui::setup::SetupEvent::GoTo(Page::WorkDirs),
    )));
    b.pump();
    click(&mut a, "[ ] ", None);
    b.press(" ");
    assert!(!a.ui().preview(Page::WorkDirs).is_empty());
    assert_eq!(
        a.ui().preview(Page::WorkDirs),
        b.ui().preview(Page::WorkDirs)
    );
    assert!(a.writes.lock().unwrap().is_empty());
    // the write button is a click on its key, as Enter is
    let btn = neil_ui::setup::page_view(a.ui()).unwrap().buttons;
    let primary = btn.iter().find(|b| b.primary).expect("primary button");
    click(&mut a, &primary.hint().label, None);
    assert_eq!(a.writes.lock().unwrap().len(), 1);
}

#[test]
fn the_wheel_scrolls_and_the_border_is_inert() {
    let mut r = Rig::new("wheel", 80, 24, Some(BROKEN), true);
    r.open();
    let before = r.t.render();
    r.t.wheel(10, 8, 2);
    let after = r.t.render();
    assert_ne!(before, after, "the page scrolled");
    r.t.wheel(10, 8, -2);
    assert_eq!(r.t.render(), before);
    // the frame belongs to the layer and does nothing
    let screen = r.ui().screen;
    r.t.click(0, 0).click(79, 23);
    assert_eq!(r.ui().screen, screen);
    assert_eq!(r.t.core.app.layers, vec![Layer::Setup]);
}
