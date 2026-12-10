//! Integrations, app side (docs/design/integrations-onboarding.md §4–§8): gathers
//! [`Facts`] (detection, config, secret *presence*, files on disk), runs live tests, stores
//! and forgets secrets in the OS keychain, edits `neil.toml` through `onboard::write`, and
//! drives `neil connect`.
//!
//! The functions here are the hooks the hub (GUI) calls: [`reports`], [`test`], [`save`],
//! [`set_secret`], [`forget_secret`], [`set_enabled`]; [`Hooks`] bundles them as
//! `Arc<dyn Fn>` closures and [`Hooks::fixture`] is a fake for the demo.
//!
//! A secret value is only ever held in a `Zeroizing` buffer between the prompt (or stdin)
//! and the keychain call. It never reaches a [`Report`], a [`TestOutcome`], a log or stdout.

use crate::{cli::ConnectArgs, wire};
use neil_core::config::{
    Config, ValidateCtx, expand_home,
    profile::{secret_account, secret_env_var},
    user_config_path, validate,
};
use neil_core::integrations::{
    self as ig, AnuFacts, AnuIdentityFacts, BackupFacts, ClaudeFacts, Facts, Features, FieldKind,
    Fix, GhFacts, GhState, Id, NarroFacts, PluginFacts, Report, SecretSource, Shape, Status,
    TestOutcome, ToolFacts, ToolSecretFacts, ToolsFacts, WebFacts, WorkflowFacts, WorkflowFile,
    WorkflowSecret, spec,
};
use neil_core::onboard::{
    AUTH_TIMEOUT, Claude, ClaudeRun, Limits, Login, Probe, SystemProbe, claude_login,
    detect_claude,
    write::{self, Edits, Mode},
};
use std::{
    io::{BufRead, Read, Write as _},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

// ---------- context ----------

/// Where things are. Cheap to clone; every hook re-reads the files, so a hub that stays
/// open sees edits made elsewhere.
#[derive(Clone, Debug)]
pub struct Ctx {
    /// Config layers, weakest first.
    pub paths: Vec<PathBuf>,
    /// `--config`, the write target when given.
    pub explicit: Option<PathBuf>,
    /// `--profile`.
    pub profile_flag: Option<String>,
    pub tools_file: PathBuf,
    pub anu_file: PathBuf,
}

impl Ctx {
    pub fn new(explicit: Option<&Path>, profile: Option<&str>) -> Self {
        Self {
            paths: wire::config_paths(explicit),
            explicit: explicit.map(Path::to_path_buf),
            profile_flag: profile.map(str::to_string),
            tools_file: neil_tools::Registry::default_path(),
            anu_file: neil_anu::AnuFile::default_path(),
        }
    }

    /// The validated config, or every problem as text.
    pub fn config(&self) -> Result<Config, String> {
        wire::load_validated(&self.paths).map_err(|es| {
            es.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// The active profile: like the app when the config loads, else the flag,
    /// `NEIL_PROFILE`, `default`.
    pub fn profile(&self, cfg: &Config) -> String {
        wire::resolve_profile(cfg, self.profile_flag.as_deref())
            .ok()
            .or_else(|| self.profile_flag.clone())
            .or_else(|| std::env::var(neil_core::config::PROFILE_ENV).ok())
            .filter(|p| neil_core::config::valid_profile_name(p))
            .unwrap_or_else(|| neil_core::config::DEFAULT_PROFILE.into())
    }

    /// The file `neil init` writes: `--config`, `NEIL_CONFIG`, the user config.
    pub fn target(&self) -> Option<PathBuf> {
        let env = |k: &str| std::env::var_os(k);
        self.explicit
            .clone()
            .or_else(|| {
                env("NEIL_CONFIG")
                    .filter(|v| !v.is_empty())
                    .map(PathBuf::from)
            })
            .or_else(|| user_config_path(&env))
    }
}

fn home() -> PathBuf {
    // Never relative (SA-33); with no home at all `/` (nothing is created there).
    crate::tools::user_home().unwrap_or_else(|| PathBuf::from("/"))
}

// ---------- secrets: presence, store, forget ----------

/// Whether the keychain holds `account` (service `neil`). The value is dropped at once.
#[cfg(feature = "keychain")]
fn keychain_has(account: &str) -> bool {
    keyring::Entry::new("neil", account)
        .and_then(|e| e.get_password())
        .map(Zeroizing::new)
        .is_ok()
}
#[cfg(not(feature = "keychain"))]
fn keychain_has(_: &str) -> bool {
    false
}

#[cfg(feature = "keychain")]
fn keychain_store(account: &str, value: &str) -> Result<(), String> {
    keyring::Entry::new("neil", account)
        .and_then(|e| e.set_password(value))
        .map_err(|e| format!("keychain entry {account:?}: {e}"))
}
#[cfg(not(feature = "keychain"))]
fn keychain_store(_: &str, _: &str) -> Result<(), String> {
    Err("this build has no keychain support".into())
}

#[cfg(feature = "keychain")]
fn keychain_delete(account: &str) -> Result<bool, String> {
    match keyring::Entry::new("neil", account).and_then(|e| e.delete_credential()) {
        Ok(()) => Ok(true),
        Err(keyring::Error::NoEntry) => Ok(false),
        Err(e) => Err(format!("keychain entry {account:?}: {e}")),
    }
}
#[cfg(not(feature = "keychain"))]
fn keychain_delete(_: &str) -> Result<bool, String> {
    Err("this build has no keychain support".into())
}

fn env_set(var: &str) -> bool {
    std::env::var_os(var).is_some_and(|v| !v.is_empty())
}

/// Presence of a workflow-style secret: `NEIL_SECRET_<NAME>[__<PROFILE>]`, else the keychain.
fn named_secret(profile: &str, name: &str) -> Option<SecretSource> {
    if let Some(v) = secret_env_var(profile, name).filter(|v| env_set(v)) {
        return Some(SecretSource::Env { var: v });
    }
    let account = secret_account(profile, name);
    keychain_has(&account).then_some(SecretSource::Keychain { account })
}

/// One secret a card can ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretTarget {
    /// Keychain secret name (`anu-me`, `gh-token`); the account is per profile.
    pub name: String,
    pub label: String,
    pub shape: Shape,
    pub present: Option<SecretSource>,
    /// The environment variable to set instead when there is no keychain.
    pub env_var: Option<String>,
    /// `false` when Neil reads it from an `env:` reference only (it cannot be stored).
    pub storable: bool,
    pub create_link: String,
    pub create_command: String,
    pub scopes: Vec<String>,
}

fn target_from(
    id: Id,
    name: String,
    present: Option<SecretSource>,
    env_var: Option<String>,
) -> SecretTarget {
    let s = &spec(id).secrets[0];
    SecretTarget {
        name,
        label: s.label.into(),
        shape: s.shape,
        present,
        env_var,
        storable: true,
        create_link: s.create_link(),
        create_command: s.create_command.into(),
        scopes: s.scopes.iter().map(|x| x.to_string()).collect(),
    }
}

/// The secrets `id` uses (narrowed to one tool / identity / secret name by `entry`).
pub fn secrets(ctx: &Ctx, id: Id, entry: Option<&str>) -> Result<Vec<SecretTarget>, String> {
    let cfg = ctx.config().unwrap_or_default();
    let profile = ctx.profile(&cfg);
    let f = gather_with(ctx, &cfg, &profile, false);
    Ok(match id {
        Id::Anu => f
            .anu
            .identities
            .iter()
            .filter(|i| entry.is_none_or(|e| e == i.name))
            .map(|i| {
                let mut s = target_from(
                    id,
                    neil_anu::secret_name(&i.name),
                    i.key.clone(),
                    Some(i.env_var.clone()),
                );
                s.label = format!("anu API key of {}", i.name);
                s
            })
            .collect(),
        Id::Tools => f
            .tools
            .tools
            .iter()
            .filter(|t| entry.is_none_or(|e| e == t.name))
            .flat_map(|t| {
                t.secrets.iter().map(move |s| {
                    let (name, env_var, storable) = match s.reference.split_once(':') {
                        Some(("keychain", n)) => (n.to_string(), None, true),
                        Some((_, v)) => (v.to_string(), Some(v.to_string()), false),
                        None => (s.reference.clone(), None, false),
                    };
                    let mut x = target_from(id, name, s.present.clone(), env_var);
                    x.label = format!("{} {}", t.name, s.var);
                    x.storable = storable;
                    x
                })
            })
            .collect(),
        Id::Workflows => {
            let mut v: Vec<SecretTarget> = vec![];
            for s in f.workflows.files.iter().flat_map(|w| &w.secrets) {
                if entry.is_some_and(|e| e != s.name) || v.iter().any(|x| x.name == s.name) {
                    continue;
                }
                let mut x = target_from(
                    id,
                    s.name.clone(),
                    s.present.clone(),
                    Some(s.env_var.clone()),
                );
                x.label = format!("Workflow secret {}", s.name);
                v.push(x);
            }
            v
        }
        _ => vec![],
    })
}

fn no_keychain_message(t: &SecretTarget) -> String {
    match &t.env_var {
        Some(v) => format!(
            "This build has no keychain, so nothing is stored. Set {v} in the environment Neil \
             starts from instead."
        ),
        None => "This build has no keychain, so nothing is stored (rebuild with --features \
                 keychain)."
            .into(),
    }
}

/// Store a secret in the OS keychain after checking its shape. `name` is one of
/// [`secrets`]' names. Returns what to tell the user;
/// never the value.
///
/// # Errors
/// Unknown name, refused shape, no keychain in this build, keychain failure.
pub fn set_secret(ctx: &Ctx, id: Id, name: &str, value: &str) -> Result<String, String> {
    let cfg = ctx.config()?;
    let profile = ctx.profile(&cfg);
    let targets = secrets(ctx, id, None)?;
    let t = targets.iter().find(|t| t.name == name).ok_or_else(|| {
        let names: Vec<&str> = targets.iter().map(|t| t.name.as_str()).collect();
        if names.is_empty() {
            format!("{id} has no secret to store")
        } else {
            format!("{id} has no secret {name:?} (one of: {})", names.join(", "))
        }
    })?;
    ig::check_shape(t.shape, value).map_err(|e| e.to_string())?;
    if !t.storable {
        return Err(format!(
            "{} is read from the environment variable {}; set it there",
            t.label,
            t.env_var.as_deref().unwrap_or("?")
        ));
    }
    if !cfg!(feature = "keychain") {
        return Err(no_keychain_message(t));
    }
    let account = secret_account(&profile, &t.name);
    keychain_store(&account, value.trim())?;
    Ok(format!("{} stored in the keychain", t.label))
}

/// Delete a stored secret (`name` as in [`set_secret`]; `None`: the only/first stored one).
///
/// # Errors
/// Nothing to forget, no keychain in this build, keychain failure.
pub fn forget_secret(ctx: &Ctx, id: Id, name: Option<&str>) -> Result<String, String> {
    let cfg = ctx.config().unwrap_or_default();
    let profile = ctx.profile(&cfg);
    let targets = secrets(ctx, id, None)?;
    let t = match name {
        Some(n) => targets
            .iter()
            .find(|t| t.name == n || neil_anu::secret_name(n) == t.name),
        None => targets
            .iter()
            .find(|t| matches!(t.present, Some(SecretSource::Keychain { .. })))
            .or(targets.first()),
    }
    .ok_or_else(|| format!("{id} has no stored secret"))?;
    if !cfg!(feature = "keychain") {
        return Err("this build has no keychain support; nothing is stored".into());
    }
    let account = secret_account(&profile, &t.name);
    Ok(if keychain_delete(&account)? {
        format!("{} removed from the keychain", t.label)
    } else {
        format!("{} was not in the keychain", t.label)
    })
}

// ---------- facts ----------

fn features() -> Features {
    Features {
        keychain: cfg!(feature = "keychain"),
        os_notify: cfg!(feature = "os-notify"),
        gui: cfg!(feature = "gui"),
        web: cfg!(feature = "web"),
        plugins: cfg!(feature = "plugins"),
    }
}

/// Gather everything [`ig::assess`] needs. Blocking (at most a few seconds: `claude
/// --version`, `gh auth status`); never fails, never writes.
pub fn gather(ctx: &Ctx) -> Facts {
    let cfg = ctx.config().unwrap_or_default();
    let profile = ctx.profile(&cfg);
    gather_with(ctx, &cfg, &profile, true)
}

/// How a session of `profile` runs `claude` (program, environment, config folder).
fn claude_run_of(cfg: &Config, profile: &str, home: &Path) -> ClaudeRun {
    neil_core::onboard::claude_run(cfg, profile, home, std::env::vars())
}

/// The Slack connector's server name for `profile` (read only, like the hub); blocks on
/// `claude mcp list`, so call it off the UI thread.
#[cfg(feature = "app-handle")]
pub(crate) fn slack_server(cfg: &Config, profile: &str) -> Option<String> {
    let run = claude_run_of(cfg, profile, &home());
    slack_via(&SystemSlackSource, &run).map(|v| v.name)
}

fn gather_with(ctx: &Ctx, cfg: &Config, profile: &str, probes: bool) -> Facts {
    let p = SystemProbe;
    let home = home();
    let run = claude_run_of(cfg, profile, &home);
    let (claude, gh) = if probes {
        std::thread::scope(|s| {
            let c = s.spawn(|| claude_facts(&p, &run, &home));
            let g = s.spawn(|| gh_facts(&p, cfg));
            (c.join().unwrap_or_default(), g.join().unwrap_or_default())
        })
    } else {
        (ClaudeFacts::default(), GhFacts::default())
    };
    let data = wire::data_dir(cfg);
    Facts {
        features: features(),
        profile: profile.to_string(),
        config_file: ctx.target(),
        claude,
        gh,
        slack: ig::SlackFacts {
            via: if probes {
                slack_via(&SystemSlackSource, &run)
            } else {
                None
            },
        },
        notify: ig::NotifyFacts {
            enabled: cfg.notify.enabled,
        },
        anu: anu_facts(&p, &ctx.anu_file, profile),
        narro: narro_facts(&p, cfg, &home),
        tools: tools_facts(&p, &ctx.tools_file, profile),
        web: WebFacts {
            enabled: cfg.surface.web.enabled,
            port: cfg.surface.web.port,
        },
        plugins: plugin_facts(&data),
        workflows: workflow_facts(&data, profile),
        backup: backup_facts(cfg, &home),
        update: ig::UpdateFacts {
            auto: cfg.update.auto,
            current: env!("CARGO_PKG_VERSION").into(),
            latest: neil_update::read_cache(&neil_update::cache_path(&data)).latest,
        },
    }
}

/// Claude as a session of the profile runs it: its `claude_bin`, its environment (login).
fn claude_facts(p: &dyn Probe, run: &ClaudeRun, home: &Path) -> ClaudeFacts {
    let c = detect_claude(p, &run.bin, home, &Limits::default());
    let login = match &c {
        Claude::Found { path, .. } => {
            // Never a work folder (SA-11): same private folder as `claude mcp list`.
            let cwd = mcp_list_cwd(run);
            claude_login(
                p,
                path,
                Some(&run.env),
                cwd.as_deref(),
                &run.config_dir,
                AUTH_TIMEOUT,
            )
        }
        _ => Login::Unknown,
    };
    let configured = run.bin.clone();
    match c {
        Claude::Found { path, version, .. } => ClaudeFacts {
            checked: true,
            path: Some(path),
            version,
            login,
            configured,
            did_you_mean: None,
        },
        Claude::Missing { did_you_mean, .. } => ClaudeFacts {
            checked: true,
            login,
            configured,
            did_you_mean,
            ..ClaudeFacts::default()
        },
        Claude::Unknown => ClaudeFacts {
            configured,
            ..ClaudeFacts::default()
        },
    }
}

/// `Logged in to github.com account octocat (keyring)` / `… as octocat` → `octocat`.
fn gh_account(out: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let rest = l
            .split_once(" account ")
            .or_else(|| l.split_once(" as "))?
            .1;
        let name: String = rest
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        (!name.is_empty() && l.contains("Logged in")).then_some(name)
    })
}

fn gh_facts(_p: &dyn Probe, cfg: &Config) -> GhFacts {
    let has_source = cfg.source.iter().any(|s| s.kind == "github_pr");
    let Some(path) = SystemProbe.which("gh") else {
        return GhFacts {
            state: GhState::Missing,
            has_source,
            ..GhFacts::default()
        };
    };
    let (state, account) =
        match run_capture(&path, &["auth", "status"], Duration::from_millis(1500)) {
            Some((0, out)) => (GhState::Ready, gh_account(&out)),
            Some(_) => (GhState::NotLoggedIn, None),
            None => (GhState::Unknown, None),
        };
    GhFacts {
        state,
        path: Some(path),
        account,
        has_source,
    }
}

/// What the Slack detection reads: `claude mcp list` and Claude's JSON files. Injectable.
trait SlackSource {
    /// Output of `claude mcp list`; `None` when Claude is missing, fails or is too slow.
    /// Run with the profile's program and session environment.
    fn mcp_list(&self, run: &ClaudeRun) -> Option<String>;
    fn read(&self, path: &Path) -> Option<String>;
    fn cwd(&self) -> Option<PathBuf>;
}

struct SystemSlackSource;

/// Where `claude mcp list` runs: Claude's own config folder (private to the user, no project
/// files), else the profile's home; none of them exists: no check. Never a work folder.
/// Local-scope servers kept per work folder are read from `.claude.json` instead ("not
/// checked").
fn mcp_list_cwd(run: &ClaudeRun) -> Option<PathBuf> {
    [&run.config_dir, &run.home]
        .into_iter()
        .find(|d| d.is_dir())
        .cloned()
}

/// Largest Claude JSON file read (`.claude.json` grows with history, but 4 MiB is plenty).
const MAX_CLAUDE_JSON: u64 = 4 << 20;

/// A value of the expected type, else nothing (a wrong type never fails the whole file).
fn lenient<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    Ok(serde_json::from_value(v).ok())
}

