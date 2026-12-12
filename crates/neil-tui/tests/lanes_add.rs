//! Add any activity (`a` + letter), opencode sessions and attachments from the lanes
//! (docs/design/tui/10-eval-r2.md E5, E6, E8). Demo data only. Snapshots: `tests/snapshots/lanes_add/`.
use neil_core::Agent;
use neil_core::project::{ActivityId, ProjectId};
use neil_storage::Db;
use neil_tui::app::{App, Fleet};
use neil_tui::rt::test::TestLoop;
use neil_tui::rt::{Fx, MouseIn, Program};
use neil_tui::ui::Node;
use neil_tui::views::home::Msg as H;
use neil_tui::views::home::store::{
    AgentChoice, LocalStart, PrLine, RepoCand, RepoKind, Snapshot, Store,
};
use neil_tui::views::lanes::{Msg as L, local};
use neil_tui::{Msg, views};
use ratatui::crossterm::event::KeyEvent;
use std::sync::{Arc, Mutex};

/// Demo data only (acme/*).
struct Demo {
    db: Db,
    gh: Option<Vec<String>>,
    local: Vec<String>,
    started: Mutex<Vec<LocalStart>>,
    fail: Option<String>,
    agents: Vec<Agent>,
    default_agent: Agent,
    opencode_keys: Vec<String>,
    /// Agents listed whose program is missing.
    missing: Vec<Agent>,
    /// Sessions (by key) that run another agent.
    agent_keys: Vec<(String, Agent)>,
}

impl Store for Demo {
    fn snapshot(&self) -> Result<Snapshot, String> {
        let mut s = self.db.snapshot()?;
        s.opencode = (s.acts.iter())
            .filter(|a| self.opencode_keys.contains(&a.key))
            .map(|a| a.id)
            .collect();
        s.agents = (s.acts.iter())
            .filter_map(|a| {
                let (_, ag) = self.agent_keys.iter().find(|(k, _)| *k == a.key)?;
                Some((a.id, *ag))
            })
            .collect();
        Ok(s)
    }
    fn agents(&self) -> (Vec<AgentChoice>, Agent) {
        let v = (self.agents.iter())
            .map(|a| match self.missing.contains(a) {
                true => AgentChoice::missing(*a, a.as_str()),
                false => AgentChoice::installed(*a),
            })
            .collect();
        (v, self.default_agent)
    }
    fn file(&self, a: ActivityId, to: Option<ProjectId>) -> Result<(), String> {
        self.db.file(a, to)
    }
    fn create_project(&self, n: &str, note: &str, r: &[String]) -> Result<ProjectId, String> {
        self.db.create_project(n, note, r)
    }
    fn create_project_under(&self, n: &str, p: Option<ProjectId>) -> Result<ProjectId, String> {
        self.db.create_project_under(n, p)
    }
    fn local_repos(&self, _p: ProjectId) -> Vec<RepoCand> {
        (self.local.iter())
            .map(|s| RepoCand::new(s.clone(), RepoKind::Checkout))
            .collect()
    }
    fn gh_repos(&self) -> Option<Vec<String>> {
        self.gh.clone()
    }
    fn open_prs(&self, repo: &str) -> Result<Vec<PrLine>, String> {
        let pr = |number, t: &str| PrLine {
            number,
            title: t.into(),
        };
        match repo {
            "acme/widgets" => Ok(vec![pr(12, "Fix the build"), pr(31, "Add docs")]),
            _ => Err("gh is not installed".into()),
        }
    }
    fn start_local(
        &self,
        s: &LocalStart,
        progress: &(dyn Fn(String) + Sync),
    ) -> Result<String, String> {
        progress("acme/api: Receiving objects: 50%".into());
        if let Some(e) = &self.fail {
            return Err(e.clone());
        }
        self.started.lock().unwrap().push(s.clone());
        Ok(format!("session started in {}", s.cwd))
    }
}

struct P(App, Arc<Demo>);

