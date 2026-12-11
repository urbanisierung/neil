//! 3.x: the Cmds of the reducer that act through `AppHandle` (the GUI's `exec(Cmd)`):
//! opens, PR tasks, cloud check, view reloads, resume, follow/clone, spawn, group edits,
//! terminate, Allow rules. Each runs off the loop thread (H3, the app's runtime) and answers
//! with [`LensMsg::Done`] (a toast) or a lens message the loop applies.
//!
//! Not here (phase 2, they need a terminal guard or screen): `Answer`, `SendLine`,
//! `Compact`, `SendKeys`, `Narro`, `Local` terminal Cmds. Not here either: `Config` (the
//! Settings lens keeps its own edit state, 4b) and the dialogs of setup.

use super::Msg as LensMsg;
use super::host::one;
use crate::Msg as RootMsg;
use crate::app::Jobs;
use neil_board::Surface;
use neil_core::SessionId;
use neil_ui::registry::ViewId;
use neil_ui::stage::allow_lens::{AllowCmd, AllowIn};
use neil_ui::views::ViewData;
use neil_ui::{BrowserLink, Cmd, Toast};
use std::future::Future;

impl Jobs {
    /// Runs the Cmds of this file; any other Cmd comes back.
    pub fn run_more(&self, cmd: Cmd) -> Option<Cmd> {
        let h = self.h.clone();
        match cmd {
            Cmd::OpenPr(l) => self.open(BrowserLink::Pr(l), None),
            Cmd::OpenCompare(l) => self.open(BrowserLink::Compare(l), None),
            Cmd::OpenArtifact { link, profile } => {
                self.open(BrowserLink::Artifact(link), Some(profile));
            }
            Cmd::OpenClaude { link, profile, by } => self.open_claude(link, profile, by),
            Cmd::PrTask { kind, repo, number } => {
                let Some(hub) = h.hub.clone() else {
                    self.done(Toast::warn("No GitHub read here"));
                    return None;
                };
                let (task, w) = (
                    h.rt.spawn((hub.pr_task)(kind, repo.clone(), number)),
                    self.wake.clone(),
                );
                h.rt.spawn(neil_core::task::boxed(async move {
                    let m = match task.await {
                        Ok(Ok(text)) => LensMsg::PrTask { repo, text },
                        Ok(Err(e)) => LensMsg::Done(Some(Toast::warn(e))),
                        Err(_) => {
                            LensMsg::Done(Some(Toast::error("Could not read the pull request")))
                        }
                    };
                    w.send(RootMsg::Lens(m));
                }));
            }
            Cmd::CloudCheck => {
                let Some(check) = h.hub.as_ref().and_then(|x| x.cloud_check.clone()) else {
                    self.done(Toast::warn("No cloud source is running"));
                    return None;
                };
                let j = self.clone();
                // The source's own task checks; the board read shows what it found.
                h.rt.spawn_blocking(neil_core::task::blocking(move || {
                    check();
                    j.read_board();
                }));
            }
            Cmd::ReloadView(v) => self.load_view(v),
            Cmd::Spawn(r) => {
                self.act("Started", async move {
                    let id = h.orch.spawn(r).await.map_err(|e| chain(&e))?;
                    started(&h, &id)
                });
            }
            Cmd::Resume(id) => {
                self.act("Resumed", async move {
                    h.orch.resume(&id).await.map_err(|e| chain(&e))?;
                    started(&h, &id)
                });
            }
            Cmd::FollowCloud(id, how) => {
                self.act("Following", async move {
                    h.orch.follow_cloud(&id, how).await.map_err(|e| chain(&e))?;
                    started(&h, &id)
                });
            }
            Cmd::Alongside(id, branch) => {
                self.act("Started alongside", async move {
                    (h.orch.alongside(&id, &branch).await.map(|_| ())).map_err(|e| chain(&e))
                });
            }
            Cmd::CloneCheckout { id, then } => {
                self.act("Cloned", async move {
                    h.orch.clone_checkout(&id).await.map_err(|e| chain(&e))?;
                    match then {
                        neil_ui::CloneThen::Follow(how) => {
                            h.orch.follow_cloud(&id, how).await.map_err(|e| chain(&e))?;
                            started(&h, &id)
                        }
                        neil_ui::CloneThen::Alongside(b) => {
                            (h.orch.alongside(&id, &b).await.map(|_| ())).map_err(|e| chain(&e))
                        }
                    }
                });
            }
            Cmd::CancelClone(id) => {
                self.act("Clone cancelled", async move {
                    if h.orch.cancel_clone(&id) {
                        Ok(())
                    } else {
                        Err("No clone is running".into())
                    }
                });
            }
            Cmd::Terminate(id) => {
                self.act("Ended", async move {
                    h.orch.terminate(&id).await.map_err(|e| chain(&e))
                });
            }
            Cmd::Group(e) => {
                // A store write: a blocking thread, not the loop.
                let (w, rt) = (self.wake.clone(), h.rt.clone());
                rt.spawn_blocking(neil_core::task::blocking(move || {
                    let r = h.orch.edit_group(e, Surface::Local).map(|_| ());
                    let r = r.map_err(|e| chain(&e));
                    w.send(RootMsg::Lens(LensMsg::Done(Some(one("Done", r)))));
                }));
            }
            Cmd::Allow(a) => self.allow(a),
            other => return Some(other),
        }
        None
    }

