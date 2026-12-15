//! `neil plugin …` and the app side of the plugin host (see docs/PLUGINS.md).
//!
//! The orchestrator never waits on a plugin: bus events are forwarded with a
//! non-blocking `try_send`, the fleet snapshot is refreshed off the hot path, and
//! plugin output comes back as effects that this module applies through local-only
//! paths (desktop notice, log). Write requests are never applied here.
use crate::{
    cli::{PluginCmd, PluginSecretCmd},
    wire,
};
use anyhow::{Result, anyhow};
use neil_plugin::{Capability, CapabilitySet, Registry};
use std::{path::PathBuf, process::ExitCode};

fn registry(paths: &[PathBuf]) -> Result<Registry> {
    let cfg = wire::load_validated(paths).map_err(|es| anyhow!("{}", es[0]))?;
    Ok(Registry::open(wire::data_dir(&cfg).join("plugins")))
}

fn caps(c: &CapabilitySet) -> String {
    let v: Vec<&str> = c.iter().map(|c| c.as_str()).collect();
    if v.is_empty() {
        "-".into()
    } else {
        v.join(",")
    }
}

pub fn cli(paths: &[PathBuf], c: PluginCmd) -> Result<ExitCode> {
    let r = registry(paths)?;
    match c {
        PluginCmd::Install { path, yes } => {
            let p = r.install(&path)?;
            print!("{}", neil_plugin::install::ask_text(&p));
            if p.enabled {
                println!("enabled (same component and grants as before)");
            } else if yes || ask_yes()? {
                let p = r.enable(&p.manifest.name, &p.manifest.capabilities)?;
                println!("granted {}, enabled", caps(&p.granted));
            } else {
                println!(
                    "installed, disabled. grant with: neil plugin enable {} --grant <list> | --grant-all",
                    p.manifest.name
                );
                return Ok(ExitCode::SUCCESS);
            }
            compile(&r, &p.manifest.name);
            println!("restart neil to load it");
        }
        PluginCmd::List { json } => {
            let ps = r.list()?;
            if json {
                let v: Vec<_> = ps
                    .iter()
                    .map(|p| {
                        serde_json::json!({
                            "name": p.manifest.name, "version": p.manifest.version,
                            "enabled": p.enabled, "sha256": p.sha256,
                            "requested": p.manifest.capabilities, "granted": p.granted,
                            "commands": p.manifest.commands.iter().map(|c| &c.id).collect::<Vec<_>>(),
                            "steps": p.manifest.steps.iter().map(|s| &s.kind).collect::<Vec<_>>(),
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&v)?);
            } else if ps.is_empty() {
                println!("no plugins installed");
            } else {
                for p in &ps {
                    println!(
                        "{:<20} {:<10} {:<8} granted={} requested={}",
                        p.manifest.name,
                        p.manifest.version,
                        if p.enabled { "enabled" } else { "disabled" },
                        caps(&p.granted),
                        caps(&p.manifest.capabilities)
                    );
                }
            }
        }
        PluginCmd::Show { name, json } => show(&r.get(&name)?, json)?,
        PluginCmd::Secret { cmd } => return secret_cmd(&r, cmd),
        PluginCmd::Enable {
            name,
            grant,
            grant_all,
        } => {
            let p = r.get(&name)?;
            let set: CapabilitySet = if grant_all {
                p.manifest.capabilities.clone()
            } else if grant.is_empty() {
                // Fail closed: never enable without an explicit grant.
                eprintln!("{name} asks for:");
                for c in &p.manifest.capabilities {
                    eprintln!("  {:<15} {}", c.as_str(), c.describe());
                }
                eprintln!("pass --grant <list> or --grant-all");
                return Ok(ExitCode::from(2));
            } else {
                grant
                    .iter()
                    .map(|g| g.trim().parse::<Capability>().map_err(|e| anyhow!(e)))
                    .collect::<Result<_>>()?
            };
            let p = r.enable(&name, &set)?;
            println!(
                "enabled {name} with {} (restart neil to load it)",
                caps(&p.granted)
            );
        }
        PluginCmd::Disable { name } => {
            r.disable(&name)?;
            println!("disabled {name}");
        }
        PluginCmd::Remove { name } => {
            r.remove(&name)?;
            println!("removed {name}");
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Keychain account of a plugin secret (`[[secret]] keychain = "<item>"`), service `neil`:
/// `neil-plugin/<plugin>/<item>`, from the broker's single scoping function. Never a
/// profile secret or another plugin's; a hostile name maps to an account that holds nothing.
pub fn secret_account(plugin: &str, item: &str) -> String {
    neil_plugin::broker::scoped_secret_account(plugin, item)
        .unwrap_or_else(|| "neil-plugin/invalid".to_string())
}

/// Whether the keychain holds the plugin's secret item (for the Integrations card).
pub fn secret_is_set(plugin: &str, item: &str) -> bool {
    keychain::get(&secret_account(plugin, item)).is_some()
}

#[cfg(feature = "keychain")]
mod keychain {
    use zeroize::Zeroizing;
    pub fn get(account: &str) -> Option<Zeroizing<String>> {
        keyring::Entry::new("neil", account)
            .and_then(|e| e.get_password())
            .ok()
            .map(Zeroizing::new)
    }
    pub fn set(account: &str, v: &str) -> Result<(), String> {
        keyring::Entry::new("neil", account)
            .and_then(|e| e.set_password(v))
            .map_err(|e| format!("keychain entry {account:?}: {e}"))
    }
    pub fn delete(account: &str) -> Result<bool, String> {
        match keyring::Entry::new("neil", account).and_then(|e| e.delete_credential()) {
            Ok(()) => Ok(true),
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(e) => Err(format!("keychain entry {account:?}: {e}")),
        }
    }
}
#[cfg(not(feature = "keychain"))]
mod keychain {
    pub fn get(_: &str) -> Option<zeroize::Zeroizing<String>> {
        None
    }
    pub fn set(_: &str, _: &str) -> Result<(), String> {
        Err("this build has no keychain support (rebuild with --features keychain)".into())
    }
    pub fn delete(_: &str) -> Result<bool, String> {
        Err("this build has no keychain support (rebuild with --features keychain)".into())
    }
}

/// Where plugin `[[secret]]` values come from: the OS keychain. A value that is read is
/// registered with the redactor, so it is masked in every log, event and error. It is
/// handed to the host's HTTP broker and nowhere else.
#[cfg(feature = "plugins")]
pub struct KeychainSecrets;

#[cfg(feature = "plugins")]
impl neil_plugin::broker::SecretStore for KeychainSecrets {
    fn get(&self, account: &str) -> Option<String> {
        // Only the plugin namespace; the broker already scoped the name.
        if !account.starts_with(neil_plugin::broker::SECRET_NAMESPACE) || account.contains("..") {
            return None;
        }
        let v = keychain::get(account)?;
        neil_runner::register_secret(&v);
        Some(v.to_string())
    }
}

/// The Feed row text (`sub.failed`) of a plugin that was suspended for failures or for
/// running over its time budget.
pub fn suspended_text(plugin: &str) -> String {
    format!(
        "plugin {plugin} is suspended: it failed or ran over its time or fuel budget 3 times in a row; restart neil to run it again (see `neil plugin show {plugin}`)"
    )
}

/// The one question of `install`. Without a terminal the answer is no (use `--yes`).
fn ask_yes() -> Result<bool> {
    use std::io::{IsTerminal, Write};
    if !std::io::stdin().is_terminal() {
        println!("(no terminal: pass --yes to grant)");
        return Ok(false);
    }
    print!("grant all of this and enable? [y/N] ");
    std::io::stdout().flush()?;
    let mut l = String::new();
    std::io::stdin().read_line(&mut l)?;
    Ok(matches!(l.trim(), "y" | "Y" | "yes"))
}

/// Compiles the installed plugin with the helper next to `neil`. A failure is reported,
/// not fatal: the plugin stays installed and the printed command repeats the step.
fn compile(r: &Registry, name: &str) {
    let root = r.root().display();
    match neil_plugin::install::find_helper() {
        None => println!(
            "compile it: {} {root} {name}   (helper not found next to neil)",
            neil_plugin::install::HELPER
        ),
        Some(h) => match neil_plugin::install::run_helper(
            &h,
            r.root(),
            name,
            neil_plugin::install::COMPILE_TIMEOUT,
        ) {
            Ok(l) => println!("{l}"),
            Err(e) => println!(
                "compile failed: {e}\n  repeat: {} {root} {name}",
                h.display()
            ),
        },
    }
}

fn show(p: &neil_plugin::InstalledPlugin, json: bool) -> Result<()> {
    print!("{}", show_text(p, json)?);
    Ok(())
}

/// `neil plugin show`: what the plugin asks for and has. Secrets by name and presence
/// only, never a value.
fn show_text(p: &neil_plugin::InstalledPlugin, json: bool) -> Result<String> {
    show_with(p, json, &|s| {
        keychain::get(&secret_account(&p.manifest.name, &s.keychain)).is_some()
    })
}

fn show_with(
    p: &neil_plugin::InstalledPlugin,
    json: bool,
    is_set: &dyn Fn(&neil_plugin::SecretDecl) -> bool,
) -> Result<String> {
    use std::fmt::Write;
    let mut o = String::new();
    macro_rules! w {
        ($($t:tt)*) => {
            let _ = writeln!(o, $($t)*);
        };
    }
    let m = &p.manifest;
    let set = |s: &neil_plugin::SecretDecl| is_set(s);
    if json {
        let v = serde_json::json!({
            "name": m.name, "version": m.version, "api": m.api, "description": m.description,
            "sha256": p.sha256, "enabled": p.enabled,
            "requested": m.capabilities, "granted": p.granted,
            "http": m.http, "poll": m.poll, "emits": m.emits, "actions": m.actions,
            // Presence only, never the value.
            "secrets": m.secrets.iter().map(|s| serde_json::json!({
                "name": s.name, "keychain": s.keychain, "header": s.header,
                "hosts": m.secret_hosts(s), "set": set(s),
            })).collect::<Vec<_>>(),
        });
        writeln!(o, "{}", serde_json::to_string_pretty(&v)?)?;
        return Ok(o);
    }
    w!(
        "{} {} (api {}) {}",
        m.name,
        m.version,
        m.api,
        if p.enabled { "enabled" } else { "disabled" }
    );
    if !m.description.is_empty() {
        w!("  {}", m.description);
    }
    w!(
        "  component  sha256 {}",
        &p.sha256[..12.min(p.sha256.len())]
    );
    w!("  granted    {}", caps(&p.granted));
    let missing: Vec<&str> = m
        .capabilities
        .iter()
        .filter(|c| !p.granted.contains(c))
        .map(|c| c.as_str())
        .collect();
    if !missing.is_empty() {
        w!("  not granted {}", missing.join(","));
    }
    for l in m.network_summary() {
        w!("  {l}");
    }
    for s in &m.secrets {
        w!(
            "  secret `{}`: {}",
            s.name,
            if set(s) {
                "set in the keychain".to_string()
            } else {
                format!(
                    "NOT SET: {}",
                    neil_plugin::broker::secret_missing_hint(&m.name, &s.name)
                )
            }
        );
    }
    if m.poll.is_some() {
        w!(
            "  budgets    poll 30 s wall clock, 50 M fuel per call; 3 failures in a row suspend it until restart"
        );
    }
    if let Some(po) = &m.poll {
        w!(
            "  polls every {}s (minimum 60); subscribe with:\n    [[subscription]]\n    id = \"{n}\"\n    kind = \"plugin\"\n    plugin = \"{n}\"",
            po.every_secs,
            n = m.name
        );
    }
    for e in &m.emits {
        w!("  emits      {} ({})", e.kind, e.label);
    }
    for a in &m.actions {
        w!("  action     {} ({})", a.id, a.title);
    }
    Ok(o)
}

fn secret_cmd(r: &Registry, c: PluginSecretCmd) -> Result<ExitCode> {
    let (plugin, name, set) = match &c {
        PluginSecretCmd::Set { plugin, secret } => (plugin, secret, true),
        PluginSecretCmd::Forget { plugin, secret } => (plugin, secret, false),
    };
    let p = r.get(plugin)?;
    let Some(decl) = p.manifest.secrets.iter().find(|s| &s.name == name) else {
        let names: Vec<&str> = p.manifest.secrets.iter().map(|s| s.name.as_str()).collect();
        return Err(anyhow!(
            "{plugin} declares no secret {name:?} (it has: {})",
            if names.is_empty() {
                "none".into()
            } else {
                names.join(", ")
            }
        ));
    };
    let account = secret_account(&p.manifest.name, &decl.keychain);
    if set {
        let v = read_secret(&format!("{plugin} secret {name}: "))?;
        keychain::set(&account, v.trim()).map_err(|e| anyhow!(e))?;
        println!("{plugin} secret {name} stored in the keychain");
    } else if keychain::delete(&account).map_err(|e| anyhow!(e))? {
        println!("{plugin} secret {name} removed from the keychain");
    } else {
        println!("{plugin} secret {name} was not in the keychain");
    }
    Ok(ExitCode::SUCCESS)
}

/// A value from a pipe, or a no-echo prompt on a terminal. Never an argument (shell
/// history) and never echoed.
fn read_secret(prompt: &str) -> Result<zeroize::Zeroizing<String>> {
    use std::io::{IsTerminal, Read};
    let v = if std::io::stdin().is_terminal() {
        rpassword::prompt_password(prompt)?
    } else {
        let mut s = String::new();
        std::io::stdin().take(64 * 1024).read_to_string(&mut s)?;
        s
    };
    if v.trim().is_empty() {
        return Err(anyhow!("empty value"));
    }
    Ok(zeroize::Zeroizing::new(v))
}

#[cfg(feature = "plugins")]
pub use runtime::{host, poll_wait, register_steps, start, start_for_check};

/// Adds the `[[rule]]`s of enabled, untampered plugins granted `rules` as attention
/// rules named `plugin.<plugin>.<rule>`. They notify no bridge (they only raise
/// attention on the board) and never touch a guard, gate or write shape. A rule whose
/// CEL does not compile, or whose name is taken, is skipped with a warning.
pub fn merge_rules(cfg: &mut neil_core::config::Config, root: &std::path::Path) {
    let (ok, _) = Registry::open(root).loadable();
    for p in ok.iter().filter(|p| p.granted.contains(&Capability::Rules)) {
        for r in &p.manifest.rules {
            let name = format!("plugin.{}.{}", p.manifest.name, r.name);
            if cfg.attention.iter().any(|a| a.name == name) {
                continue;
            }
            if let Err(e) = neil_rules::compile_check(&r.when) {
                tracing::warn!("plugin rule {name} skipped: {e}");
                continue;
            }
            cfg.attention.push(neil_core::config::Attention {
                name,
                when: r.when.clone(),
                priority: 0,
                notify: vec![],
            });
        }
    }
}

/// Palette commands of the loaded plugins and a non-blocking way to run them.
#[cfg(all(feature = "plugins", feature = "app-handle"))]
pub fn gui_hooks(
    host: Option<&std::sync::Arc<neil_plugin::host::PluginHost>>,
) -> neil_ui::handle::PluginHooks {
    let Some(host) = host else {
        return Default::default();
    };
    let h = host.clone();
    neil_ui::handle::PluginHooks {
        commands: host
            .commands()
            .into_iter()
            .map(|(plugin, c)| neil_ui::PluginCommand {
                plugin,
                command: c.id,
                title: c.title,
            })
            .collect(),
        run: Some(std::sync::Arc::new(move |p, c, s| {
            h.run_command(p, c, s.map(|s| s.to_string()))
                .map_err(|e| e.to_string())
        })),
    }
}

#[cfg(feature = "plugins")]
mod runtime {
    use crate::wire::{self, Wire};
    use neil_bridge::{CommBridge, OsNotifyBridge, Outbound};
    use neil_core::{Light, SessionId};
    use neil_plugin::{
        Registry,
        host::{Effect, FleetEntry, HostConfig, PluginEvent, PluginHost},
    };
    use neil_runner::Redactor;
    use std::{sync::Arc, time::Duration};
    use tokio_util::sync::CancellationToken;

    /// A plugin `[[step]]` kind as a workflow step kind. The step's params and run
    /// context go to the plugin as JSON (`{"params":…,"ctx":…}`); a JSON object answer
    /// becomes the step's outputs, anything else lands in `output`. Never a write.
    struct PluginStep {
        host: Arc<PluginHost>,
        plugin: String,
        kind: &'static str,
    }

    #[async_trait::async_trait]
    impl neil_workflow::StepKind for PluginStep {
        fn name(&self) -> &'static str {
            self.kind
        }
        fn validate(&self, _params: &toml::Table) -> Result<(), String> {
            Ok(())
        }
        fn describe(&self, _params: &toml::Table) -> String {
            format!("plugin {} step {}", self.plugin, self.kind)
        }
        async fn run(
            &self,
            cx: &neil_workflow::StepCx<'_>,
        ) -> Result<neil_workflow::Outputs, String> {
            let params = serde_json::to_value(cx.params).map_err(|e| e.to_string())?;
            let input = serde_json::json!({ "params": params, "ctx": cx.ctx }).to_string();
            let rx = self
                .host
                .run_step(self.kind, &input)
                .map_err(|e| e.to_string())?;
            let out = tokio::time::timeout(Duration::from_secs(10), rx)
                .await
                .map_err(|_| format!("plugin {} step {} timed out", self.plugin, self.kind))?
                .map_err(|_| format!("plugin {} stopped", self.plugin))??;
            Ok(match serde_json::from_str::<serde_json::Value>(&out) {
                Ok(serde_json::Value::Object(m)) => m,
                Ok(v) => [("output".to_string(), v)].into_iter().collect(),
                Err(_) => [("output".to_string(), out.into())].into_iter().collect(),
            })
        }
    }

    /// Adds the step kinds of plugins granted `workflow-steps` to a workflow registry.
    /// A kind that clashes with an existing one is skipped (built-ins win).
    pub fn register_steps(host: &Arc<PluginHost>, reg: &mut neil_workflow::Registry) {
        for (plugin, s) in host.step_kinds() {
            // Leaked once per kind at startup: the registry keys are `&'static str`.
            let kind: &'static str = Box::leak(s.kind.into_boxed_str());
            let step = PluginStep {
                host: host.clone(),
                plugin: plugin.clone(),
                kind,
            };
            if let Err(e) = reg.register(Arc::new(step)) {
                tracing::warn!(plugin, "plugin step skipped: {e}");
            }
        }
    }

    static HOST: std::sync::RwLock<Option<Arc<PluginHost>>> = std::sync::RwLock::new(None);

    /// Held by a test for as long as its host is the running one: tests that need a host
    /// run one after the other, each with its own, so none sees the host of another.
    #[cfg(all(test, feature = "plugin-compile"))]
    pub struct TestHost(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

    #[cfg(all(test, feature = "plugin-compile"))]
    impl Drop for TestHost {
        fn drop(&mut self) {
            *HOST.write().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    /// Make `h` the running host until the returned guard drops. Waits for any other
    /// test that holds one.
    #[cfg(all(test, feature = "plugin-compile"))]
    pub fn set_host_for_test(h: Arc<PluginHost>) -> TestHost {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        *HOST.write().unwrap_or_else(|e| e.into_inner()) = Some(h);
        TestHost(g)
    }

    /// The running plugin host, once [`start`] has made one. Subscriptions of
    /// `kind = "plugin"` poll through it.
    pub fn host() -> Option<Arc<PluginHost>> {
        HOST.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The host, waiting (without blocking a thread) up to `wait` for [`start`]: the
    /// subscription loops begin a moment before the plugin host is up.
    pub async fn host_within(wait: Duration) -> Option<Arc<PluginHost>> {
        let t = std::time::Instant::now();
        loop {
            if let Some(h) = host() {
                return Some(h);
            }
            if t.elapsed() >= wait {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// One poll of `plugin`. `Ok(None)`: the host's floor between two polls said "too
    /// soon" (not an error). Never blocks: the work runs on the plugin's own thread and
    /// this only awaits the reply, bounded.
    pub async fn poll_wait(
        plugin: &str,
        cursor: Option<String>,
    ) -> Result<Option<neil_plugin::PollOut>, String> {
        use neil_plugin::host::HostError;
        let Some(h) = host_within(Duration::from_secs(5)).await else {
            return Err(format!(
                "plugin {plugin} is not running (installed, enabled, granted `poll`? see `neil plugin show {plugin}`)"
            ));
        };
        if h.stats()
            .iter()
            .any(|(n, st)| n == plugin && st.suspended.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(super::suspended_text(plugin));
        }
        let rx = match h.poll(plugin, cursor) {
            Ok(rx) => rx,
            Err(HostError::TooSoon(_)) => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        match tokio::time::timeout(Duration::from_secs(60), rx).await {
            Err(_) => Err(format!("plugin {plugin} poll timed out")),
            Ok(Err(_)) => Err(format!("plugin {plugin} stopped")),
            Ok(Ok(r)) => r.map(Some),
        }
    }

    /// A host for `neil sub check`: no event forwarding, just polls. A no-op if the app
    /// already made one (it never does in a CLI process).
    pub fn start_for_check(w: &Arc<Wire>) {
        if host().is_none() {
            // The token is never cancelled: the process exits when the check is done.
            let _ = start(w, CancellationToken::new());
        }
    }

    /// Loads the enabled, granted, untampered plugins and wires them to the bus.
    /// `None` when there is nothing to run.
    pub fn start(w: &Arc<Wire>, stop: CancellationToken) -> Option<Arc<PluginHost>> {
        let reg = Registry::open(wire::data_dir(&w.cfg).join("plugins"));
        let (ok, skipped) = reg.loadable();
        for e in &skipped {
            tracing::warn!("plugin skipped: {e}");
        }
        if ok.is_empty() {
            return None;
        }
        let redactor = Arc::new(Redactor::default());
        let r = redactor.clone();
        let cfg = HostConfig {
            redact: Arc::new(move |s: &str| r.redact(s)),
            cache: true,
            secrets: Some(Arc::new(super::KeychainSecrets)),
            ..HostConfig::default()
        };
        let (host, effects, errs) = PluginHost::start(ok, cfg);
        for e in &errs {
            tracing::warn!("plugin not loaded: {e}");
        }
        if host.is_empty() {
            return None;
        }
        let host = Arc::new(host);
        {
            // The first host stays the running one.
            let mut w = HOST.write().unwrap_or_else(|e| e.into_inner());
            if w.is_none() {
                *w = Some(host.clone());
            }
        }
        tokio::spawn(forward_events(
            host.clone(),
            w.bus.subscribe(),
            stop.clone(),
        ));
        if host.wants_fleet() {
            tokio::spawn(refresh_fleet(host.clone(), w.clone(), stop.clone()));
        }
        tokio::spawn(apply_effects(effects, redactor, stop));
        Some(host)
    }

    async fn forward_events(
        host: Arc<PluginHost>,
        mut rx: tokio::sync::broadcast::Receiver<Arc<neil_core::Event>>,
        stop: CancellationToken,
    ) {
        loop {
            let ev = tokio::select! {
                _ = stop.cancelled() => return,
                r = rx.recv() => match r {
                    Ok(ev) => ev,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => return,
                },
            };
            if host.wants(&ev.kind) {
                host.dispatch(Arc::new(PluginEvent {
                    session_id: ev.session_id.to_string(),
                    kind: ev.kind.clone(),
                    data_json: ev.data.to_string(),
                    ts_unix: ev.ts.unix_timestamp(),
                }));
            }
        }
    }

    async fn refresh_fleet(host: Arc<PluginHost>, w: Arc<Wire>, stop: CancellationToken) {
        loop {
            let w2 = w.clone();
            if let Ok(views) =
                tokio::task::spawn_blocking(neil_core::task::blocking(move || w2.views())).await
            {
                host.set_fleet(
                    views
                        .into_iter()
                        .map(|v| FleetEntry {
                            id: v.facts.id.to_string(),
                            title: v.title,
                            repo: v.facts.repo,
                            status: v.facts.status,
                            state: v.facts.state,
                            light: format!("{:?}", v.facts.light).to_lowercase(),
                        })
                        .collect(),
                );
            }
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            }
        }
    }

    async fn apply_effects(
        mut rx: tokio::sync::mpsc::Receiver<Effect>,
        redactor: Arc<Redactor>,
        stop: CancellationToken,
    ) {
        let os = OsNotifyBridge::new(Redactor::default());
        let notice = |title: String, text: String| Outbound {
            session_id: SessionId::new(),
            title,
            text: redactor.redact(&text),
            light: Light::Blue,
            thread: None,
            repo: None,
            muted: false,
        };
        loop {
            let e = tokio::select! {
                _ = stop.cancelled() => return,
                e = rx.recv() => match e { Some(e) => e, None => return },
            };
            match e {
                Effect::Notify {
                    plugin,
                    title,
                    body,
                } => {
                    tracing::info!(plugin, "plugin notice: {title}");
                    let _ = os.notify(&notice(format!("{plugin}: {title}"), body)).await;
                }
                Effect::Inbox {
                    plugin,
                    title,
                    body,
                    ..
                } => {
                    tracing::info!(plugin, "plugin inbox item: {title}");
                    let _ = os
                        .notify(&notice(format!("{plugin} · inbox: {title}"), body))
                        .await;
                }
                // Fail closed: a plugin can ask, but nothing writes on its behalf yet.
                // Approval through the guarded write path is tracked in docs/PLUGINS.md.
                Effect::WriteRequest {
                    plugin,
                    shape,
                    session,
                    ..
                } => tracing::warn!(
                    plugin,
                    "plugin asked for write shape {shape} on {session}; not applied (plugin writes need approval)"
                ),
                Effect::Log { plugin, msg } => tracing::info!(plugin, "{msg}"),
                Effect::Failed {
                    plugin,
                    call,
                    error,
                } => {
                    tracing::warn!(plugin, "plugin {call} failed: {error}")
                }
                Effect::Suspended { plugin } => {
                    tracing::warn!(plugin, "plugin suspended after repeated failures");
                    let _ = os
                        .notify(&notice(
                            format!("Plugin {plugin} suspended"),
                            "It failed or ran over its time budget repeatedly; it stays off until neil restarts.".into(),
                        ))
                        .await;
                }
            }
        }
    }
}

#[cfg(all(test, feature = "plugin-compile"))]
pub use runtime::set_host_for_test;

/// Plugin items (capability `activities`, `a e`): the kinds the running plugins declare,
/// their `list-items` (bounded wait, a job thread only) and why a plugin cannot answer.
/// Neil never reads a token here: the plugin's own requests go through the broker.
#[cfg(all(feature = "plugins", feature = "tui"))]
pub mod items {
    use neil_core::kind::{ItemState, State};
    use neil_subscribe::plugin::{ItemKind, url_on_hosts};
    use neil_tui::views::home::store::{ItemKindLine, ListedItem};
    use std::time::Duration;

    /// How long `a e` waits for a plugin's `list-items`.
    pub const LIST_WAIT: Duration = Duration::from_secs(10);

    /// The item kinds of the running plugins granted `activities`, with their labels.
    pub fn kinds() -> Vec<(ItemKind, String)> {
        let Some(h) = super::runtime::host() else {
            return vec![];
        };
        (h.activity_kinds().into_iter())
            .map(|(plugin, d, hosts)| {
                (
                    ItemKind {
                        plugin,
                        kind: d.kind,
                        hosts,
                    },
                    d.label,
                )
            })
            .collect()
    }

    pub fn lines() -> Vec<ItemKindLine> {
        (kinds().into_iter())
            .map(|(k, label)| ItemKindLine {
                plugin: k.plugin,
                kind: k.kind,
                label,
            })
            .collect()
    }

    /// One `list-items` call. BLOCKS (at most [`LIST_WAIT`]): a job thread only.
    pub fn list(
        rt: &tokio::runtime::Handle,
        plugin: &str,
        kind: &str,
        query: &str,
    ) -> Result<Vec<ListedItem>, String> {
        if let Some(why) = down(plugin) {
            return Err(why);
        }
        let h = super::runtime::host().ok_or("no plugin is running")?;
        let hosts = (kinds().into_iter())
            .find(|(k, _)| k.plugin == plugin && k.kind == kind)
            .map(|(k, _)| k.hosts)
            .unwrap_or_default();
        let rx = h
            .list_items(plugin, kind, query)
            .map_err(|e| e.to_string())?;
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        match rt.block_on(async { tokio::time::timeout(LIST_WAIT, rx).await }) {
            Err(_) | Ok(Err(_)) => Err(neil_tui::views::lanes::kinds::ext::NO_ANSWER.into()),
            Ok(Ok(r)) => r.map(|v| {
                (v.into_iter())
                    .map(|i| ListedItem {
                        id: i.id,
                        title: i.title,
                        state: ItemState {
                            state: State::parse(&i.state),
                            needs: i.needs,
                            text: i.text,
                            url: i.url.filter(|u| url_on_hosts(u, &hosts)),
                            facts: vec![],
                            read_at: now,
                        }
                        .clean(),
                    })
                    .collect()
            }),
        }
    }

    /// How long the `.` menu waits for an item action. The plugin's own call is stopped
    /// earlier, at the host's `poll_budget`; this bounds the wait for a busy queue too.
    pub const ACTION_WAIT: Duration = Duration::from_secs(15);

    /// The item actions of the running plugins granted `activities` (no plugin call).
    pub fn actions() -> Vec<neil_tui::views::home::store::ItemActionLine> {
        let Some(h) = super::runtime::host() else {
            return vec![];
        };
        (h.item_actions().into_iter())
            .filter_map(|(plugin, a, granted)| {
                Some(neil_tui::views::home::store::ItemActionLine {
                    plugin,
                    kind: a.kind?,
                    id: a.id,
                    label: a.title,
                    key: a.key,
                    write: a.write,
                    granted,
                })
            })
            .collect()
    }

    /// Runs item action `action` on item `id` of `kind`. BLOCKS (at most
    /// [`ACTION_WAIT`]): a job thread only. The plugin gets the item id, never a shell.
    /// An answer that is the item as JSON (as in its item events) is its new state.
    pub fn run(
        rt: &tokio::runtime::Handle,
        plugin: &str,
        kind: &str,
        id: &str,
        action: &str,
    ) -> Result<Option<ItemState>, String> {
        if let Some(why) = down(plugin) {
            return Err(why);
        }
        let h = super::runtime::host().ok_or("no plugin is running")?;
        let k = (kinds().into_iter())
            .find(|(k, _)| k.plugin == plugin && k.kind == kind)
            .map(|(k, _)| k)
            .ok_or_else(|| format!("plugin {plugin} has no item kind {kind}"))?;
        let rx = (h.run_item_action(plugin, action, kind, id)).map_err(|e| e.to_string())?;
        let answer = match rt.block_on(async { tokio::time::timeout(ACTION_WAIT, rx).await }) {
            Err(_) | Ok(Err(_)) => return Err(neil_tui::views::lanes::kinds::ext::NO_ANSWER.into()),
            Ok(Ok(r)) => r?,
        };
        Ok(state_of(&k, id, &answer))
    }

    /// The item's state from an action's answer: the item as JSON with the same id (checked
    /// like an item event: https URL on a manifest host, text capped). Else `None`.
    pub fn state_of(k: &ItemKind, id: &str, answer: &str) -> Option<ItemState> {
        let now = time::OffsetDateTime::now_utc().unix_timestamp();
        let ev = vec![(k.kind.clone(), answer.to_string())];
        let (items, _) =
            neil_subscribe::plugin::split_items(&k.plugin, std::slice::from_ref(k), ev, now);
        let key = neil_subscribe::plugin::item_key(&k.kind, id);
        items.into_iter().find(|i| i.key == key).map(|i| i.state)
    }

    /// Why `plugin` cannot answer now (not running, suspended, changed or not granted
    /// `activities`), `None` while it runs.
    pub fn down(plugin: &str) -> Option<String> {
        let Some(h) = super::runtime::host() else {
            return Some(format!(
                "plugin {plugin} is not running (see `neil plugin show {plugin}`)"
            ));
        };
        let st = h.stats().into_iter().find(|(n, _)| n == plugin);
        match st {
            None => Some(format!(
                "plugin {plugin} is not loaded: changed since it was granted, or disabled (see `neil plugin show {plugin}`)"
            )),
            Some((_, s)) if s.suspended.load(std::sync::atomic::Ordering::Relaxed) => {
                Some(super::suspended_text(plugin))
            }
            Some(_) if !kinds().iter().any(|(k, _)| k.plugin == plugin) => Some(format!(
                "plugin {plugin} is not granted `activities` (see `neil plugin show {plugin}`)"
            )),
            Some(_) => None,
        }
    }

    /// Marks the rows of plugins that cannot answer: state unknown (`…`) and the reason as
    /// a fact Details shows. Only the in-memory snapshot changes; the stored state stays.
    pub fn mark_down(s: &mut neil_tui::views::home::store::Snapshot) {
        use neil_core::project::ActivityKind;
        let mut why: Vec<(String, Option<String>)> = vec![];
        for a in s.acts.iter().filter(|a| a.kind == ActivityKind::Ext) {
            let Some((plugin, _, _)) = neil_tui::views::lanes::kinds::ext::parts(&a.key) else {
                continue;
            };
            let d = match why.iter().find(|(p, _)| p == plugin) {
                Some((_, d)) => d.clone(),
                None => {
                    let d = down(plugin);
                    why.push((plugin.to_string(), d.clone()));
                    d
                }
            };
            let Some(d) = d else { continue };
            let i = match s.states.iter().position(|(id, _)| *id == a.id) {
                Some(i) => i,
                None => {
                    s.states.push((a.id, ItemState::default()));
                    s.states.len() - 1
                }
            };
            let st = &mut s.states[i].1;
            st.state = State::Unknown;
            st.needs = false;
            st.facts.push(("Plugin".into(), d));
        }
    }

    #[cfg(test)]
    mod action_tests {
        use super::*;

        #[test]
        fn an_action_answer_is_the_items_state_only_for_the_same_item() {
            let k = ItemKind {
                plugin: "acme-tracker".into(),
                kind: "acme-tracker.ticket".into(),
                hosts: vec!["tracker.example".into()],
            };
            let ok = r#"{"id":"T-1","title":"t","state":"done","needs":false,"text":"closed by you","url":"https://tracker.example/acme/widgets/1"}"#;
            let st = state_of(&k, "T-1", ok).unwrap();
            assert_eq!((st.state, st.text.as_str()), (State::Done, "closed by you"));
            assert!(st.url.is_some());
            // Another item's state, plain text or a link off the manifest hosts.
            assert!(state_of(&k, "T-2", ok).is_none());
            assert!(state_of(&k, "T-1", "closed").is_none());
            let off = ok.replace("tracker.example", "evil.example");
            assert!(state_of(&k, "T-1", &off).unwrap().url.is_none());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn granted_rules_become_attention_rules_others_do_not() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("plugin.toml"),
            "name = \"r\"\nversion = \"1\"\napi = 1\ncapabilities = [\"rules\"]\n\
             [[rule]]\nname = \"stale\"\nwhen = \"session.age_secs > 3600\"\n\
             [[rule]]\nname = \"bad\"\nwhen = \"((\"\n",
        )
        .unwrap();
        fs::write(src.join("plugin.wasm"), b"\0asm").unwrap();
        let root = t.path().join("plugins");
        let reg = Registry::open(&root);
        reg.install(&src).unwrap();
        let mut cfg = neil_core::config::Config::default();
        merge_rules(&mut cfg, &root);
        assert!(cfg.attention.is_empty(), "not enabled: nothing merged");
        reg.enable("r", &[Capability::Rules].into()).unwrap();
        merge_rules(&mut cfg, &root);
        let names: Vec<_> = cfg.attention.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["plugin.r.stale"]);
        assert!(cfg.attention[0].notify.is_empty());
    }
}

// Installs a raw `.wasm`, which only a build with the Cranelift compiler can load (decision D4).
#[cfg(all(test, feature = "plugin-compile"))]
mod runtime_tests {
    use super::*;
    use neil_plugin::host::{HostConfig, PluginHost};
    use std::{fs, sync::Arc};

    const FIXTURE: &[u8] =
        include_bytes!("../../../crates/neil-plugin/tests/fixtures/test-plugin.wasm");

    #[tokio::test]
    async fn plugin_steps_register_as_workflow_kinds() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("plugin.toml"),
            "name = \"fx\"\nversion = \"1\"\napi = 1\ncapabilities = [\"workflow-steps\"]\n\
             [[step]]\nkind = \"echo\"\n[[step]]\nkind = \"run\"\n",
        )
        .unwrap();
        fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
        let reg = Registry::open(t.path().join("plugins"));
        reg.install(&src).unwrap();
        reg.enable("fx", &[Capability::WorkflowSteps].into())
            .unwrap();
        let (host, _rx, errs) = PluginHost::start(reg.loadable().0, HostConfig::default());
        assert!(errs.is_empty(), "{errs:?}");
        let host = Arc::new(host);
        let mut wf = neil_workflow::Registry::builtin();
        register_steps(&host, &mut wf);
        // `run` is a built-in: the plugin cannot shadow it.
        assert!(wf.get("echo").is_some());
        let run = wf.get("run").unwrap().describe(&toml::Table::new());
        assert!(!run.starts_with("plugin"), "{run}");
        let rx = host.run_step("echo", "{}").unwrap();
        assert_eq!(rx.await.unwrap().unwrap(), "{\"kind\":\"echo\",\"len\":2}");
    }
}

// The shipped build has the runtime but no compiler (decision D4): a plugin runs only from a
// `plugin.cwasm` written by `neil-plugin-compile`. This test builds that helper with cargo
// (the compiler lives in the helper's build, never in this one), precompiles the fixture and
// loads it through the plugin host. Same workspace lockfile, so the wasmtime version matches.
#[cfg(all(test, feature = "plugins", not(feature = "plugin-compile")))]
mod cwasm_tests {
    use super::*;
    use neil_plugin::host::{HostConfig, PluginHost};
    use std::{fs, process::Command};

    const FIXTURE: &[u8] =
        include_bytes!("../../../crates/neil-plugin/tests/fixtures/test-plugin.wasm");

    #[tokio::test]
    async fn runtime_only_build_loads_a_precompiled_cwasm() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(
            src.join("plugin.toml"),
            "name = \"fx\"\nversion = \"1\"\napi = 1\ncapabilities = [\"workflow-steps\"]\n\
             [[step]]\nkind = \"echo\"\n",
        )
        .unwrap();
        fs::write(src.join("plugin.wasm"), FIXTURE).unwrap();
        let root = t.path().join("plugins");
        let reg = Registry::open(&root);
        reg.install(&src).unwrap();
        reg.enable("fx", &[Capability::WorkflowSteps].into())
            .unwrap();
        // Without a `.cwasm` this build cannot load the component.
        let (_, _, errs) = PluginHost::start(reg.loadable().0, HostConfig::default());
        if errs.is_empty() {
            eprintln!("skipped: another crate in this build enabled neil-plugin/compile");
            return;
        }
        let out = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .args([
                "run",
                "--quiet",
                "-p",
                "neil-plugin",
                "--features",
                "compile",
                "--bin",
                "neil-plugin-compile",
                "--",
            ])
            .arg(&root)
            .arg("fx")
            .output()
            .expect("run cargo");
        assert!(
            out.status.success(),
            "neil-plugin-compile: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(root.join("fx").join("plugin.cwasm").exists());
        let (host, _rx, errs) = PluginHost::start(reg.loadable().0, HostConfig::default());
        assert!(errs.is_empty(), "{errs:?}");
        let rx = host.run_step("echo", "{}").unwrap();
        assert_eq!(rx.await.unwrap().unwrap(), "{\"kind\":\"echo\",\"len\":2}");
    }

    const LINEAR_LIKE: &str = "name = \"acme-board\"\nversion = \"0.1.0\"\napi = 2\n\
        capabilities = [\"http\", \"poll\", \"emit-events\"]\n\
        [http]\nhosts = [\"api.acme.example\"]\n\
        [[secret]]\nname = \"board\"\nheader = \"Authorization\"\nkeychain = \"board-key\"\nprefix = \"Bearer \"\n\
        [poll]\nevery_secs = 120\n\
        [[emits]]\nkind = \"acme-board.card\"\nlabel = \"Card\"\n";

    #[test]
    fn show_names_secrets_and_never_prints_a_value() {
        let t = tempfile::tempdir().unwrap();
        let src = t.path().join("src");
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join("plugin.toml"), LINEAR_LIKE).unwrap();
        fs::write(src.join("plugin.wasm"), b"\0asm").unwrap();
        let p = Registry::open(t.path().join("plugins"))
            .install(&src)
            .unwrap();
        // The value a keychain would hold: the closure answers presence only.
        let value = "hunter2-0123456789abcdef";
        for json in [false, true] {
            for set in [false, true] {
                let out = show_with(&p, json, &|_| set).unwrap();
                assert!(!out.contains(value), "{out}");
                assert!(!out.contains("Bearer hunter"), "{out}");
                assert!(out.contains("board"), "{out}");
                assert!(out.contains(&p.sha256[..12]), "{out}");
                if !json {
                    assert!(
                        out.contains(if set {
                            "set in the keychain"
                        } else {
                            "NOT SET"
                        }),
                        "{out}"
                    );
                }
            }
        }
        let q = neil_plugin::install::ask_text(&p);
        assert!(q.contains("api.acme.example") && q.contains("`board`") && !q.contains(value));
    }
}
