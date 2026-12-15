//! Step kinds. Each kind parses and checks its own params; new kinds (plugins) implement
//! [`StepKind`] and are added to a [`Registry`].
use crate::{
    dur,
    host::{ClaudeReq, EnvVal, GhRead, GhWrite, Host, ProcSpec, parse_pr},
    redact::RunRedactor,
    template,
};
use async_trait::async_trait;
use neil_rules::{Expr, Vars};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
    time::Duration,
};

pub type Outputs = Map<String, Value>;

/// What a running step sees. `params` are already rendered (except the kind's raw keys).
pub struct StepCx<'a> {
    pub host: &'a dyn Host,
    pub params: &'a toml::Table,
    /// The step's params as written (unrendered), for run-time checks of what templating
    /// changed.
    pub raw: &'a toml::Table,
    pub step_id: &'a str,
    /// Run context: `inputs`, `steps`, `event`, `run`, `workflow`.
    pub ctx: &'a Value,
    pub log: &'a (dyn Fn(&str) + Send + Sync),
    pub redact: &'a RunRedactor,
    /// Sessions this run started (only those may be answered).
    pub sessions: &'a Mutex<Vec<String>>,
    /// The person who started this run confirmed its approve steps (`RunOpts::confirm_approve`).
    pub approve_confirmed: bool,
}

#[async_trait]
pub trait StepKind: Send + Sync {
    fn name(&self) -> &'static str;
    /// Top-level params not templated (CEL sources).
    fn raw_keys(&self) -> &'static [&'static str] {
        &[]
    }
    /// Static check of the unrendered params.
    fn validate(&self, params: &toml::Table) -> Result<(), String>;
    /// Writes outside neil (never retried).
    fn is_write(&self, _params: &toml::Table) -> bool {
        false
    }
    /// Needs the person's explicit confirmation of this run (never unattended): `gh`
    /// `approve`. Such a workflow takes no schedule and no event trigger.
    fn needs_confirm(&self, _params: &toml::Table) -> bool {
        false
    }
    /// One line for dry-run, from rendered params.
    fn describe(&self, params: &toml::Table) -> String;
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String>;
}

#[derive(Clone)]
pub struct Registry(BTreeMap<&'static str, Arc<dyn StepKind>>);

impl Registry {
    pub fn empty() -> Self {
        Self(BTreeMap::new())
    }
    pub fn builtin() -> Self {
        let mut r = Self::empty();
        for k in [
            Arc::new(Claude) as Arc<dyn StepKind>,
            Arc::new(Run),
            Arc::new(Wait),
            Arc::new(Answer),
            Arc::new(Notify),
            Arc::new(Gh),
        ] {
            r.register(k).expect("builtin kinds are distinct");
        }
        r
    }
    pub fn register(&mut self, k: Arc<dyn StepKind>) -> Result<(), String> {
        if self.0.contains_key(k.name()) {
            return Err(format!("step kind {:?} already registered", k.name()));
        }
        self.0.insert(k.name(), k);
        Ok(())
    }
    pub fn get(&self, name: &str) -> Option<&Arc<dyn StepKind>> {
        self.0.get(name)
    }
    pub fn names(&self) -> Vec<&'static str> {
        self.0.keys().copied().collect()
    }
}

fn parse<T: DeserializeOwned>(t: &toml::Table) -> Result<T, String> {
    toml::Value::Table(t.clone())
        .try_into()
        .map_err(|e: toml::de::Error| e.message().to_string())
}

fn cel(src: &str) -> Result<Expr, String> {
    Expr::compile(src).map_err(|e| e.to_string())
}

/// CEL variables of a run context.
pub fn vars(ctx: &Value) -> Vars {
    let g = |k: &str| ctx.get(k).cloned().unwrap_or(json!({}));
    Vars::new()
        .with("inputs", g("inputs"))
        .with("steps", g("steps"))
        .with("event", g("event"))
}

// ---- claude ---------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ClaudeP {
    /// The task for Claude; `${{ ... }}` templates allowed.
    prompt: String,
    /// Repository the session works in, as `owner/name`.
    repo: Option<String>,
    /// Environment id (`[[environments]]`) the session runs in.
    env: Option<String>,
    /// Session title shown in the fleet list.
    title: Option<String>,
    /// Profile name (literal); absent ⇒ the run's profile.
    profile: Option<String>,
    /// `local` | `cloud` (a literal: anything else fails to parse). Absent ⇒ the profile's
    /// `default_location`.
    #[serde(rename = "where")]
    location: Option<neil_core::Location>,
    /// Working directory of a local session; literal, never templated.
    dir: Option<String>,
    /// `claude` | `opencode`; absent ⇒ the profile's `default_agent`. Literal.
    agent: Option<neil_core::Agent>,
}
fn opt(s: Option<String>) -> Option<String> {
    s.filter(|s| !s.trim().is_empty())
}