    fn done(&self, t: Toast) {
        self.wake.send(RootMsg::Lens(LensMsg::Done(Some(t))));
    }

    /// Runs `f` on the runtime; its result is one toast, then one board read.
    fn act(
        &self,
        verb: &'static str,
        f: impl Future<Output = Result<(), String>> + Send + 'static,
    ) {
        let (w, j) = (self.wake.clone(), self.clone());
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let r = f.await;
            w.send(RootMsg::Lens(LensMsg::Done(Some(one(verb, r)))));
            j.read_board();
        }));
    }

    /// Hands a link to the browser (a process spawn: blocking thread); only a failure is told.
    fn open(&self, link: BrowserLink, profile: Option<String>) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            let t = (h.open)(&link, profile.as_deref())
                .err()
                .map(|e| Toast::error(format!("Not opened: {e}")));
            w.send(RootMsg::Lens(LensMsg::Done(t)));
        }));
    }

    /// One view's data off the loop (`hub.load`), answered as [`LensMsg::View`].
    pub fn load_view(&self, v: ViewId) {
        let Some(hub) = self.h.hub.clone() else {
            return;
        };
        let w = self.wake.clone();
        self.h.rt.spawn_blocking(neil_core::task::blocking(move || {
            if let Some(d) = (hub.load)(v) {
                w.send(RootMsg::Lens(LensMsg::View(Box::new(d))));
            }
        }));
    }

    /// `Cmd::Allow`: the read of the suggestions or the write of a rule (the answer is
    /// [`LensMsg::Allow`] for the stage reducer).
    fn allow(&self, c: AllowCmd) {
        let (h, w) = (self.h.clone(), self.wake.clone());
        let path = (h.setup.as_ref().and_then(|s| s.target.clone()))
            .or_else(|| neil_core::config::user_config_path(&|k| std::env::var_os(k)));
        self.h.rt.spawn(neil_core::task::boxed(async move {
            let i = match c {
                AllowCmd::Fetch => AllowIn::Suggestions(h.orch.allow_suggestions().await),
                AllowCmd::Set { rule, accept } => {
                    let result = match path {
                        Some(p) => {
                            neil_orchestrator::Orchestrator::set_allow_rule(p, rule.clone(), accept)
                                .await
                        }
                        None => Err("Neil has no user config file to write".into()),
                    };
                    AllowIn::Done {
                        rule,
                        accept,
                        result,
                    }
                }
            };
            w.send(RootMsg::Lens(LensMsg::Allow(i)));
        }));
    }
}

/// A session that is stored but fails to start says why, not just "queued".
fn started(h: &neil_ui::handle::AppHandle, id: &SessionId) -> Result<(), String> {
    match h.orch.take_start_failure(id) {
        Some(why) => Err(format!("session could not start: {why}")),
        None => Ok(()),
    }
}

fn chain(e: &(dyn std::error::Error + 'static)) -> String {
    let mut s = e.to_string();
    let mut src = e.source();
    while let Some(c) = src {
        s.push_str(": ");
        s.push_str(&c.to_string());
        src = c.source();
    }
    s
}

/// What the loop does with a loaded view (`hub.load`): the same as the GUI's `load_view`.
pub fn view_loaded(app: &mut crate::App, d: ViewData) {
    match d {
        ViewData::Prs(p) => app.host.set_prs(p),
        d => {
            if let ViewData::Feed(f) = &d {
                neil_ui::updates::on_feed_load(&mut app.host.st, f);
            }
            app.host.st.hub.set(d);
            app.host.remake();
        }
    }
}
