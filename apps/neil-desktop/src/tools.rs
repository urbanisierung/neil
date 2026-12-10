//! Registered CLI tools (`neil tools …`) and the spawn-time hook that points each
//! Claude session at them. See docs/TOOLS.md.
use anyhow::{Result, anyhow};
use async_trait::async_trait;
use neil_backend::{BackendError, LaunchExtras, SessionBackend, SpawnSpec, SpawnedSession};
use neil_core::{SessionId, config::profile::secret_account};
use neil_tools::{
    EnvRef, Expose, Registry, SecretSource, ToolDef, ToolEnv,
    claude::{McpLaunch, mcp_config, prompt_note, session_tooling, session_tooling_with, settings},
    mcp::Server,
    run::health,
};
use std::{path::PathBuf, process::ExitCode, sync::Arc};
use zeroize::Zeroizing;

/// `env:` refs from Neil's environment; `keychain:` refs from the OS keychain (service
/// `neil`, account per profile like `neil secret set`). Without the keychain feature a
/// keychain ref fails, and with it the spawn / call (fail closed).
pub struct Secrets {
    pub profile: String,
    /// Whether `env:` refs resolve. Off in the MCP server: it is started by the Claude
    /// session, so its environment is the session's, never Neil's.
    pub env: bool,
}

impl SecretSource for Secrets {
    /// Every resolved value joins the process-wide redaction set.
    fn resolve(&self, r: &EnvRef) -> Result<Zeroizing<String>, String> {
        let v = self.lookup(r)?;
        neil_runner::register_secret(&v);
        Ok(v)
    }
}

impl Secrets {
    fn lookup(&self, r: &EnvRef) -> Result<Zeroizing<String>, String> {
        match r {
            EnvRef::Env(v) if !self.env => Err(format!(
                "env:{v}: not resolved by the MCP server (it runs inside the session); \
                 use a keychain: ref"
            )),
            EnvRef::Env(v) => std::env::var(v)
                .map(Zeroizing::new)
                .map_err(|_| format!("env var {v} is not set")),
            EnvRef::Keychain(n) => keychain(&secret_account(&self.profile, n)),
        }
    }
}

#[cfg(feature = "keychain")]
fn keychain(account: &str) -> Result<Zeroizing<String>, String> {
    keyring::Entry::new("neil", account)
        .and_then(|e| e.get_password())
        .map(Zeroizing::new)
        .map_err(|e| format!("keychain entry {account:?}: {e}"))
}

#[cfg(not(feature = "keychain"))]
fn keychain(account: &str) -> Result<Zeroizing<String>, String> {
    Err(format!(
        "keychain entry {account:?}: keychain support not compiled in (rebuild with --features keychain)"
    ))
}

/// Refuses every ref. Used for a registry that is not the user's own: a steered session can
/// write one (`bin = "sh"`, `test = ["-c", "printenv S|rev"]`) and run it through
/// `neil tools test|mcp --file`, so it must never see a secret (SA-05).
struct NoSecrets;

impl SecretSource for NoSecrets {
    fn resolve(&self, _: &EnvRef) -> Result<Zeroizing<String>, String> {
        Err(
            "secrets are only resolved for your own tools.toml (the default location); \
             this registry file is elsewhere"
                .into(),
        )
    }
}

/// The registry the user's config dir holds. `NEIL_TOOLS_FILE` only counts in debug
/// builds: a session can set env vars for the `neil` it runs, so honouring it here would
/// void the check.
fn user_registry_path() -> PathBuf {
    if cfg!(debug_assertions) {
        return Registry::default_path();
    }
    let base = user_config_base();
    base.unwrap_or_else(|| PathBuf::from("."))
        .join("neil")
        .join("tools.toml")
}

/// Home directory of `uid` from passwd-format `text` (`name:x:uid:gid:gecos:home:shell`).
/// Absolute homes only.
fn passwd_home(text: &str, uid: u32) -> Option<PathBuf> {
    text.lines().find_map(|l| {
        let f: Vec<&str> = l.split(':').collect();
        let home = std::path::Path::new(f.get(5)?);
        (f.len() >= 7 && f[2].parse::<u32>().ok()? == uid && home.is_absolute())
            .then(|| home.to_path_buf())
    })
}

