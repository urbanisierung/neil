//! Which layer set a key (`Loaded::origins`) and the effective merge order.
//! Own test binary: the project layer is `./neil.toml`, so cases chdir into a temp dir and
//! run one after another in a single test.
use neil_core::config::{Layer, classify_paths, default_paths_from, load_outcome_with};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

struct Rig {
    _dir: tempfile::TempDir,
    root: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(root.join("home/.config/neil")).unwrap();
        std::fs::create_dir_all(root.join("proj")).unwrap();
        Rig { _dir: dir, root }
    }
    fn user(&self) -> PathBuf {
        self.root.join("home/.config/neil/neil.toml")
    }
    fn write(&self, p: &Path, s: &str) {
        std::fs::write(p, s).unwrap();
    }
    fn project(&self, s: &str) {
        self.write(&self.root.join("proj/neil.toml"), s);
    }
    fn load(
        &self,
        explicit: Option<&Path>,
        neil_config: Option<&Path>,
    ) -> neil_core::config::Loaded {
        std::env::set_current_dir(self.root.join("proj")).unwrap();
        let home = self.root.join("home");
        let nc = neil_config.map(|p| p.as_os_str().to_owned());
        let env = move |k: &str| -> Option<OsString> {
            match k {
                "HOME" => Some(home.as_os_str().to_owned()),
                "NEIL_CONFIG" => nc.clone(),
                _ => None,
            }
        };
        let paths = default_paths_from(explicit, &env);
        load_outcome_with(&paths, &env).unwrap()
    }
}

const REPO_U: &str = "[[repos]]\nslug = \"a/b\"\npolicy = \"none\"\n";

fn run_all() {
    // No files at all: everything is default.
    let r = Rig::new();
    let l = r.load(None, None);
    assert_eq!(l.origins.of("notify.sound").layer, Layer::Default);
    assert_eq!(l.origins.of("repos:a/b").path, None);

    // User only.
    r.write(&r.user(), REPO_U);
    let l = r.load(None, None);
    let o = l.origins.of("repos:a/b");
    assert_eq!(o.layer, Layer::User);
    assert_eq!(o.path.as_deref(), Some(r.user().as_path()));
    assert_eq!(o.describe(), format!("user ({})", r.user().display()));
    assert_eq!(l.origins.of("repos:other").layer, Layer::Default);

    // Project sets a queue (allowed): project. A project [[repos]] is ignored: still user.
    r.project(
        "[[queue]]\nname = \"p\"\nfilter = \"true\"\n[[repos]]\nslug = \"a/b\"\npolicy = \"none\"\n[[repos]]\nslug = \"x/y\"\npolicy = \"none\"\n",
    );
    let l = r.load(None, None);
    assert_eq!(l.origins.of("queue:p").layer, Layer::Project);
    assert_eq!(l.origins.of("repos:a/b").layer, Layer::User);
    assert_eq!(l.origins.of("repos:x/y").layer, Layer::Default);
    std::fs::remove_file(r.root.join("proj/neil.toml")).unwrap();

    // Scalar keys; a project value is skipped unless allowed (thresholds and data_dir are not).
    r.write(
        &r.user(),
        "[thresholds]\npoll_secs = 7\n[global]\ndata_dir = \"/x\"\n",
    );
    r.project("[thresholds]\npoll_secs = 3\n[global]\ndata_dir = \"/evil\"\n");
    let l = r.load(None, None);
    assert_eq!(l.origins.of("thresholds.poll_secs").layer, Layer::User);
    assert_eq!(l.origins.of("global.data_dir").layer, Layer::User);
    std::fs::remove_file(r.root.join("proj/neil.toml")).unwrap();

    // System + user define one slug: user wins. (/etc may not exist in the test box, so
    // check the classifier for the system path and the item rule through env + user.)
    let env = |_: &str| None;
    let paths = vec![
        PathBuf::from("/etc/neil/neil.toml"),
        PathBuf::from("neil.toml"),
    ];
    assert_eq!(
        classify_paths(&paths, &env),
        vec![Layer::System, Layer::Project]
    );

    // State lists are replaced as a whole by the later layer that defines any.
    let sys_like = r.root.join("env.toml");
    r.write(
        &r.user(),
        "[[state]]\nname = \"s1\"\nlight = \"green\"\nenter = \"true\"\n[[state]]\nname = \"s2\"\nlight = \"green\"\nenter = \"true\"\n",
    );
    r.write(
        &sys_like,
        "[[state]]\nname = \"s2\"\nlight = \"green\"\nenter = \"true\"\n",
    );
    let l = r.load(None, Some(&sys_like));
    assert_eq!(l.origins.of("state:s2").layer, Layer::Env);
    assert_eq!(l.origins.of("state:s1").layer, Layer::Default);

    // --config wins over NEIL_CONFIG and user.
    let ex = r.root.join("explicit.toml");
    r.write(&ex, "[notify]\nsound = true\n");
    r.write(&sys_like, "[notify]\nsound = false\n");
    let l = r.load(Some(&ex), Some(&sys_like));
    let o = l.origins.of("notify.sound");
    assert_eq!(o.layer, Layer::Explicit);
    assert_eq!(o.layer.label(), "--config");
    assert_eq!(o.path.as_deref(), Some(ex.as_path()));
    let l = r.load(None, Some(&sys_like));
    assert_eq!(l.origins.of("notify.sound").layer, Layer::Env);

    // Merge order: surfaces AND, so a later layer can only turn one off.
    r.write(&r.user(), "[surface.web]\nenabled = true\n");
    r.project("[surface.web]\nenabled = false\n");
    let l = r.load(None, None);
    // `surface` is not in CWD_ALLOWED, so the project file cannot narrow it ...
    assert!(l.cfg.surface.web.enabled);
    assert!(l.ignored.iter().any(|k| k.starts_with("surface")));
    // ... but an env/explicit layer can.
    r.write(&ex, "[surface.web]\nenabled = false\n");
    let l = r.load(Some(&ex), None);
    assert!(!l.cfg.surface.web.enabled);
    // And a later `true` cannot undo an earlier `false`.
    r.write(&r.user(), "[surface.web]\nenabled = false\n");
    r.write(&ex, "[surface.web]\nenabled = true\n");
    let l = r.load(Some(&ex), None);
    assert!(!l.cfg.surface.web.enabled);
}

#[test]
fn origins_and_merge_order() {
    run_all();
}