impl Program for P {
    type Msg = Msg;
    fn update(&mut self, m: Msg, fx: &mut Fx) {
        let loaded = |s: &Demo| Msg::Home(H::Loaded(s.snapshot().map(Arc::new)));
        match m {
            Msg::Home(H::Reload) => views::update(&mut self.0, loaded(&self.1), fx),
            m => views::update(&mut self.0, m, fx),
        }
        for op in std::mem::take(&mut self.0.lanes.pending) {
            let r = op.run(self.1.as_ref());
            views::update(&mut self.0, Msg::Lanes(L::Ran(r)), fx);
            views::update(&mut self.0, loaded(&self.1), fx);
        }
        let jobs = (self.0.lanes.local.as_mut()).map(|s| std::mem::take(&mut s.pending));
        for j in jobs.unwrap_or_default() {
            let out = Mutex::new(vec![]);
            local::run(j, self.1.as_ref(), &|m| out.lock().unwrap().push(m));
            for m in out.into_inner().unwrap() {
                self.update(local::wrap(m), fx);
            }
        }
    }
    fn view(&self) -> Node<Msg> {
        self.0.view()
    }
    fn key(&self, k: &KeyEvent, kitty: bool) -> Option<Msg> {
        self.0.key(k, kitty)
    }
    fn intercept(&self, k: &KeyEvent, kitty: bool, f: Option<&str>) -> Option<Msg> {
        self.0.intercept(k, kitty, f)
    }
    fn text_key(&self, k: &KeyEvent) -> Option<Msg> {
        self.0.text_key(k)
    }
    fn typing(&self) -> bool {
        self.0.typing()
    }
    fn mouse(&self, ev: &MouseIn) -> Option<Msg> {
        self.0.mouse(ev)
    }
    fn paste(&self, t: String) -> Option<Msg> {
        self.0.paste(t)
    }
    fn resize(&self, c: u16, r: u16) -> Option<Msg> {
        self.0.resize(c, r)
    }
}

#[derive(Default)]
struct Setup {
    agents: Vec<Agent>,
    default_agent: Agent,
    opencode_keys: Vec<String>,
    missing: Vec<Agent>,
    agent_keys: Vec<(String, Agent)>,
}

fn at(agents: &[Agent], default_agent: Agent) -> (TestLoop<P>, Arc<Demo>) {
    at_with(Setup {
        agents: agents.to_vec(),
        default_agent,
        ..Default::default()
    })
}