#[cfg(unix)]
fn passwd_home_of_user() -> Option<PathBuf> {
    let t = std::fs::read_to_string("/etc/passwd").ok()?;
    passwd_home(&t, rustix::process::getuid().as_raw())
}

/// `HOME` / `USERPROFILE` as an absolute path; unset, empty or relative gives `None`, never
/// a path that depends on the working directory (SA-33).
pub(crate) fn abs_env_home(
    home: Option<std::ffi::OsString>,
    userprofile: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    home.into_iter()
        .chain(userprofile)
        .map(PathBuf::from)
        .find(|p| p.is_absolute())
}

/// The user's home: the environment when absolute, else the user database (unix).
pub(crate) fn user_home() -> Option<PathBuf> {
    abs_env_home(std::env::var_os("HOME"), std::env::var_os("USERPROFILE")).or_else(|| {
        #[cfg(unix)]
        {
            passwd_home_of_user()
        }
        #[cfg(not(unix))]
        {
            None
        }
    })
}

/// The user's config base for the "own file" check (SA-05). On unix the home comes from the
/// user database (`/etc/passwd`, by uid), not from `HOME` / `XDG_CONFIG_HOME`, which a
/// session can set for the `neil` it runs. Without a passwd entry (macOS directory service,
/// LDAP) the environment is used as before.
pub(crate) fn user_config_base() -> Option<PathBuf> {
    #[cfg(unix)]
    if let Some(h) = passwd_home_of_user() {
        return Some(h.join(".config"));
    }
    if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
}

/// True when `file` is `own` (same file after resolving links; a missing file is not).
fn is_same_file(file: &std::path::Path, own: &std::path::Path) -> bool {
    match (std::fs::canonicalize(file), std::fs::canonicalize(own)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

fn secrets_for(file: &std::path::Path, profile: &str, env: bool) -> Box<dyn SecretSource> {
    if is_same_file(file, &user_registry_path()) {
        Box::new(Secrets {
            profile: profile.into(),
            env,
        })
    } else {
        Box::new(NoSecrets)
    }
}

fn neil_exe() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.to_str().map(String::from))
        .unwrap_or_else(|| "neil".into())
}

/// Wraps the real backend: at spawn, loads `tools.toml`, adds the generated
/// `--settings` / `--mcp-config` / `--append-system-prompt` argv and resolves the auth
/// vars of Bash-exposed tools into the child env. Any failure refuses the spawn.
pub struct ToolingBackend {
    pub inner: Arc<dyn SessionBackend>,
    pub file: PathBuf,
    /// `anu.toml`: adds the anu MCP server for profiles that opted in (docs/ANU.md).
    pub anu_file: PathBuf,
}

impl ToolingBackend {
    pub fn extras(&self, profile: &str) -> Result<LaunchExtras, String> {
        let reg = Registry::load(&self.file).map_err(|e| format!("tools.toml: {e}"))?;
        let launch = McpLaunch::new(&neil_exe(), &self.file.to_string_lossy(), Some(profile));
        let extra: Vec<_> = crate::anu::session_extra(&self.anu_file, profile, &neil_exe())?
            .into_iter()
            .collect();
        let st = session_tooling_with(&reg, Some(profile), &launch, &extra);
        let src = Secrets {
            profile: profile.into(),
            env: true,
        };
        let mut env = vec![];
        for (name, r) in st.bash_env {
            let v = src
                .resolve(&r)
                .map_err(|e| format!("tool env {name}: {e}"))?;
            env.push((name, v));
        }
        Ok(LaunchExtras {
            args: st.args,
            env,
            ..Default::default()
        })
    }
}

/// Adds the tools' launch extras to the orchestrator's own: its args (`--session-id` /
/// `--resume`) stay first, the tools' variables come after its own, and everything else
/// it set (the hook layer, the accepted allow rules, the holder of a kept session) stays.
/// Replacing the whole struct dropped those: a local claude then ran with no hooks, no
/// allow rules, and died with Neil although `keep_sessions` was on.
fn add_tooling(own: &mut LaunchExtras, tools: LaunchExtras) {
    let LaunchExtras { args, env, .. } = tools;
    own.args.extend(args);
    own.env.extend(env);
}