pub struct Claude;
#[async_trait]
impl StepKind for Claude {
    fn name(&self) -> &'static str {
        "claude"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let c: ClaudeP = parse(p)?;
        if c.prompt.trim().is_empty() {
            return Err("prompt is empty".into());
        }
        // The profile is part of what a trust review approves: a literal, never chosen at
        // run time by an input or event.
        if c.profile.as_deref().is_some_and(|p| p.contains("${{")) {
            return Err("profile must be a literal name (templating refused)".into());
        }
        // Where the agent runs (and on which directory of this machine) is reviewed too.
        // Only Claude Code has a cloud mode: any other agent says `where = "local"`, so a
        // profile whose default location is the cloud cannot turn the step into a run-time
        // failure.
        if let Some(a) = c.agent.filter(|a| !a.supports_cloud())
            && c.location != Some(neil_core::Location::Local)
        {
            return Err(format!(
                "agent = \"{a}\" needs where = \"local\" (no cloud mode)"
            ));
        }
        if let Some(d) = &c.dir {
            if d.contains("${{") {
                return Err("dir must be a literal path (templating refused)".into());
            }
            if c.location != Some(neil_core::Location::Local) {
                return Err("dir needs where = \"local\"".into());
            }
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        let c: ClaudeP = match parse(p) {
            Ok(c) => c,
            Err(e) => return e,
        };
        let at = match (c.location, c.dir.as_deref()) {
            (Some(neil_core::Location::Local), Some(d)) => format!("locally in {d:?}"),
            (Some(neil_core::Location::Local), None) => "locally (profile's work dir)".into(),
            (Some(neil_core::Location::Cloud), _) => "in the cloud".into(),
            (None, _) => "where the profile defaults to".into(),
        };
        let who = c.agent.map_or("Claude".to_string(), |a| a.to_string());
        format!(
            "start a {} session {at} in {} under {} and wait: {:?}",
            who,
            c.repo.as_deref().unwrap_or("(no repo)"),
            opt(c.profile)
                .map(|p| format!("profile {p:?}"))
                .unwrap_or_else(|| "the run's profile".into()),
            c.prompt
        )
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let c: ClaudeP = parse(cx.params)?;
        let id = cx
            .host
            .spawn_claude(ClaudeReq {
                prompt: c.prompt,
                repo: opt(c.repo),
                env: opt(c.env),
                title: opt(c.title),
                profile: opt(c.profile),
                location: c.location,
                dir: opt(c.dir),
                agent: c.agent,
            })
            .await?;
        cx.sessions.lock().expect("lock").push(id.clone());
        (cx.log)(&format!("session {id} started"));
        let st = loop {
            cx.host.tick().await;
            let st = cx.host.session_state(&id).await?;
            if st.ended {
                break st;
            }
            // Interactive claude never exits after its turn: a finished turn is the end of
            // the step, and the step ends its session (a prompt or blocking screen is not).
            if st.turn_done {
                (cx.log)(&format!("session {id} finished its turn"));
                if let Err(e) = cx.host.terminate(&id).await {
                    (cx.log)(&format!("session {id} not stopped: {e}"));
                }
                let mut o = Outputs::new();
                o.insert("session_id".into(), json!(id));
                o.insert("status".into(), json!("done"));
                o.insert("exit_code".into(), Value::Null);
                return Ok(o);
            }
            tokio::time::sleep(cx.host.poll()).await;
        };
        (cx.log)(&format!("session {id} ended: {}", st.status));
        let mut o = Outputs::new();
        o.insert("session_id".into(), json!(id));
        o.insert("status".into(), json!(st.status));
        o.insert("exit_code".into(), json!(st.exit_code));
        if st.exit_code != Some(0) {
            return Err(format!("session {id} ended {}", st.status));
        }
        Ok(o)
    }
}

// ---- run ------------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(untagged)]
/// An environment variable value: text, or `{ secret = "name" }` from `neil secret set`.
enum EnvSpec {
    Plain(String),
    Secret(SecretRef),
}
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SecretRef {
    /// Name of a secret stored with `neil secret set` (the value never appears in a file).
    secret: String,
}

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunP {
    /// Program and arguments on every OS; no shell is added.
    argv: Option<Vec<String>>,
    /// argv on Linux only (wins over `argv_unix` and `argv`).
    argv_linux: Option<Vec<String>>,
    /// argv on macOS only (wins over `argv_unix` and `argv`).
    argv_macos: Option<Vec<String>>,
    /// argv on Linux and macOS (wins over `argv`).
    argv_unix: Option<Vec<String>>,
    /// argv on Windows only (wins over `argv`).
    argv_windows: Option<Vec<String>>,
    /// Working directory of the program.
    cwd: Option<String>,
    /// Extra environment variables; secrets only as `{ secret = "name" }`.
    #[serde(default)]
    env: BTreeMap<String, EnvSpec>,
    /// Parse stdout as JSON into the `json` output.
    #[serde(default)]
    json: bool,
    /// Exit codes that count as success (default `[0]`).
    ok_codes: Option<Vec<i32>>,
    /// Names of variables of Neil's own environment to pass through.
    #[serde(default)]
    inherit_env: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    Macos,
    Windows,
}
impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Macos
        } else {
            Os::Linux
        }
    }
}

impl RunP {
    fn argv(&self, os: Os) -> Option<&Vec<String>> {
        match os {
            Os::Linux => self.argv_linux.as_ref().or(self.argv_unix.as_ref()),
            Os::Macos => self.argv_macos.as_ref().or(self.argv_unix.as_ref()),
            Os::Windows => self.argv_windows.as_ref(),
        }
        .or(self.argv.as_ref())
    }
    fn all(&self) -> impl Iterator<Item = &Vec<String>> {
        [
            &self.argv,
            &self.argv_linux,
            &self.argv_macos,
            &self.argv_unix,
            &self.argv_windows,
        ]
        .into_iter()
        .flatten()
    }
}