fn at_with(c: Setup) -> (TestLoop<P>, Arc<Demo>) {
    let db = Db::open_in_memory().unwrap();
    db.project_create_under("Billing", None, 1_000).unwrap();
    let s = Arc::new(Demo {
        db,
        gh: Some(vec!["acme/docs".into()]),
        local: vec!["acme/widgets".into(), "acme/api".into()],
        started: Mutex::default(),
        fail: None,
        agents: c.agents,
        default_agent: c.default_agent,
        opencode_keys: c.opencode_keys,
        missing: c.missing,
        agent_keys: c.agent_keys,
    });
    let mut app = App::with_fleet(Fleet::demo(1));
    app.home.store = Some(s.clone());
    app.lanes.on = true;
    let mut t = TestLoop::new(P(app, s.clone()), 120, 40);
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

fn lanes(t: &TestLoop<P>) -> &neil_tui::views::lanes::State {
    &t.core.app.0.lanes
}

const BOTH: [Agent; 2] = [Agent::Claude, Agent::Opencode];

#[test]
fn a_letter_starts_each_kind() {
    use neil_tui::views::dialogs::Kind;
    // a l: the local flow
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("l");
    assert!(lanes(&t).local.is_some() && lanes(&t).picker.is_none());
    // a o: the local flow with the agent preset
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("o");
    let s = lanes(&t).local.as_ref().unwrap();
    assert_eq!(s.agent, Some(Agent::Opencode));
    // a c: the cloud prompt field
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("c");
    let p = lanes(&t).picker.as_ref().unwrap();
    assert_eq!(
        p.input.as_ref().map(|(s, _)| *s),
        Some(neil_tui::views::lanes::picker::Start::Kind(
            neil_core::project::ActivityKind::Cloud,
            'c'
        ))
    );
    // a t: a terminal (the plain Db cannot add it, the error says so)
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("t");
    assert!(lanes(&t).picker.is_none());
    assert!(
        lanes(&t).status.contains("not available"),
        "{}",
        lanes(&t).status
    );
    // a p: watch a PR, choose the repository
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("p");
    assert!(t.render().contains("choose the repository"));
    // a w: the command field
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("w");
    let p = lanes(&t).picker.as_ref().unwrap();
    assert_eq!(
        p.input.as_ref().map(|(s, _)| *s),
        Some(neil_tui::views::lanes::picker::Start::Kind(
            neil_core::project::ActivityKind::WatchCmd,
            'w'
        ))
    );
    // a s: subscriptions of the project
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("s");
    assert!(lanes(&t).subs.is_some() && lanes(&t).picker.is_none());
    // a k: the Slack dialog
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("k");
    assert_eq!(t.core.app.0.dialogs.open, Some(Kind::Slack));
    // a q: the session profiles (quick session)
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("q");
    assert!(lanes(&t).profiles.is_some() && lanes(&t).picker.is_none());
}

#[test]
fn letters_show_on_the_rows_and_do_not_act_in_a_field() {
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a");
    t.snapshot("lanes_add", "picker_120x40");
    let r = t.render();
    assert!(r.contains("New opencode session") && r.contains("◇"), "{r}");
    // In the command field every letter is text.
    t.press("w").type_text("l o c");
    let p = lanes(&t).picker.as_ref().unwrap();
    assert_eq!(p.input.as_ref().map(|(_, t)| t.as_str()), Some("l o c"));
}

fn to_repo_done(t: &mut TestLoop<P>) {
    t.type_text("wid").press("enter");
}

#[test]
fn one_agent_installed_shows_no_agent_step() {
    let (mut t, _) = at(&[Agent::Claude], Agent::Claude);
    t.press("a").press("l");
    to_repo_done(&mut t);
    assert_eq!(lanes(&t).local.as_ref().unwrap().step, local::Step::Model);
}

#[test]
fn two_agents_show_the_step_and_preselect_the_default() {
    for (def, row) in [(Agent::Claude, 0), (Agent::Opencode, 0)] {
        let (mut t, _) = at(&BOTH, def);
        t.press("a").press("l");
        to_repo_done(&mut t);
        let s = lanes(&t).local.as_ref().unwrap();
        assert_eq!((s.step, s.sel), (local::Step::Agent, row));
        assert_eq!(s.agent_rows()[0], def, "the default comes first");
    }
    let (mut t, _) = at(&BOTH, Agent::Claude);
    t.press("a").press("l");
    to_repo_done(&mut t);
    t.snapshot("lanes_add", "agent_step_120x40");
    // opencode: no model step; the prompt follows, then the start carries the agent.
    t.press("down").press("enter");
    assert_eq!(lanes(&t).local.as_ref().unwrap().step, local::Step::Prompt);
    t.type_text("fix the build").press("enter");
    t.press("esc");
}

#[test]
fn an_opencode_start_carries_the_agent_and_no_model() {
    let (mut t, s) = at(&BOTH, Agent::Claude);
    t.press("a").press("o");
    to_repo_done(&mut t);
    // no Agent step (preset), no Model step: straight to the prompt
    assert_eq!(lanes(&t).local.as_ref().unwrap().step, local::Step::Prompt);
    t.type_text("fix the build").press("enter");
    let v = s.started.lock().unwrap().clone();
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].agent, Some(Agent::Opencode));
    assert_eq!(v[0].model, None);
}

#[test]
fn a_claude_start_through_the_agent_step_names_claude() {
    let (mut t, s) = at(&BOTH, Agent::Opencode);
    t.press("a").press("l");
    to_repo_done(&mut t);
    // the default (opencode) is the first row; pick Claude Code (second)
    t.press("down").press("enter");
    assert_eq!(lanes(&t).local.as_ref().unwrap().step, local::Step::Model);
    t.press("enter").type_text("go").press("enter");
    let v = s.started.lock().unwrap().clone();
    assert_eq!(v[0].agent, Some(Agent::Claude));
}