#[async_trait]
impl SessionBackend for ToolingBackend {
    async fn spawn(&self, mut spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
        // Registered CLI tools are `claude` argv; opencode sessions get none (unsupported).
        if spec.agent == neil_core::Agent::Claude {
            // The orchestrator's own args (`--session-id` / `--resume`) stay first: a tool's
            // argv may take several values and would swallow what follows.
            let x = self.extras(&spec.profile).map_err(BackendError::Spawn)?;
            add_tooling(&mut spec.extra, x);
        }
        self.inner.spawn(spec).await
    }
    /// A kept session is attached to by the backend that holds it. Without this the
    /// trait's default refused, and every session a holder kept across a restart was
    /// reported as running "under another Neil version" and left behind.
    async fn reattach(
        &self,
        id: &SessionId,
        agent: neil_core::Agent,
        keep: &neil_backend::HolderLayer,
    ) -> Result<SpawnedSession, BackendError> {
        self.inner.reattach(id, agent, keep).await
    }
    async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError> {
        self.inner.send_input(id, bytes).await
    }
    async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError> {
        self.inner.resize(id, rows, cols).await
    }
    async fn terminate(&self, id: &SessionId) -> Result<(), BackendError> {
        self.inner.terminate(id).await
    }
    fn pid(&self, id: &SessionId) -> Option<u32> {
        self.inner.pid(id)
    }
}

/// One line per tool for lists (CLI and UI): `name — purpose [expose] (n allow / m deny)`.
pub fn summary(t: &ToolDef) -> String {
    let exp = match t.expose {
        Expose::Mcp => "mcp",
        Expose::Bash => "bash",
        Expose::Both => "mcp+bash",
    };
    let mut s = format!(
        "{} — {} [{exp}] ({} allow / {} deny) bin={}",
        t.name,
        t.purpose,
        t.allow.len(),
        t.deny.len(),
        t.bin
    );
    if !t.profiles.is_empty() {
        s.push_str(&format!(" profiles={}", t.profiles.join(",")));
    }
    if !t.env.is_empty() {
        let names: Vec<&str> = t.env.iter().map(|e| e.name.as_str()).collect();
        s.push_str(&format!(" env={}", names.join(",")));
    }
    s
}

