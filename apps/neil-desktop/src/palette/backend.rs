//! The only interface to neil: contract C1–C9 (`docs/plans/magic-palette-plugin.md`).
//! `CliNeil` runs the CLI as a subprocess; tests use fakes.

use serde::Deserialize;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub type Res<T> = Result<T, String>;

/// One row of C1 (`neil project list --json`).
#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
pub struct Project {
    pub id: i64,
    pub name: String,
    #[serde(default)]
    pub parent_id: Option<i64>,
    #[serde(default)]
    pub depth: u32,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub account: Option<String>,
    #[serde(default)]
    pub repos: Vec<String>,
    #[serde(default)]
    pub archived: bool,
    #[serde(default)]
    pub children: u32,
    #[serde(default)]
    pub activities: u32,
}

/// One row of C5.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Dir {
    pub path: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub source: String,
}

/// C6 answer.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Spawned {
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub running: bool,
    #[serde(default)]
    pub instance: Option<String>,
    #[serde(default)]
    pub request: Option<String>,
}

/// C7 answer.
#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct Opened {
    #[serde(default)]
    pub delivered: bool,
    #[serde(default)]
    pub running: bool,
}

pub trait Neil {
    fn list(&self) -> Res<Vec<Project>>;
    fn new_project(&self, name: &str, parent: Option<i64>) -> Res<i64>;
    fn move_(&self, id: i64, parent: Option<i64>) -> Res<()>;
    fn rename(&self, id: i64, name: &str) -> Res<()>;
    fn archive(&self, id: i64, undo: bool) -> Res<()>;
    fn rm(&self, id: i64) -> Res<()>;
    fn dirs(&self, id: i64) -> Res<Vec<Dir>>;
    fn spawn_detach(&self, project: i64, dir: &str, task: &str) -> Res<Spawned>;
    fn open(&self, link: &str) -> Res<Opened>;
    /// Absolute path of the neil binary (for `run_terminal`).
    fn bin(&self) -> String;
    /// Named instance this plugin drives (D8), if any.
    fn instance(&self) -> Option<String>;
    /// Offered by `serve` after `hello`: the instance from `<dirs.config>/instance`.
    fn set_default_instance(&self, _name: Option<String>) {}
}

pub struct CliNeil {
    bin: PathBuf,
    env_instance: Option<String>,
    file_instance: Mutex<Option<String>>,
    pub timeout: Duration,
}

impl CliNeil {
    /// `$NEIL_BIN`, else this executable.
    pub fn from_env() -> Self {
        let bin = std::env::var_os("NEIL_BIN")
            .filter(|b| !b.is_empty())
            .map(PathBuf::from)
            .or_else(|| std::env::current_exe().ok())
            .unwrap_or_else(|| PathBuf::from("neil"));
        let env_instance = std::env::var("NEIL_INSTANCE")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Self::new(bin, env_instance)
    }

    pub fn new(bin: PathBuf, instance: Option<String>) -> Self {
        Self {
            bin,
            env_instance: instance,
            file_instance: Mutex::new(None),
            timeout: Duration::from_secs(5),
        }
    }

    /// Run one command; `(exit code, stdout)`. Err = spawn failure or timeout (child killed).
    fn run(&self, args: &[String]) -> Res<(i32, String, String)> {
        let mut cmd = Command::new(&self.bin);
        if let Some(i) = self.instance() {
            cmd.arg("--instance").arg(i);
        }
        let mut child = cmd
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("cannot run {}: {e}", self.bin.display()))?;
        fn drain<T: Read + Send + 'static>(s: Option<T>) -> std::thread::JoinHandle<String> {
            std::thread::spawn(move || {
                let mut b = String::new();
                if let Some(mut s) = s {
                    let _ = s.read_to_string(&mut b);
                }
                b
            })
        }
        let (o, e) = (drain(child.stdout.take()), drain(child.stderr.take()));
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if start.elapsed() >= self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("neil timed out after {} s", self.timeout.as_secs()));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(e) => return Err(format!("neil: {e}")),
            }
        };
        let out = o.join().unwrap_or_default();
        let err = e.join().unwrap_or_default();
        Ok((status.code().unwrap_or(-1), out, err))
    }

    /// Exit 0 → stdout; else the last stderr line as the error (D10, contract "Errors").
    fn ok(&self, args: &[&str]) -> Res<String> {
        let a: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let (code, out, err) = self.run(&a)?;
        if code == 0 {
            Ok(out)
        } else {
            Err(fail(code, &err))
        }
    }

    fn json<T: for<'de> Deserialize<'de>>(&self, args: &[&str]) -> Res<T> {
        let out = self.ok(args)?;
        serde_json::from_str(out.trim()).map_err(|e| format!("neil printed bad JSON: {e}"))
    }
}

