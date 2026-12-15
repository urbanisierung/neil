//! Test rig of the Home pages (V2): a fake `Store` that records its calls, jobs that run at
//! once and whose answers wait in a queue until `pump` delivers them. Demo data only.
#![allow(dead_code)]

use neil_core::plan::{Plan, Step};
use neil_core::project::{ActivityId, ProjectId};
use neil_tui::app::{App, Fleet};
use neil_tui::msg::Msg;
use neil_tui::rt::test::TestLoop;
use neil_tui::views::home::store::{AccountLine, Login, PromptLine, Snapshot, Store};
use neil_tui::views::home::{Msg as Home, Page, Runner};
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Fake {
    pub calls: Mutex<Vec<String>>,
    pub plan: Option<Plan>,
    pub accounts: Vec<AccountLine>,
    pub prompts: Vec<PromptLine>,
}

impl Fake {
    fn rec(&self, s: impl Into<String>) {
        self.calls.lock().unwrap().push(s.into());
    }
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

impl Store for Fake {
    fn snapshot(&self) -> Result<Snapshot, String> {
        Ok(Snapshot::default())
    }
    fn file(&self, _: ActivityId, _: Option<ProjectId>) -> Result<(), String> {
        self.rec("file");
        Ok(())
    }
    fn create_project(&self, n: &str, _: &str, _: &[String]) -> Result<ProjectId, String> {
        self.rec(format!("create_project:{n}"));
        Ok(1)
    }
    fn plan(&self, _prompt: &str) -> Result<Plan, String> {
        self.rec("plan");
        self.plan.clone().ok_or_else(|| "no plan".to_string())
    }
    fn apply(&self, p: &Plan) -> Result<Vec<String>, String> {
        self.rec("apply");
        Ok(p.steps.iter().map(Step::describe).collect())
    }
    fn add_activity(&self, _: ProjectId, _: &Step) -> Result<String, String> {
        self.rec("add_activity");
        Ok("ok".into())
    }
    fn accounts(&self) -> Vec<AccountLine> {
        self.accounts.clone()
    }
    fn auth_status(&self, a: &str) -> String {
        self.rec(format!("auth_status:{a}"));
        if a == "work" {
            "signed in"
        } else {
            "not signed in"
        }
        .into()
    }
    fn login(&self, a: &str) -> Option<Login> {
        self.rec(format!("login:{a}"));
        Some(Login {
            argv: vec!["claude".into(), "auth".into(), "login".into()],
            env: vec![(
                "CLAUDE_CONFIG_DIR".into(),
                format!("/home/demo/.claude-{a}"),
            )],
        })
    }
    fn prompts(&self) -> Vec<PromptLine> {
        self.prompts.clone()
    }
    fn plan_cancel(&self) {
        self.rec("plan_cancel");
    }
    fn add_account(&self, n: &str) -> Result<String, String> {
        self.rec(format!("add_account:{n}"));
        Ok(format!(
            "added [profiles.{n}] claude_config_dir = \"~/.claude-{n}\""
        ))
    }
    fn prompt_save(&self, n: &str, body: &str) -> Result<(), String> {
        self.rec(format!("prompt_save:{n}:{body}"));
        Ok(())
    }
    fn prompt_remove(&self, n: &str) -> Result<(), String> {
        self.rec(format!("prompt_remove:{n}"));
        Ok(())
    }
}

pub struct Rig {
    pub t: TestLoop<App>,
    pub store: Arc<Fake>,
    queue: Arc<Mutex<Vec<Home>>>,
}

pub fn demo_plan() -> Plan {
    Plan {
        title: "Billing".into(),
        summary: "Invoices for acme/api".into(),
        steps: vec![
            Step::CreateProject {
                name: "Billing".into(),
                note: None,
            },
            Step::AddRepo {
                repo: "acme/api".into(),
            },
            Step::StartSession {
                repo: Some("acme/api".into()),
                prompt: "Add invoices".into(),
                account: None,
                location: None,
            },
            Step::WatchPr {
                repo: "acme/api".into(),
                number: 3,
            },
        ],
    }
}

pub fn rig(store: Fake, cols: u16, rows: u16) -> Rig {
    let store = Arc::new(store);
    let queue: Arc<Mutex<Vec<Home>>> = Arc::default();
    let q = queue.clone();
    let mut app = App::with_fleet(Fleet::demo(3));
    let s: Arc<dyn Store> = store.clone();
    app.home.store = Some(s);
    app.home.runner = Some(Runner(Arc::new(move |s, f| {
        let m = f(s.as_ref());
        q.lock().unwrap().push(m);
    })));
    Rig {
        t: TestLoop::new(app, cols, rows),
        store,
        queue,
    }
}

impl Rig {
    pub fn pump(&mut self) -> &mut Self {
        loop {
            let ms: Vec<_> = std::mem::take(&mut *self.queue.lock().unwrap());
            if ms.is_empty() {
                return self;
            }
            for m in ms {
                self.t.msg(Msg::Home(m));
            }
        }
    }
    pub fn open(&mut self, p: Page) -> &mut Self {
        self.t.msg(Msg::Home(Home::Open(p)));
        self.pump()
    }
    pub fn press(&mut self, c: &str) -> &mut Self {
        self.t.press(c);
        self.pump()
    }
    pub fn type_text(&mut self, s: &str) -> &mut Self {
        self.t.type_text(s);
        self.pump()
    }
    pub fn screen(&self) -> String {
        self.t.render()
    }
}