const SHELLS: &[&str] = &[
    "sh",
    "bash",
    "zsh",
    "fish",
    "dash",
    "ksh",
    "mksh",
    "ash",
    "csh",
    "tcsh",
    "nu",
    "xonsh",
    "elvish",
    "cmd",
    "pwsh",
    "powershell",
];
/// Programs that run another program, a command string or a script given as an argument:
/// a templated value anywhere in their argv could become code.
const WRAPPERS: &[&str] = &[
    // run another program
    "env",
    "nice",
    "nohup",
    "timeout",
    "sudo",
    "doas",
    "su",
    "runuser",
    "xargs",
    "busybox",
    "toybox",
    "stdbuf",
    "setsid",
    "time",
    "chroot",
    "unshare",
    "nsenter",
    "flock",
    "ionice",
    "taskset",
    "chrt",
    "script",
    "watch",
    "parallel",
    "exec",
    "command",
    "start",
    "wsl",
    "ssh",
    "rsh",
    "npx",
    "bunx",
    "dotnet",
    "cscript",
    "wscript",
    "mshta",
    "rundll32",
    "runas",
    "schtasks",
    "at",
    "systemd-run",
    "strace",
    "ltrace",
    "gdb",
    "valgrind",
    // interpret a script argument
    "python",
    "pypy",
    "node",
    "nodejs",
    "deno",
    "bun",
    "perl",
    "ruby",
    "php",
    "lua",
    "luajit",
    "tclsh",
    "wish",
    "osascript",
    "awk",
    "gawk",
    "mawk",
    "nawk",
    "sed",
    "make",
    "gmake",
    "find",
    "vim",
    "nvim",
    "vi",
    "ex",
    "emacs",
    "rscript",
    "julia",
    "groovy",
    "jshell",
    "expect",
    "m4",
    "jq",
];
/// Lower-cased basename without `.exe` and a trailing version (`python3.12` → `python`).
fn prog_base(prog: &str) -> String {
    let base = prog
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(prog)
        .to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    let v = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    if v.is_empty() { base } else { v }.to_string()
}
fn is_shell(prog: &str) -> bool {
    SHELLS.contains(&prog_base(prog).as_str())
}
/// Why templating into this argv is refused: argv[0] is a shell, wrapper or interpreter,
/// or any literal element names a shell (`env sh -c …`). `None` ⇒ allowed.
fn templating_refused(argv: &[String]) -> Option<String> {
    if !argv.iter().skip(1).any(|x| template::has_template(x)) {
        return None;
    }
    let prog = argv.first()?;
    let b = prog_base(prog);
    if SHELLS.contains(&b.as_str()) || WRAPPERS.contains(&b.as_str()) {
        return Some(format!(
            "templating into the arguments of {prog} (a shell, wrapper or interpreter) is refused; pass the value through env"
        ));
    }
    if let Some(sh) = argv
        .iter()
        .find(|x| !template::has_template(x) && is_shell(x))
    {
        return Some(format!(
            "templating into an argv that runs {sh} is refused; pass the value through env"
        ));
    }
    None
}
/// A rendered value that a program would read as an option (`-x`, `--upload-pack=…`, and
/// `/x` on Windows).
fn looks_like_option(s: &str) -> bool {
    s.starts_with('-') || (cfg!(windows) && s.starts_with('/'))
}
/// Git remote-helper syntax (`ext::sh -c …`, `fd::3`): `<transport>::<address>` makes git
/// run a helper program, so a templated value of this shape is code execution.
fn looks_like_transport(s: &str) -> bool {
    s.split_once("::").is_some_and(|(t, _)| {
        !t.is_empty()
            && t.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
    })
}
/// A templated `cwd` must render to an existing directory without `..` components.
fn check_cwd(raw: Option<&str>, rendered: &str) -> Result<(), String> {
    if !raw.is_some_and(template::has_template) || rendered.is_empty() {
        return Ok(());
    }
    let p = std::path::Path::new(rendered);
    if p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        return Err("templated cwd must not contain `..`".into());
    }
    if !p.is_dir() {
        return Err(format!(
            "templated cwd {rendered:?} is not an existing directory"
        ));
    }
    Ok(())
}
/// Run-time check of the rendered argv against its source: a templated element must not
/// turn into an option unless it follows a literal `--`.
fn check_rendered(raw: &[String], rendered: &[String]) -> Result<(), String> {
    if raw.len() != rendered.len() {
        return Err("argv changed while rendering".into());
    }
    let mut after_dd = false;
    for (i, (r, v)) in raw.iter().zip(rendered).enumerate().skip(1) {
        if template::has_template(r) && looks_like_transport(v) {
            return Err(format!(
                "argv[{i}] {r:?} renders to a git transport ({:?}); refused",
                v.chars().take(40).collect::<String>()
            ));
        }
        if r == "--" {
            after_dd = true;
            continue;
        }
        if !after_dd && template::has_template(r) && !looks_like_option(r) && looks_like_option(v) {
            return Err(format!(
                "argv[{i}] {r:?} renders to an option ({:?}); put a literal \"--\" before it",
                v.chars().take(40).collect::<String>()
            ));
        }
    }
    Ok(())
}
/// `inherit_env` may not pull Neil's own, login or secret variables into a child (their
/// values would not be in the run's redactor).
fn reserved_inherit(k: &str) -> bool {
    let k = k.to_ascii_uppercase();
    ["NEIL_", "CLAUDE_", "ANTHROPIC_"]
        .iter()
        .any(|p| k.starts_with(p))
}
fn env_name_ok(k: &str) -> bool {
    let mut c = k.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_alphabetic() || f == '_')
        && c.all(|x| x.is_ascii_alphanumeric() || x == '_')
}

