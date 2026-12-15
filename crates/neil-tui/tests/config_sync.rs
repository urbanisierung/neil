//! 09-config-sync: the Config sync layer over a real git folder and a local bare repository
//! (demo data only: `acme/widgets`). Snapshots: `tests/snapshots/layers/sync_*.snap`.

use neil_core::config_sync::{self as cs, Problem, Status};
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::views::layers::sync::{self, Ops, Stage};
use neil_tui::views::layers::{Layer, Msg as LayerMsg};
use neil_tui::{Msg as RootMsg, rt::RtMsg};
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Rig {
    t: TestLoop<App>,
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    bare: PathBuf,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = cs::git::git(dir, args);
    assert!(o.ok, "git {args:?}: {}", o.err);
    o.out
}

fn rig(cols: u16, rows: u16) -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let bare = tmp.path().join("widgets.git");
    std::fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare", "-b", "main"]);
    let dir = tmp.path().join("config");
    std::fs::create_dir_all(dir.join("prompts")).unwrap();
    std::fs::write(dir.join("neil.toml"), "default_profile = \"acme\"\n").unwrap();
    std::fs::write(dir.join("prompts/review.md"), "Review acme/widgets\n").unwrap();
    std::fs::write(dir.join("secrets.toml"), "token = \"demo\"\n").unwrap();
    let mut app = App::with_fleet(Fleet::demo(3));
    let b = bare.to_string_lossy().to_string();
    app.lu.sync.ops = Ops {
        dir: Some(dir.clone()),
        repos: Arc::new(|| Ok(vec!["acme/widgets".into(), "acme/neil-config".into()])),
        create: Arc::new(move |_| Ok(b.clone())),
        live: Arc::new(Status::default),
        ..Ops::default()
    };
    Rig {
        t: TestLoop::new(app, cols, rows),
        _tmp: tmp,
        dir,
        bare,
    }
}

impl Rig {
    fn open(&mut self) -> &mut TestLoop<App> {
        self.t.msg(RootMsg::Rt(RtMsg::OpenLayer(Layer::Sync)));
        &mut self.t
    }
    fn st(&self) -> &sync::State {
        &self.t.core.app.lu.sync
    }
    fn remote_files(&self) -> String {
        git(&self.bare, &["ls-tree", "-r", "--name-only", "main"])
    }
}

#[test]
fn opens_from_settings_palette_action() {
    let mut r = rig(120, 40);
    r.t.msg(RootMsg::Layer(LayerMsg::Run(
        neil_ui::keymap::Action::OpenConfigSync,
    )));
    assert_eq!(r.t.core.app.layers, vec![Layer::Sync]);
    assert!(r.st().read);
    assert!(!r.st().status.on);
    assert!(r.t.render().contains("Choose a repository"));
    r.t.press("q");
    assert!(r.t.core.app.layers.is_empty());
}

#[test]
fn link_a_typed_repository() {
    let mut r = rig(120, 40);
    r.open().press("c");
    assert_eq!(r.st().stage, Stage::Pick);
    assert!(r.t.render().contains("acme/neil-config"));
    let path = r.bare.to_string_lossy().to_string();
    r.t.type_text(&path).press("enter");
    assert_eq!(r.st().stage, Stage::Home);
    assert!(r.st().status.on, "{:?}", r.st().msg);
    assert_eq!(r.st().msg.as_ref().unwrap().0, "Synced.");
    assert_eq!(
        r.remote_files(),
        ".gitignore\nneil.toml\nprompts/review.md\n",
        "no secrets"
    );
    let screen = r.t.render();
    assert!(screen.contains("Sync now") && screen.contains("Turn sync off"));
    // Off: the repository stays.
    r.t.press("x");
    assert!(!r.st().status.on);
    assert!(cs::engine::is_repo(&r.dir));
}

#[test]
fn pick_from_the_list_with_arrows() {
    let mut r = rig(120, 40);
    r.open().press("c").type_text("neil").press("down");
    assert_eq!(r.st().pick, Some(0));
    assert_eq!(sync::matches(r.st()), vec!["acme/neil-config".to_string()]);
    // Typing again goes back to the text.
    r.t.type_text("x");
    assert_eq!(r.st().pick, None);
    assert_eq!(r.st().input.text, "neilx");
    r.t.press("esc");
    assert_eq!(r.st().stage, Stage::Home);
}