#[derive(serde::Deserialize, serde::Serialize, Default)]
#[serde(default)]
struct SlimServer {
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    args: Option<Vec<String>>,
}

#[derive(serde::Deserialize, serde::Serialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct SlimScope {
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    mcp_servers: Option<std::collections::BTreeMap<String, SlimServer>>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    disabled_mcp_servers: Option<Vec<String>>,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    disabled_mcpjson_servers: Option<Vec<String>>,
}

#[derive(serde::Deserialize, serde::Serialize, Default)]
#[serde(default)]
struct SlimFile {
    #[serde(flatten)]
    top: SlimScope,
    #[serde(deserialize_with = "lenient", skip_serializing_if = "Option::is_none")]
    projects: Option<std::collections::BTreeMap<String, SlimScope>>,
}

/// Only what Slack detection needs from a Claude JSON file (server name, url / command /
/// args, the disabled lists, `projects.<dir>`), as JSON for `parse_mcp_json`. `env`,
/// `headers` and everything else are skipped while parsing and never held. `None` when it
/// is not JSON.
fn slim_mcp_json(r: impl std::io::Read) -> Option<String> {
    let f: SlimFile = serde_json::from_reader(r).ok()?;
    serde_json::to_string(&f).ok()
}

/// How long `claude mcp list` may take (it waits on each server's health check).
const MCP_LIST_TIMEOUT: Duration = Duration::from_secs(35);

impl SlackSource for SystemSlackSource {
    fn mcp_list(&self, run: &ClaudeRun) -> Option<String> {
        let bin = find_bin(&SystemProbe, &run.bin, &home())?;
        // `claude mcp list` checks each server's health itself; Neil adds no request. One
        // hung stdio server makes it wait about 30 s, so allow 35 s: every caller runs off
        // the UI thread (hub hooks on a blocking thread, `neil connect` / `neil doctor`).
        // Never in a work folder: a shared repository's `.mcp.json` could get its stdio
        // server started by the health check.
        let cwd = mcp_list_cwd(run)?;
        let cwd = Some(cwd.as_path());
        match run_capture_env(
            &bin,
            &["mcp", "list"],
            Some(&run.env),
            cwd,
            MCP_LIST_TIMEOUT,
        ) {
            Some((0, out)) => Some(out),
            _ => None,
        }
    }
    fn read(&self, path: &Path) -> Option<String> {
        // Refuse anything odd; read through the typed filter, so `env` / `headers` (tokens)
        // never sit in memory as values (SA-33).
        let m = std::fs::metadata(path).ok()?;
        if !(m.is_file() && m.len() <= MAX_CLAUDE_JSON) {
            return None;
        }
        let f = std::fs::File::open(path).ok()?;
        slim_mcp_json(std::io::Read::take(
            std::io::BufReader::new(f),
            MAX_CLAUDE_JSON,
        ))
    }
    fn cwd(&self) -> Option<PathBuf> {
        std::env::current_dir().ok()
    }
}

/// Slack through Claude: a Slack MCP server / connector Claude Code has. `claude mcp list`
/// first (health, and connectors that have no file), then the config files:
/// `.claude.json` (its `projects.<dir>` entries inside the profile's work folders, where
/// `claude mcp add` keeps a local-scope server), the Claude config dir's `settings.json`
/// (both of the active profile), and `.mcp.json` and `.claude/settings*.json` of the first
/// work folder and of the working directory. Reads only; never a value or header.
fn slack_via(src: &dyn SlackSource, run: &ClaudeRun) -> Option<ig::SlackVia> {
    let cwd = src.cwd();
    // The folders a local session may run in (`local_roots`), and Neil's own.
    let mut roots: Vec<PathBuf> = if run.work_dirs.is_empty() {
        vec![run.home.clone()]
    } else {
        run.work_dirs.clone()
    };
    roots.extend(cwd.clone());
    let root_refs: Vec<&Path> = roots.iter().map(PathBuf::as_path).collect();
    let mut project_dirs: Vec<PathBuf> = run.work_dirs.first().cloned().into_iter().collect();
    if let Some(c) = &cwd
        && !project_dirs.contains(c)
    {
        project_dirs.push(c.clone());
    }
    let cli = src
        .mcp_list(run)
        .map(|o| ig::parse_mcp_list(&o))
        .unwrap_or_default();
    let json_label = if run.claude_json == run.home.join(".claude.json") {
        "~/.claude.json"
    } else {
        "Claude .claude.json"
    };
    let mut files: Vec<(String, PathBuf)> = vec![
        (json_label.into(), run.claude_json.clone()),
        (
            "Claude settings.json".into(),
            run.config_dir.join("settings.json"),
        ),
    ];
    for c in &project_dirs {
        files.push((".mcp.json".into(), c.join(".mcp.json")));
        files.push((
            ".claude/settings.json".into(),
            c.join(".claude/settings.json"),
        ));
        files.push((
            ".claude/settings.local.json".into(),
            c.join(".claude/settings.local.json"),
        ));
    }
    let parsed: Vec<(String, Vec<ig::McpServer>)> = files
        .into_iter()
        .filter_map(|(label, path)| {
            let text = src.read(&path)?;
            Some((label, ig::parse_mcp_json(&text, &root_refs)))
        })
        .collect();
    let refs: Vec<(&str, Vec<ig::McpServer>)> = parsed
        .iter()
        .map(|(l, v)| (l.as_str(), v.clone()))
        .collect();
    ig::detect_slack(&cli, &refs)
}