pub struct Run;
#[async_trait]
impl StepKind for Run {
    fn name(&self) -> &'static str {
        "run"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let r: RunP = parse(p)?;
        if r.argv(Os::current()).is_none() {
            return Err(format!("no argv for {:?}", Os::current()));
        }
        for a in r.all() {
            let Some(prog) = a.first() else {
                return Err("argv is empty".into());
            };
            if template::has_template(prog) {
                return Err("the program (argv[0]) cannot be templated".into());
            }
            if let Some(why) = templating_refused(a) {
                return Err(why);
            }
        }
        for k in &r.inherit_env {
            if !env_name_ok(k) {
                return Err(format!("bad inherit_env name {k:?}"));
            }
            if reserved_inherit(k) {
                return Err(format!(
                    "inherit_env {k:?}: NEIL_*, CLAUDE_*, ANTHROPIC_* are reserved (use {{ secret = \"…\" }})"
                ));
            }
        }
        for (k, v) in &r.env {
            if !env_name_ok(k) {
                return Err(format!("bad env name {k:?}"));
            }
            if let EnvSpec::Secret(s) = v {
                if template::has_template(&s.secret) {
                    return Err("a secret name cannot be templated".into());
                }
                if !neil_core::config::profile::valid_env_secret_name(&s.secret) {
                    return Err(format!(
                        "bad secret name {:?} ([a-z0-9][a-z0-9_-]*, no consecutive '-'/'_')",
                        s.secret
                    ));
                }
            }
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        let r: RunP = match parse(p) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let env: Vec<&str> = r.env.keys().map(String::as_str).collect();
        format!(
            "run {:?}{}{}",
            r.argv(Os::current()).cloned().unwrap_or_default(),
            r.cwd.map(|d| format!(" in {d}")).unwrap_or_default(),
            if env.is_empty() {
                String::new()
            } else {
                format!(" env {}", env.join(","))
            }
        )
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let r: RunP = parse(cx.params)?;
        let argv = r.argv(Os::current()).ok_or("no argv for this OS")?.clone();
        // Fail closed at run time too: re-check the source argv, then what it rendered to.
        let raw: RunP = parse(cx.raw)?;
        let raw_argv = raw.argv(Os::current()).ok_or("no argv for this OS")?;
        if let Some(why) = templating_refused(raw_argv) {
            return Err(why);
        }
        check_rendered(raw_argv, &argv)?;
        if let Some(d) = &r.cwd {
            check_cwd(raw.cwd.as_deref(), d)?;
        }
        if let Some(k) = r.inherit_env.iter().find(|k| reserved_inherit(k)) {
            return Err(format!("inherit_env {k:?} is reserved"));
        }
        let mut env = vec![];
        for (k, v) in r.env {
            let v = match v {
                EnvSpec::Plain(s) => EnvVal::Plain(s),
                EnvSpec::Secret(s) => {
                    let sec = cx.host.secret(&s.secret)?;
                    cx.redact.add(sec.expose());
                    EnvVal::Secret(sec)
                }
            };
            env.push((k, v));
        }
        (cx.log)(&format!("$ {argv:?}"));
        let out = cx
            .host
            .run_process(ProcSpec {
                argv,
                cwd: r.cwd.filter(|d| !d.is_empty()).map(Into::into),
                env,
                inherit: r.inherit_env,
            })
            .await?;
        let (so, se) = (cx.redact.redact(&out.stdout), cx.redact.redact(&out.stderr));
        for l in so.lines().chain(se.lines()) {
            (cx.log)(l);
        }
        let mut o = Outputs::new();
        o.insert("exit_code".into(), json!(out.code));
        if r.json {
            let v: Value =
                serde_json::from_str(&so).map_err(|e| format!("stdout is not JSON: {e}"))?;
            o.insert("json".into(), v);
        }
        o.insert("stdout".into(), json!(so));
        o.insert("stderr".into(), json!(se));
        let ok = r.ok_codes.unwrap_or_else(|| vec![0]);
        match out.code {
            Some(c) if ok.contains(&c) => Ok(o),
            c => Err(format!("exit code {c:?}")),
        }
    }
}

// ---- wait -----------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitP {
    /// Fixed wait, for example `5m`.
    #[serde(rename = "for")]
    dur: Option<String>,
    /// CEL condition polled until true (or the step `timeout`).
    until: Option<String>,
    /// Poll interval for `until` (default `30s`).
    every: Option<String>,
    /// Pull request `owner/name#number` read on each poll (`pr.state`, `pr.checks`).
    pr: Option<String>,
}