#[test]
fn an_opencode_row_differs_from_a_claude_row() {
    use neil_core::project::ActivityKind as K;
    use neil_core::project::NewActivity;
    let (mut t, s) = at_with(Setup {
        agents: BOTH.to_vec(),
        default_agent: Agent::Claude,
        opencode_keys: vec!["o1".into()],
        ..Default::default()
    });
    let p = s.db.projects_all().unwrap()[0].id;
    let new = |key: &str, title: &str| NewActivity {
        kind: K::Local,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    s.db.activities_sync(&[new("c1", "Claude one"), new("o1", "Opencode one")], 2_000)
        .unwrap();
    for a in
        s.db.activities(neil_storage::ActivityScope::Unsorted)
            .unwrap()
    {
        s.db.activity_file(a.id, Some(p), 2_001).unwrap();
    }
    t.msg(Msg::Home(H::Reload));
    t.press("tab");
    let r = t.render();
    let line = |name: &str| {
        r.lines()
            .find(|l| l.contains(name))
            .unwrap_or("")
            .to_string()
    };
    assert!(line("Opencode one").contains('◇'), "{r}");
    assert!(line("Claude one").contains('●'), "{r}");
    // Details name the agent and the limits in words.
    let r = t.render();
    assert!(r.contains("Agent      opencode"), "{r}");
    assert!(
        r.contains("no prompt detection") && r.contains("resume not supported"),
        "{r}"
    );
    t.snapshot("lanes_add", "opencode_row_120x40");
    t.press("down");
    let r = t.render();
    assert!(r.contains("Agent      Claude Code"), "{r}");
}

#[test]
fn attach_refuses_with_a_reason() {
    use neil_core::project::ActivityKind as K;
    use neil_core::project::NewActivity;
    let (mut t, s) = at(&BOTH, Agent::Claude);
    let p = s.db.projects_all().unwrap()[0].id;
    let new = |k, key: &str| NewActivity {
        kind: k,
        key: key.into(),
        title: format!("demo {key}"),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    s.db.activities_sync(&[new(K::Local, "l1"), new(K::Cloud, "c1")], 2_000)
        .unwrap();
    for a in
        s.db.activities(neil_storage::ActivityScope::Unsorted)
            .unwrap()
    {
        s.db.activity_file(a.id, Some(p), 2_001).unwrap();
    }
    t.msg(Msg::Home(H::Reload));
    let app = &t.core.app.0;
    let id = |key: &str| app.home.snap.acts.iter().find(|a| a.key == key).unwrap().id;
    let e = neil_tui::views::lanes::attach_target(app, id("c1")).unwrap_err();
    assert!(e.contains("claude.ai"), "{e}");
    let e = neil_tui::views::lanes::attach_target(app, id("l1")).unwrap_err();
    assert!(e.contains("not running"), "{e}");
    // `@` and `Ctrl+V` in the Activities lane say the same in the status line.
    t.press("tab");
    t.press("@");
    assert!(!lanes(&t).status.is_empty());
    t.press("ctrl+v");
    assert!(!lanes(&t).status.is_empty());
    assert!(
        t.core.app.0.dialogs.open.is_none(),
        "no dialog without a session"
    );
}

#[test]
fn the_staged_token_follows_the_agent_and_goes_out_once() {
    use neil_ui::attach::Staged;
    let (mut t, s) = at_with(Setup {
        agents: BOTH.to_vec(),
        default_agent: Agent::Claude,
        opencode_keys: vec!["77777777-0000-4000-8000-000000000001".into()],
        ..Default::default()
    });
    let new = |key: &str| neil_core::project::NewActivity {
        kind: neil_core::project::ActivityKind::Local,
        key: key.into(),
        title: "demo".into(),
        repo: None,
        account: None,
        parent: None,
    };
    s.db.activities_sync(
        &[
            new("77777777-0000-4000-8000-000000000001"),
            new("77777777-0000-4000-8000-000000000002"),
        ],
        2_000,
    )
    .unwrap();
    t.msg(Msg::Home(H::Reload));
    let oc: neil_core::SessionId = "77777777-0000-4000-8000-000000000001".parse().unwrap();
    let cc: neil_core::SessionId = "77777777-0000-4000-8000-000000000002".parse().unwrap();
    let img = Staged {
        path: "/data/attachments/s/01-shot.png".into(),
        name: "shot.png".into(),
        image: true,
        bytes: 3,
        thumb: None,
    };
    let app = &mut t.core.app.0;
    for id in [&oc, &cc] {
        app.dialogs.attach.tray.stage(id, img.clone());
    }
    let d = neil_tui::views::dialogs::attach::take_for_send;
    assert_eq!(d(app, &oc), " @/data/attachments/s/01-shot.png ");
    assert_eq!(d(app, &cc), " /data/attachments/s/01-shot.png ");
    // taken: nothing goes out twice
    assert_eq!(d(app, &oc), "");
}

const FOUR: [Agent; 4] = [Agent::Claude, Agent::Codex, Agent::Gemini, Agent::Aider];

/// Two local sessions filed in the project: `c1` (Claude, older) and `x1` (newer, `agent`).
fn with_rows(agent: Agent, missing: Vec<Agent>) -> (TestLoop<P>, Arc<Demo>) {
    use neil_core::project::ActivityKind as K;
    use neil_core::project::NewActivity;
    let (mut t, s) = at_with(Setup {
        agents: FOUR.to_vec(),
        default_agent: Agent::Claude,
        missing,
        agent_keys: vec![("x1".into(), agent)],
        ..Default::default()
    });
    let p = s.db.projects_all().unwrap()[0].id;
    let new = |key: &str, title: &str| NewActivity {
        kind: K::Local,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: None,
    };
    s.db.activities_sync(&[new("c1", "Claude one")], 2_000)
        .unwrap();
    s.db.activities_sync(&[new("x1", "Other one")], 3_000)
        .unwrap();
    for a in
        s.db.activities(neil_storage::ActivityScope::Unsorted)
            .unwrap()
    {
        s.db.activity_file(a.id, Some(p), 3_001).unwrap();
    }
    t.msg(Msg::Home(H::Reload));
    (t, s)
}

#[test]
fn a_codex_row_has_its_mark_and_no_usage() {
    let (mut t, _) = with_rows(Agent::Codex, vec![]);
    t.press("tab");
    let r = t.render();
    let line = |name: &str| {
        r.lines()
            .find(|l| l.contains(name))
            .unwrap_or("")
            .to_string()
    };
    assert!(line("Other one").contains('⬢'), "{r}");
    assert!(line("Claude one").contains('●'), "{r}");
    let mut hit = false;
    for _ in 0..2 {
        let r = t.render();
        if r.contains("Agent      Codex CLI") {
            assert!(r.contains("Tokens     —"), "{r}");
            assert!(
                r.contains("resume: the latest session of its folder"),
                "{r}"
            );
            hit = true;
            t.snapshot("lanes_add", "codex_row_120x40");
            break;
        }
        t.press("down");
    }
    assert!(hit, "no Details for the codex row");
}

#[test]
fn the_picker_remembers_the_projects_last_agent() {
    let (mut t, _) = with_rows(Agent::Gemini, vec![]);
    t.press("a").press("l");
    to_repo_done(&mut t);
    let s = lanes(&t).local.as_ref().unwrap();
    assert_eq!(s.step, local::Step::Agent);
    assert_eq!(s.agent_rows()[0], Agent::Gemini, "last agent first");
    t.press("enter");
    let s = lanes(&t).local.as_ref().unwrap();
    assert_eq!(s.step, local::Step::Prompt, "no model step for gemini");
}

#[test]
fn a_missing_agent_shows_a_hint_and_cannot_be_picked() {
    // the project's last agent (aider) is missing: claude stays the default
    let (mut t, s) = with_rows(Agent::Aider, vec![Agent::Aider]);
    t.press("a").press("l");
    to_repo_done(&mut t);
    let st = lanes(&t).local.as_ref().unwrap();
    assert_eq!(st.agent_rows()[0], Agent::Claude);
    let i = st
        .agent_rows()
        .iter()
        .position(|a| *a == Agent::Aider)
        .unwrap();
    for _ in 0..i {
        t.press("down");
    }
    t.press("enter");
    let st = lanes(&t).local.as_ref().unwrap();
    assert_eq!(st.step, local::Step::Agent, "a missing agent is not picked");
    let r = t.render();
    assert!(r.contains("not installed"), "{r}");
    assert!(r.contains("aider not found"), "{r}");
    t.snapshot("lanes_add", "agent_missing_120x40");
    // a working one still starts
    t.press("up").press("enter");
    t.type_text("fix the build").press("enter");
    let v = s.started.lock().unwrap().clone();
    assert_eq!(v[0].agent, Some(Agent::Gemini), "{v:?}");
    assert_eq!(v[0].model, None);
}
