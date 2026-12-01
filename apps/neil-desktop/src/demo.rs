//! `neil demo`: the GUI on a throwaway sample fleet. Read-only by construction:
//! no orchestrator loop, no sources, no live PTYs (so every guard is `None`).
use crate::wire;
use anyhow::Result;
use neil_core::{Light, SessionId};
use neil_storage::{PrTrackerRow, SessionRow, SessionStatus, ThreadRow};
use neil_vt::Size;
use std::{collections::HashMap, process::ExitCode, sync::Arc};

const CONFIG: &str = include_str!("../../../examples/neil.toml");

struct Seed {
    id: &'static str,
    parent: Option<&'static str>,
    repo: &'static str,
    title: &'static str,
    state: &'static str,
    light: Light,
    age: i64,
    unread: u32,
    pr: Option<(u64, &'static str)>,
    screen: &'static str,
}

const PROMPT: &str = "\x1b[1m● Edit\x1b[0m src/auth/token.rs\r\n\
  \x1b[32m+ 42 lines\x1b[0m  \x1b[31m- 7 lines\x1b[0m\r\n\r\n\
\x1b[33m╭──────────────────────────────────────────────────────╮\x1b[0m\r\n\
\x1b[33m│\x1b[0m \x1b[1mRun `cargo test -p auth`?\x1b[0m                            \x1b[33m│\x1b[0m\r\n\
\x1b[33m│\x1b[0m                                                      \x1b[33m│\x1b[0m\r\n\
\x1b[33m│\x1b[0m \x1b[36m❯ 1. Yes\x1b[0m                                             \x1b[33m│\x1b[0m\r\n\
\x1b[33m│\x1b[0m   2. Yes, and don't ask again for cargo test         \x1b[33m│\x1b[0m\r\n\
\x1b[33m│\x1b[0m   3. No, tell Claude what to do differently          \x1b[33m│\x1b[0m\r\n\
\x1b[33m╰──────────────────────────────────────────────────────╯\x1b[0m\r\n";

const WORKING: &str = "\x1b[1m● Read\x1b[0m crates/api/src/routes.rs \x1b[90m(214 lines)\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m cargo check --workspace\r\n\
  \x1b[32m    Finished\x1b[0m `dev` profile in 12.4s\r\n\r\n\
\x1b[1m● Edit\x1b[0m crates/api/src/routes.rs\r\n\
  \x1b[32m+ 18 lines\x1b[0m  \x1b[31m- 3 lines\x1b[0m\r\n\r\n\
\x1b[35m✻\x1b[0m Wiring pagination into the list endpoint… \x1b[90m(48s · esc to interrupt)\x1b[0m\r\n";

const SEEDS: &[Seed] = &[
    Seed {
        id: "s-auth",
        parent: None,
        repo: "acme/api",
        title: "Rotate auth tokens",
        state: "needs_me",
        light: Light::Red,
        age: 1260,
        unread: 2,
        pr: Some((482, "review")),
        screen: PROMPT,
    },
    Seed {
        id: "s-auth-tests",
        parent: Some("s-auth"),
        repo: "acme/api",
        title: "Add token expiry tests",
        state: "working",
        light: Light::Green,
        age: 540,
        unread: 0,
        pr: None,
        screen: WORKING,
    },
    Seed {
        id: "s-page",
        parent: None,
        repo: "acme/api",
        title: "Paginate list endpoints",
        state: "working",
        light: Light::Green,
        age: 3900,
        unread: 0,
        pr: Some((479, "open")),
        screen: WORKING,
    },
    Seed {
        id: "s-flaky",
        parent: None,
        repo: "acme/api",
        title: "Fix flaky upload test",
        state: "stalled",
        light: Light::Yellow,
        age: 7300,
        unread: 1,
        pr: None,
        screen: "",
    },
    Seed {
        id: "s-dark",
        parent: None,
        repo: "acme/web",
        title: "Dark mode for settings",
        state: "needs_me",
        light: Light::Red,
        age: 420,
        unread: 0,
        pr: Some((91, "draft")),
        screen: PROMPT,
    },
    Seed {
        id: "s-deps",
        parent: None,
        repo: "acme/web",
        title: "Bump dependencies",
        state: "pending",
        light: Light::Pending,
        age: 30,
        unread: 0,
        pr: None,
        screen: "",
    },
    Seed {
        id: "s-docs",
        parent: None,
        repo: "acme/web",
        title: "Document the release flow",
        state: "done",
        light: Light::Grey,
        age: 90_000,
        unread: 0,
        pr: Some((88, "merged")),
        screen: "",
    },
];

fn screen(bytes: &str) -> String {
    let mut vt = neil_vt::new_engine(Size {
        rows: 30,
        cols: 100,
    });
    vt.feed(bytes.as_bytes());
    neil_vt::render_html(&*vt, &Default::default())
}

pub fn run() -> Result<ExitCode> {
    let dir = std::env::temp_dir().join(format!("neil-demo-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let w = Arc::new(wire::build_wire_in(
        neil_core::config::load_str(CONFIG)?,
        &dir,
    )?);
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut screens = HashMap::<SessionId, String>::new();
    for s in SEEDS {
        let id: SessionId = s.id.parse()?;
        w.db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: s.parent.map(str::parse).transpose()?,
            env_id: "default".into(),
            repo: Some(s.repo.into()),
            title: s.title.into(),
            status: if s.state == "done" {
                SessionStatus::Exited
            } else {
                SessionStatus::Running
            },
            state: s.state.into(),
            light: s.light,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: now - s.age,
            updated_at: now,
            archived_at: None,
        })?;
        if let Some((number, stage)) = s.pr {
            w.db.upsert_pr(&PrTrackerRow {
                session_id: id.clone(),
                repo: s.repo.into(),
                number,
                stage: stage.into(),
                problems: serde_json::json!([]),
                snapshot: serde_json::json!({}),
                updated_at: now,
            })?;
        }
        if s.unread > 0 {
            w.db.upsert_thread(&ThreadRow {
                session_id: id.clone(),
                bridge: "demo".into(),
                external_id: s.id.into(),
                unread: s.unread,
                updated_at: now,
            })?;
        }
        if !s.screen.is_empty() {
            screens.insert(id, screen(s.screen));
        }
    }
    let (v, b) = (w.clone(), w.clone());
    neil_ui::gui::launch(neil_ui::gui::GuiHandle {
        cfg: w.cfg.clone(),
        orch: w.orchestrator.clone(),
        bus: w.bus.clone(),
        rt: tokio::runtime::Handle::current(),
        views: Arc::new(move || v.views()),
        build: Arc::new(move |s, f| b.board(s, f)),
        term: Arc::new(move |id| screens.get(id).cloned()),
    });
    let _ = std::fs::remove_dir_all(&dir);
    Ok(ExitCode::SUCCESS)
}