fn fail(code: i32, stderr: &str) -> String {
    let line = stderr.lines().rev().find(|l| !l.trim().is_empty());
    match line {
        Some(l) => l
            .trim()
            .strip_prefix("Error: ")
            .unwrap_or(l.trim())
            .to_string(),
        None => format!("neil exited with code {code}"),
    }
}

impl Neil for CliNeil {
    fn list(&self) -> Res<Vec<Project>> {
        self.json(&["project", "list", "--json"])
    }
    fn new_project(&self, name: &str, parent: Option<i64>) -> Res<i64> {
        let mut a = vec!["project", "new"];
        let p = parent.map(|p| p.to_string());
        if let Some(p) = &p {
            a.extend(["--parent", p]);
        }
        a.extend(["--", name]);
        let out = self.ok(&a)?;
        out.trim()
            .parse()
            .map_err(|_| format!("neil printed no project id: {:?}", out.trim()))
    }
    fn move_(&self, id: i64, parent: Option<i64>) -> Res<()> {
        let (i, p) = (id.to_string(), parent.map(|p| p.to_string()));
        let mut a = vec!["project", "move", &i];
        if let Some(p) = &p {
            a.push(p);
        }
        self.ok(&a).map(drop)
    }
    fn rename(&self, id: i64, name: &str) -> Res<()> {
        self.ok(&["project", "rename", &id.to_string(), "--", name])
            .map(drop)
    }
    fn archive(&self, id: i64, undo: bool) -> Res<()> {
        let i = id.to_string();
        let mut a = vec!["project", "archive", &i];
        if undo {
            a.push("--undo");
        }
        self.ok(&a).map(drop)
    }
    fn rm(&self, id: i64) -> Res<()> {
        self.ok(&["project", "rm", &id.to_string()]).map(drop)
    }
    fn dirs(&self, id: i64) -> Res<Vec<Dir>> {
        self.json(&["project", "dirs", &id.to_string(), "--json"])
    }
    fn spawn_detach(&self, project: i64, dir: &str, task: &str) -> Res<Spawned> {
        self.json(&[
            "spawn",
            "--local",
            "--detach",
            "--project",
            &project.to_string(),
            &format!("--dir={dir}"),
            &format!("--task={task}"),
            "--json",
        ])
    }
    fn open(&self, link: &str) -> Res<Opened> {
        let a: Vec<String> = ["open", link, "--no-start", "--json"]
            .map(String::from)
            .to_vec();
        let (code, out, err) = self.run(&a)?;
        // Not running: exit 1 with `{"delivered":false,"running":false}` (C7).
        match serde_json::from_str::<Opened>(out.trim()) {
            Ok(o) => Ok(o),
            Err(_) if code == 0 => Err("neil printed bad JSON".into()),
            Err(_) => Err(fail(code, &err)),
        }
    }
    fn bin(&self) -> String {
        let p = &self.bin;
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.clone())
            .to_string_lossy()
            .into_owned()
    }
    fn instance(&self) -> Option<String> {
        self.env_instance
            .clone()
            .or_else(|| self.file_instance.lock().ok().and_then(|g| g.clone()))
    }
    fn set_default_instance(&self, name: Option<String>) {
        if let Ok(mut g) = self.file_instance.lock() {
            *g = name;
        }
    }
}
