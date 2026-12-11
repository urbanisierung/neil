//! The Home views' store in the real app (6.8-6.10): local metadata is the database's; the
//! planner, running a plan, accounts and login are added by the view lane (V2).
use crate::wire::Wire;
use neil_core::project::{ActivityId, ProjectId};
use neil_tui::views::home::store::{AccountLine, Login, PromptLine, Snapshot, Store};
use std::sync::Arc;

pub struct DesktopStore {
    pub w: Arc<Wire>,
}

impl DesktopStore {
    pub fn new(w: Arc<Wire>) -> Self {
        Self { w }
    }
}

impl Store for DesktopStore {
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.w.db.snapshot()
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.w.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, repos: &[String]) -> Result<ProjectId, String> {
        self.w.db.create_project(n, note, repos)
    }
    fn plan(&self, prompt: &str) -> Result<neil_core::plan::Plan, String> {
        use neil_core::plan::{parse_plan, validate};
        let args = plan_argv(prompt)?;
        let exe = std::env::current_exe().map_err(|e| format!("cannot find neil: {e}"))?;
        let account = self.w.orchestrator.active_profile();
        let env = neil_core::config::profile::process_env(
            std::env::vars(),
            &neil_core::accounts::spawn_env(&self.w.cfg, &account, home().as_deref()),
            &[],
        );
        let mut run = crate::plan::claude_planner(
            &exe.to_string_lossy(),
            &env,
            std::time::Duration::from_secs(180),
        );
        let out = run(&args, "")?;
        let plan = parse_plan(&out).map_err(|e| e.to_string())?;
        let ctx = crate::projects_cmd::plan_context(&self.w).map_err(|e| e.to_string())?;
        validate(&plan, &ctx).map_err(|e| e.to_string())?;
        Ok(plan)
    }
    fn apply(&self, plan: &neil_core::plan::Plan) -> Result<Vec<String>, String> {
        crate::projects_cmd::apply_plan(&self.w, plan).map_err(|e| format!("{e:#}"))
    }
    fn add_activity(&self, p: ProjectId, step: &neil_core::plan::Step) -> Result<String, String> {
        use crate::plan::PlanExecutor;
        use neil_core::plan::Step;
        if !matches!(
            step,
            Step::OpenTerminal { .. } | Step::WatchPr { .. } | Step::WatchCommand { .. }
        ) {
            return Err("only a terminal or a watch can be added here".into());
        }
        let one = neil_core::plan::Plan {
            title: "activity".into(),
            summary: String::new(),
            steps: vec![step.clone()],
        };
        neil_core::plan::validate(&one, &Default::default()).map_err(|e| e.to_string())?;
        let mut x = crate::projects_cmd::DbExecutor::new(&self.w.db, vec![]);
        x.project = Some(p);
        x.exec(step).map_err(|e| format!("{e:#}"))
    }
    fn accounts(&self) -> Vec<AccountLine> {
        neil_core::accounts::list(&self.w.cfg, home().as_deref())
            .into_iter()
            .map(|a| AccountLine {
                name: a.name,
                label: a.label,
                login: None,
                dir: a.claude_config_dir.map(|d| d.display().to_string()),
                repos: a.repos.unwrap_or_default(),
            })
            .collect()
    }
    fn auth_status(&self, account: &str) -> String {
        use neil_core::onboard::detect::Login as L;
        // `claude auth status` of that account (a child process; no file is read).
        match neil_core::accounts::auth_status(
            &neil_core::onboard::probe::SystemProbe,
            &self.w.cfg,
            account,
            home().as_deref(),
            std::env::vars(),
            neil_core::onboard::detect::AUTH_TIMEOUT,
        ) {
            L::Present => "signed in",
            L::Absent => "not signed in",
            L::Unknown => "unknown",
        }
        .into()
    }
    fn login(&self, account: &str) -> Option<Login> {
        let h = home();
        let a = neil_core::accounts::list(&self.w.cfg, h.as_deref())
            .into_iter()
            .find(|a| a.name == account)?;
        Some(Login {
            argv: vec![a.claude_bin, "auth".into(), "login".into()],
            env: neil_core::accounts::spawn_env(&self.w.cfg, account, h.as_deref()),
        })
    }
    fn prompts(&self) -> Vec<PromptLine> {
        let Ok(d) = crate::projects_cmd::prompts_dir() else {
            return vec![];
        };
        neil_core::snippets::load_dir(&d)
            .0
            .into_iter()
            .map(|s| PromptLine {
                vars: s.vars(),
                name: s.name,
                body: s.body,
            })
            .collect()
    }
    fn prompt_remove(&self, name: &str) -> Result<(), String> {
        let d = crate::projects_cmd::prompts_dir().map_err(|e| e.to_string())?;
        neil_core::snippets::remove(&d, name).map_err(|e| e.to_string())
    }
}

fn home() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(std::path::PathBuf::from)
}

/// The argv of the planning child: `plan --json -- <words>` (a word that starts with `-` is
/// text). The prompt travels in argv, so a long one is refused; it is never logged.
fn plan_argv(prompt: &str) -> Result<Vec<String>, String> {
    if prompt.len() > 4096 {
        return Err("the prompt is too long for the planner (4 KB at most)".into());
    }
    let mut args = vec!["plan".to_string(), "--json".into(), "--".into()];
    args.extend(prompt.split_whitespace().map(str::to_string));
    if args.len() == 3 {
        return Err("say what you want to plan".into());
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::plan_argv;

    #[test]
    fn argv_is_closed_and_long_prompts_are_refused() {
        let a = plan_argv(
            "add  invoices
-x now",
        )
        .unwrap();
        assert_eq!(a, ["plan", "--json", "--", "add", "invoices", "-x", "now"]);
        assert!(plan_argv("   ").is_err());
        assert!(plan_argv(&"a ".repeat(2100)).is_err());
        assert!(plan_argv(&"a ".repeat(2000)).is_ok());
    }
}