pub struct Wait;
#[async_trait]
impl StepKind for Wait {
    fn name(&self) -> &'static str {
        "wait"
    }
    fn raw_keys(&self) -> &'static [&'static str] {
        &["until"]
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let w: WaitP = parse(p)?;
        match (&w.dur, &w.until) {
            (Some(d), None) => dur::parse(d).map(|_| ()),
            (None, Some(u)) => {
                if let Some(e) = &w.every {
                    dur::parse(e)?;
                }
                cel(u).map(|_| ())
            }
            _ => Err("wait needs exactly one of `for` or `until`".into()),
        }
    }
    fn describe(&self, p: &toml::Table) -> String {
        let w: WaitP = match parse(p) {
            Ok(w) => w,
            Err(e) => return e,
        };
        match (w.dur, w.until) {
            (Some(d), _) => format!("wait {d}"),
            (_, Some(u)) => format!(
                "wait until {u}{}",
                w.pr.map(|p| format!(" (reading {p})")).unwrap_or_default()
            ),
            _ => String::new(),
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let w: WaitP = parse(cx.params)?;
        let t0 = tokio::time::Instant::now();
        let done = |o: &mut Outputs| {
            o.insert("waited_secs".into(), json!(t0.elapsed().as_secs()));
        };
        let mut o = Outputs::new();
        if let Some(d) = w.dur {
            tokio::time::sleep(dur::parse(&d)?).await;
            done(&mut o);
            return Ok(o);
        }
        let e = cel(w.until.as_deref().ok_or("no until")?)?;
        let every = match w.every {
            Some(s) => dur::parse(&s)?,
            None => Duration::from_secs(30),
        };
        loop {
            let mut v = vars(cx.ctx);
            if let Some(pr) = &w.pr {
                v = v.with("pr", cx.host.gh_read(GhRead::View, pr).await?);
            }
            if e.eval_bool(&v).map_err(|e| e.to_string())? {
                done(&mut o);
                return Ok(o);
            }
            tokio::time::sleep(every).await;
        }
    }
}

// ---- answer ---------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerP {
    /// Id of a session this run started, e.g. `${{ steps.fix.outputs.session_id }}`.
    session: String,
    /// What to type: `y`, `n`, `enter` or `1`-`9`.
    answer: String,
    /// CEL over `question`; false ⇒ nothing is typed.
    when: Option<String>,
}
const ANSWERS: &[&str] = &[
    "y", "n", "enter", "1", "2", "3", "4", "5", "6", "7", "8", "9",
];

pub struct Answer;
#[async_trait]
impl StepKind for Answer {
    fn name(&self) -> &'static str {
        "answer"
    }
    fn raw_keys(&self) -> &'static [&'static str] {
        &["when"]
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let a: AnswerP = parse(p)?;
        if !ANSWERS.contains(&a.answer.as_str()) {
            return Err(format!("answer must be one of {ANSWERS:?}"));
        }
        if let Some(w) = &a.when {
            cel(w)?;
        }
        Ok(())
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<AnswerP>(p) {
            Ok(a) => format!("answer {:?} to session {}", a.answer, a.session),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let a: AnswerP = parse(cx.params)?;
        if !cx.sessions.lock().expect("lock").contains(&a.session) {
            return Err(format!("session {} was not started by this run", a.session));
        }
        let q = cx
            .host
            .pending_question(&a.session)
            .await?
            .ok_or("no pending prompt")?;
        let mut o = Outputs::new();
        if let Some(w) = &a.when
            && !cel(w)?
                .eval_bool(&Vars::new().with("question", json!(q)))
                .map_err(|e| e.to_string())?
        {
            (cx.log)("prompt does not match `when`; not answered");
            o.insert("answered".into(), json!(false));
            return Ok(o);
        }
        cx.host.answer(&a.session, &a.answer).await?;
        (cx.log)(&format!("answered {:?}", a.answer));
        o.insert("answered".into(), json!(true));
        Ok(o)
    }
}

// ---- notify ---------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotifyP {
    /// Notification title.
    title: String,
    /// Notification body.
    #[serde(default)]
    text: String,
}

pub struct Notify;
#[async_trait]
impl StepKind for Notify {
    fn name(&self) -> &'static str {
        "notify"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        parse::<NotifyP>(p).map(|_| ())
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<NotifyP>(p) {
            Ok(n) => format!("notify {:?}: {:?}", n.title, n.text),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let n: NotifyP = parse(cx.params)?;
        cx.host
            .notify(&cx.redact.redact(&n.title), &cx.redact.redact(&n.text))
            .await?;
        Ok(Outputs::new())
    }
}

// ---- gh -------------------------------------------------------------------

#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GhP {
    /// `view` or `checks` (read), `comment`, `auto_merge` or `approve` (write; `approve`
    /// only in a run the person confirmed, see docs/WORKFLOWS.md).
    action: String,
    /// Pull request as `owner/name#number`.
    pr: String,
    /// Comment text (`comment` only).
    body: Option<String>,
}