fn anu_facts(p: &dyn Probe, file: &Path, profile: &str) -> AnuFacts {
    let mut f = AnuFacts {
        file: file.to_path_buf(),
        cli: p.which("anu"),
        ..AnuFacts::default()
    };
    match neil_anu::AnuFile::load(file) {
        Err(e) => f.parse_error = Some(e.to_string()),
        Ok(a) => {
            let active = a.settings(profile).active;
            f.identities = a
                .for_profile(profile)
                .into_iter()
                .map(|i| {
                    let env_var =
                        neil_anu::registry::key_env_var(profile, &i.name).unwrap_or_default();
                    let key = if !env_var.is_empty() && env_set(&env_var) {
                        Some(SecretSource::Env {
                            var: env_var.clone(),
                        })
                    } else {
                        let account = neil_anu::registry::key_account(profile, &i.name);
                        keychain_has(&account).then_some(SecretSource::Keychain { account })
                    };
                    AnuIdentityFacts {
                        name: i.name.clone(),
                        handle: i.handle.clone(),
                        active: active.as_deref() == Some(i.name.as_str()),
                        key,
                        env_var,
                    }
                })
                .collect();
        }
    }
    f
}

fn find_bin(p: &dyn Probe, bin: &str, home: &Path) -> Option<PathBuf> {
    if bin.contains(['/', '\\']) {
        let path = expand_home(bin, Some(home));
        p.is_file(&path).then_some(path)
    } else {
        p.which(bin)
    }
}

fn narro_facts(p: &dyn Probe, cfg: &Config, home: &Path) -> NarroFacts {
    let n = cfg.integrations.narro.clone();
    let configured = n.is_some();
    let bin = n.as_ref().map_or_else(|| "narro".into(), |n| n.bin.clone());
    NarroFacts {
        configured,
        enabled: n.as_ref().is_some_and(|n| n.enabled),
        found: find_bin(p, &bin, home),
        bin,
        allowed_hosts: n.map(|n| n.allowed_hosts).unwrap_or_default(),
        chromium_var: ["NARRO_CHROMIUM", "CHROME_PATH"]
            .into_iter()
            .find(|v| env_set(v))
            .map(str::to_string),
    }
}

fn tools_facts(p: &dyn Probe, file: &Path, profile: &str) -> ToolsFacts {
    let mut f = ToolsFacts {
        file: file.to_path_buf(),
        ..ToolsFacts::default()
    };
    match neil_tools::Registry::load(file) {
        Err(e) => f.parse_error = Some(e.to_string()),
        Ok(reg) => {
            f.tools = reg
                .for_profile(Some(profile))
                .into_iter()
                .map(|t| ToolFacts {
                    name: t.name.clone(),
                    bin: t.bin.clone(),
                    bin_found: find_bin(p, &t.bin, &home()).is_some(),
                    secrets: t
                        .env_for(Some(profile))
                        .into_iter()
                        .map(|(var, r)| {
                            let present = match &r {
                                neil_tools::EnvRef::Env(v) => {
                                    env_set(v).then(|| SecretSource::Env { var: v.clone() })
                                }
                                neil_tools::EnvRef::Keychain(n) => {
                                    let account = secret_account(profile, n);
                                    keychain_has(&account)
                                        .then_some(SecretSource::Keychain { account })
                                }
                            };
                            ToolSecretFacts {
                                var,
                                reference: r.to_string(),
                                present,
                            }
                        })
                        .collect(),
                })
                .collect();
        }
    }
    f
}

fn plugin_facts(data: &Path) -> PluginFacts {
    let dir = data.join("plugins");
    let reg = neil_plugin::Registry::open(&dir);
    let mut f = PluginFacts {
        dir: dir.clone(),
        ..PluginFacts::default()
    };
    match reg.list() {
        Ok(ps) => {
            f.installed = ps.len();
            f.enabled = ps.iter().filter(|p| p.enabled).count();
            let (_, errs) = reg.loadable();
            f.problems = errs.iter().map(ToString::to_string).collect();
            for p in &ps {
                let m = &p.manifest;
                let mut parts = vec![if p.enabled { "on" } else { "off" }.to_string()];
                if let Some(poll) = &m.poll {
                    parts.push(format!("polls every {}s", poll.every_secs.max(60)));
                }
                if !m.emits.is_empty() {
                    let k: Vec<&str> = m.emits.iter().map(|e| e.kind.as_str()).collect();
                    parts.push(format!("events: {}", k.join(", ")));
                }
                for s in &m.secrets {
                    let set = crate::plugin::secret_is_set(&m.name, &s.keychain);
                    parts.push(format!(
                        "secret {}: {}",
                        s.name,
                        if set { "set" } else { "not set" }
                    ));
                    if p.enabled && !set {
                        f.missing_secrets.push((
                            format!(
                                "{}: {}",
                                m.name,
                                neil_plugin::broker::secret_missing_hint(&m.name, &s.name)
                            ),
                            format!("neil plugin secret set {} {}", m.name, s.name),
                        ));
                    }
                }
                f.lines.push(format!("{} - {}", m.name, parts.join(" · ")));
            }
        }
        Err(e) => f.problems.push(e.to_string()),
    }
    f
}

/// `{ secret = "name" }` anywhere in a step's parameters.
fn secret_refs(v: &toml::Value, out: &mut Vec<String>) {
    match v {
        toml::Value::Table(t) => {
            if t.len() == 1
                && let Some(toml::Value::String(s)) = t.get("secret")
            {
                if !out.contains(s) {
                    out.push(s.clone());
                }
                return;
            }
            t.values().for_each(|x| secret_refs(x, out));
        }
        toml::Value::Array(a) => a.iter().for_each(|x| secret_refs(x, out)),
        _ => {}
    }
}

fn workflow_facts(data: &Path, profile: &str) -> WorkflowFacts {
    let dirs = crate::workflows::dirs();
    let dir = dirs
        .first()
        .map(|(d, _)| d.clone())
        .unwrap_or_else(|| home().join(".neil/workflows"));
    // Trust pins live in the database; read it only when it exists (never create one here).
    let db_path = data.join("neil.db");
    let history = db_path
        .exists()
        .then(|| neil_storage::Db::open(&db_path).ok())
        .flatten()
        .and_then(|db| neil_workflow::History::new(db).ok());
    let pinned = |p: &str| history.as_ref().and_then(|h| h.pinned(p));
    let (loaded, errs) =
        neil_workflow::discover(&dirs, &neil_workflow::Registry::builtin(), &pinned);
    let mut files: Vec<WorkflowFile> = loaded
        .into_iter()
        .map(|l| {
            let mut names = vec![];
            for s in &l.wf.steps {
                secret_refs(&toml::Value::Table(s.params.clone()), &mut names);
            }
            WorkflowFile {
                name: l.wf.name.clone(),
                errors: l.errors.clone(),
                repo: l.origin == neil_workflow::Origin::Repo,
                trusted: l.trusted,
                scheduled: l.wf.schedule.is_some(),
                secrets: names
                    .into_iter()
                    .map(|n| WorkflowSecret {
                        present: named_secret(profile, &n),
                        env_var: secret_env_var(profile, &n).unwrap_or_default(),
                        name: n,
                    })
                    .collect(),
                path: l.path,
            }
        })
        .collect();
    files.extend(errs.into_iter().map(|e| WorkflowFile {
        path: e.path,
        errors: vec![e.error],
        ..WorkflowFile::default()
    }));
    WorkflowFacts { dir, files }
}

fn backup_dir(cfg: &Config, home: &Path) -> PathBuf {
    match cfg.backup.as_ref().and_then(|b| b.dir.as_deref()) {
        Some(d) => expand_home(d, Some(home)),
        None => wire::data_dir(cfg).join("backups"),
    }
}

/// The folder, or its nearest existing parent, is a directory that is not read-only.
fn writable(dir: &Path) -> bool {
    dir.ancestors()
        .find_map(|a| std::fs::metadata(a).ok())
        .is_some_and(|m| m.is_dir() && !m.permissions().readonly())
}

fn backup_facts(cfg: &Config, home: &Path) -> BackupFacts {
    let b = cfg.backup.clone().unwrap_or_default();
    let dir = backup_dir(cfg, home);
    let now = std::time::SystemTime::now();
    let newest = std::fs::read_dir(&dir).ok().and_then(|rd| {
        rd.flatten()
            .filter_map(|e| e.metadata().ok()?.modified().ok())
            .max()
    });
    BackupFacts {
        exists: dir.is_dir(),
        writable: writable(&dir),
        dir_configured: b.dir.is_some(),
        interval_secs: b.interval_secs,
        keep: b.keep,
        newest_age_secs: newest.and_then(|t| now.duration_since(t).ok().map(|d| d.as_secs())),
        dir,
    }
}

/// Every integration's report, in display order. Blocking.
pub fn reports(ctx: &Ctx) -> Vec<Report> {
    ig::assess_all(&gather(ctx))
}

// ---------- processes ----------

/// Run `bin args` with stdout and stderr captured (16 KiB each), killed after `timeout`.
pub(crate) fn run_capture(bin: &Path, args: &[&str], timeout: Duration) -> Option<(i32, String)> {
    run_capture_env(bin, args, None, None, timeout)
}

/// [`run_capture`] with exactly the variables `env` (Neil's own when `None`) in `cwd`.
fn run_capture_env(
    bin: &Path,
    args: &[&str],
    env: Option<&[(String, String)]>,
    cwd: Option<&Path>,
    timeout: Duration,
) -> Option<(i32, String)> {
    use std::process::{Command, Stdio};
    let mut cmd = Command::new(bin);
    cmd.args(args);
    if let Some(env) = env {
        cmd.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    }
    if let Some(d) = cwd.filter(|d| d.is_dir()) {
        cmd.current_dir(d);
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let pipes: Vec<Box<dyn Read + Send>> = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .collect();
    let n = pipes.len();
    for mut p in pipes {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = (&mut p).take(16 * 1024).read_to_end(&mut buf);
            let _ = tx.send(buf);
            let _ = std::io::copy(&mut p, &mut std::io::sink());
        });
    }
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < timeout => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let mut out = Vec::new();
    for _ in 0..n {
        let left = timeout
            .saturating_sub(start.elapsed())
            .max(Duration::from_millis(200));
        if let Ok(b) = rx.recv_timeout(left) {
            out.extend(b);
        }
    }
    Some((
        status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out).into_owned(),
    ))
}

fn first_lines(s: &str, n: usize) -> Vec<String> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(n)
        .map(|l| l.chars().filter(|c| !c.is_control()).collect::<String>())
        .collect()
}

// ---------- tests ----------

