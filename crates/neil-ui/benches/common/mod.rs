//! Synthetic fleets for the UI benches.
#![allow(dead_code)]
use neil_board::{BoardFilter, BoardInput, Overlay, SessionView, build};
use neil_core::{
    Light, LightRank, SessionId,
    config::{Config, load_str},
};
use neil_rules::{AttentionHit, SessionFacts};
use neil_ui::{PaletteItem, UiState, keymap::Action, set_board};

pub fn cfg() -> Config {
    load_str(include_str!("../../../../examples/neil.toml")).unwrap()
}

pub fn fleet(n: usize) -> Vec<SessionView> {
    let lights = [
        Light::Green,
        Light::Red,
        Light::Yellow,
        Light::Grey,
        Light::Pending,
    ];
    let states = ["working", "needs_me", "stalled", "done", "pending"];
    (0..n)
        .map(|i| {
            let k = i % 5;
            SessionView {
                facts: SessionFacts {
                    id: format!("s{i:05}").parse().unwrap(),
                    repo: Some(format!("acme/repo{}", i % 20)),
                    status: "running".into(),
                    state: states[k].into(),
                    light: lights[k],
                    age_secs: (i as u64 * 37) % 4000,
                    unread: (i % 3) as u32,
                    context: Some(neil_rules::ContextUsage {
                        percent: (i % 100) as u8,
                        is_estimate: false,
                    }),
                    blocked_children: 0,
                },
                parent: (i % 10 != 0).then(|| format!("s{:05}", i - i % 10).parse().unwrap()),
                title: format!("session {i}: refactor module {}", i % 37),
                overlay: Overlay::default(),
                prs: vec![],
                archived: i % 50 == 49,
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
                attention: if k == 1 {
                    vec![AttentionHit {
                        name: "decision".into(),
                        priority: 100,
                        notify: vec![],
                    }]
                } else {
                    vec![]
                },
            }
        })
        .collect()
}

pub fn state_for(views: &[SessionView], cfg: &Config) -> UiState {
    let rank = LightRank::default_rank();
    let b = build(&BoardInput {
        cfg,
        user_groups: &[],
        rank: &rank,
        sessions: views,
        now: 0,
        filter: BoardFilter::default(),
    });
    let mut st = UiState::default();
    set_board(&mut st, b);
    st.selected = views.get(views.len() / 2).map(|v| v.facts.id.clone());
    st
}

pub fn palette_items(views: &[SessionView]) -> Vec<PaletteItem> {
    views
        .iter()
        .map(|v| PaletteItem {
            label: v.title.clone(),
            detail: format!(
                "session · {} · {}",
                v.facts.repo.clone().unwrap_or_default(),
                v.facts.state
            ),
            keys: None,
            action: Action::Select(v.facts.id.clone() as SessionId),
            light: Some(v.facts.light),
        })
        .collect()
}
