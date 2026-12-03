use neil_core::config::Config;
use neil_core::onboard::{
    Availability, BuildFeatures, Claude, Detected, Gh, Limits, Login, Probe, detect, detect_claude,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const HOME: &str = "/home/u";
const GIT: &str = "/usr/bin/git";

#[derive(Default)]
struct FakeProbe {
    files: HashSet<PathBuf>,
    dirs: HashMap<PathBuf, Vec<String>>,
    path_bins: HashMap<String, PathBuf>,
    cmds: HashMap<String, (i32, String)>,
    env: HashMap<String, String>,
    delay: Duration,
}

impl FakeProbe {
    fn file(&mut self, p: &str) -> &mut Self {
        self.files.insert(p.into());
        self
    }
    fn dir(&mut self, p: &str, names: &[&str]) -> &mut Self {
        self.dirs
            .insert(p.into(), names.iter().map(|s| s.to_string()).collect());
        self
    }
    fn bin(&mut self, name: &str, at: &str) -> &mut Self {
        self.path_bins.insert(name.into(), at.into());
        self.files.insert(at.into());
        self
    }
    fn cmd(&mut self, line: &str, code: i32, out: &str) -> &mut Self {
        self.cmds.insert(line.into(), (code, out.into()));
        self
    }
    /// `n` repos directly under `root`, each with a `.git` dir.
    fn repos(&mut self, root: &str, n: usize) -> &mut Self {
        let names: Vec<String> = (0..n).map(|i| format!("r{i}")).collect();
        for nm in &names {
            self.dirs
                .insert(format!("{root}/{nm}").into(), vec![".git".into()]);
            self.dirs.insert(format!("{root}/{nm}/.git").into(), vec![]);
        }
        self.dirs.insert(root.into(), names);
        self
    }
}

impl Probe for FakeProbe {
    fn env(&self, k: &str) -> Option<String> {
        self.env.get(k).cloned()
    }
    fn is_file(&self, p: &Path) -> bool {
        self.files.contains(p)
    }
    fn is_dir(&self, p: &Path) -> bool {
        self.dirs.contains_key(p)
    }
    fn read_dir_names(&self, p: &Path, max: usize) -> Vec<String> {
        self.dirs
            .get(p)
            .map(|v| v.iter().take(max).cloned().collect())
            .unwrap_or_default()
    }
    fn which(&self, name: &str) -> Option<PathBuf> {
        self.path_bins.get(name).cloned()
    }
    fn run(&self, bin: &Path, args: &[&str], timeout: Duration) -> Option<(i32, String)> {
        if self.delay > timeout {
            std::thread::sleep(timeout);
            return None;
        }
        std::thread::sleep(self.delay);
        let line = format!("{} {}", bin.display(), args.join(" "));
        self.cmds.get(line.trim()).cloned()
    }
    /// A command run with a `CLAUDE_CONFIG_DIR` is looked up as `CLAUDE_CONFIG_DIR=<d> <line>`
    /// first; a run with a whole environment must not see `ANTHROPIC_API_KEY`.
    fn run_with(
        &self,
        bin: &Path,
        args: &[&str],
        env: Option<&[(String, String)]>,
        _cwd: Option<&Path>,
        timeout: Duration,
    ) -> Option<(i32, String)> {
        if let Some(env) = env {
            assert!(
                env.iter().all(|(k, _)| k != "ANTHROPIC_API_KEY"),
                "a probe gets the session's environment, not Neil's: {env:?}"
            );
            if let Some((_, d)) = env.iter().find(|(k, _)| k == "CLAUDE_CONFIG_DIR") {
                let line = format!("CLAUDE_CONFIG_DIR={d} {} {}", bin.display(), args.join(" "));
                if let Some(hit) = self.cmds.get(line.trim()) {
                    return Some(hit.clone());
                }
            }
        }
        self.run(bin, args, timeout)
    }
}

fn limits() -> Limits {
    Limits::default()
}

fn run(p: &FakeProbe) -> Detected {
    detect(
        p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/tmp/x"),
        limits(),
    )
}

fn claude_probe() -> FakeProbe {
    let mut p = FakeProbe::default();
    p.bin("claude", "/usr/local/bin/claude").cmd(
        "/usr/local/bin/claude --version",
        0,
        "2.4.1 (Claude Code)\n",
    );
    p
}

#[test]
fn claude_on_path() {
    let p = claude_probe();
    let c = detect_claude(&p, "claude", Path::new(HOME), &limits());
    assert_eq!(
        c,
        Claude::Found {
            path: "/usr/local/bin/claude".into(),
            version: Some("2.4.1".into()),
            on_path: true
        }
    );
}

#[test]
fn claude_in_known_place() {
    let mut p = FakeProbe::default();
    p.file("/home/u/.claude/local/claude").cmd(
        "/home/u/.claude/local/claude --version",
        0,
        "2.4.1\n",
    );
    match detect_claude(&p, "claude", Path::new(HOME), &limits()) {
        Claude::Found {
            path,
            on_path,
            version,
        } => {
            assert_eq!(path, PathBuf::from("/home/u/.claude/local/claude"));
            assert!(!on_path);
            assert_eq!(version.as_deref(), Some("2.4.1"));
        }
        other => panic!("{other:?}"),
    }
}

/// Detection searches exactly the folders spawning does (`local::fallback_bin_dirs`).
#[test]
fn claude_and_opencode_in_the_shared_fallback_folders() {
    let home = Path::new(HOME);
    let mut p = FakeProbe::default();
    p.dir("/home/u/.nvm/versions/node", &["v22.1.0"])
        .file("/home/u/.nvm/versions/node/v22.1.0/bin/claude")
        .file("/home/u/.volta/bin/opencode");
    match detect_claude(&p, "claude", home, &limits()) {
        Claude::Found { path, on_path, .. } => {
            assert_eq!(
                path,
                PathBuf::from("/home/u/.nvm/versions/node/v22.1.0/bin/claude")
            );
            assert!(!on_path);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        run(&p).opencode,
        Some(PathBuf::from("/home/u/.volta/bin/opencode"))
    );
    let want: Vec<PathBuf> =
        neil_core::local::fallback_bin_dirs(Some(home), &|_| None, &|_| vec![])
            .into_iter()
            .map(|d| d.join("claude"))
            .collect();
    match detect_claude(&FakeProbe::default(), "claude", home, &limits()) {
        Claude::Missing { searched, .. } => assert_eq!(searched, want),
        other => panic!("{other:?}"),
    }
}

#[test]
fn claude_missing_lists_searched() {
    let p = FakeProbe::default();
    match detect_claude(&p, "claude", Path::new(HOME), &limits()) {
        Claude::Missing {
            searched,
            did_you_mean,
        } => {
            assert!(searched.len() >= 4, "{searched:?}");
            assert!(did_you_mean.is_none());
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn claude_configured_wins() {
    let mut p = claude_probe();
    p.file("/opt/x/claude-code")
        .cmd("/opt/x/claude-code --version", 0, "9.9.9");
    match detect_claude(&p, "/opt/x/claude-code", Path::new(HOME), &limits()) {
        Claude::Found { path, on_path, .. } => {
            assert_eq!(path, PathBuf::from("/opt/x/claude-code"));
            assert!(!on_path);
        }
        other => panic!("{other:?}"),
    }
    let mut p = FakeProbe::default();
    p.dir("/opt/x", &["claude-code"]).file("/opt/x/claude-code");
    match detect_claude(&p, "/opt/x/claude-cdoe", Path::new(HOME), &limits()) {
        Claude::Missing { did_you_mean, .. } => {
            assert_eq!(did_you_mean, Some(PathBuf::from("/opt/x/claude-code")));
        }
        other => panic!("{other:?}"),
    }
    // Too far away: no suggestion.
    let mut p = FakeProbe::default();
    p.dir("/opt/x", &["totally-different"]);
    match detect_claude(&p, "/opt/x/claude-code", Path::new(HOME), &limits()) {
        Claude::Missing { did_you_mean, .. } => assert!(did_you_mean.is_none()),
        other => panic!("{other:?}"),
    }
}

#[test]
fn login_states() {
    let mut p = FakeProbe::default();
    p.file("/home/u/.claude/.credentials.json");
    assert_eq!(run(&p).login, Login::Present);
    assert_eq!(run(&FakeProbe::default()).login, Login::Unknown);
    // Neil's own CLAUDE_CONFIG_DIR never reaches a session (only a profile's does), so
    // the login a session would use is the one in ~/.claude.
    let mut p = FakeProbe::default();
    p.file("/cfg/.credentials.json");
    p.env.insert("CLAUDE_CONFIG_DIR".into(), "/cfg".into());
    assert_eq!(run(&p).login, Login::Unknown);
}

const AUTH: &str = "/usr/local/bin/claude auth status --json";

/// macOS keeps the login in the Keychain (no `.credentials.json`): `claude auth status`
/// decides. Exit 0 + `loggedIn: true` is signed in; `loggedIn: false` (exit 1) is not.
#[test]
fn login_from_claude_auth_status() {
    let mut p = claude_probe();
    p.cmd(
        AUTH,
        0,
        r#"{"loggedIn": true, "authMethod": "claude.ai", "configDirectory": "/home/u/.claude"}"#,
    );
    assert_eq!(run(&p).login, Login::Present);
    let mut p = claude_probe();
    p.cmd(AUTH, 1, r#"{"loggedIn": false}"#);
    assert_eq!(run(&p).login, Login::Absent);
    // A stale login file does not override Claude's own answer.
    p.file("/home/u/.claude/.credentials.json");
    assert_eq!(run(&p).login, Login::Absent);
    // No usable answer (an old claude without `auth status`, a timeout): the file decides.
    let mut p = claude_probe();
    p.cmd(AUTH, 1, "error: unknown option '--json'");
    assert_eq!(run(&p).login, Login::Unknown);
    p.file("/home/u/.claude/.credentials.json");
    assert_eq!(run(&p).login, Login::Present);
}

/// A login in the Keychain leaves no credentials file; `.claude.json` marks a used folder.
#[test]
fn extra_logins_without_a_credentials_file() {
    let mut p = FakeProbe::default();
    p.dir(HOME, &[".claude-mac", ".claude-empty"])
        .file("/home/u/.claude-mac/.claude.json");
    assert_eq!(run(&p).extra_logins, vec!["mac".to_string()]);
}

#[test]
fn extra_logins() {
    let mut p = FakeProbe::default();
    p.dir(
        HOME,
        &[".claude", ".claude-work", ".claude-empty", ".bashrc"],
    )
    .file("/home/u/.claude-work/.credentials.json");
    assert_eq!(run(&p).extra_logins, vec!["work".to_string()]);
}

#[test]
fn work_dirs_ranked() {
    let mut p = FakeProbe::default();
    p.dir(HOME, &["src", "Developer", ".hidden"]);
    p.repos("/home/u/src", 14).repos("/home/u/Developer", 2);
    let d = run(&p);
    let paths: Vec<_> = d.work_dirs.iter().map(|h| h.path.clone()).collect();
    assert_eq!(
        paths,
        vec![
            PathBuf::from("/home/u/src"),
            PathBuf::from("/home/u/Developer")
        ]
    );
    assert_eq!(d.work_dirs[0].repos, 14);
    assert_eq!(d.work_dirs[1].repos, 2);
}

#[test]
fn work_dirs_never_home_or_hidden_and_cwd_parent_included() {
    let mut p = FakeProbe::default();
    p.dir(HOME, &[".code"]);
    p.dir("/home/u/.code", &[]);
    // cwd inside a repo whose parent is /srv/work.
    p.dir("/srv/work/app/sub", &[])
        .dir("/srv/work/app", &[".git", "sub"]);
    p.dir("/srv/work/app/.git", &[]);
    p.dir("/srv/work", &["app"]);
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/srv/work/app/sub"),
        limits(),
    );
    let paths: Vec<_> = d.work_dirs.iter().map(|h| h.path.clone()).collect();
    assert_eq!(paths, vec![PathBuf::from("/srv/work")]);
    // A repo directly under home: its parent is home, which is never returned.
    let mut p = FakeProbe::default();
    p.dir("/home/u/app", &[".git"]).dir("/home/u/app/.git", &[]);
    p.dir(HOME, &["app"]);
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/home/u/app"),
        limits(),
    );
    assert!(d.work_dirs.is_empty(), "{:?}", d.work_dirs);
}

#[test]
fn repos_from_remotes() {
    let mut p = FakeProbe::default();
    p.bin("git", GIT);
    p.dir(HOME, &["src"]);
    p.repos("/home/u/src", 6);
    p.cmd(
        &format!("{GIT} -C /home/u/src/r0 remote get-url origin"),
        0,
        "git@github.com:acme/api.git\n",
    )
    .cmd(
        &format!("{GIT} -C /home/u/src/r1 remote get-url origin"),
        0,
        "https://github.com/acme/web\n",
    )
    .cmd(
        &format!("{GIT} -C /home/u/src/r2 remote get-url origin"),
        0,
        "https://gitlab.com/acme/nope.git\n",
    )
    .cmd(
        &format!("{GIT} -C /home/u/src/r3 remote get-url origin"),
        0,
        "https://github.com/acme/api.git\n",
    )
    .cmd(
        &format!("{GIT} -C /home/u/src/r4 remote get-url origin"),
        0,
        "ssh://git@github.com/acme/cli.git\n",
    )
    .cmd(
        &format!("{GIT} -C /home/u/src/r5 remote get-url origin"),
        1,
        "",
    );
    let d = run(&p);
    let mut got: Vec<String> = d.repos.iter().map(|r| r.to_string()).collect();
    got.sort();
    assert_eq!(got, vec!["acme/api", "acme/cli", "acme/web"]);
    assert_eq!(d.git, Some(PathBuf::from(GIT)));

    let mut l = limits();
    l.max_repos = 2;
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/tmp/x"),
        l,
    );
    assert_eq!(d.repos.len(), 2);
}

#[test]
fn gh_states() {
    assert_eq!(run(&FakeProbe::default()).gh, Gh::Missing);
    let mut p = FakeProbe::default();
    p.bin("gh", "/usr/bin/gh")
        .cmd("/usr/bin/gh auth status", 1, "");
    assert_eq!(run(&p).gh, Gh::NotLoggedIn);
    p.cmd("/usr/bin/gh auth status", 0, "");
    assert_eq!(run(&p).gh, Gh::Ready);
    // No answer in time: unknown, not an error.
    let mut p = FakeProbe::default();
    p.bin("gh", "/usr/bin/gh");
    assert_eq!(run(&p).gh, Gh::Unknown);
}

#[test]
fn budget() {
    let mut p = claude_probe();
    p.bin("gh", "/usr/bin/gh")
        .cmd("/usr/bin/gh auth status", 0, "");
    p.delay = Duration::from_millis(400);
    let l = Limits {
        per_probe: Duration::from_millis(20),
        total: Duration::from_millis(100),
        ..Limits::default()
    };
    let t = Instant::now();
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/tmp/x"),
        l,
    );
    assert!(
        t.elapsed() < Duration::from_millis(300),
        "{:?}",
        t.elapsed()
    );
    assert_eq!(d.gh, Gh::Unknown);
    match d.claude {
        Claude::Found { version, .. } => assert_eq!(version, None),
        other => panic!("{other:?}"),
    }
}

#[test]
fn default_budget_fits_network_and_cold_start() {
    // `gh auth status` goes over the network and a cold `claude --version` (node start-up)
    // often takes more than a second: 500 ms / 1.5 s reported them as "unknown".
    let l = Limits::default();
    assert!(l.per_probe >= Duration::from_secs(3), "{:?}", l.per_probe);
    assert!(l.total >= Duration::from_secs(6), "{:?}", l.total);
    assert!(l.total >= l.per_probe * 2);
}

#[test]
fn read_only() {
    // The trait has no write methods: this impl lists every method it can have. Adding a
    // write method to `Probe` without a default would break this compile.
    struct Ro;
    impl Probe for Ro {
        fn env(&self, _: &str) -> Option<String> {
            None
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
    let d = detect(
        &Ro,
        &Config::default(),
        Path::new(HOME),
        Path::new("/tmp"),
        limits(),
    );
    assert!(matches!(d.claude, Claude::Missing { .. }));
}

#[test]
fn no_cloud_environment_from_the_environment() {
    // claude reads no such variable (its cloud environment is the
    // `remote.defaultEnvironmentId` setting), so detection does not offer it either.
    let mut p = FakeProbe::default();
    p.env
        .insert("CLAUDE_CODE_REMOTE_ENVIRONMENT_ID".into(), "env_abc".into());
    let json = serde_json::to_string(&run(&p)).unwrap();
    assert!(!json.contains("env_abc"), "{json}");
    assert!(!json.contains("cloud_env_id"), "{json}");
}

#[test]
fn misc_flags_and_layers() {
    let mut p = FakeProbe::default();
    p.bin("narro", "/usr/bin/narro")
        .file("/home/u/.config/neil/neil.toml");
    p.env.insert("WAYLAND_DISPLAY".into(), "wayland-0".into());
    let l = Limits {
        features: BuildFeatures {
            keychain: true,
            os_notify: false,
            gui: true,
        },
        ..Limits::default()
    };
    let d = detect(&p, &Config::default(), Path::new(HOME), Path::new("/w"), l);
    assert_eq!(d.narro, Some(PathBuf::from("/usr/bin/narro")));
    assert_eq!(d.keychain, Availability::Available);
    assert_eq!(d.notify, Availability::Unavailable);
    assert!(!d.tty);
    assert!(
        d.existing_layers
            .iter()
            .any(|l| l.path == Path::new("/home/u/.config/neil/neil.toml") && l.exists)
    );
    let local = d
        .existing_layers
        .iter()
        .find(|l| l.path == Path::new("/w/neil.toml"))
        .expect("local layer listed");
    assert!(local.restricted && !local.exists);
}

#[test]
fn fixtures() {
    let a = Detected::fixture_all_found();
    assert!(matches!(
        a.claude,
        Claude::Found {
            version: Some(_),
            on_path: true,
            ..
        }
    ));
    assert_eq!(a.gh, Gh::Ready);
    assert_eq!(a.work_dirs[0].repos, 14);
    let m = Detected::fixture_claude_missing();
    assert!(matches!(m.claude, Claude::Missing { .. }));
    serde_json::to_string(&a).unwrap();
}

#[test]
fn home_repo_does_not_climb_and_deadline_stops_scans() {
    // $HOME itself is a repository: cwd inside it must not yield `/home`.
    let mut p = FakeProbe::default();
    p.dir(HOME, &[".git", "sub"]).dir("/home/u/.git", &[]);
    p.dir("/home/u/sub", &[]).dir("/home", &["u"]);
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/home/u/sub"),
        limits(),
    );
    assert!(d.work_dirs.is_empty(), "{:?}", d.work_dirs);
    // A zero budget scans nothing.
    let mut p = FakeProbe::default();
    p.repos("/home/u/src", 5);
    let l = Limits {
        total: Duration::ZERO,
        ..Limits::default()
    };
    let d = detect(&p, &Config::default(), Path::new(HOME), Path::new("/w"), l);
    assert!(d.work_dirs.is_empty());
}

#[test]
fn layers_follow_env_paths() {
    let mut p = FakeProbe::default();
    p.env.insert("XDG_CONFIG_HOME".into(), "/xdg".into());
    let d = detect(
        &p,
        &Config::default(),
        Path::new(HOME),
        Path::new("/w"),
        limits(),
    );
    assert!(
        d.existing_layers
            .iter()
            .any(|l| l.path == Path::new("/xdg/neil/neil.toml"))
    );
}

#[test]
fn opencode_on_path_or_configured_path() {
    let p = claude_probe();
    assert_eq!(run(&p).opencode, None);
    let mut p = claude_probe();
    p.bin("opencode", "/usr/local/bin/opencode");
    assert_eq!(
        run(&p).opencode,
        Some(PathBuf::from("/usr/local/bin/opencode"))
    );
    let mut cfg = Config::default();
    cfg.global.opencode_bin = "/opt/oc/opencode".into();
    let mut p = claude_probe();
    p.file("/opt/oc/opencode");
    let d = detect(&p, &cfg, Path::new(HOME), Path::new("/tmp/x"), limits());
    assert_eq!(d.opencode, Some(PathBuf::from("/opt/oc/opencode")));
}

const PROFILES: &str = r#"
[global]
default_profile = "work"
[profiles.work]
claude_bin = "~/w/claude"
claude_config_dir = "~/.claude-work"
opencode_bin = "/opt/w/opencode"
work_dirs = ["~/src/acme"]
[profiles.personal]
"#;

/// Setup checks what a session of the active profile runs: its `claude_bin`, its
/// `CLAUDE_CONFIG_DIR` (login), its `opencode_bin`; not `global.*` and Neil's own env.
#[test]
fn probes_follow_the_active_profile() {
    let cfg = neil_core::config::load_str(PROFILES).unwrap();
    let mut p = claude_probe();
    p.env
        .insert("ANTHROPIC_API_KEY".into(), "sk-neil-own".into());
    p.env.insert("CLAUDE_CONFIG_DIR".into(), "/neil/own".into());
    p.file("/home/u/w/claude")
        .file("/opt/w/opencode")
        .cmd("/home/u/w/claude --version", 0, "3.0.0 (Claude Code)")
        // Signed in only in the profile's config folder.
        .cmd(
            "/home/u/w/claude auth status --json",
            1,
            r#"{"loggedIn":false}"#,
        )
        .cmd(
            "CLAUDE_CONFIG_DIR=/home/u/.claude-work /home/u/w/claude auth status --json",
            0,
            r#"{"loggedIn":true}"#,
        );
    let d = detect(&p, &cfg, Path::new(HOME), Path::new("/tmp/x"), limits());
    match &d.claude {
        Claude::Found { path, version, .. } => {
            assert_eq!(path, &PathBuf::from("/home/u/w/claude"));
            assert_eq!(version.as_deref(), Some("3.0.0"));
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(d.login, Login::Present);
    assert_eq!(d.opencode, Some(PathBuf::from("/opt/w/opencode")));
    // NEIL_PROFILE picks another profile: plain claude, no profile config dir.
    p.env.insert("NEIL_PROFILE".into(), "personal".into());
    let d = detect(&p, &cfg, Path::new(HOME), Path::new("/tmp/x"), limits());
    assert!(
        matches!(&d.claude, Claude::Found { path, .. } if path == Path::new("/usr/local/bin/claude")),
        "{:?}",
        d.claude
    );
    // The login file fallback looks in the profile's folder, not Neil's CLAUDE_CONFIG_DIR.
    let mut p = FakeProbe::default();
    p.env.insert("CLAUDE_CONFIG_DIR".into(), "/neil/own".into());
    p.file("/home/u/w/claude")
        .file("/home/u/.claude-work/.credentials.json");
    let d = detect(&p, &cfg, Path::new(HOME), Path::new("/tmp/x"), limits());
    assert_eq!(d.login, Login::Present);
}

#[test]
fn claude_run_is_the_session_environment() {
    use neil_core::onboard::claude_run;
    let cfg = neil_core::config::load_str(PROFILES).unwrap();
    let inherited = vec![
        ("PATH".to_string(), "/usr/bin".to_string()),
        ("ANTHROPIC_API_KEY".to_string(), "sk".to_string()),
        ("CLAUDE_CONFIG_DIR".to_string(), "/neil/own".to_string()),
    ];
    let r = claude_run(&cfg, "work", Path::new(HOME), inherited.clone());
    assert_eq!(r.bin, "~/w/claude");
    assert!(r.env.contains(&("PATH".into(), "/usr/bin".into())));
    assert!(
        r.env
            .contains(&("CLAUDE_CONFIG_DIR".into(), "/home/u/.claude-work".into()))
    );
    assert!(!r.env.iter().any(|(k, _)| k == "ANTHROPIC_API_KEY"));
    assert_eq!(r.config_dir, PathBuf::from("/home/u/.claude-work"));
    assert_eq!(
        r.claude_json,
        PathBuf::from("/home/u/.claude-work/.claude.json")
    );
    assert_eq!(r.work_dirs, vec![PathBuf::from("/home/u/src/acme")]);
    // A profile without overrides: claude's defaults under the user's home; Neil's own
    // CLAUDE_CONFIG_DIR does not reach a session, so it is not used either.
    let r = claude_run(&cfg, "personal", Path::new(HOME), inherited);
    assert_eq!(r.bin, "claude");
    assert_eq!(r.config_dir, PathBuf::from("/home/u/.claude"));
    assert_eq!(r.claude_json, PathBuf::from("/home/u/.claude.json"));
    assert!(!r.env.iter().any(|(k, _)| k == "CLAUDE_CONFIG_DIR"));
}