/// Run the live test of `id` (`entry`: one tool / identity). Never contains a secret value.
pub async fn test(ctx: &Ctx, id: Id, entry: Option<&str>) -> TestOutcome {
    let start = Instant::now();
    let out = match ctx.config() {
        Err(e) => TestOutcome::failed(vec![format!("the config does not load: {e}")]),
        Ok(cfg) => {
            let profile = ctx.profile(&cfg);
            run_test(ctx, &cfg, &profile, id, entry).await
        }
    };
    out.with_ms(start.elapsed().as_millis() as u64)
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

async fn run_test(
    ctx: &Ctx,
    cfg: &Config,
    profile: &str,
    id: Id,
    entry: Option<&str>,
) -> TestOutcome {
    let home = home();
    match id {
        Id::Claude => {
            let run = claude_run_of(cfg, profile, &home);
            let Some(c) = blocking(move || claude_facts(&SystemProbe, &run, &home)).await else {
                return TestOutcome::failed(vec!["Claude Code could not be checked".into()]);
            };
            let Some(path) = c.path else {
                return TestOutcome::failed(vec!["Claude Code was not found".into()]);
            };
            match blocking(move || run_capture(&path, &["--version"], Duration::from_secs(10)))
                .await
                .flatten()
            {
                Some((0, out)) => {
                    // `--version` alone passes for a claude that is not signed in.
                    let mut l = first_lines(&out, 1);
                    match c.login {
                        Login::Present => l.push("signed in (claude auth status)".into()),
                        Login::Absent => {
                            l.push("not signed in (claude auth status)".into());
                            l.push("Run: claude auth login".into());
                            return TestOutcome::failed(l);
                        }
                        Login::Unknown => {
                            l.push("login not verified (claude auth status did not answer)".into())
                        }
                    }
                    TestOutcome::ok(l)
                }
                Some((c, out)) => {
                    let mut l = vec![format!("claude --version exited with {c}")];
                    l.extend(first_lines(&out, 3));
                    TestOutcome::failed(l)
                }
                None => TestOutcome::failed(vec!["claude --version did not answer".into()]),
            }
        }
        Id::Github => {
            let Some(gh) = SystemProbe.which("gh") else {
                return TestOutcome::failed(vec![
                    "gh is not installed (https://cli.github.com)".into(),
                ]);
            };
            match blocking(move || run_capture(&gh, &["auth", "status"], Duration::from_secs(15)))
                .await
                .flatten()
            {
                Some((0, out)) => TestOutcome::ok(first_lines(&out, 4)),
                Some((_, out)) => {
                    let mut l = first_lines(&out, 4);
                    l.push("Run: gh auth login --web".into());
                    TestOutcome::failed(l)
                }
                None => TestOutcome::failed(vec!["gh auth status did not answer".into()]),
            }
        }
        Id::Slack => {
            // Read-only: Neil only reports what Claude has.
            // `claude mcp list` may take half a minute: off the async workers.
            let c = ctx.clone();
            let Some(f) = blocking(move || gather(&c)).await else {
                return TestOutcome::failed(vec!["Slack could not be checked".into()]);
            };
            let r = ig::assess(Id::Slack, &f);
            let mut l = vec![r.summary.clone()];
            l.extend(r.problems.iter().map(|p| p.what.clone()));
            if r.status == Status::Unavailable {
                l.push(ig::SLACK_HOWTO.into());
            }
            if r.status == Status::Connected {
                TestOutcome::ok(l)
            } else {
                TestOutcome::failed(l)
            }
        }
        Id::Notify => {
            let ncfg = cfg.notify.clone();
            blocking(move || {
                use neil_bridge::{Notifier, NotifyKind, NotifyOutcome, NotifyRequest};
                let n = Notifier::os(ncfg, neil_runner::Redactor::default());
                let r = NotifyRequest::new(
                    NotifyKind::Test,
                    "Neil test notification",
                    "Notifications work. You see these when a session needs you.",
                );
                match n.send_with(&r, neil_bridge::NotifyCtx::live(&n.cfg()), Box::new(|| {})) {
                    Ok(NotifyOutcome::Shown) => TestOutcome::ok(vec!["notification sent".into()]),
                    Ok(NotifyOutcome::Skipped(s)) => {
                        TestOutcome::failed(vec![format!("not shown: {}", s.as_str())])
                    }
                    Err(e) => TestOutcome::failed(vec![e.to_string()]),
                }
            })
            .await
            .unwrap_or_else(|| TestOutcome::failed(vec!["the test did not finish".into()]))
        }
        Id::Anu => {
            let f = anu_facts(&SystemProbe, &ctx.anu_file, profile);
            if let Some(e) = f.parse_error {
                return TestOutcome::failed(vec![format!("anu.toml: {e}")]);
            }
            let ids: Vec<_> = f
                .identities
                .iter()
                .filter(|i| entry.is_none_or(|e| e == i.name))
                .collect();
            if ids.is_empty() {
                return TestOutcome::failed(vec!["no anu identity to test".into()]);
            }
            let api = match neil_anu::Base::from_env()
                .and_then(|b| neil_anu::HttpApi::new(b).map_err(|e| e.to_string()))
            {
                Ok(a) => a,
                Err(e) => return TestOutcome::failed(vec![e]),
            };
            let mut lines = vec![];
            let mut ok = true;
            for i in ids {
                use neil_anu::AnuApi;
                match crate::anu::cli_key(profile, &i.name) {
                    Err(_) => {
                        ok = false;
                        lines.push(format!("{}: no API key", i.name));
                    }
                    Ok(key) => match api.me(key.trim()).await {
                        Ok(me) => lines.push(format!("{}: {}", i.name, me.summary())),
                        Err(e) => {
                            ok = false;
                            lines.push(format!("{}: {e}", i.name));
                        }
                    },
                }
            }
            if ok {
                TestOutcome::ok(lines)
            } else {
                TestOutcome::failed(lines)
            }
        }
        Id::Narro => {
            let n = narro_facts(&SystemProbe, cfg, &home);
            let Some(bin) = n.found else {
                return TestOutcome::failed(vec![format!(
                    "{} was not found; install it: {}",
                    n.bin,
                    ig::spec(Id::Narro).install
                )]);
            };
            match blocking(move || run_capture(&bin, &["--version"], Duration::from_secs(20)))
                .await
                .flatten()
            {
                Some((0, out)) => {
                    let mut l = first_lines(&out, 1);
                    if n.chromium_var.is_none() {
                        l.push(
                            "a first check may download Chromium (or set NARRO_CHROMIUM)".into(),
                        );
                    }
                    TestOutcome::ok(l)
                }
                Some((c, out)) => {
                    let mut l = vec![format!("narro --version exited with {c}")];
                    l.extend(first_lines(&out, 3));
                    TestOutcome::failed(l)
                }
                None => TestOutcome::failed(vec!["narro --version did not answer".into()]),
            }
        }
        Id::Tools => {
            let reg = match neil_tools::Registry::load(&ctx.tools_file) {
                Ok(r) => r,
                Err(e) => return TestOutcome::failed(vec![format!("tools.toml: {e}")]),
            };
            let tools: Vec<_> = reg
                .for_profile(Some(profile))
                .into_iter()
                .filter(|t| entry.is_none_or(|e| e == t.name))
                .collect();
            if tools.is_empty() {
                return TestOutcome::failed(vec!["no tool to test".into()]);
            }
            let src = crate::tools::Secrets {
                profile: profile.into(),
                env: true,
            };
            let (mut ok, mut lines) = (true, vec![]);
            for t in tools {
                match neil_tools::run::health(t, Some(profile), &src).await {
                    Ok(o) if o.ok() => lines.push(format!(
                        "ok   {}: {}",
                        t.name,
                        first_lines(&format!("{}\n{}", o.stdout, o.stderr), 1)
                            .first()
                            .cloned()
                            .unwrap_or_default()
                    )),
                    Ok(o) => {
                        ok = false;
                        lines.push(format!(
                            "fail {}: exit {}",
                            t.name,
                            o.code.map_or("none".into(), |c| c.to_string())
                        ));
                    }
                    Err(e) => {
                        ok = false;
                        lines.push(format!("fail {}: {e}", t.name));
                    }
                }
            }
            if ok {
                TestOutcome::ok(lines)
            } else {
                TestOutcome::failed(lines)
            }
        }
        Id::Web => {
            if !cfg!(feature = "web") {
                return TestOutcome::failed(vec!["this build has no web page".into()]);
            }
            let port = cfg
                .surface
                .web
                .port
                .unwrap_or_else(neil_core::config::default_web_port);
            if port == 0 {
                return TestOutcome::ok(vec![
                    "a free port is picked at start and written to <data dir>/web.port".into(),
                ]);
            }
            match std::net::TcpListener::bind(("127.0.0.1", port)) {
                Ok(_) => TestOutcome::ok(vec![format!(
                    "port {port} is free: the page will be at http://127.0.0.1:{port}"
                )]),
                Err(e) => TestOutcome::failed(vec![
                    format!("port {port} cannot be used: {e}"),
                    "Neil may already serve it; otherwise pick another port".into(),
                ]),
            }
        }
        Id::Plugins => {
            let reg = neil_plugin::Registry::open(wire::data_dir(cfg).join("plugins"));
            let (ok, errs) = reg.loadable();
            if errs.is_empty() {
                TestOutcome::ok(vec![format!("{} plugin(s) can load", ok.len())])
            } else {
                TestOutcome::failed(errs.iter().map(ToString::to_string).collect())
            }
        }
        Id::Workflows => {
            let f = workflow_facts(&wire::data_dir(cfg), profile);
            let r = ig::assess(
                Id::Workflows,
                &Facts {
                    workflows: f,
                    ..Facts::default()
                },
            );
            let lines: Vec<String> = if r.problems.is_empty() {
                vec![r.summary.clone()]
            } else {
                r.problems.iter().map(|p| p.what.clone()).collect()
            };
            if matches!(r.status, Status::Connected | Status::Off) {
                TestOutcome::ok(lines)
            } else {
                TestOutcome::failed(lines)
            }
        }
        Id::Backup => {
            let dir = backup_dir(cfg, &home);
            let probe = dir.join(".neil-write-test");
            let r = std::fs::create_dir_all(&dir)
                .and_then(|()| std::fs::write(&probe, b"ok"))
                .and_then(|()| std::fs::remove_file(&probe));
            match r {
                Ok(()) => TestOutcome::ok(vec![format!("{} is writable", dir.display())]),
                Err(e) => TestOutcome::failed(vec![format!("{}: {e}", dir.display())]),
            }
        }
        Id::Update => {
            use neil_update::Outcome;
            match neil_update::update_with(env!("CARGO_PKG_VERSION"), true, &mut |_| {}).await {
                Ok(Outcome::UpToDate(v)) => TestOutcome::ok(vec![format!("up to date (neil {v})")]),
                Ok(Outcome::Available(v)) => {
                    TestOutcome::ok(vec![format!("neil {v} is available; run `neil update`")])
                }
                Ok(Outcome::Updated { to, .. }) => TestOutcome::ok(vec![format!("neil {to}")]),
                Err(e) => TestOutcome::failed(vec![format!("update check failed: {e}")]),
            }
        }
    }
}

// ---------- config edits ----------

fn validator(c: &Config) -> Result<(), Vec<neil_core::ConfigError>> {
    validate(
        c,
        &ValidateCtx {
            ceiling: &wire::GUARD_CEILING,
            compile_expr: &neil_rules::compile_check,
        },
    )
}

/// Render `edits` (plus raw TOML appended at the end, for `[[source]]` blocks the writer
/// cannot add) onto the write target and write it (`.bak`, atomic, validated).
fn write_config(ctx: &Ctx, edits: &Edits, append: Option<&str>) -> Result<PathBuf, String> {
    let target = ctx
        .target()
        .ok_or("there is no place for the config file (HOME is not set); pass --config")?;
    let existing = std::fs::read_to_string(&target).ok();
    if let Some(t) = &existing {
        neil_core::config::load_str(t)
            .map_err(|e| format!("{} does not load: {e}", target.display()))?;
    }
    let mode = if existing.is_some() {
        Mode::Edit
    } else {
        Mode::New
    };
    let mut text =
        write::render(existing.as_deref(), edits, mode, &validator).map_err(|e| e.to_string())?;
    if let Some(a) = append {
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(a);
        let cfg = neil_core::config::load_str(&text).map_err(|e| e.to_string())?;
        validator(&cfg).map_err(|es| {
            es.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join("; ")
        })?;
    }
    write::write(&target, &text).map_err(|e| e.to_string())?;
    Ok(target)
}

fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "true" | "on" | "yes" | "y" | "1" => Some(true),
        "false" | "off" | "no" | "n" | "0" => Some(false),
        _ => None,
    }
}