pub struct Gh;
#[async_trait]
impl StepKind for Gh {
    fn name(&self) -> &'static str {
        "gh"
    }
    fn validate(&self, p: &toml::Table) -> Result<(), String> {
        let g: GhP = parse(p)?;
        match (g.action.as_str(), &g.body) {
            ("view" | "checks" | "auto_merge" | "approve", None) => {}
            ("comment", Some(b)) if !b.trim().is_empty() => {}
            ("comment", _) => return Err("comment needs a body".into()),
            ("view" | "checks" | "auto_merge" | "approve", Some(_)) => {
                return Err(format!("{} takes no body", g.action));
            }
            (a, _) => {
                return Err(format!(
                    "gh action {a:?} unknown (view, checks, comment, auto_merge, approve)"
                ));
            }
        }
        if !template::has_template(&g.pr) {
            parse_pr(&g.pr)?;
        }
        Ok(())
    }
    fn is_write(&self, p: &toml::Table) -> bool {
        // Unknown / unparsable counts as a write (fail closed).
        parse::<GhP>(p).map_or(true, |g| !matches!(g.action.as_str(), "view" | "checks"))
    }
    fn needs_confirm(&self, p: &toml::Table) -> bool {
        // Unparsable counts as needing confirmation (fail closed).
        parse::<GhP>(p).map_or(true, |g| g.action == "approve")
    }
    fn describe(&self, p: &toml::Table) -> String {
        match parse::<GhP>(p) {
            Ok(g) => format!(
                "gh {} {}{}",
                g.action,
                g.pr,
                g.body.map(|b| format!(" body {b:?}")).unwrap_or_default()
            ),
            Err(e) => e,
        }
    }
    async fn run(&self, cx: &StepCx<'_>) -> Result<Outputs, String> {
        let g: GhP = parse(cx.params)?;
        parse_pr(&g.pr)?;
        let mut o = Outputs::new();
        match g.action.as_str() {
            "view" | "checks" => {
                let w = if g.action == "view" {
                    GhRead::View
                } else {
                    GhRead::Checks
                };
                o.insert("json".into(), cx.host.gh_read(w, &g.pr).await?);
            }
            "comment" => {
                let body = g.body.ok_or("no body")?;
                let r = cx
                    .host
                    .gh_write(GhWrite::Comment {
                        pr: g.pr,
                        body: cx.redact.redact(&body),
                    })
                    .await?;
                o.insert("outcome".into(), json!(r));
            }
            "auto_merge" => {
                let r = cx.host.gh_write(GhWrite::AutoMerge { pr: g.pr }).await?;
                o.insert("outcome".into(), json!(r));
            }
            "approve" => {
                // Belt and braces: the engine refuses an unconfirmed run before any step.
                if !cx.approve_confirmed {
                    return Err(
                        "approve needs your confirmation: neil wf run <name> --confirm-approve"
                            .into(),
                    );
                }
                let r = cx.host.gh_write(GhWrite::Approve { pr: g.pr }).await?;
                o.insert("outcome".into(), json!(r));
            }
            a => return Err(format!("gh action {a:?} unknown")),
        }
        Ok(o)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn t(s: &str) -> toml::Table {
        toml::from_str(s).unwrap()
    }
    #[test]
    fn claude_profile_is_literal_and_shown_in_review() {
        let c = Claude;
        assert!(
            c.validate(&t(r#"prompt = "x"
profile = "work""#))
                .is_ok()
        );
        let e = c
            .validate(&t(r#"prompt = "x"
profile = "${{ inputs.p }}""#))
            .unwrap_err();
        assert!(e.contains("literal"), "{e}");
        assert!(
            c.describe(&t(r#"prompt = "x"
profile = "work""#))
                .contains("profile \"work\"")
        );
        assert!(
            c.describe(&t(r#"prompt = "x""#))
                .contains("the run's profile")
        );
    }
    #[test]
    fn claude_where_is_literal_and_reviewed() {
        let c = Claude;
        assert!(
            c.validate(&t(r#"prompt = "x"
where = "local"
dir = "~/src/app""#))
                .is_ok()
        );
        assert!(
            c.validate(&t(r#"prompt = "x"
where = "${{ inputs.w }}""#))
                .is_err()
        );
        assert!(
            c.validate(&t(r#"prompt = "x"
where = "local"
dir = "${{ inputs.d }}""#))
                .unwrap_err()
                .contains("literal")
        );
        assert!(
            c.validate(&t(r#"prompt = "x"
dir = "/tmp""#))
                .unwrap_err()
                .contains("local")
        );
        assert!(
            c.describe(&t(r#"prompt = "x"
where = "local"
dir = "/w""#))
                .contains("locally in \"/w\"")
        );
        assert!(
            c.describe(&t(r#"prompt = "x"
where = "cloud""#))
                .contains("in the cloud")
        );
    }
    #[test]
    fn run_refuses_shell_templating() {
        let r = Run;
        assert!(
            r.validate(&t(r#"argv = ["cargo", "update", "-p", "${{ inputs.x }}"]"#))
                .is_ok()
        );
        let e = r
            .validate(&t(r#"argv = ["sh", "-c", "echo ${{ inputs.x }}"]"#))
            .unwrap_err();
        assert!(e.contains("refused"), "{e}");
        assert!(
            r.validate(&t(
                r#"argv = ["C:\\Windows\\cmd.exe", "/c", "x ${{ inputs.x }}"]"#
            ))
            .is_err()
        );
        assert!(r.validate(&t(r#"argv = ["${{ inputs.p }}"]"#)).is_err());
        // Wrappers, interpreters and a shell anywhere in argv: templating refused.
        for argv in [
            r#"["env", "sh", "-c", "echo ${{ event.question }}"]"#,
            r#"["/usr/bin/nice", "bash", "-c", "${{ inputs.x }}"]"#,
            r#"["sudo", "-u", "x", "${{ inputs.x }}"]"#,
            r#"["timeout", "5", "${{ inputs.x }}"]"#,
            r#"["xargs", "${{ inputs.x }}"]"#,
            r#"["busybox", "sh", "-c", "${{ inputs.x }}"]"#,
            r#"["python3", "-c", "print('${{ inputs.x }}')"]"#,
            r#"["python3.12", "-c", "${{ inputs.x }}"]"#,
            r#"["node", "-e", "${{ inputs.x }}"]"#,
            r#"["perl", "-e", "${{ inputs.x }}"]"#,
            r#"["ruby", "-e", "${{ inputs.x }}"]"#,
            r#"["osascript", "-e", "${{ inputs.x }}"]"#,
            r#"["ssh", "host", "${{ inputs.x }}"]"#,
            r#"["CMD.EXE", "/c", "${{ inputs.x }}"]"#,
            r#"["powershell", "-Command", "${{ inputs.x }}"]"#,
            r#"["wsl", "${{ inputs.x }}"]"#,
            r#"["awk", "${{ inputs.x }}"]"#,
            r#"["tool", "--via", "/bin/zsh", "${{ inputs.x }}"]"#,
        ] {
            let e = r.validate(&t(&format!("argv = {argv}"))).unwrap_err();
            assert!(e.contains("refused"), "{argv}: {e}");
            let e = r
                .validate(&t(&format!("argv = [\"x\"]\nargv_unix = {argv}")))
                .unwrap_err();
            assert!(e.contains("refused"), "{argv}: {e}");
        }
        // Without templates these programs are fine (explicit scripts in a trusted file).
        assert!(
            r.validate(&t(r#"argv = ["env", "sh", "-c", "ls | wc -l"]"#))
                .is_ok()
        );
        assert!(
            r.validate(&t(r#"argv = ["git", "fetch", "--", "${{ inputs.x }}"]"#))
                .is_ok()
        );
        assert!(r.validate(&t(r#"argv = []"#)).is_err());
        assert!(r.validate(&t(r#"argv_windows = ["x"]"#)).is_err() != cfg!(windows));
        assert!(
            r.validate(&t(r#"argv = ["x"]
env = { "BAD-NAME" = "1" }"#))
                .is_err()
        );
        assert!(
            r.validate(&t(r#"argv = ["x"]
bogus = 1"#))
                .is_err()
        );
    }
    #[test]
    fn run_rendered_transport_values_refused() {
        let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let raw = v(&["git", "fetch", "--", "${{ inputs.r }}"]);
        let e = check_rendered(&raw, &v(&["git", "fetch", "--", "ext::sh -c id"])).unwrap_err();
        assert!(e.contains("transport"), "{e}");
        assert!(check_rendered(&raw, &v(&["git", "fetch", "--", "fd::3"])).is_err());
        assert!(check_rendered(&raw, &v(&["git", "fetch", "--", "https://h/r.git"])).is_ok());
        assert!(check_rendered(&raw, &v(&["git", "fetch", "--", "a:b"])).is_ok());
        // A literal transport is the author's choice.
        let lit = v(&["git", "fetch", "ext::x"]);
        assert!(check_rendered(&lit, &lit).is_ok());
    }
    #[test]
    fn templated_cwd_must_be_existing_dir_without_dotdot() {
        let t = Some("${{ inputs.dir }}");
        let d = std::env::temp_dir();
        assert!(check_cwd(t, d.to_str().unwrap()).is_ok());
        assert!(check_cwd(t, "/nonexistent-neil-dir").is_err());
        let up = format!("{}/..", d.display());
        assert!(check_cwd(t, &up).unwrap_err().contains(".."));
        // A literal cwd is the author's own.
        assert!(check_cwd(Some("/nonexistent-neil-dir"), "/nonexistent-neil-dir").is_ok());
    }
    #[test]
    fn run_rendered_options_and_reserved_names() {
        let v = |a: &[&str]| a.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let raw = v(&["git", "fetch", "${{ inputs.r }}"]);
        assert!(check_rendered(&raw, &v(&["git", "fetch", "origin"])).is_ok());
        let e =
            check_rendered(&raw, &v(&["git", "fetch", "--upload-pack=touch /tmp/x"])).unwrap_err();
        assert!(e.contains("option"), "{e}");
        // After a literal `--` a leading '-' is data.
        let raw = v(&["git", "fetch", "--", "${{ inputs.r }}"]);
        assert!(check_rendered(&raw, &v(&["git", "fetch", "--", "-x"])).is_ok());
        // A literal option prefix is the author's choice.
        let raw = v(&["gh", "--title=${{ inputs.t }}"]);
        assert!(check_rendered(&raw, &v(&["gh", "--title=x"])).is_ok());
        assert!(check_rendered(&raw, &v(&["gh"])).is_err());
        let r = Run;
        for k in [
            "NEIL_SECRET_X",
            "ANTHROPIC_API_KEY",
            "CLAUDE_CONFIG_DIR",
            "neil_x",
        ] {
            let e = r
                .validate(&t(&format!("argv = [\"x\"]\ninherit_env = [\"{k}\"]")))
                .unwrap_err();
            assert!(e.contains("reserved"), "{k}: {e}");
        }
        assert!(
            r.validate(&t(r#"argv = ["x"]
inherit_env = ["GOPATH"]"#))
                .is_ok()
        );
        for n in ["Bad", "a/b", "x--y", "x_-y", "", "-x"] {
            let src = format!("argv = [\"x\"]\nenv = {{ T = {{ secret = \"{n}\" }} }}");
            assert!(r.validate(&t(&src)).is_err(), "{n}");
        }
        assert!(
            r.validate(&t(r#"argv = ["x"]
env = { T = { secret = "gh-token" } }"#))
                .is_ok()
        );
    }
    #[test]
    fn gh_shapes() {
        let g = Gh;
        assert!(
            g.validate(&t(r#"action = "comment"
pr = "a/b#1""#))
                .is_err()
        );
        assert!(
            g.validate(&t(r#"action = "merge"
pr = "a/b#1""#))
                .is_err()
        );
        assert!(
            g.validate(&t(r#"action = "view"
pr = "a/b""#))
                .is_err()
        );
        assert!(g.is_write(&t(r#"action = "comment"
pr = "a/b#1"
body = "x""#)));
        assert!(!g.is_write(&t(r#"action = "checks"
pr = "a/b#1""#)));
    }
    #[test]
    fn wait_and_answer() {
        assert!(Wait.validate(&t(r#"for = "5m""#)).is_ok());
        assert!(
            Wait.validate(&t(r#"for = "5m"
until = "true""#))
                .is_err()
        );
        assert!(Wait.validate(&t(r#"until = "(""#)).is_err());
        assert!(
            Answer
                .validate(&t(r#"session = "s"
answer = "yes""#))
                .is_err()
        );
        assert!(
            Answer
                .validate(&t(r#"session = "s"
answer = "y"
when = "question.contains('tests')""#))
                .is_ok()
        );
    }
}

/// JSON Schema of one `[[step]]`: the common fields plus the params of each built-in kind
/// (`crates/neil-schema` writes it into docs/neil.schema.json).
#[cfg(feature = "schema")]
pub mod schema {
    use super::*;
    use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
    use serde_json::{Map, Value as J};

    fn params<T: JsonSchema>(g: &mut SchemaGenerator) -> Schema {
        T::json_schema(g)
    }

    /// The built-in kinds with their params schema, in registry order.
    pub fn kinds(g: &mut SchemaGenerator) -> Vec<(&'static str, &'static str, Schema)> {
        vec![
            (
                "claude",
                "Start a Claude Code session and wait until its turn ends.",
                params::<ClaudeP>(g),
            ),
            (
                "run",
                "Run a program by argv (no shell is added).",
                params::<RunP>(g),
            ),
            (
                "wait",
                "Wait a fixed time (`for`) or until a CEL condition (`until`) holds.",
                params::<WaitP>(g),
            ),
            (
                "answer",
                "Answer the pending prompt of a session this run started.",
                params::<AnswerP>(g),
            ),
            (
                "notify",
                "Show a desktop notification.",
                params::<NotifyP>(g),
            ),
            (
                "gh",
                "Read or write a GitHub pull request through the checked writer.",
                params::<GhP>(g),
            ),
        ]
    }

    fn common() -> Map<String, J> {
        let s = |d: &str| serde_json::json!({ "type": "string", "description": d });
        let mut m = Map::new();
        m.insert(
            "id".into(),
            s("Unique step id; outputs are `steps.<id>.outputs`."),
        );
        m.insert(
            "if".into(),
            s("CEL condition; the step is skipped when false."),
        );
        m.insert(
            "timeout".into(),
            s("Step time limit (`90s`, `10m`, `2h`); default `[defaults] timeout`."),
        );
        m.insert("retries".into(), serde_json::json!({ "type": "integer", "minimum": 0, "default": 0, "description": "Extra attempts after a failure." }));
        m.insert("backoff".into(), serde_json::json!({ "type": "string", "default": "10s", "description": "Wait between attempts." }));
        m.insert("continue_on_error".into(), serde_json::json!({ "type": "boolean", "default": false, "description": "Run the next steps even when this one fails." }));
        m
    }

    impl JsonSchema for crate::def::Step {
        fn schema_name() -> std::borrow::Cow<'static, str> {
            "Step".into()
        }
        fn json_schema(g: &mut SchemaGenerator) -> Schema {
            let names: Vec<&str> = kinds(g).iter().map(|k| k.0).collect();
            let mut branches: Vec<J> = kinds(g)
                .into_iter()
                .map(|(kind, about, p)| {
                    let mut p = p.to_value();
                    let o = p.as_object_mut().expect("params are an object");
                    let props = o
                        .entry("properties")
                        .or_insert_with(|| J::Object(Map::new()))
                        .as_object_mut()
                        .expect("properties");
                    for (k, v) in common() {
                        props.entry(k).or_insert(v);
                    }
                    props.insert(
                        "kind".into(),
                        serde_json::json!({
                            "const": kind,
                            "description": format!("Step kind (`{}`, or one a plugin adds). `{kind}`: {about}", names.join("`, `")),
                        }),
                    );
                    let req = o
                        .entry("required")
                        .or_insert_with(|| J::Array(vec![]))
                        .as_array_mut()
                        .expect("required");
                    req.insert(0, J::from("kind"));
                    req.insert(0, J::from("id"));
                    o.insert("title".into(), J::from(format!("kind = \"{kind}\"")));
                    o.insert("description".into(), J::from(about));
                    o.insert("additionalProperties".into(), J::Bool(false));
                    p
                })
                .collect();
            let mut props = common();
            props.insert(
                "kind".into(),
                serde_json::json!({ "type": "string", "not": { "enum": names }, "description": "A step kind added by a plugin; its params are checked by the plugin." }),
            );
            branches.push(serde_json::json!({
                "title": "plugin step kind",
                "type": "object",
                "required": ["id", "kind"],
                "properties": props,
            }));
            json_schema!({
                "type": "object",
                "description": "One `[[step]]`: `id`, `kind` and that kind's params. Steps run in order.",
                "oneOf": branches,
            })
        }
    }
}
