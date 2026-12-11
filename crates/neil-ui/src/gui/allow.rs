//! The Allow rules lens and the spawn notice (improve PLAN 12.4): the orchestrator's read
//! and write run on the runtime, never on the UI thread; each answer goes back to the
//! stage reducer as `stage::Input::Allow` (`back`). Nothing here decides anything.
use super::GuiHandle;
use crate::{
    model::UiState,
    stage::allow_lens::{AllowCmd, AllowIn},
};
use dioxus::prelude::*;
use neil_orchestrator::{Orchestrator, SpawnRequest};

/// The user config the rules are written to: the one setup writes, else the default path.
fn user_config(h: &GuiHandle) -> Option<std::path::PathBuf> {
    let env = |k: &str| std::env::var_os(k);
    (h.setup.as_ref().and_then(|s| s.target.clone()))
        .or_else(|| neil_core::config::user_config_path(&env))
}

/// `Cmd::Allow`: the read of the suggestions or the write of a rule; `back` gets the answer.
pub(crate) fn run(h: &GuiHandle, c: AllowCmd, back: impl FnOnce(AllowIn) + 'static) {
    let o = h.orch.clone();
    let path = user_config(h);
    let task = h.rt.spawn(neil_core::task::boxed(async move {
        match c {
            AllowCmd::Fetch => AllowIn::Suggestions(o.allow_suggestions().await),
            AllowCmd::Set { rule, accept } => {
                let result = match path {
                    Some(p) => Orchestrator::set_allow_rule(p, rule.clone(), accept).await,
                    None => Err("Neil has no user config file to write".into()),
                };
                AllowIn::Done {
                    rule,
                    accept,
                    result,
                }
            }
        }
    }));
    spawn(async move {
        if let Ok(i) = tokio::task::unconstrained(task).await {
            back(i);
        }
    });
}

/// `Cmd::Spawn` from the stage: started as every spawn is, with its toast; a local claude
/// session then names its folder to the stage (`AllowIn::Spawned`), which lists the rules
/// that apply there. The folder is read from the stored session off the UI thread. `back`
/// is called once the spawn is done, with that answer when there is one.
pub(crate) fn start(
    h: &GuiHandle,
    r: SpawnRequest,
    label: Option<String>,
    types: bool,
    mut ui: Signal<UiState>,
    back: impl FnOnce(Option<AllowIn>) + 'static,
) {
    let (o, views) = (h.orch.clone(), h.views.clone());
    let task = h.rt.spawn(neil_core::task::boxed(async move {
        let id = o.spawn(r).await.map_err(|e| e.to_string())?;
        if let Some(why) = o.take_start_failure(&id) {
            return Err(format!("session could not start: {why}"));
        }
        let waits = o.is_queued(&id);
        let cwd = tokio::task::spawn_blocking(neil_core::task::blocking(move || {
            views()
                .into_iter()
                .find(|v| v.facts.id == id)
                .and_then(|v| {
                    let claude = v.agent == neil_core::Agent::Claude;
                    (v.location == neil_core::Location::Local && claude)
                        .then_some(v.work_dir)
                        .flatten()
                })
        }))
        .await
        .ok()
        .flatten();
        Ok((cwd, waits))
    }));
    spawn(async move {
        let res = match tokio::task::unconstrained(task).await {
            Ok(r) => r,
            Err(e) => Err(e.to_string()),
        };
        let (cwd, waits) = res.as_ref().ok().cloned().unwrap_or_default();
        if let Some(l) = label {
            let l = if waits {
                crate::view::queued_label(&l)
            } else {
                l
            };
            ui.write().toast = Some(crate::view::cmd_feedback_for(&l, types, res.map(|_| ())));
        }
        back(cwd.map(|cwd| AllowIn::Spawned { cwd }));
    });
}
