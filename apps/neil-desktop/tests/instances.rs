//! Several instances at once (`neil --instance NAME`): own data dir, lock, database and web
//! port per name; the same name twice is refused with a clear message; nothing blocks.
#![cfg(all(unix, feature = "web"))]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

fn neil_bin() -> PathBuf {
    assert_cmd::cargo::cargo_bin("neil")
}

struct Home(tempfile::TempDir);

impl Home {
    fn new(config: &str) -> Self {
        let d = tempfile::tempdir().unwrap();
        let bin = d.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let c = bin.join("claude");
        std::fs::write(&c, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&c, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::create_dir_all(d.path().join("work")).unwrap();
        let cfg = d.path().join(".config/neil/neil.toml");
        std::fs::create_dir_all(cfg.parent().unwrap()).unwrap();
        std::fs::write(cfg, config).unwrap();
        Self(d)
    }
    fn p(&self) -> &Path {
        self.0.path()
    }
    fn cmd(&self, args: &[&str]) -> Command {
        let mut c = Command::new(neil_bin());
        c.current_dir(self.p().join("work"))
            .args(args)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("NEIL_CONFIG")
            .env_remove("NEIL_PROFILE")
            .env_remove("NEIL_INSTANCE")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env("HOME", self.p())
            .env("NEIL_NO_UPDATE_CHECK", "1")
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.p().join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        c
    }
    fn data(&self, name: &str) -> PathBuf {
        self.p().join(format!(".local/share/neil/instances/{name}"))
    }
}

const CFG: &str = "[surface.web]\nenabled = true\n\n[profiles.work]\n[profiles.home]\n";

struct Running(Child);
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(f: impl Fn() -> bool, what: &str) {
    let t = Instant::now();
    while !f() {
        assert!(t.elapsed() < Duration::from_secs(30), "timeout: {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn start(h: &Home, name: &str) -> Running {
    Running(
        h.cmd(&["--instance", name, "--foreground"])
            .spawn()
            .unwrap(),
    )
}

fn web_port(h: &Home, name: &str) -> u16 {
    let f = h.data(name).join("web.port");
    wait_for(|| f.exists(), "web.port");
    std::fs::read_to_string(f).unwrap().trim().parse().unwrap()
}

#[test]
fn different_names_run_side_by_side() {
    let h = Home::new(CFG);
    let (a, b) = (start(&h, "work"), start(&h, "home"));
    let (pa, pb) = (web_port(&h, "work"), web_port(&h, "home"));
    assert_ne!(pa, pb, "each instance has its own web port");
    for n in ["work", "home"] {
        wait_for(|| h.data(n).join("neil.db").exists(), "database");
        assert!(h.data(n).join("neil.lock").exists(), "own lock for {n}");
    }
    // both stay up: neither blocked the other
    std::thread::sleep(Duration::from_millis(300));
    for mut r in [a, b] {
        assert!(r.0.try_wait().unwrap().is_none(), "instance exited");
    }
    // the shared (non-instance) data dir was never touched
    assert!(!h.p().join(".local/share/neil/neil.db").exists());
}

#[test]
fn same_name_twice_is_refused_with_a_message() {
    let h = Home::new(CFG);
    let first = start(&h, "work");
    wait_for(|| h.data("work").join("web.port").exists(), "first up");
    let out = h
        .cmd(&["--instance", "work", "--foreground"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("instance \"work\" is already running"),
        "{err}"
    );
    // a different name is not affected, and the first one is still alive
    let other = start(&h, "home");
    web_port(&h, "home");
    for mut r in [first, other] {
        assert!(r.0.try_wait().unwrap().is_none());
    }
}

#[test]
fn a_taken_web_port_falls_back_with_a_message() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let taken = l.local_addr().unwrap().port();
    let h = Home::new(&format!("[surface.web]\nenabled = true\nport = {taken}\n"));
    let mut r = start(&h, "work");
    let got = web_port(&h, "work");
    assert_ne!(got, taken);
    r.0.kill().unwrap();
    let mut err = String::new();
    use std::io::Read;
    r.0.stderr.take().unwrap().read_to_string(&mut err).unwrap();
    assert!(
        err.contains(&format!("port {taken} is not available")),
        "{err}"
    );
}

#[test]
fn sessions_list_uses_the_instance_db() {
    let h = Home::new(CFG);
    let ok = h
        .cmd(&["--instance", "work", "sessions", "list"])
        .status()
        .unwrap();
    assert!(ok.success());
    assert!(h.data("work").join("neil.db").exists());
    assert!(!h.data("home").exists());
}

#[test]
fn invalid_instance_name_is_rejected() {
    let h = Home::new(CFG);
    let out = h
        .cmd(&["--instance", "../x", "sessions", "list"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("invalid instance name"));
}