#[test]
fn create_needs_an_explicit_yes() {
    let mut r = rig(120, 40);
    r.open().press("n");
    assert_eq!(r.st().stage, Stage::Create);
    assert_eq!(r.st().input.text, cs::DEFAULT_REPO);
    r.t.type_text(" x").press("enter");
    assert_eq!(r.st().stage, Stage::Create, "a bad name stays");
    assert!(r.st().msg.as_ref().unwrap().1);
    r.t.press("backspace").press("backspace").press("enter");
    assert_eq!(r.st().stage, Stage::Confirm);
    r.t.press("n");
    assert_eq!(r.st().stage, Stage::Create);
    assert!(!r.st().status.on);
    r.t.press("enter").press("y");
    assert!(r.st().status.on, "{:?}", r.st().msg);
    assert!(r.remote_files().contains("neil.toml"));
}

#[test]
fn conflict_shows_and_resolves() {
    let mut r = rig(120, 40);
    let url = r.bare.to_string_lossy().to_string();
    assert_eq!(cs::engine::enable(&r.dir, &url, 1).problem, None);
    // Another machine changes the same file.
    let other = r._tmp.path().join("other");
    assert_eq!(cs::engine::enable(&other, &url, 2).problem, None);
    std::fs::write(other.join("neil.toml"), "default_profile = \"other\"\n").unwrap();
    assert_eq!(cs::engine::sync(&other, 3).problem, None);
    std::fs::write(r.dir.join("neil.toml"), "default_profile = \"mine\"\n").unwrap();
    assert!(matches!(
        cs::engine::sync(&r.dir, 4).problem,
        Some(Problem::Conflict(_))
    ));
    r.open();
    let screen = r.t.render();
    assert!(screen.contains("Paused"), "{screen}");
    assert!(screen.contains("Keep mine"));
    r.t.press("m");
    assert_eq!(r.st().status.problem, None, "{:?}", r.st().msg);
    assert_eq!(
        git(&r.bare, &["show", "main:neil.toml"]),
        "default_profile = \"mine\"\n"
    );
}

#[test]
fn onboarding_offers_skip() {
    let mut r = rig(120, 40);
    r.t.msg(sync::wrap(sync::Msg::Offer(true)));
    assert_eq!(r.t.core.app.layers, vec![Layer::Sync]);
    assert!(r.t.render().contains("Skip for now"));
    let state = r._tmp.path().join("state");
    r.t.core.app.lu.sync.state_dir = Some(state.clone());
    r.t.press("s");
    assert!(r.t.core.app.layers.is_empty());
    assert!(
        neil_core::onboard::State::load(&state).sync_offered,
        "offered once"
    );
    r.t.msg(sync::wrap(sync::Msg::Offer(false)));
    assert!(r.t.core.app.layers.is_empty());
}

#[test]
fn line_chip_shows_the_worker_status() {
    let mut r = rig(120, 40);
    let dir = r.dir.clone();
    r.t.core.app.lu.sync.ops.live = Arc::new(move || Status {
        dir: Some(dir.clone()),
        on: true,
        problem: Some(Problem::Conflict(vec!["neil.toml".into()])),
        ..Status::default()
    });
    r.t.msg(sync::wrap(sync::Msg::Changed));
    let top = r.t.render().lines().next().unwrap_or_default().to_string();
    assert!(top.contains("⇅ sync paused"), "{top}");
}

#[test]
fn line_has_no_chip_when_off() {
    let r = rig(120, 40);
    assert!(!r.t.render().contains('⇅'));
}

// ---------------------------------------------------------------- snapshots

fn fixed(on: bool, problem: Option<Problem>) -> Status {
    Status {
        dir: Some("/demo/.config/neil".into()),
        on,
        remote: on.then(|| "https://github.com/acme/neil-config.git".into()),
        last_ok: None,
        problem,
        ..Status::default()
    }
}

fn shot(name: &str, prep: impl Fn(&mut Rig)) {
    for (c, rows) in [(80, 24), (120, 40)] {
        let mut r = rig(c, rows);
        r.open();
        prep(&mut r);
        r.t.snapshot("layers", &format!("sync_{name}_{c}x{rows}"));
    }
}

#[test]
fn snapshots() {
    shot("off", |r| {
        r.t.msg(sync::wrap(sync::Msg::Status(Box::new(fixed(false, None)))));
    });
    shot("on", |r| {
        r.t.msg(sync::wrap(sync::Msg::Status(Box::new(fixed(true, None)))));
    });
    shot("conflict", |r| {
        r.t.msg(sync::wrap(sync::Msg::Status(Box::new(fixed(
            true,
            Some(Problem::Conflict(vec!["neil.toml".into()])),
        )))));
    });
    shot("pick", |r| {
        r.t.msg(sync::wrap(sync::Msg::Status(Box::new(fixed(false, None)))));
        r.t.press("c").type_text("acme");
    });
    shot("confirm", |r| {
        r.t.msg(sync::wrap(sync::Msg::Status(Box::new(fixed(false, None)))));
        r.t.press("n").press("enter");
    });
}