fn split_list(v: &str) -> Vec<String> {
    v.split([',', '\n', ' '])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Parse a typed value for `f`, with field-specific checks.
fn field_value(f: &ig::FieldSpec, v: &str) -> Result<toml::Value, String> {
    let bad = |why: &str| Err(format!("{}: {why}", f.key));
    let v = v.trim();
    Ok(match f.kind {
        FieldKind::Bool => match parse_bool(v) {
            Some(b) => toml::Value::Boolean(b),
            None => return bad("use true or false"),
        },
        FieldKind::List => {
            let items = split_list(v);
            toml::Value::Array(items.into_iter().map(toml::Value::String).collect())
        }
        FieldKind::Number => match v.parse::<i64>() {
            Ok(n) if n >= 0 => toml::Value::Integer(n),
            _ => return bad("use a whole number"),
        },
        FieldKind::Port => match v.parse::<u16>() {
            Ok(n) if n > 0 => toml::Value::Integer(i64::from(n)),
            _ => return bad("use a port number 1-65535"),
        },
        FieldKind::Text | FieldKind::Path => {
            if v.contains(['\n', '\r', '\0']) {
                return bad("one line only");
            }
            toml::Value::String(v.to_string())
        }
    })
}

/// Save field values for `id` (`--set key=value`; keys as in [`ig::Spec::fields`] or full
/// `neil.toml` paths). Saving a config-backed integration also turns it on. Returns what
/// was done.
///
/// # Errors
/// Unknown key, a value of the wrong type, a config that would not validate, I/O.
pub fn save(ctx: &Ctx, id: Id, sets: &[(String, String)]) -> Result<String, String> {
    let s = spec(id);
    match id {
        Id::Slack => return Err(slack_read_only()),
        Id::Anu => return save_anu(ctx, sets),
        Id::Tools => return save_tool(ctx, sets),
        Id::Github => {
            if let Some((k, _)) = sets.first() {
                return Err(format!(
                    "github has no setting {k:?}; `neil connect github` adds the pull request source"
                ));
            }
            return add_github_source(ctx);
        }
        _ => {}
    }
    if sets.is_empty() {
        return Err(format!("nothing to save for {id}"));
    }
    let mut edits = Edits::default();
    for (k, v) in sets {
        if k == "enabled" || Some(k.as_str()) == s.enable_key {
            let key = s
                .enable_key
                .ok_or_else(|| format!("{id} has no on/off switch"))?;
            let b = parse_bool(v).ok_or("enabled: use true or false")?;
            edits.sets.push((key.into(), toml::Value::Boolean(b)));
            continue;
        }
        let f = s.field(k).ok_or_else(|| {
            let keys: Vec<&str> = s.fields.iter().map(|f| f.key).collect();
            if keys.is_empty() {
                format!("{id} has no settings to --set")
            } else {
                format!("{id} has no setting {k:?} (one of: {})", keys.join(", "))
            }
        })?;
        let path = f
            .path
            .ok_or_else(|| format!("{} is not a neil.toml setting", f.key))?;
        edits.sets.push((path.into(), field_value(f, v)?));
    }
    if let Some(k) = s.enable_key
        && !edits.sets.iter().any(|(p, _)| p == k)
    {
        edits.sets.push((k.into(), toml::Value::Boolean(true)));
    }
    let target = write_config(ctx, &edits, None)?;
    let keys: Vec<String> = edits.sets.iter().map(|(p, _)| p.clone()).collect();
    Ok(format!("wrote {} to {}", keys.join(", "), target.display()))
}

fn slack_read_only() -> String {
    "Slack comes through Claude's Slack connector; there is nothing to set in Neil. \
     Add or sign in to the connector in Claude."
        .into()
}

fn add_github_source(ctx: &Ctx) -> Result<String, String> {
    let cfg = ctx.config()?;
    if cfg.source.iter().any(|s| s.kind == "github_pr") {
        return Ok("the pull request source is already configured".into());
    }
    let id = if cfg.source.iter().any(|s| s.id == "prs") {
        "github-prs"
    } else {
        "prs"
    };
    let comment = neil_core::config::docs::get("source.kind").map_or("", |d| d.summary);
    let block = format!("\n# {comment}\n[[source]]\nid = \"{id}\"\nkind = \"github_pr\"\n");
    let target = write_config(ctx, &Edits::default(), Some(&block))?;
    Ok(format!(
        "added the pull request source to {}",
        target.display()
    ))
}

/// Add (or replace) a CLI tool: the steps of `neil tools add`, with the same keys
/// (`neil connect tools --set name=kc --set bin=kubectl --set purpose=…`).
fn save_tool(ctx: &Ctx, sets: &[(String, String)]) -> Result<String, String> {
    let add = crate::tools::add_from_sets(sets).map_err(|e| e.to_string())?;
    let name = add.name.clone();
    let has_keychain_env = add.env.iter().any(|e| e.contains("keychain:"));
    let mut msg = crate::tools::register(&ctx.tools_file, add).map_err(|e| e.to_string())?;
    if has_keychain_env {
        msg.push_str(&format!(
            "; store its secret next: neil connect tools {name}"
        ));
    }
    Ok(msg)
}

fn save_anu(ctx: &Ctx, sets: &[(String, String)]) -> Result<String, String> {
    let cfg = ctx.config().unwrap_or_default();
    let profile = ctx.profile(&cfg);
    let mut name = None;
    let mut handle = None;
    for (k, v) in sets {
        match k.as_str() {
            "identity" | "name" => name = Some(v.trim().to_string()),
            "handle" => handle = Some(v.trim().to_string()).filter(|h| !h.is_empty()),
            _ => {
                return Err(format!(
                    "anu has no setting {k:?} (one of: identity, handle)"
                ));
            }
        }
    }
    let name = name.ok_or("anu: --set identity=<name> is required")?;
    let mut f = neil_anu::AnuFile::load(&ctx.anu_file).map_err(|e| format!("anu.toml: {e}"))?;
    let msg = if let Some(i) = f
        .identities
        .iter_mut()
        .find(|i| i.profile == profile && i.name == name)
    {
        if handle.is_some() {
            i.handle = handle;
        }
        format!("updated anu identity {name}")
    } else {
        f.add(neil_anu::Identity {
            name: name.clone(),
            profile: profile.clone(),
            handle,
        })
        .map_err(|e| e.to_string())?;
        format!("added anu identity {name} to profile {profile}")
    };
    f.save(&ctx.anu_file).map_err(|e| e.to_string())?;
    Ok(msg)
}

/// Turn an integration on or off, keeping its settings and secrets.
///
/// # Errors
/// No switch for this integration, or the config write failed.
pub fn set_enabled(ctx: &Ctx, id: Id, on: bool) -> Result<String, String> {
    let word = if on { "on" } else { "off" };
    let edits = match (id, spec(id).enable_key) {
        (Id::Slack, _) => return Err(slack_read_only()),
        (Id::Backup, _) => {
            let cfg = ctx.config()?;
            let cur = cfg.backup.as_ref().map_or(0, |b| b.interval_secs);
            let v = match (on, cur) {
                (false, _) => 0,
                (true, 0) => 86_400,
                (true, n) => n,
            };
            Edits {
                sets: vec![(
                    "backup.interval_secs".into(),
                    toml::Value::Integer(v as i64),
                )],
                ..Edits::default()
            }
        }
        (_, Some(k)) => Edits {
            sets: vec![(k.into(), toml::Value::Boolean(on))],
            ..Edits::default()
        },
        (Id::Plugins, None) => {
            return Err(
                "turn plugins on or off one by one: neil plugin enable|disable <name>".into(),
            );
        }
        (Id::Workflows, None) => {
            return Err(
                "turn schedules on or off one by one: neil wf schedule enable|disable <name>"
                    .into(),
            );
        }
        (_, None) => return Err(format!("{id} has no on/off switch")),
    };
    let target = write_config(ctx, &edits, None)?;
    Ok(format!("turned {id} {word} ({})", target.display()))
}

// ---------- hooks for the hub ----------

type Res = Result<String, String>;

/// The hub's view of this module, as closures so a demo can swap in [`Hooks::fixture`].
/// Every hook blocks: call it off the UI thread and off the async runtime's workers (a
/// plain thread or `spawn_blocking`).
// The hub uses it with the `gui` feature; without it only tests do.
#[derive(Clone)]
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub struct Hooks {
    pub reports: Arc<ReportsFn>,
    pub test: Arc<TestFn>,
    pub save: Arc<SaveFn>,
    pub set_secret: Arc<SetSecretFn>,
    pub forget_secret: Arc<ForgetSecretFn>,
    pub set_enabled: Arc<SetEnabledFn>,
}

pub type ReportsFn = dyn Fn() -> Vec<Report> + Send + Sync;
pub type TestFn = dyn Fn(Id, Option<String>) -> TestOutcome + Send + Sync;
/// `(id, [(key, value)])`, keys as for `--set`.
pub type SaveFn = dyn Fn(Id, Vec<(String, String)>) -> Res + Send + Sync;
/// `(id, secret name, value)`; see [`set_secret`].
pub type SetSecretFn = dyn Fn(Id, String, Zeroizing<String>) -> Res + Send + Sync;
pub type ForgetSecretFn = dyn Fn(Id, Option<String>) -> Res + Send + Sync;
pub type SetEnabledFn = dyn Fn(Id, bool) -> Res + Send + Sync;

/// Run a future to completion from blocking code: on the current runtime's handle when
/// there is one (from `spawn_blocking`), else on a small runtime of its own.
#[cfg_attr(not(test), allow(dead_code))]
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    match tokio::runtime::Handle::try_current() {
        Ok(h) => h.block_on(f),
        Err(_) => tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime")
            .block_on(f),
    }
}

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
impl Hooks {
    /// The real thing for `ctx`.
    pub fn live(ctx: Ctx) -> Self {
        let c = Arc::new(ctx);
        let (c1, c2, c3, c4, c5, c6) = (c.clone(), c.clone(), c.clone(), c.clone(), c.clone(), c);
        Self {
            reports: Arc::new(move || reports(&c1)),
            test: Arc::new(move |id, e| block_on(test(&c2, id, e.as_deref()))),
            save: Arc::new(move |id, sets| save(&c3, id, &sets)),
            set_secret: Arc::new(move |id, name, v| set_secret(&c4, id, &name, &v)),
            forget_secret: Arc::new(move |id, name| forget_secret(&c5, id, name.as_deref())),
            set_enabled: Arc::new(move |id, on| set_enabled(&c6, id, on)),
        }
    }

