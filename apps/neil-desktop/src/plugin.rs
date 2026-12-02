//! `neil plugin …` and the app side of the plugin host (see docs/PLUGINS.md).
//!
//! The orchestrator never waits on a plugin: bus events are forwarded with a
//! non-blocking `try_send`, the fleet snapshot is refreshed off the hot path, and
//! plugin output comes back as effects that this module applies through local-only
//! paths (desktop notice, log). Write requests are never applied here.
use crate::{cli::PluginCmd, wire};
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
        PluginCmd::Install { path } => {
            let p = r.install(&path)?;
            println!(
                "installed {} {} ({}), {}",
                p.manifest.name,
                p.manifest.version,
                &p.sha256[..12],
                if p.enabled {
                    "enabled (same component as before)"
                } else {
                    "disabled"
                }
            );
            if !p.enabled {
                println!("it asks for:");
                for c in &p.manifest.capabilities {
                    println!("  {:<15} {}", c.as_str(), c.describe());
                }
                println!(
                    "grant with: neil plugin enable {} --grant <list> | --grant-all",
                    p.manifest.name
                );
            }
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

#[cfg(feature = "plugins")]
#[allow(unused_imports)]
// `register_steps` is called once the workflow engine is wired into the app
pub use runtime::{register_steps, start};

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
#[cfg(all(feature = "plugins", feature = "gui"))]
pub fn gui_hooks(
    host: Option<&std::sync::Arc<neil_plugin::host::PluginHost>>,
) -> neil_ui::gui::PluginHooks {
    let Some(host) = host else {
        return Default::default();
    };
    let h = host.clone();
    neil_ui::gui::PluginHooks {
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
    // Used once the workflow engine is wired into the app (see docs/PLUGINS.md).
    #[cfg_attr(not(test), allow(dead_code))]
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
    #[cfg_attr(not(test), allow(dead_code))]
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
            if let Ok(views) = tokio::task::spawn_blocking(move || w2.views()).await {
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
            detail: None,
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

#[cfg(all(test, feature = "plugins"))]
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
        assert!(errs.is_empty());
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