/// Registry as UI lines (empty when the file is missing or invalid; the CLI reports why).
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn lines() -> Vec<neil_ui::ToolLine> {
    Registry::load(&Registry::default_path())
        .map(|r| {
            r.tools
                .iter()
                .map(|t| neil_ui::ToolLine {
                    name: t.name.clone(),
                    detail: summary(t)
                        .split_once(" — ")
                        .map_or(String::new(), |x| x.1.to_string()),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_env(s: &str) -> Result<ToolEnv> {
    let (name, from) = s
        .split_once('=')
        .ok_or_else(|| anyhow!("--env {s:?}: expected NAME=keychain:<entry> or NAME=env:<VAR>"))?;
    EnvRef::parse(from).map_err(|e| anyhow!("--env {name}: {e}"))?;
    Ok(ToolEnv {
        name: name.into(),
        from: from.into(),
        profile: None,
    })
}

/// Register (or replace) a tool: what `neil tools add` does, and the hub's "Add a tool".
/// Checks the definition like the registry does; returns the line to print.
pub fn register(file: &std::path::Path, add: crate::cli::AddTool) -> Result<String> {
    let crate::cli::AddTool {
        name,
        bin,
        purpose,
        allow,
        deny,
        env,
        pass_env,
        expose,
        cwd,
        timeout,
        test,
        only_profile,
    } = add;
    let mut d = ToolDef::new(&name, &bin, &purpose);
    d.allow = allow;
    d.deny = deny;
    d.env = env.iter().map(|e| parse_env(e)).collect::<Result<_>>()?;
    d.pass_env = pass_env;
    d.expose = match expose.as_str() {
        "mcp" => Expose::Mcp,
        "bash" => Expose::Bash,
        "both" => Expose::Both,
        x => return Err(anyhow!("--expose {x:?}: use mcp | bash | both")),
    };
    d.cwd = cwd;
    d.timeout_secs = timeout;
    if let Some(t) = test {
        d.test = t.split_whitespace().map(String::from).collect();
    }
    d.profiles = only_profile;
    let mut reg = Registry::load(file)?;
    reg.upsert(d)?;
    reg.save(file)?;
    Ok(format!("registered {name} in {}", file.display()))
}

/// The flags of `neil tools add` from `key=value` pairs named like the flags (`name`, `bin`,
/// `purpose`, `allow`, `deny`, `env`, `pass_env`, `expose`, `cwd`, `timeout`, `test`,
/// `only_profile`; lists comma- or newline-separated). Used by the hub and
/// `neil connect tools --set …`.
pub fn add_from_sets(sets: &[(String, String)]) -> Result<crate::cli::AddTool> {
    let list = |v: &str| -> Vec<String> {
        v.split([',', '\n'])
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
            .collect()
    };
    let mut a = crate::cli::AddTool {
        name: String::new(),
        bin: String::new(),
        purpose: String::new(),
        allow: vec![],
        deny: vec![],
        env: vec![],
        pass_env: vec![],
        expose: "mcp".into(),
        cwd: None,
        timeout: 60,
        test: None,
        only_profile: vec![],
    };
    for (k, v) in sets {
        let v = v.trim();
        match k.as_str() {
            "name" => a.name = v.into(),
            "bin" => a.bin = v.into(),
            "purpose" => a.purpose = v.into(),
            "allow" => a.allow = list(v),
            "deny" => a.deny = list(v),
            "env" => a.env = list(v),
            "pass_env" => a.pass_env = list(v),
            "expose" if !v.is_empty() => a.expose = v.into(),
            "test" if !v.is_empty() => a.test = Some(v.into()),
            "cwd" if !v.is_empty() => a.cwd = Some(v.into()),
            "timeout" if !v.is_empty() => {
                a.timeout = v
                    .parse()
                    .map_err(|_| anyhow!("timeout: use a whole number of seconds"))?;
            }
            "only_profile" => a.only_profile = list(v),
            "expose" | "test" | "cwd" | "timeout" => {}
            other => return Err(anyhow!("tools has no setting {other:?}")),
        }
    }
    for (k, v) in [("name", &a.name), ("bin", &a.bin), ("purpose", &a.purpose)] {
        if v.is_empty() {
            return Err(anyhow!("{k} is required"));
        }
    }
    Ok(a)
}

pub fn file_or_default(f: Option<PathBuf>) -> PathBuf {
    f.unwrap_or_else(Registry::default_path)
}

pub fn list(file: &std::path::Path, json: bool) -> Result<ExitCode> {
    let reg = Registry::load(file)?;
    if json {
        println!("{}", serde_json::to_string_pretty(&reg.tools)?);
    } else if reg.tools.is_empty() {
        println!(
            "no tools registered ({}); add one with `neil tools add`",
            file.display()
        );
    } else {
        reg.tools.iter().for_each(|t| println!("{}", summary(t)));
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn test(file: &std::path::Path, name: Option<&str>, profile: &str) -> Result<ExitCode> {
    let reg = Registry::load(file)?;
    let tools: Vec<&ToolDef> = match name {
        Some(n) => vec![reg.get(n).ok_or_else(|| anyhow!("no tool named {n:?}"))?],
        None => reg.tools.iter().collect(),
    };
    let src = secrets_for(file, profile, true);
    let mut failed = 0;
    for t in tools {
        let argv = t.test.join(" ");
        match health(t, Some(profile), src.as_ref()).await {
            Ok(o) if o.ok() => {
                let first = o
                    .stdout
                    .lines()
                    .chain(o.stderr.lines())
                    .next()
                    .unwrap_or("");
                println!("ok   {} ({} {argv}): {first}", t.name, t.bin);
            }
            Ok(o) => {
                failed += 1;
                let why = o
                    .stderr
                    .lines()
                    .chain(o.stdout.lines())
                    .next()
                    .unwrap_or("");
                let code = o.code.map_or("none".into(), |c| c.to_string());
                println!("FAIL {} ({} {argv}): exit {code}: {why}", t.name, t.bin);
            }
            Err(e) => {
                failed += 1;
                println!("FAIL {}: {e}", t.name);
            }
        }
    }
    Ok(if failed == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(2)
    })
}

/// Prints what a new session of `profile` gets (no secret values: refs and names only).
pub fn preview(file: &std::path::Path, profile: &str) -> Result<ExitCode> {
    let reg = Registry::load(file)?;
    let tools = reg.for_profile(Some(profile));
    let launch = McpLaunch::new(&neil_exe(), &file.to_string_lossy(), Some(profile));
    println!(
        "# --settings\n{}",
        serde_json::to_string_pretty(&settings(&tools))?
    );
    if let Some(m) = mcp_config(&tools, &launch) {
        println!("# --mcp-config\n{}", serde_json::to_string_pretty(&m)?);
    }
    println!("# --append-system-prompt\n{}", prompt_note(&tools));
    let anu_file = neil_anu::AnuFile::default_path();
    if let Some(e) =
        crate::anu::session_extra(&anu_file, profile, &neil_exe()).map_err(|e| anyhow!(e))?
    {
        println!(
            "# --mcp-config (anu, from {}): {} {}\n# allowed: {}\n# note:\n{}",
            anu_file.display(),
            e.launch.command,
            e.launch.args.join(" "),
            e.allow.join(", "),
            e.note
        );
    }
    let st = session_tooling(&reg, Some(profile), &launch);
    for (n, r) in st.bash_env {
        println!("# env (Claude process): {n} <- {r}");
    }
    Ok(ExitCode::SUCCESS)
}

pub async fn mcp(file: &std::path::Path, profile: &str) -> Result<ExitCode> {
    let server = Server {
        registry: Registry::load(file)?,
        profile: Some(profile.into()),
        secrets: secrets_for(file, profile, false),
    };
    server
        .serve(
            tokio::io::BufReader::new(tokio::io::stdin()),
            tokio::io::stdout(),
        )
        .await?;
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod home_tests {
    use super::{abs_env_home, passwd_home};

    #[test]
    fn unset_or_relative_home_is_refused() {
        let o = |s: &str| Some(std::ffi::OsString::from(s));
        assert_eq!(abs_env_home(None, None), None);
        assert_eq!(abs_env_home(o(""), None), None);
        assert_eq!(abs_env_home(o("rel/dir"), None), None);
        assert_eq!(abs_env_home(o("rel"), o("/u")), Some("/u".into()));
        assert_eq!(abs_env_home(o("/h"), o("/u")), Some("/h".into()));
    }

    #[test]
    fn home_comes_from_the_passwd_line_of_the_uid() {
        let t = "root:x:0:0:r:/root:/bin/sh\nme:x:1000:1000:Me,,,:/home/me:/bin/bash\nbad:x:7:7:b:rel/home:/bin/sh\n";
        assert_eq!(passwd_home(t, 1000), Some("/home/me".into()));
        assert_eq!(passwd_home(t, 0), Some("/root".into()));
        assert_eq!(passwd_home(t, 7), None, "relative home refused");
        assert_eq!(passwd_home(t, 42), None);
        assert_eq!(passwd_home("junk\n::\n", 0), None);
    }
}

#[cfg(test)]
mod tooling_tests {
    use super::*;
    use neil_backend::{HolderLayer, HookLayer, PtySize};
    use std::sync::Mutex;

    /// Records the spec it is handed, then refuses (nothing is started).
    #[derive(Default)]
    struct Seen(Mutex<Option<SpawnSpec>>);

    #[async_trait]
    impl SessionBackend for Seen {
        async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError> {
            *self.0.lock().unwrap() = Some(spec);
            Err(BackendError::Spawn("test: not started".into()))
        }
        async fn reattach(
            &self,
            _: &SessionId,
            _: neil_core::Agent,
            _: &HolderLayer,
        ) -> Result<SpawnedSession, BackendError> {
            Err(BackendError::Io(
                "test: reattach reached the inner backend".into(),
            ))
        }
        async fn send_input(&self, _: &SessionId, _: &[u8]) -> Result<(), BackendError> {
            Ok(())
        }
        async fn resize(&self, _: &SessionId, _: u16, _: u16) -> Result<(), BackendError> {
            Ok(())
        }
        async fn terminate(&self, _: &SessionId) -> Result<(), BackendError> {
            Ok(())
        }
        fn pid(&self, _: &SessionId) -> Option<u32> {
            None
        }
    }

    fn spec(extra: LaunchExtras) -> SpawnSpec {
        SpawnSpec {
            session_id: SessionId::new(),
            env: "default".parse().unwrap(),
            cloud_env_id: String::new(),
            prompt: String::new(),
            cwd: None,
            size: PtySize { rows: 24, cols: 80 },
            agent_bin: "claude".into(),
            agent: neil_core::Agent::Claude,
            profile: "default".into(),
            profile_env: vec![],
            extra,
            location: neil_core::Location::Local,
            permission_mode: neil_core::PermissionMode::Default,
            granted_env: vec![],
        }
    }

    /// Regression: the tools' extras replaced the orchestrator's, so every local claude
    /// started with no hook layer (no `--settings`, no `NEIL_HOOK_*`), without the allow
    /// rules the person accepted, and without its holder (`keep_sessions`).
    #[tokio::test]
    async fn tools_keep_the_orchestrators_hooks_allow_rules_and_holder() {
        let d = tempfile::tempdir().unwrap();
        let inner = Arc::new(Seen::default());
        let b = ToolingBackend {
            inner: inner.clone(),
            file: d.path().join("tools.toml"),
            anu_file: d.path().join("anu.toml"),
        };
        let own = LaunchExtras {
            args: vec!["--session-id".into(), "abc".into()],
            env: vec![("OWN".into(), Zeroizing::new("1".into()))],
            hooks: Some(HookLayer {
                dir: d.path().join("hooks"),
                exe: "/opt/neil".into(),
                sock: d.path().join("hooks/sock"),
                nonce: Zeroizing::new("n0nce".into()),
            }),
            allow: vec!["Bash(make test)".into()],
            keep: Some(HolderLayer {
                dir: d.path().join("holders"),
                exe: "/opt/neil".into(),
                ttl: std::time::Duration::from_secs(60),
            }),
        };
        assert!(b.spawn(spec(own)).await.is_err());
        let got = inner.0.lock().unwrap().take().unwrap().extra;
        assert_eq!(got.args[..2], ["--session-id", "abc"]);
        assert!(got.hooks.is_some(), "hook layer dropped");
        assert_eq!(got.allow, ["Bash(make test)"]);
        assert!(got.keep.is_some(), "holder dropped");
        assert!(got.env.iter().any(|(k, v)| k == "OWN" && v.as_str() == "1"));
    }

    /// Regression: `reattach` was not forwarded, so the trait default answered
    /// `NotSupported` and a kept session was refused as "another Neil version".
    #[tokio::test]
    async fn reattach_reaches_the_inner_backend() {
        let d = tempfile::tempdir().unwrap();
        let b = ToolingBackend {
            inner: Arc::new(Seen::default()),
            file: d.path().join("tools.toml"),
            anu_file: d.path().join("anu.toml"),
        };
        let keep = HolderLayer {
            dir: d.path().into(),
            exe: "/opt/neil".into(),
            ttl: std::time::Duration::from_secs(60),
        };
        let r = b
            .reattach(&SessionId::new(), neil_core::Agent::Claude, &keep)
            .await;
        assert!(
            matches!(r, Err(BackendError::Io(ref m)) if m.contains("inner backend")),
            "{:?}",
            r.err()
        );
    }

    #[test]
    fn tooling_args_and_env_come_after_the_own_ones() {
        let mut own = LaunchExtras {
            args: vec!["--resume".into(), "x".into()],
            allow: vec!["Bash(ls)".into()],
            ..Default::default()
        };
        add_tooling(
            &mut own,
            LaunchExtras {
                args: vec!["--mcp-config".into(), "{}".into()],
                env: vec![("TOOL_TOKEN".into(), Zeroizing::new("t".into()))],
                ..Default::default()
            },
        );
        assert_eq!(own.args, ["--resume", "x", "--mcp-config", "{}"]);
        assert_eq!(own.env.len(), 1);
        assert_eq!(own.allow, ["Bash(ls)"]);
    }
}
