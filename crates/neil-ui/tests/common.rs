#![allow(dead_code)]
use neil_board::*;
use neil_core::{
    Light, LightRank, SessionId,
    config::{Config, load_str},
};
use neil_rules::SessionFacts;

pub fn cfg() -> Config {
    load_str(include_str!("../../../examples/neil.toml")).unwrap()
}

pub fn view(id: &str, light: Light, state: &str, parent: Option<&str>) -> SessionView {
    SessionView {
        facts: SessionFacts {
            id: id.parse().unwrap(),
            repo: Some("acme/api".into()),
            status: "running".into(),
            state: state.into(),
            light,
            age_secs: 125,
            unread: 0,
            context: Some(neil_rules::ContextUsage {
                percent: 40,
                is_estimate: false,
            }),
            blocked_children: 0,
        },
        parent: parent.map(|p| p.parse().unwrap()),
        title: format!("t-{id}<x>"),
        overlay: Default::default(),
        prs: vec![PrView {
            repo: "acme/api".into(),
            number: 7,
            light: Light::Green,
            stage: "open".into(),
        }],
        archived: false,
        attention: vec![],
        profile: "default".into(),
        cloud_session_id: None,
        location: Default::default(),
        agent: Default::default(),
        discovered: false,
        subagents: vec![],
        branch: None,
        status_child: false,
        last_change: 0,
        last_seen: None,
        work_dir: None,
        checkout: None,
        clone_plan: None,
    }
}

pub fn board(cfg: &Config, v: &[SessionView], f: BoardFilter) -> Board {
    let rank = LightRank::default_rank();
    build(&BoardInput {
        cfg,
        user_groups: &[],
        rank: &rank,
        sessions: v,
        now: 0,
        filter: f,
    })
}

pub fn sid(s: &str) -> SessionId {
    s.parse().unwrap()
}