    /// Demo fixture: fixed reports covering every status, a fake test, writes nothing.
    pub fn fixture() -> Self {
        let facts = Facts::fixture_mixed();
        Self {
            reports: Arc::new(move || ig::assess_all(&facts)),
            test: Arc::new(|id, _| match id {
                Id::Narro => TestOutcome::failed(vec![
                    "narro was not found; install it: npm install -g @getnarro/cli".into(),
                ])
                .with_ms(12),
                _ => TestOutcome::ok(vec![format!("{id}: ok (demo)")]).with_ms(80),
            }),
            save: Arc::new(|id, _| Ok(format!("{id}: saved (demo, nothing written)"))),
            set_secret: Arc::new(|id, _, v| {
                let shape = spec(id).secrets.first().map_or(Shape::Opaque, |s| s.shape);
                ig::check_shape(shape, &v).map_err(|e| e.to_string())?;
                Ok("stored in keychain (demo, nothing stored)".into())
            }),
            forget_secret: Arc::new(|id, _| Ok(format!("{id}: forgotten (demo)"))),
            set_enabled: Arc::new(|id, on| {
                Ok(format!(
                    "{id} turned {} (demo)",
                    if on { "on" } else { "off" }
                ))
            }),
        }
    }
}

// ---------- the hub's card data and GUI hooks ----------

#[cfg_attr(not(feature = "gui"), allow(dead_code))]
fn slot(t: SecretTarget, keychain: bool) -> neil_ui::integrations::SecretSlot {
    neil_ui::integrations::SecretSlot {
        stored: t.present.as_ref().map(SecretSource::describe),
        name: t.name,
        label: t.label,
        shape: Some(t.shape),
        storable: t.storable,
        env_var: t.env_var,
        keychain,
        create_link: t.create_link,
        create_command: t.create_command,
        scopes: t.scopes,
    }
}

/// What a hub card shows beyond the report: current field values (by key) and the secrets
/// with their presence. Never a secret value.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn card(ctx: &Ctx, id: Id) -> neil_ui::integrations::CardData {
    let cfg = ctx.config().unwrap_or_default();
    let values = if id == Id::Anu {
        let f = anu_facts(&SystemProbe, &ctx.anu_file, &ctx.profile(&cfg));
        f.identities
            .first()
            .map(|i| {
                vec![
                    ("identity".to_string(), i.name.clone()),
                    ("handle".to_string(), i.handle.clone().unwrap_or_default()),
                ]
            })
            .unwrap_or_default()
    } else {
        current_values(&cfg, id)
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
    };
    let keychain = cfg!(feature = "keychain");
    neil_ui::integrations::CardData {
        values,
        secrets: secrets(ctx, id, None)
            .unwrap_or_default()
            .into_iter()
            .map(|t| slot(t, keychain))
            .collect(),
    }
}

/// The demo's card data: the same facts as [`Facts::fixture_mixed`], nothing read.
#[cfg_attr(not(feature = "gui"), allow(dead_code))]
pub fn card_fixture(id: Id) -> neil_ui::integrations::CardData {
    let target = |name: &str, label: &str, present: Option<SecretSource>| {
        let mut t = target_from(
            id,
            name.into(),
            present,
            Some(format!(
                "NEIL_SECRET_{}",
                name.to_ascii_uppercase().replace('-', "_")
            )),
        );
        t.label = label.into();
        slot(t, true)
    };
    let kv = |v: &[(&str, &str)]| -> Vec<(String, String)> {
        v.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    };
    let (values, secrets) = match id {
        Id::Narro => (
            kv(&[("allowed_hosts", "localhost"), ("bin", "narro")]),
            vec![],
        ),
        Id::Notify => (kv(&[("urgency", "normal"), ("sound", "true")]), vec![]),
        Id::Anu => (
            kv(&[("identity", "octo"), ("handle", "github:octocat")]),
            vec![target("anu-octo", "anu API key of octo", None)],
        ),
        Id::Workflows => (
            vec![],
            vec![target("gh-token", "Workflow secret gh-token", None)],
        ),
        Id::Backup => (kv(&[("keep", "7"), ("interval_secs", "86400")]), vec![]),
        _ => (vec![], vec![]),
    };
    neil_ui::integrations::CardData { values, secrets }
}

/// Hand an integration's page (a token page, an install page) to the system browser. Only
/// `https://` addresses without spaces; one argv entry to a fixed program, no shell.
pub fn open_url(u: &str) -> Result<(), String> {
    if !u.starts_with("https://") {
        return Err("refusing to open an address that is not https://".into());
    }
    neil_core::browser::open(u, None)
}

#[cfg(feature = "app-handle")]
/// [`open_url`] in the browser of the orchestrator's active profile
/// (`profiles.<p>.browser`, else `global.browser`, else the OS default).
pub fn open_url_profile(o: &neil_orchestrator::Orchestrator, u: &str) -> Result<(), String> {
    if !u.starts_with("https://") {
        return Err("refusing to open an address that is not https://".into());
    }
    let cfg = o.cfg();
    let browser = neil_core::browser::browser_for(&cfg, cfg.profiles.get(&o.active_profile()));
    neil_core::browser::open(u, browser)
}

/// The hub's hooks from [`Hooks`] plus the card data, the opener and the editor.
#[cfg(feature = "gui")]
pub fn gui_hooks(
    h: Hooks,
    card: Arc<neil_ui::handle::HubCardFn>,
    open_url: Arc<neil_ui::handle::OpenUrlFn>,
    open_file: Arc<neil_ui::handle::OpenFileFn>,
    start: Option<Option<Id>>,
) -> neil_ui::handle::IntegrationsHooks {
    neil_ui::handle::IntegrationsHooks {
        reports: h.reports,
        card,
        test: h.test,
        save: h.save,
        set_secret: h.set_secret,
        forget_secret: h.forget_secret,
        set_enabled: h.set_enabled,
        open_url,
        open_file,
        hidden: std::env::var("NEIL_NO_SETUP").as_deref() == Ok("1"),
        start,
    }
}

// ---------- terminal ----------

/// Current values of `id`'s fields, by key (empty string when unset).
fn current_values(cfg: &Config, id: Id) -> Vec<(&'static str, String)> {
    let v = toml::Value::try_from(cfg).unwrap_or(toml::Value::Table(Default::default()));
    spec(id)
        .fields
        .iter()
        .map(|f| {
            let val = f
                .path
                .and_then(|p| {
                    p.split('.')
                        .try_fold(&v, |cur, seg| cur.as_table()?.get(seg))
                })
                .map(|x| match x {
                    toml::Value::String(s) => s.clone(),
                    toml::Value::Array(a) => a
                        .iter()
                        .map(|i| i.as_str().map_or_else(|| i.to_string(), str::to_string))
                        .collect::<Vec<_>>()
                        .join(", "),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            (f.key, val)
        })
        .collect()
}

/// The exact flags a script must pass to finish connecting `id`.
fn missing_flags(ctx: &Ctx, cfg: &Config, r: &Report, entry: Option<&str>) -> Vec<String> {
    let s = spec(r.id);
    let mut v = vec![];
    match r.id {
        Id::Anu => {
            let f = anu_facts(&SystemProbe, &ctx.anu_file, &ctx.profile(cfg));
            if f.identities.is_empty() {
                v.push("--set identity=<name>".into());
                v.push("--token-stdin".into());
            } else if f.identities.iter().all(|i| i.key.is_none()) {
                v.push("--token-stdin".into());
            }
            return v;
        }
        Id::Github | Id::Claude | Id::Slack | Id::Plugins => return v,
        _ => {}
    }
    for (k, val) in current_values(cfg, r.id) {
        if val.is_empty()
            && let Some(f) = s.field(k).filter(|f| f.required)
        {
            let ph = if f.kind == FieldKind::List {
                "<a,b>"
            } else {
                "<value>"
            };
            v.push(format!("--set {}={ph}", f.key));
        }
    }
    if cfg!(feature = "keychain")
        && let Ok(ts) = secrets(ctx, r.id, entry)
        && ts.iter().any(|t| t.present.is_none() && t.storable)
    {
        v.push("--token-stdin".into());
    }
    if v.is_empty() && r.status == Status::Off && (s.enable_key.is_some() || r.id == Id::Backup) {
        v.push("--on".into());
    }
    v
}

fn print_table(rs: &[Report]) {
    let count = |s: Status| rs.iter().filter(|r| r.status == s).count();
    let need = count(Status::NeedsSetup) + count(Status::Error);
    println!(
        "{need} need you · {} connected · {} off",
        count(Status::Connected),
        count(Status::Off) + count(Status::Unavailable)
    );
    println!();
    for r in rs {
        let next = r.next_step().map(|f| f.terminal()).unwrap_or_default();
        let line = format!(
            "{:<12} {:<14} {:<44} {next}",
            r.status.label(),
            r.id.as_str(),
            r.summary
        );
        println!("{}", line.trim_end());
    }
}

fn print_card(r: &Report) {
    let s = spec(r.id);
    // Slack's state is a sentence ("via Claude (server)", "disabled for now").
    let head = if r.id == Id::Slack {
        r.summary.as_str()
    } else {
        r.status.label()
    };
    println!("{} — {head}", s.name);
    println!("{}", s.purpose);
    if !r.facts.is_empty() {
        println!("Found:");
        for f in &r.facts {
            match &f.source {
                Some(src) => println!("  {:<20} {} ({src})", f.label, f.value),
                None => println!("  {:<20} {}", f.label, f.value),
            }
        }
    }
    if !r.problems.is_empty() {
        println!("Problems:");
        for p in &r.problems {
            println!("  - {}", p.what);
            println!("    fix: {}", p.fix.terminal());
        }
    }
}

fn print_json<T: serde::Serialize>(v: &T) -> ExitCode {
    match serde_json::to_string_pretty(v) {
        Ok(s) => {
            println!("{s}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("neil: {e}");
            ExitCode::from(1)
        }
    }
}

fn exit_for(s: Status) -> ExitCode {
    match s {
        Status::Connected | Status::Unavailable => ExitCode::SUCCESS,
        Status::Error => ExitCode::from(1),
        Status::NeedsSetup | Status::Off => ExitCode::from(3),
    }
}

fn report_for(ctx: &Ctx, id: Id) -> Report {
    ig::assess(id, &gather(ctx))
}

fn parse_sets(v: &[String]) -> Result<Vec<(String, String)>, String> {
    v.iter()
        .map(|s| {
            s.split_once('=')
                .map(|(k, v)| (k.trim().to_string(), v.to_string()))
                .filter(|(k, _)| !k.is_empty())
                .ok_or_else(|| format!("--set {s:?}: expected key=value"))
        })
        .collect()
}

/// The secret `--token-stdin` stores for `id` (with `entry`, or the anu identity just set).
fn stdin_target(
    ctx: &Ctx,
    id: Id,
    entry: Option<&str>,
    sets: &[(String, String)],
) -> Result<SecretTarget, String> {
    if id == Id::Anu {
        let name = entry
            .map(str::to_string)
            .or_else(|| {
                sets.iter()
                    .find(|(k, _)| k == "identity" || k == "name")
                    .map(|(_, v)| v.trim().to_string())
            })
            .or_else(|| {
                let cfg = ctx.config().unwrap_or_default();
                let f = anu_facts(&SystemProbe, &ctx.anu_file, &ctx.profile(&cfg));
                f.identities
                    .iter()
                    .find(|i| i.key.is_none())
                    .map(|i| i.name.clone())
            })
            .ok_or("anu: name the identity (--set identity=<name>)")?;
        let mut t = target_from(
            id,
            neil_anu::secret_name(&name),
            None,
            neil_anu::registry::key_env_var(&ctx.profile(&ctx.config().unwrap_or_default()), &name),
        );
        t.label = format!("anu API key of {name}");
        return Ok(t);
    }
    let ts = secrets(ctx, id, entry)?;
    let missing: Vec<&SecretTarget> = ts.iter().filter(|t| t.present.is_none()).collect();
    match (ts.len(), missing.as_slice()) {
        (0, _) => Err(format!("{id} has no secret to read from stdin")),
        (1, _) => Ok(ts[0].clone()),
        (_, [one]) => Ok((*one).clone()),
        _ => Err(format!(
            "{id} uses several secrets ({}); name one: neil connect {id} <name> --token-stdin",
            ts.iter()
                .map(|t| t.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

/// `neil connect …` (design §5 "Terminal").
pub async fn cli(a: ConnectArgs, explicit: Option<&Path>, profile: Option<&str>) -> ExitCode {
    let ctx = Ctx::new(explicit, profile);
    let Some(name) = a.name.as_deref() else {
        if let Err(e) = ctx.config() {
            eprintln!("{e}\nFix the file or run: neil config check");
            return ExitCode::from(2);
        }
        let mut rs = tokio::task::block_in_place(|| reports(&ctx));
        if a.json {
            return print_json(&rs);
        }
        ig::sort_worst_first(&mut rs);
        print_table(&rs);
        return ExitCode::SUCCESS;
    };
    let Some(id) = Id::parse(name) else {
        eprintln!(
            "neil: unknown integration {name:?}. One of: {}",
            Id::ALL.map(Id::as_str).join(", ")
        );
        return ExitCode::from(2);
    };
    let cfg = match ctx.config() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{e}\nFix the file or run: neil config check");
            return ExitCode::from(2);
        }
    };
    let entry = a.entry.as_deref();
    let fail = |e: String| {
        eprintln!("neil: {e}");
        ExitCode::from(2)
    };

    if a.test {
        let t = test(&ctx, id, entry).await;
        if a.json {
            let _ = print_json(&t);
        } else {
            for l in &t.lines {
                println!("{l}");
            }
            println!(
                "{} ({} ms)",
                if t.ok { "test ok" } else { "test failed" },
                t.ms
            );
        }
        return if t.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    if a.on || a.off {
        return match set_enabled(&ctx, id, a.on) {
            Ok(m) => {
                println!("{m}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        };
    }
    if a.forget {
        return match forget_secret(&ctx, id, entry) {
            Ok(m) => {
                println!("{m}");
                ExitCode::SUCCESS
            }
            Err(e) => fail(e),
        };
    }

    let scripted = !a.set.is_empty() || a.token_stdin || a.yes;
    if scripted {
        let sets = match parse_sets(&a.set) {
            Ok(s) => s,
            Err(e) => return fail(e),
        };
        // Read and check the secret before anything is written.
        let secret = if a.token_stdin {
            let t = match stdin_target(&ctx, id, entry, &sets) {
                Ok(t) => t,
                Err(e) => return fail(e),
            };
            let s = match neil_runner::Secret::from_stdin_line() {
                Ok(s) => s,
                Err(e) => return fail(format!("reading the secret from stdin: {e}")),
            };
            if let Err(e) = ig::check_shape(t.shape, s.expose()) {
                return fail(format!("refused: {e}"));
            }
            if !t.storable {
                return fail(format!(
                    "{} is read from {}; set that variable instead",
                    t.label,
                    t.env_var.as_deref().unwrap_or("its variable")
                ));
            }
            if !cfg!(feature = "keychain") {
                return fail(no_keychain_message(&t));
            }
            Some((t, s))
        } else {
            None
        };
        if id == Id::Github && gh_facts(&SystemProbe, &cfg).state != GhState::Ready {
            // Never add the source for a gh that cannot answer; say what to run first.
            return finish(&ctx, id, entry, a.json);
        }
        if !sets.is_empty() || (id == Id::Github && a.yes) {
            match save(&ctx, id, &sets) {
                Ok(m) => println!("{m}"),
                Err(e) => return fail(e),
            }
        } else if a.yes && report_for(&ctx, id).status == Status::Off {
            match set_enabled(&ctx, id, true) {
                Ok(m) => println!("{m}"),
                Err(e) => return fail(e),
            }
        }
        if let Some((t, s)) = secret {
            match set_secret(&ctx, id, &t.name, s.expose()) {
                Ok(m) => println!("{m}"),
                Err(e) => return fail(e),
            }
            drop(s);
        }
        return finish(&ctx, id, entry, a.json);
    }

    // Guided.
    use std::io::IsTerminal;
    let tty = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !tty || a.json {
        let r = tokio::task::block_in_place(|| report_for(&ctx, id));
        if a.json {
            let _ = print_json(&r);
        } else {
            print_card(&r);
        }
        if matches!(r.status, Status::NeedsSetup | Status::Off) && !a.json {
            let flags = missing_flags(&ctx, &cfg, &r, entry);
            eprintln!();
            if flags.is_empty() {
                eprintln!("Not a terminal: nothing was asked. Fix the problems above.");
            } else {
                eprintln!(
                    "Not a terminal: nothing was asked. Missing: {}",
                    flags.join(" ")
                );
                eprintln!("Run: neil connect {id} {}", flags.join(" "));
            }
        }
        return exit_for(r.status);
    }
    guided(&ctx, id, entry).await
}

/// Print the final state of `id` after a scripted change.
fn finish(ctx: &Ctx, id: Id, entry: Option<&str>, json: bool) -> ExitCode {
    let r = tokio::task::block_in_place(|| report_for(ctx, id));
    if json {
        let _ = print_json(&r);
    } else {
        println!("{}: {} — {}", id, r.status.label(), r.summary);
        for p in &r.problems {
            println!("  - {}", p.what);
            println!("    fix: {}", p.fix.terminal());
        }
    }
    if matches!(r.status, Status::NeedsSetup | Status::Off) {
        let cfg = ctx.config().unwrap_or_default();
        let flags = missing_flags(ctx, &cfg, &r, entry);
        if !flags.is_empty() {
            eprintln!("Missing: {}", flags.join(" "));
        }
    }
    exit_for(r.status)
}

// ---------- guided (interactive) ----------

struct Term {
    input: std::io::StdinLock<'static>,
}

impl Term {
    fn new() -> Self {
        Self {
            input: std::io::stdin().lock(),
        }
    }

    /// One line; `None` on end of input.
    fn ask(&mut self, prompt: &str) -> Option<String> {
        print!("{prompt}");
        let _ = std::io::stdout().flush();
        let mut s = String::new();
        match self.input.read_line(&mut s) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(s.trim().to_string()),
        }
    }

    fn yes(&mut self, prompt: &str, default: bool) -> bool {
        let d = if default { "[Y/n]" } else { "[y/N]" };
        match self.ask(&format!("{prompt} {d} ")) {
            Some(a) if a.is_empty() => default,
            Some(a) => parse_bool(&a).unwrap_or(false),
            None => false,
        }
    }

    /// No-echo prompt; the value goes straight into a zeroizing buffer.
    fn secret(&mut self, prompt: &str) -> Option<Zeroizing<String>> {
        rpassword::prompt_password(prompt)
            .ok()
            .map(Zeroizing::new)
            .filter(|s| !s.trim().is_empty())
    }
}

async fn guided(ctx: &Ctx, id: Id, entry: Option<&str>) -> ExitCode {
    let mut t = Term::new();
    let r = tokio::task::block_in_place(|| report_for(ctx, id));
    print_card(&r);
    println!();
    let s = spec(id);
    match id {
        Id::Claude => {
            if r.status != Status::Connected {
                println!("Install Claude Code: {}", s.install);
                println!("Then sign in by running `claude` once, or run `neil init`.");
            }
            return exit_for(r.status);
        }
        Id::Slack => {
            match &gather(ctx).slack.via {
                Some(_) => println!(
                    "Agent sessions can use it through Claude. Neil only reports it; sign in or change it in Claude."
                ),
                None => println!("{}", ig::SLACK_HOWTO),
            }
            return exit_for(r.status);
        }
        Id::Plugins => {
            println!(
                "Plugins are managed with: neil plugin install <dir> | list | enable <name> --grant <caps> | disable <name>"
            );
            return exit_for(r.status);
        }
        Id::Github => return guided_github(ctx, &mut t).await,
        _ => {}
    }

    // anu: which identity.
    let mut entry = entry.map(str::to_string);
    if id == Id::Anu {
        let cfg = ctx.config().unwrap_or_default();
        let f = anu_facts(&SystemProbe, &ctx.anu_file, &ctx.profile(&cfg));
        if entry.is_none() {
            entry = f
                .identities
                .iter()
                .find(|i| i.key.is_none())
                .map(|i| i.name.clone());
        }
        let known = entry
            .as_deref()
            .is_some_and(|e| f.identities.iter().any(|i| i.name == e));
        if !known {
            let name = match entry.clone() {
                Some(n) => n,
                None => match t.ask("Identity name (a-z, 0-9, -): ") {
                    Some(n) if !n.is_empty() => n,
                    _ => return ExitCode::from(3),
                },
            };
            let handle = t
                .ask("Handle on anu (example.com or github:you, Enter to skip): ")
                .unwrap_or_default();
            let mut sets = vec![("identity".to_string(), name.clone())];
            if !handle.is_empty() {
                sets.push(("handle".into(), handle));
            }
            match save(ctx, id, &sets) {
                Ok(m) => println!("{m}"),
                Err(e) => {
                    eprintln!("neil: {e}");
                    return ExitCode::from(2);
                }
            }
            entry = Some(name);
        }
    }

    // Secrets first (the token test can fill workspace_host).
    let targets = secrets(ctx, id, entry.as_deref()).unwrap_or_default();
    for st in targets.iter().filter(|x| x.present.is_none()) {
        println!("{}", st.label);
        if !st.create_link.is_empty() {
            println!("  Create it here: {}", st.create_link);
        }
        if !st.create_command.is_empty() {
            println!("  Or run: {}", st.create_command);
        }
        if !st.scopes.is_empty() {
            println!("  Scopes: {}", st.scopes.join(", "));
        }
        if !st.storable {
            println!(
                "  Neil reads it from {}; set that variable in the environment Neil starts from.",
                st.env_var.as_deref().unwrap_or("its variable")
            );
            continue;
        }
        if !cfg!(feature = "keychain") {
            println!("  {}", no_keychain_message(st));
            continue;
        }
        for _ in 0..3 {
            let Some(v) = t.secret(&format!(
                "  Paste it ({}), Enter to skip: ",
                st.shape.hint()
            )) else {
                break;
            };
            match set_secret(ctx, id, &st.name, &v) {
                Ok(m) => {
                    println!("  {m}");
                    break;
                }
                Err(e) => println!("  {e}"),
            }
        }
    }

    // Required fields that are still empty.
    let cfg = ctx.config().unwrap_or_default();
    let mut sets: Vec<(String, String)> = vec![];
    for (k, val) in current_values(&cfg, id) {
        let Some(f) = s.field(k).filter(|f| f.required && val.is_empty()) else {
            continue;
        };
        println!("{} — {}", f.label, f.help());
        if !f.hint.is_empty() {
            println!("  {}", f.hint);
        }
        while let Some(v) = t.ask(&format!("  {}: ", f.label)) {
            if v.is_empty() {
                break;
            }
            match field_value(f, &v) {
                Ok(_) => {
                    sets.push((f.key.into(), v));
                    break;
                }
                Err(e) => println!("  {e}"),
            }
        }
    }
    // Integrations that are only on or off.
    let off = report_for(ctx, id).status == Status::Off;
    if sets.is_empty() && off && (s.enable_key.is_some() || id == Id::Backup) {
        if t.yes(&format!("Turn {} on?", s.name), true) {
            match set_enabled(ctx, id, true) {
                Ok(m) => println!("{m}"),
                Err(e) => eprintln!("neil: {e}"),
            }
        }
    } else if !sets.is_empty() {
        match save(ctx, id, &sets) {
            Ok(m) => println!("{m}"),
            Err(e) => {
                eprintln!("neil: {e}");
                return ExitCode::from(2);
            }
        }
    }
    let r = report_for(ctx, id);
    println!();
    println!("{}: {} — {}", id, r.status.label(), r.summary);
    for p in &r.problems {
        println!("  - {}", p.what);
        println!("    fix: {}", p.fix.terminal());
    }
    if r.status == Status::Connected {
        let tr = test(ctx, id, entry.as_deref()).await;
        for l in &tr.lines {
            println!("  {l}");
        }
        println!("{}", if tr.ok { "test ok" } else { "test failed" });
        return if tr.ok {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    exit_for(r.status)
}

async fn guided_github(ctx: &Ctx, t: &mut Term) -> ExitCode {
    let g = gh_facts(&SystemProbe, &ctx.config().unwrap_or_default());
    match g.state {
        GhState::Missing => {
            println!("Install the GitHub CLI first: https://cli.github.com");
            return ExitCode::from(3);
        }
        GhState::NotLoggedIn | GhState::Unknown => {
            if t.yes("Sign in with `gh auth login --web` now?", true) {
                let ok = std::process::Command::new(g.path.as_deref().unwrap_or(Path::new("gh")))
                    .args(["auth", "login", "--web"])
                    .status()
                    .is_ok_and(|s| s.success());
                if !ok {
                    eprintln!("gh auth login did not finish");
                    return ExitCode::from(1);
                }
            } else {
                println!("Run it yourself: gh auth login --web");
                return ExitCode::from(3);
            }
        }
        GhState::Ready => {}
    }
    let cfg = ctx.config().unwrap_or_default();
    if !cfg.source.iter().any(|s| s.kind == "github_pr")
        && t.yes(
            "Add the pull request source (CI and review state in Neil)?",
            true,
        )
    {
        match add_github_source(ctx) {
            Ok(m) => println!("{m}"),
            Err(e) => eprintln!("neil: {e}"),
        }
    }
    let tr = test(ctx, Id::Github, None).await;
    tr.lines.iter().for_each(|l| println!("  {l}"));
    if tr.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

// ---------- doctor ----------

/// `neil doctor`'s integration lines: everything not off/unavailable (Slack is always
/// listed: "via Claude (<server>)" or "disabled for now"). Only `claude` can fail; anything
/// else that needs attention is a warning.
pub fn doctor_lines(paths: &[PathBuf]) -> Vec<(Id, crate::doctor::Status, String, Option<String>)> {
    use crate::doctor::Status as D;
    let ctx = Ctx {
        paths: paths.to_vec(),
        ..Ctx::new(None, None)
    };
    reports(&ctx)
        .into_iter()
        .filter(|r| r.id == Id::Slack || !matches!(r.status, Status::Off | Status::Unavailable))
        .map(|r| {
            let st = match (r.status, spec(r.id).required) {
                (Status::Connected | Status::Unavailable, _) => D::Ok,
                (_, true) => D::Fail,
                _ => D::Warn,
            };
            let fix = (st != D::Ok).then(|| {
                r.next_step()
                    .map(|f| match f {
                        Fix::Connect(_) => format!("neil connect {}", r.id),
                        other => other.terminal(),
                    })
                    .unwrap_or_else(|| format!("neil connect {}", r.id))
            });
            (r.id, st, r.summary, fix)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gh_account_lines() {
        assert_eq!(
            gh_account("github.com\n  ✓ Logged in to github.com account octocat (keyring)\n")
                .as_deref(),
            Some("octocat")
        );
        assert_eq!(
            gh_account("✓ Logged in to github.com as mona-lisa (oauth_token)").as_deref(),
            Some("mona-lisa")
        );
        assert_eq!(gh_account("You are not logged into any GitHub hosts"), None);
    }

    #[test]
    fn secret_refs_found_anywhere() {
        let v: toml::Value = toml::from_str(
            r#"argv = ["x"]
env = { T = { secret = "gh-token" }, U = "plain", V = { secret = "gh-token" } }
nested = [{ W = { secret = "other" } }]"#,
        )
        .unwrap();
        let mut out = vec![];
        secret_refs(&v, &mut out);
        assert_eq!(out, ["gh-token", "other"]);
    }

    #[test]
    fn field_values_are_typed_and_checked() {
        let p = spec(Id::Web).field("port").unwrap();
        assert_eq!(field_value(p, "8080").unwrap(), toml::Value::Integer(8080));
        assert!(field_value(p, "0").is_err());
        assert!(field_value(p, "70000").is_err());
    }

    #[test]
    fn fixture_hooks_cover_every_status_and_write_nothing() {
        let h = Hooks::fixture();
        let rs = (h.reports)();
        for s in [
            Status::Connected,
            Status::NeedsSetup,
            Status::Error,
            Status::Off,
            Status::Unavailable,
        ] {
            assert!(rs.iter().any(|r| r.status == s));
        }
        assert!(!(h.test)(Id::Narro, None).ok);
        assert!(
            (h.set_secret)(
                Id::Anu,
                "anu-octo".into(),
                Zeroizing::new("two words".into())
            )
            .unwrap_err()
            .contains("spaces")
        );
    }

    #[derive(Default)]
    struct FakeSource {
        list: Option<&'static str>,
        files: Vec<(&'static str, &'static str)>,
        /// `(bin, CLAUDE_CONFIG_DIR)` of each `mcp list`.
        ran: std::sync::Mutex<Vec<(String, Option<String>)>>,
        read: std::sync::Mutex<Vec<PathBuf>>,
    }
    impl FakeSource {
        fn new(list: Option<&'static str>, files: Vec<(&'static str, &'static str)>) -> Self {
            Self {
                list,
                files,
                ..Self::default()
            }
        }
    }
    impl SlackSource for FakeSource {
        fn mcp_list(&self, run: &ClaudeRun) -> Option<String> {
            let dir = run
                .env
                .iter()
                .find(|(k, _)| k == "CLAUDE_CONFIG_DIR")
                .map(|(_, v)| v.clone());
            self.ran.lock().unwrap().push((run.bin.clone(), dir));
            self.list.map(String::from)
        }
        fn read(&self, path: &Path) -> Option<String> {
            self.read.lock().unwrap().push(path.to_path_buf());
            self.files
                .iter()
                .find(|(n, _)| path.ends_with(n))
                .map(|(_, t)| t.to_string())
        }
        fn cwd(&self) -> Option<PathBuf> {
            Some("/w".into())
        }
    }

    #[test]
    fn mcp_list_never_runs_in_a_work_dir() {
        let t = tempfile::tempdir().unwrap();
        let (cfgd, work) = (t.path().join("cfg"), t.path().join("work"));
        std::fs::create_dir_all(&cfgd).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let mut run = ClaudeRun {
            config_dir: cfgd.clone(),
            home: t.path().to_path_buf(),
            work_dirs: vec![work],
            ..ClaudeRun::default()
        };
        assert_eq!(mcp_list_cwd(&run), Some(cfgd));
        run.config_dir = t.path().join("missing");
        assert_eq!(mcp_list_cwd(&run), Some(t.path().to_path_buf()));
        run.home = t.path().join("nohome");
        assert_eq!(mcp_list_cwd(&run), None);
        // `claude auth status` uses the same folder, never `work_dirs[0]` (SA-11).
        let src = include_str!("connect.rs");
        assert!(!src.contains(concat!("run.work_dirs.first()", ".map(PathBuf::as_path)")));
    }

    #[test]
    fn slim_parse_drops_env_and_headers() {
        let raw = r#"{"numStartups":3,"mcpServers":{"slack":{"type":"http","url":"https://mcp.slack.com/mcp","headers":{"Authorization":"Bearer SECRET1"}},
            "x":{"command":"npx","args":["-y","pkg"],"env":{"TOKEN":"SECRET2"}}},
            "projects":{"/w":{"mcpServers":{"p":{"url":"u","env":{"A":"SECRET3"}}},"disabledMcpServers":["x"],"history":[1,2]}}}"#;
        let out = slim_mcp_json(raw.as_bytes()).unwrap();
        assert!(!out.contains("SECRET"), "{out}");
        let w = Path::new("/w");
        let v = ig::parse_mcp_json(&out, &[w]);
        let names: Vec<_> = v.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["slack", "x", "p"]);
        assert_eq!(v[0].target, "https://mcp.slack.com/mcp");
        assert!(slim_mcp_json("nope".as_bytes()).is_none());
        // wrong types do not fail the file
        assert!(slim_mcp_json(r#"{"mcpServers":5,"projects":[]}"#.as_bytes()).is_some());
    }

    fn run_of(cfg: &Config, profile: &str) -> ClaudeRun {
        neil_core::onboard::claude_run(cfg, profile, Path::new("/h"), Vec::new())
    }

    /// `claude mcp list` and Claude's files are those of the active profile.
    #[test]
    fn slack_uses_the_profile_claude_and_config_dir() {
        let cfg = neil_core::config::load_str(
            "[profiles.work]\nclaude_bin = \"/opt/claude-w\"\nclaude_config_dir = \"~/.claude-work\"\n",
        )
        .unwrap();
        let src = FakeSource::new(None, vec![]);
        assert!(slack_via(&src, &run_of(&cfg, "work")).is_none());
        assert_eq!(
            src.ran.lock().unwrap().clone(),
            vec![(
                "/opt/claude-w".to_string(),
                Some("/h/.claude-work".to_string())
            )]
        );
        let read = src.read.lock().unwrap().clone();
        assert!(
            read.contains(&PathBuf::from("/h/.claude-work/.claude.json")),
            "{read:?}"
        );
        assert!(
            read.contains(&PathBuf::from("/h/.claude-work/settings.json")),
            "{read:?}"
        );
        assert!(
            !read.contains(&PathBuf::from("/h/.claude.json")),
            "{read:?}"
        );
    }

    #[test]
    fn slack_is_found_via_claude_list_then_files() {
        let run = run_of(&Config::default(), "default");
        let none = FakeSource::new(None, vec![]);
        assert!(slack_via(&none, &run).is_none());
        let listed = FakeSource::new(
            Some("claude.ai Slack: https://mcp.slack.com/mcp - ✓ Connected\n"),
            vec![],
        );
        let v = slack_via(&listed, &run).unwrap();
        assert_eq!(
            (v.name.as_str(), v.health.as_str()),
            ("claude.ai Slack", "connected")
        );
        // Claude missing: the files still tell.
        let files = FakeSource::new(
            None,
            vec![(
                ".mcp.json",
                r#"{"mcpServers":{"slack":{"url":"https://mcp.slack.com/mcp"}}}"#,
            )],
        );
        let v = slack_via(&files, &run).unwrap();
        assert_eq!((v.name.as_str(), v.source.as_str()), ("slack", ".mcp.json"));
        // Garbage in either place is tolerated.
        let junk = FakeSource::new(Some("error: boom"), vec![("settings.json", "{{{")]);
        assert!(slack_via(&junk, &run).is_none());
    }

    #[test]
    fn block_on_without_runtime() {
        assert_eq!(block_on(async { 7 }), 7);
    }

    #[cfg(unix)]
    #[test]
    fn run_capture_reads_both_streams_and_times_out() {
        let (c, out) = run_capture(
            Path::new("/bin/sh"),
            &["-c", "echo out; echo err >&2; exit 4"],
            Duration::from_secs(5),
        )
        .unwrap();
        assert_eq!(c, 4);
        assert!(out.contains("out") && out.contains("err"), "{out}");
        assert!(
            run_capture(
                Path::new("/bin/sh"),
                &["-c", "sleep 5"],
                Duration::from_millis(100)
            )
            .is_none()
        );
    }
}
