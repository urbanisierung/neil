//! `neil demo`: the GUI on a throwaway sample fleet, end to end but entirely in memory.
//! Sessions run on `FakeBackend` (no process, no network, nothing outside a temp dir): the
//! real orchestrator probes their screens, so `y` / `n` / `i` travel the real guarded path
//! and a scripted "agent" reacts to what was sent.
use crate::wire;
use anyhow::Result;
use neil_backend::FakeBackend;
use neil_core::{Light, NewEvent, SessionId};
use neil_orchestrator::SpawnRequest;
use neil_storage::{PrTrackerRow, SessionRow, SessionStatus, ThreadRow};
use serde_json::{Value, json};
use std::{collections::HashMap, process::ExitCode, sync::Arc};
use tokio_util::sync::CancellationToken;

const CONFIG: &str = include_str!("../../../examples/neil.toml");

/// Saved commands of the demo (`[[command]]`, docs/WATCHES.md): namespace `demo` only. The
/// demo has no cluster: started, they fail like any missing program would.
const DEMO_COMMANDS: &str = "\n[[command]]\nname = \"pods\"\nargv = [\"kubectl\", \"get\", \"pods\", \"-n\", \"demo\", \"-w\"]\nproject = \"Widgets\"\n\n[[command]]\nname = \"rollout\"\nargv = [\"kubectl\", \"rollout\", \"status\", \"deploy/widgets-api\", \"-n\", \"demo\"]\nkind = \"once\"\n\n[[command]]\nname = \"compose\"\nargv = [\"docker\", \"compose\", \"ps\"]\nkind = \"once\"\n";

/// A PR watch over the two demo repositories (the rows are seeded; the demo polls nothing).
const PR_WATCH: &str = "\n[[source]]\nid = \"team-prs\"\nkind = \"pr_watch\"\nrepos = [\"acme/api\", \"acme/web\"]\nlabel = \"team\"\n";

/// A plugin subscription whose `tsuga-metrics.metric` points feed a Feed chart (seeded below).
const TSUGA_SUB: &str =
    "\n[[subscription]]\nid = \"tsuga\"\nkind = \"plugin\"\nplugin = \"tsuga-metrics\"\n";

/// Web-surface extras for `NEIL_DEMO_WEB`: a view of every session that is not done.
const WEB_EXTRA: &str = r#"
[[queue]]
name = "active"
filter = 'session.light != "grey"'
order = "oldest"

[[web.view]]
id = "active"
title = "Active sessions"
queue = "active"
"#;

/// A PR tracker row: number, stage, problems, snapshot the flow rules evaluate.
struct Pr(u64, &'static str, &'static [&'static str], fn() -> Value);

/// (seconds ago, kind, data)
type SeedEvent = (i64, &'static str, fn() -> Value);

enum Kind {
    /// Spawned through the orchestrator on the fake backend; this is its first screen.
    Live(&'static str),
    /// Row + event history only (a session whose terminal is not hosted by this window).
    Row {
        state: &'static str,
        light: Light,
        status: SessionStatus,
        age: i64,
        events: &'static [SeedEvent],
    },
}

struct Seed {
    key: &'static str,
    parent: Option<&'static str>,
    repo: &'static str,
    title: &'static str,
    unread: u32,
    pr: Option<Pr>,
    kind: Kind,
    /// Profile it runs under (`work` / `personal`, see [`profiles`]).
    profile: &'static str,
    /// claude.ai id it "printed" (`None` = no link yet).
    cloud: Option<&'static str>,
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
\x1b[35m✻\x1b[0m Wiring pagination into the list endpoint… \x1b[90m(48s · esc to interrupt)\x1b[0m\r\n\r\n\
\x1b[90m  41% context used\x1b[0m\r\n";

const WORKING_HOT: &str = "\x1b[1m● Read\x1b[0m crates/auth/tests/expiry.rs \x1b[90m(96 lines)\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m crates/auth/tests/expiry.rs\r\n\
  \x1b[32m+ 57 lines\x1b[0m\r\n\r\n\
\x1b[1m● Bash\x1b[0m cargo test -p auth expiry\r\n\
  test expiry::refresh_after_ttl ... \x1b[32mok\x1b[0m\r\n\
  test expiry::clock_skew_tolerated ... \x1b[31mFAILED\x1b[0m\r\n\r\n\
\x1b[35m✻\x1b[0m Tracking down the clock-skew failure… \x1b[90m(2m 10s · esc to interrupt)\x1b[0m\r\n\r\n\
\x1b[90m  86% context used\x1b[0m\r\n";

const PROMPT_YN: &str = "\x1b[1m● Read\x1b[0m web/src/settings/theme.css \x1b[90m(188 lines)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/settings/Appearance.tsx \x1b[90m(240 lines)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/settings/useTheme.ts \x1b[90m(64 lines)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/charts/palette.ts \x1b[90m(112 lines)\x1b[0m\r\n\
\x1b[1m●\x1b[0m The settings page has one colour set. I will add a dark set under\r\n\
  \x1b[90m[data-theme=dark]\x1b[0m and a switch that follows the system setting by default.\r\n\
\x1b[1m● Edit\x1b[0m web/src/settings/theme.css\r\n\
  \x1b[32m+ 61 lines\x1b[0m  \x1b[31m- 4 lines\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/settings/useTheme.ts\r\n\
  \x1b[32m+ 38 lines\x1b[0m  \x1b[31m- 2 lines\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/settings/Appearance.tsx\r\n\
  \x1b[32m+ 24 lines\x1b[0m  \x1b[31m- 9 lines\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/charts/palette.ts\r\n\
  \x1b[32m+ 22 lines\x1b[0m  \x1b[31m- 9 lines\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/nav/Nav.tsx \x1b[90m(96 lines)\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/nav/Nav.tsx\r\n\
  \x1b[32m+ 8 lines\x1b[0m  \x1b[31m- 8 lines\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/components/Table.tsx\r\n\
  \x1b[32m+ 9 lines\x1b[0m  \x1b[31m- 9 lines\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m rg -n \"#[0-9a-f]{3,6}\" web/src/charts\r\n\
  web/src/charts/palette.ts:14: grey: \"#888\",\r\n\
  web/src/charts/legend.tsx:22: color: \"#555\",\r\n\
  \x1b[90m2 hard coded greys left, both read through the theme now\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm lint web\r\n\
  \x1b[32m✓ no problems found\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm tsc --noEmit -p web\r\n\
  \x1b[32m✓ no type errors\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm test charts\r\n\
  \x1b[32m✓ palette.test.ts (6 tests)\x1b[0m\r\n\
  \x1b[32m✓ legend.test.tsx (4 tests)\x1b[0m\r\n\
  \x1b[32m✓ contrast.test.ts (14 tests)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/components/Card.tsx \x1b[90m(58 lines)\x1b[0m\r\n\
\x1b[1m● Edit\x1b[0m web/src/components/Card.tsx\r\n\
  \x1b[32m+ 4 lines\x1b[0m  \x1b[31m- 4 lines\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm build web\r\n\
  \x1b[32m✓ built in 11.4s\x1b[0m\r\n\
  \x1b[90mdist/assets/index-4f1c.css  38.2 kB\x1b[0m\r\n\
  \x1b[90mdist/assets/index-9ab2.js  412.7 kB\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/settings/__snapshots__/Appearance.test.tsx.snap \x1b[90m(140 lines)\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm test settings\r\n\
  \x1b[32m✓ theme.parse.test.ts (12 tests)\x1b[0m\r\n\
  \x1b[32m✓ useTheme.test.ts (7 tests)\x1b[0m\r\n\
  \x1b[32m✓ Appearance.test.tsx (9 tests)\x1b[0m\r\n\
  \x1b[31m✗ 2 snapshot tests are out of date\x1b[0m\r\n\
    \x1b[90m› Appearance renders the dark switch\x1b[0m\r\n\
    \x1b[90m› Appearance keeps the choice after reload\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m git diff --stat web/src/settings/__snapshots__\r\n\
  2 files changed, 18 insertions(+), 6 deletions(-)\r\n\
\x1b[1m●\x1b[0m The two snapshots only differ in the new dark colours.\r\n\
  The change in both is expected, so they can be rewritten.\r\n\r\n\
Update the 2 stale snapshots and re-run? (y/n) ";

/// What "Dark mode for settings" did before [`PROMPT_YN`] (B50): its scrollback, so a pane
/// out of the focus that shows it fills its height (shot 324).
const DARK_HISTORY: &str = "\x1b[90m> Add a dark mode to the settings page. Follow the system setting.\x1b[0m\r\n\r\n\
\x1b[1m● Bash\x1b[0m git log --oneline -5 web/src/settings\r\n\
  9c1e4aa Settings: group the appearance options\r\n\
  77b0d13 Settings: move the theme file next to the page\r\n\
  41f2c08 Charts: one palette module\r\n\
\x1b[1m● Bash\x1b[0m rg -l \"color:\" web/src | wc -l\r\n\
  37\r\n\
\x1b[1m● Read\x1b[0m web/src/settings/Settings.tsx \x1b[90m(204 lines)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/theme/tokens.ts \x1b[90m(88 lines)\x1b[0m\r\n\
\x1b[1m●\x1b[0m Most colours already come from the tokens. 37 files still set a colour;\r\n\
  only the charts and the table hard code greys. I will start with the tokens.\r\n\
\x1b[1m● Bash\x1b[0m pnpm test theme\r\n\
  \x1b[32m✓ tokens.test.ts (8 tests)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/charts/legend.tsx \x1b[90m(71 lines)\x1b[0m\r\n\
\x1b[1m● Read\x1b[0m web/src/components/Table.tsx \x1b[90m(133 lines)\x1b[0m\r\n\
\x1b[1m● Bash\x1b[0m pnpm dev web --port 5174\r\n\
  \x1b[90mready in 640 ms · http://localhost:5174/settings\x1b[0m\r\n\r\n";

/// Cloud facts of "Dark mode for settings" (demo data only): its branch, the PR and the
/// claude.ai recap, so the pane's recap and Changed blocks draw (stage-spec §6.1). The
/// branch has the lists of [`watched_lists`].
const DARK_EXTRA: &[SeedEvent] = &[
    (70_000, "session.discovered", || {
        jv(
            stringify!({"repo": "acme/web", "branch": "claude/dark-mode", "url": "https://claude.ai/code/session_01DemoDarkMode9Pz"}),
        )
    }),
    (69_900, "session.cloud_activity", || {
        jv(
            stringify!({"branch": "claude/dark-mode", "last_commit_at": 0, "commits": 4, "state": "cloud_busy"}),
        )
    }),
    (69_840, "pr.pushed", || {
        jv(stringify!({"number": 91, "head_sha": "3c1d8aa5e2f0941b7d66"}))
    }),
    (600, "session.cloud_status", || {
        jv(
            stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "requires_action", "connected": false, "needs_action": true, "category": "waiting", "detail": "",
            "recap": "Added a dark colour set and a theme switch that follows the system setting. The settings page and the charts use it now. Lint and types pass. Two snapshot tests are out of date because the colours changed.",
            "pending_action": ""}),
        )
    }),
];

/// What the scripted agent prints when you tell it "ask me": a second pending y/n prompt,
/// so the inbox has more than one item.
const PROMPT_ASK: &str = "\x1b[2J\x1b[H\x1b[1m● Bash\x1b[0m cargo test -p auth expiry\r\n\
  test expiry::clock_skew_tolerated ... \x1b[31mFAILED\x1b[0m\r\n\r\n\
Re-run the expiry tests with --nocapture? (y/n) ";

// The answer goes on under the transcript, as a real agent's does (the screen is not
// cleared): the handled state keeps the lines that led to the question.
const AFTER_YES: &str = "\r\n\x1b[1m● Bash\x1b[0m cargo test -p auth\r\n\
  \x1b[32m   Compiling\x1b[0m auth v0.4.1\r\n\
  \x1b[32m     Running\x1b[0m unittests src/lib.rs\r\n\
  test token::rotates_before_expiry ... \x1b[32mok\x1b[0m\r\n\
  test token::rejects_reused_refresh ... \x1b[32mok\x1b[0m\r\n\r\n\
\x1b[35m✻\x1b[0m Running the test suite… \x1b[90m(6s · esc to interrupt)\x1b[0m\r\n";

const AFTER_NO: &str = "\r\n\x1b[1m●\x1b[0m Okay, I will not run that.\r\n\r\n\
\x1b[35m✻\x1b[0m Looking for another way to verify the change… \x1b[90m(2s · esc to interrupt)\x1b[0m\r\n";

/// What `/context` prints (the info panel reads it off the screen; `NEIL_DEMO_INFO=1`).
const CONTEXT: &str = "\r\n> /context\r\n\
  \x1b[90m⎿\x1b[0m  \x1b[1mContext Usage\x1b[0m\r\n\
     claude-sonnet-4-5 · 92k/200k tokens (46%)\r\n\
     ⛁ System prompt: 2.6k tokens (1.3%)\r\n\
     ⛁ System tools: 13.4k tokens (6.7%)\r\n\
     ⛁ MCP tools: 4.1k tokens (2.1%)\r\n\
     ⛁ Memory files: 3.6k tokens (1.8%)\r\n\
     ⛁ Messages: 68.3k tokens (34.2%)\r\n\
     ⛶ Free space: 63k (31.4%)\r\n\
     ⛝ Autocompact buffer: 45.0k tokens (22.5%)\r\n\r\n\
     MCP tools · /mcp\r\n\
     └ mcp__github__get_pull_request (github): 1.4k tokens\r\n\
     └ mcp__github__list_checks (github): 1.3k tokens\r\n\
     └ mcp__linear__get_issue (linear): 1.4k tokens\r\n\r\n\
     Memory files · /memory\r\n\
     └ Project (CLAUDE.md): 3.6k tokens\r\n";

/// A literal JSON value of the seed tables, parsed at use: smaller than the expansion of
/// `json!` at each of the many call sites.
#[inline(never)]
fn jv(s: &str) -> Value {
    serde_json::from_str(s).expect("demo seed json")
}

fn none() -> Value {
    jv(stringify!({}))
}

/// A second, different y/n question: what the head ask shows after `NEIL_DEMO_FLIP=question`.
const PROMPT_YN_OTHER: &str = "\x1b[2J\x1b[H\x1b[1m● Bash\x1b[0m pnpm test settings -u\r\n\
  \x1b[32m✓ 2 snapshots written\x1b[0m\r\n\r\n\
Stage the 2 rewritten snapshot files for the commit? (y/n) ";

/// A numbered ask with a long question and seven options (`NEIL_DEMO_QUEUE=long`, stage-spec
/// §6.2, §17 row 14). The question is one line of the screen, as the extractor reads it.
const PROMPT_LONG: &str = "Which approach should the dark theme take for every chart on the settings and billing pages?\r\n\r\n\
\x1b[36m❯ 1. Reuse the light palette on a dark surface behind each chart\x1b[0m\r\n\
  2. Dedicated chart palette, 8 hues, tuned for the dark surface\r\n\
  3. Derive every hue from the theme accent with a lightness ramp\r\n\
  4. Two palettes: 8 hues for dark and 4 for high contrast\r\n\
  5. Keep the light palette and lower its opacity on dark\r\n\
  6. Let each chart choose its own colours from the tokens\r\n\
  7. Postpone it and open a follow-up issue for the colours\r\n";

/// Fleets of the stage edge-state shots, `NEIL_DEMO_QUEUE=clear|one|filtered|long`: nothing
/// waits (and no pull requests or runs: the hub is not seeded), one lone ask, one Work session that only works plus an
/// ask that only the Personal profile has (the window starts with the Work profile filter on), one lone ask with a long question.
const fn working(
    key: &'static str,
    profile: &'static str,
    title: &'static str,
    screen: &'static str,
) -> Seed {
    Seed {
        key,
        profile,
        cloud: None,
        parent: None,
        repo: if matches!(profile.as_bytes(), b"personal") {
            "acme/web"
        } else {
            "acme/api"
        },
        title,
        unread: 0,
        pr: None,
        kind: Kind::Live(screen),
    }
}
const QUEUE_CLEAR: &[Seed] = &[
    working("page", "work", "Paginate list endpoints", WORKING),
    working("auth-tests", "work", "Add token expiry tests", WORKING_HOT),
];
const QUEUE_ONE: &[Seed] = &[
    working("page", "work", "Paginate list endpoints", WORKING),
    working("dark", "work", "Dark mode for settings", PROMPT_YN),
];
const QUEUE_FILTERED: &[Seed] = &[
    working("auth-tests", "work", "Add token expiry tests", WORKING_HOT),
    working("dark", "personal", "Dark mode for settings", PROMPT_YN),
];
const QUEUE_ENDED: &[Seed] = &[
    working("page", "work", "Paginate list endpoints", WORKING),
    working("notes", "work", "Update the release notes", AFTER_YES),
];
/// A session whose screen Neil cannot read (`NEIL_DEMO_QUEUE=unknown`).
const QUEUE_UNKNOWN: &[Seed] = &[
    working("page", "work", "Paginate list endpoints", WORKING),
    Seed {
        key: "unk",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/api",
        title: "Migrate the billing tables",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "unknown_screen",
            light: Light::Red,
            status: SessionStatus::Running,
            age: 900,
            events: &[],
        },
    },
];
const QUEUE_LONG: &[Seed] = &[
    working("page", "work", "Paginate list endpoints", WORKING),
    working("dark", "work", "Dark mode for settings", PROMPT_LONG),
];

const SEEDS: &[Seed] = &[
    Seed {
        key: "auth",
        profile: "work",
        cloud: Some("session_01DemoAuthRotate7Kq"),
        parent: None,
        repo: "acme/api",
        title: "Rotate auth tokens",
        unread: 2,
        pr: Some(Pr(482, "review", &[], || {
            jv(
                stringify!({"review_requested": true, "approved": false, "checks": "success", "auto_merge": true, "mergeable": "MERGEABLE"}),
            )
        })),
        kind: Kind::Live(PROMPT),
    },
    Seed {
        key: "auth-tests",
        profile: "work",
        cloud: None,
        parent: Some("auth"),
        repo: "acme/api",
        title: "Add token expiry tests",
        unread: 0,
        pr: None,
        kind: Kind::Live(WORKING_HOT),
    },
    Seed {
        key: "page",
        profile: "work",
        cloud: Some("session_01DemoPaginate4Wx"),
        parent: None,
        repo: "acme/api",
        title: "Paginate list endpoints",
        unread: 0,
        pr: Some(Pr(479, "open", &["checks_failed"], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "failure", "auto_merge": false, "mergeable": "CONFLICTING",
                "title": "Paginate list endpoints with opaque cursors", "additions": 214, "deletions": 38,
                "head_ref": "feat/list-pagination", "checks_failing": 7,
                "check_runs": [{"name": "test (ubuntu)", "bucket": "fail"}, {"name": "test (macos)", "bucket": "pass"},
                    {"name": "lint", "bucket": "pass"}, {"name": "build", "bucket": "pass"}, {"name": "docs", "bucket": "pass"}]}),
            )
        })),
        kind: Kind::Live(WORKING),
    },
    Seed {
        key: "flaky",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/api",
        title: "Fix flaky upload test",
        unread: 1,
        pr: None,
        kind: Kind::Row {
            state: "stalled",
            light: Light::Yellow,
            status: SessionStatus::Running,
            age: 7300,
            events: &[
                (7290, "session.spawned", none),
                (7280, "vt.activity", none),
                (5200, "vt.decision", || {
                    jv(stringify!({"line": "Re-run the upload suite with --nocapture? (y/n)"}))
                }),
                (5100, "user.answered", || {
                    jv(stringify!({"via": "Remote", "answer": "Yes"}))
                }),
                (5090, "vt.activity", none),
                (2400, "vt.context_high", || jv(stringify!({"pct": 84}))),
                // The last output was an hour ago: "stalled · no output for 1h" (mockup 12).
                // The reason counts from the stall fact (the event time less `secs`).
                (3_640, "vt.stall", || jv(stringify!({"secs": 60}))),
            ],
        },
    },
    Seed {
        key: "dark",
        profile: "personal",
        cloud: Some("session_01DemoDarkMode9Pz"),
        parent: None,
        repo: "acme/web",
        title: "Dark mode for settings",
        unread: 0,
        pr: Some(Pr(91, "draft", &[], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "pending", "is_draft": true}),
            )
        })),
        kind: Kind::Live(PROMPT_YN),
    },
    Seed {
        key: "deps",
        profile: "personal",
        cloud: None,
        parent: None,
        repo: "acme/web",
        title: "Bump dependencies",
        unread: 0,
        pr: None,
        // Fifth live session with max_concurrent_sessions = 4: really queued.
        kind: Kind::Live(WORKING),
    },
    Seed {
        key: "docs",
        profile: "personal",
        cloud: Some("session_01DemoReleaseDocs2"),
        parent: None,
        repo: "acme/web",
        title: "Document the release flow",
        unread: 0,
        pr: Some(Pr(88, "merged", &[], || {
            jv(stringify!({"review_requested": true, "approved": true, "checks": "success"}))
        })),
        kind: Kind::Row {
            state: "done",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 90_000,
            events: &[
                (89_990, "session.spawned", none),
                (89_900, "vt.activity", none),
                (88_000, "user.line", || jv(stringify!({"len": 42}))),
                (86_500, "session.exited", || jv(stringify!({"code": 0}))),
            ],
        },
    },
    // Follow-ups of the merged docs session, two levels deep: the rail nests them.
    Seed {
        key: "docs-sub",
        profile: "personal",
        cloud: None,
        parent: Some("docs"),
        repo: "acme/web",
        title: "Announce the release flow",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "working",
            light: Light::Green,
            status: SessionStatus::Running,
            age: 900,
            events: &[(890, "session.spawned", none), (20, "vt.activity", none)],
        },
    },
    Seed {
        key: "docs-sub2",
        profile: "personal",
        cloud: None,
        parent: Some("docs-sub"),
        repo: "acme/web",
        title: "Check release links",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "working",
            light: Light::Green,
            status: SessionStatus::Running,
            age: 600,
            events: &[(590, "session.spawned", none), (15, "vt.activity", none)],
        },
    },
    // Found by cloud discovery (started on the phone): a root and two sessions that later
    // pushed to the same branch, shown indented ("same branch, inferred").
    Seed {
        key: "phone",
        profile: "work",
        cloud: Some("session_01DemoPhoneRoot3Qn"),
        parent: None,
        repo: "acme/api",
        title: "Retry with jitter",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_active",
            light: Light::Green,
            status: SessionStatus::Exited,
            age: 5400,
            events: &[
                (300, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/fix-retry-backoff", "url": "https://claude.ai/code/session_01DemoPhoneRoot3Qn"}),
                    )
                }),
                (240, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/fix-retry-backoff", "last_commit_at": 0, "commits": 4, "state": "cloud_active"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "phone-2",
        profile: "work",
        cloud: Some("session_01DemoPhoneNext5Rt"),
        parent: Some("phone"),
        repo: "acme/api",
        title: "Cap the backoff at 30 s",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 3600,
            events: &[
                (300, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/fix-retry-backoff", "url": "https://claude.ai/code/session_01DemoPhoneNext5Rt"}),
                    )
                }),
                (240, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/fix-retry-backoff", "last_commit_at": 0, "commits": 2, "state": "cloud_quiet"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "phone-3",
        profile: "work",
        cloud: Some("session_01DemoPhoneLast8Vz"),
        parent: Some("phone"),
        repo: "acme/api",
        title: "Update the retry docs",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_stale",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 2 * 86_400,
            events: &[
                (300, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/fix-retry-backoff", "url": "https://claude.ai/code/session_01DemoPhoneLast8Vz"}),
                    )
                }),
                (240, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/fix-retry-backoff", "last_commit_at": 0, "commits": 1, "state": "cloud_stale"}),
                    )
                }),
            ],
        },
    },
    // Status layer (opt-in hook): a busy root with two subagents (one still running, one
    // done), a true child named by the root's status ref, and a same-branch session with no
    // status ref (its parent stays "inferred").
    Seed {
        key: "status",
        profile: "work",
        cloud: Some("session_01DemoStatusRoot4Ab"),
        parent: None,
        repo: "acme/api",
        title: "Split the router module",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_busy",
            light: Light::Green,
            status: SessionStatus::Exited,
            age: 1800,
            events: &[
                (300, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/split-router", "url": "https://claude.ai/code/session_01DemoStatusRoot4Ab"}),
                    )
                }),
                (60, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "hook_state": "busy", "children": ["session_01DemoStatusKid6Cd"], "subagents": [{"id": "a1", "type": "Explore", "state": "running"}, {"id": "a2", "type": "Plan", "state": "done"}], "ref": "claude/neil-status/session_01DemoStatusRoot4Ab"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "status-kid",
        profile: "work",
        cloud: Some("session_01DemoStatusKid6Cd"),
        parent: Some("status"),
        repo: "acme/api",
        title: "Port the router tests",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_idle",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 1200,
            events: &[
                (240, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/split-router-tests", "url": "https://claude.ai/code/session_01DemoStatusKid6Cd"}),
                    )
                }),
                (50, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_idle", "hook_state": "idle", "children": [], "subagents": [], "ref": "claude/neil-status/session_01DemoStatusKid6Cd"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "status-same",
        profile: "work",
        cloud: Some("session_01DemoStatusSame7Ef"),
        parent: Some("status"),
        repo: "acme/api",
        title: "Fix the import paths",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 900,
            events: &[
                (200, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/split-router", "url": "https://claude.ai/code/session_01DemoStatusSame7Ef"}),
                    )
                }),
                (190, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/split-router", "last_commit_at": 0, "commits": 12, "state": "cloud_quiet"}),
                    )
                }),
            ],
        },
    },
    // Title row (§9.3): "Bump dependencies" in acme/web is the live session above plus these
    // two quiet, unseen ones with counters, so one title row of three.
    Seed {
        key: "deps-2",
        profile: "personal",
        cloud: None,
        parent: None,
        repo: "acme/web",
        title: "Bump dependencies (2)",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 90_000,
            events: &[
                (90_000, "session.spawned", none),
                (86_400, "vt.activity", none),
            ],
        },
    },
    Seed {
        key: "deps-3",
        profile: "personal",
        cloud: None,
        parent: None,
        repo: "acme/web",
        title: "Bump dependencies [3]",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 90_000,
            events: &[
                (90_000, "session.spawned", none),
                (86_400, "vt.activity", none),
            ],
        },
    },
    // Seen fold (§9.3): quiet, looked at after their last change; see `seen-1`/`seen-2` below.
    Seed {
        key: "seen-1",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/api",
        title: "Tidy the CI cache",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 172_800,
            events: &[
                (172_800, "session.spawned", none),
                (172_000, "vt.activity", none),
            ],
        },
    },
    Seed {
        key: "seen-2",
        profile: "personal",
        cloud: None,
        parent: None,
        repo: "acme/web",
        title: "Cache the avatar route",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 172_800,
            events: &[
                (172_800, "session.spawned", none),
                (172_000, "vt.activity", none),
            ],
        },
    },
    // Other agents (`sessions.agent`): a codex and a gemini session on this machine.
    Seed {
        key: "codex-widgets",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/widgets",
        title: "Port widget loader to async",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "working",
            light: Light::Green,
            status: SessionStatus::Running,
            age: 1_800,
            events: &[(1_790, "session.spawned", none), (60, "vt.activity", none)],
        },
    },
    Seed {
        key: "gemini-widgets",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/widgets",
        title: "Summarize widget changelog",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "done",
            light: Light::Grey,
            status: SessionStatus::Exited,
            age: 3_600,
            events: &[
                (3_590, "session.spawned", none),
                (3_000, "session.exited", || jv(stringify!({"code": 0}))),
            ],
        },
    },
];

/// `NEIL_DEMO_BRIEF=1`: "Fix the import paths" also carries the claude.ai recap (RECAP block).
const BRIEF_SAME: Kind = Kind::Row {
    state: "cloud_quiet",
    light: Light::Blue,
    status: SessionStatus::Exited,
    age: 900,
    events: &[
        (200, "session.discovered", || {
            jv(
                stringify!({"repo": "acme/api", "branch": "claude/split-router", "url": "https://claude.ai/code/session_01DemoStatusSame7Ef"}),
            )
        }),
        (190, "session.cloud_activity", || {
            jv(
                stringify!({"branch": "claude/split-router", "last_commit_at": 0, "commits": 12, "state": "cloud_quiet"}),
            )
        }),
        (180, "session.cloud_status", || {
            jv(
                stringify!({"state": "cloud_quiet", "source": "cloud_api", "recap": "Split the router into read and write modules. Fixed the import paths the split broke in 14 files. All router tests pass locally; no pull request yet."}),
            )
        }),
    ],
};

/// `NEIL_DEMO_WATCHED=1` (stage shots of the watched panes, stage-spec §7; demo data only):
/// watched sessions with what the cloud and GitHub sources store over time. A seed whose
/// key is in [`SEEDS`] takes that seed's place ("Rotate auth tokens" is then watched, not
/// hosted here); the others are added after the seeds. Without the variable the fleet is
/// unchanged.
///
/// | Title | Reach | Carries |
/// |-------|-------|---------|
/// | Rotate auth tokens | away, attach offered | ask for ≥ 2 d: last message, recap, status over time, PR #482 with 5 checks, 5 commits |
/// | Dark mode | away, attach off (the Personal login is marked unavailable) | ask for ≥ 19 h with no question stored: recap, PR #91, 5 commits |
/// | Port retry queue | away | failed 21 h ago with a status detail, PR #93 with 3 failed checks |
/// | Sync the changelog | none (found on GitHub only, no claude.ai link) | PR #96 with a failed check, pushes |
/// | Add request tracing | away, attach offered | working for 41 min: recap, status, PR #471 with checks running |
const WATCHED_SEEDS: &[Seed] = &[
    Seed {
        key: "auth",
        profile: "work",
        cloud: Some("session_01DemoAuthRotate7Kq"),
        parent: None,
        repo: "acme/api",
        title: "Rotate auth tokens",
        unread: 0,
        pr: Some(Pr(482, "draft", &[], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "success", "auto_merge": false, "mergeable": "MERGEABLE", "draft": true,
                "title": "Rotate auth tokens: tokens_v2 with a dual-read path", "additions": 612, "deletions": 238,
                "head_ref": "claude/rotate-auth-tokens",
                "check_runs": [{"name": "lint", "bucket": "pass"}, {"name": "build", "bucket": "pass"},
                    {"name": "unit tests", "bucket": "pass"}, {"name": "integration tests", "bucket": "pass"},
                    {"name": "docs check", "bucket": "pass"}]}),
            )
        })),
        kind: Kind::Row {
            state: "cloud_waiting",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 186_000,
            events: &[
                (185_940, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/rotate-auth-tokens", "url": "https://claude.ai/code/session_01DemoAuthRotate7Kq", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (185_930, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "", "detail": "", "recap": "", "pending_action": ""}),
                    )
                }),
                (185_700, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/rotate-auth-tokens", "last_commit_at": 0, "commits": 1, "state": "cloud_busy"}),
                    )
                }),
                (184_400, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/rotate-auth-tokens", "last_commit_at": 0, "commits": 2, "state": "cloud_busy"}),
                    )
                }),
                (184_020, "pr.seen", || {
                    jv(stringify!({"number": 482, "state": "draft"}))
                }),
                (182_880, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/rotate-auth-tokens", "last_commit_at": 0, "commits": 3, "state": "cloud_busy"}),
                    )
                }),
                (182_300, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/rotate-auth-tokens", "last_commit_at": 0, "commits": 4, "state": "cloud_busy"}),
                    )
                }),
                (181_800, "pr.pushed", || {
                    jv(stringify!({"number": 482, "head_sha": "a3f91c2d07b84e615c9a"}))
                }),
                (181_790, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/rotate-auth-tokens", "last_commit_at": 0, "commits": 5, "state": "cloud_busy"}),
                    )
                }),
                (181_740, "pr.checks_pending", || {
                    jv(stringify!({"number": 482}))
                }),
                (181_500, "pr.checks_failed", || {
                    jv(stringify!({"number": 482, "check": "lint", "lines": []}))
                }),
                (181_300, "pr.checks_pending", || {
                    jv(stringify!({"number": 482}))
                }),
                (181_020, "pr.checks_passed", || {
                    jv(stringify!({"number": 482}))
                }),
                (180_960, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "requires_action", "connected": true, "needs_action": true, "category": "waiting",
                        "detail": "Waits for a decision on the legacy token table",
                        "recap": "Moved token issuance to the new tokens_v2 table and added a dual-read path, so old tokens keep verifying while new ones are written in one place. It stopped before the cleanup step because dropping the old table cannot be undone from the branch.",
                        "pending_action": "",
                        "last_message": "Every active token now reads from tokens_v2. The legacy table is only touched by the dual-read fallback and has had no writes for 14 minutes. Dropping it is the last step of the plan, and it cannot be undone from the branch. I can also keep it for one more release and add the drop to the follow-up migration. Drop the legacy token table? The options and the diff are on claude.ai."}),
                    )
                }),
                (150_000, "pr.commented", || {
                    jv(stringify!({"number": 482, "new": 2}))
                }),
                (108_240, "pr.review_requested", || {
                    jv(stringify!({"number": 482}))
                }),
                (96_000, "pr.commented", || {
                    jv(stringify!({"number": 482, "new": 1}))
                }),
                (85_140, "pr.commented", || {
                    jv(stringify!({"number": 482, "new": 1}))
                }),
            ],
        },
    },
    Seed {
        key: "dark-cloud",
        profile: "personal",
        cloud: Some("session_01DemoDarkMode5Xp"),
        parent: None,
        repo: "acme/web",
        title: "Dark mode",
        unread: 0,
        pr: Some(Pr(91, "draft", &[], || {
            jv(
                stringify!({"review_requested": true, "approved": false, "checks": "pending", "auto_merge": false, "mergeable": "MERGEABLE", "draft": true,
                "title": "Dark mode: token set and theme provider", "additions": 186, "deletions": 41,
                "head_ref": "claude/dark-mode",
                "check_runs": [{"name": "lint", "bucket": "pass"}, {"name": "build", "bucket": "pass"},
                    {"name": "unit tests", "bucket": "pass"}, {"name": "visual diff", "bucket": "pending"}]}),
            )
        })),
        kind: Kind::Row {
            state: "cloud_waiting",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 77_000,
            events: &[
                (76_920, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/web", "branch": "claude/dark-mode", "url": "https://claude.ai/code/session_01DemoDarkMode5Xp", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (76_910, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "", "detail": "", "recap": "", "pending_action": ""}),
                    )
                }),
                (76_900, "session.cloud_attach_unavailable", || {
                    jv(
                        stringify!({"profile": "personal", "reason": "This login cannot attach to a cloud session."}),
                    )
                }),
                (75_500, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/dark-mode", "last_commit_at": 0, "commits": 1, "state": "cloud_busy"}),
                    )
                }),
                (74_000, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/dark-mode", "last_commit_at": 0, "commits": 2, "state": "cloud_busy"}),
                    )
                }),
                (73_860, "pr.seen", || {
                    jv(stringify!({"number": 91, "state": "draft"}))
                }),
                (71_800, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/dark-mode", "last_commit_at": 0, "commits": 3, "state": "cloud_busy"}),
                    )
                }),
                (69_840, "pr.pushed", || {
                    jv(stringify!({"number": 91, "head_sha": "3c1d8aa5e2f0941b7d66"}))
                }),
                (69_830, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/dark-mode", "last_commit_at": 0, "commits": 4, "state": "cloud_busy"}),
                    )
                }),
                (68_340, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "requires_action", "connected": false, "needs_action": true, "category": "waiting",
                        "detail": "",
                        "recap": "Added a dark token set and a theme provider that follows the system setting. Cards, tables and nav are done. Charts still use hard coded greys, which fail contrast on the dark background.",
                        "pending_action": ""}),
                    )
                }),
                (45_000, "pr.commented", || {
                    jv(stringify!({"number": 91, "new": 2}))
                }),
                (29_520, "pr.pushed", || {
                    jv(stringify!({"number": 91, "head_sha": "7e2b9c4a1d3f5086e2b7"}))
                }),
                (29_460, "pr.checks_pending", || {
                    jv(stringify!({"number": 91}))
                }),
                (27_900, "pr.commented", || {
                    jv(stringify!({"number": 91, "new": 1}))
                }),
                (27_000, "pr.review_requested", || {
                    jv(stringify!({"number": 91}))
                }),
                (21_600, "pr.commented", || {
                    jv(stringify!({"number": 91, "new": 3}))
                }),
            ],
        },
    },
    Seed {
        key: "retry-queue",
        profile: "work",
        cloud: Some("session_01DemoRetryQueue2Mf"),
        parent: None,
        repo: "acme/web",
        title: "Port retry queue",
        unread: 0,
        pr: Some(Pr(93, "draft", &["checks_failed"], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "failure", "auto_merge": false, "mergeable": "BEHIND", "draft": true,
                "title": "Port the retry queue to the shared backoff helper", "additions": 185, "deletions": 34,
                "head_ref": "claude/port-retry-queue", "checks_failing": 3,
                "check_runs": [{"name": "lint", "bucket": "fail"}, {"name": "build", "bucket": "pass"},
                    {"name": "unit tests (ubuntu)", "bucket": "fail"}, {"name": "integration tests", "bucket": "fail"},
                    {"name": "docs check", "bucket": "pass"}]}),
            )
        })),
        kind: Kind::Row {
            state: "cloud_failed",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 79_200,
            events: &[
                (79_140, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/web", "branch": "claude/port-retry-queue", "url": "https://claude.ai/code/session_01DemoRetryQueue2Mf", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (79_130, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "", "detail": "", "recap": "", "pending_action": ""}),
                    )
                }),
                (79_020, "pr.pushed", || {
                    jv(stringify!({"number": 93, "head_sha": "2b7f0a8d41c6e3957b20"}))
                }),
                (79_010, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/port-retry-queue", "last_commit_at": 0, "commits": 2, "state": "cloud_busy"}),
                    )
                }),
                (78_540, "pr.seen", || {
                    jv(stringify!({"number": 93, "state": "draft"}))
                }),
                (78_500, "pr.checks_pending", || {
                    jv(stringify!({"number": 93}))
                }),
                (78_200, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/port-retry-queue", "last_commit_at": 0, "commits": 3, "state": "cloud_busy"}),
                    )
                }),
                (77_900, "pr.checks_passed", || {
                    jv(stringify!({"number": 93}))
                }),
                (77_700, "pr.pushed", || {
                    jv(stringify!({"number": 93, "head_sha": "d91c5e2a60b8f3147c95"}))
                }),
                (77_690, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/port-retry-queue", "last_commit_at": 0, "commits": 4, "state": "cloud_busy"}),
                    )
                }),
                (77_600, "pr.checks_pending", || {
                    jv(stringify!({"number": 93}))
                }),
                (77_000, "pr.checks_passed", || {
                    jv(stringify!({"number": 93}))
                }),
                (76_860, "pr.pushed", || {
                    jv(stringify!({"number": 93, "head_sha": "6a0e4b3c92d1f7a05e48"}))
                }),
                (76_850, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/port-retry-queue", "last_commit_at": 0, "commits": 5, "state": "cloud_busy"}),
                    )
                }),
                (76_800, "pr.checks_pending", || {
                    jv(stringify!({"number": 93}))
                }),
                (75_540, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_failed", "source": "cloud_api", "worker": "idle", "connected": false, "needs_action": false, "category": "failed",
                        "detail": "git push rejected: non-fast-forward on claude/port-retry-queue. Fetch first.",
                        "recap": "Moved the retry queue to a shared backoff helper. Two of five plan steps are done and the helper has its own tests. The last push was rejected. Three checks on the pull request fail: lint, unit tests and integration tests.",
                        "pending_action": ""}),
                    )
                }),
                (75_480, "pr.checks_failed", || {
                    jv(stringify!({"number": 93, "check": "lint"}))
                }),
                (75_420, "pr.checks_failed", || {
                    jv(stringify!({"number": 93, "check": "unit tests (ubuntu)"}))
                }),
                (75_380, "pr.checks_failed", || {
                    jv(stringify!({"number": 93, "check": "integration tests"}))
                }),
            ],
        },
    },
    // Found by discovery from its pushes: no claude.ai id, so no link (§7.6, §17 row 20).
    Seed {
        key: "changelog",
        profile: "work",
        cloud: None,
        parent: None,
        repo: "acme/web",
        title: "Sync the changelog",
        unread: 0,
        pr: Some(Pr(96, "open", &["checks_failed"], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "failure", "auto_merge": false, "mergeable": "MERGEABLE",
                "title": "Sync the changelog with the release notes", "additions": 90, "deletions": 16,
                "head_ref": "claude/sync-changelog", "checks_failing": 1,
                "check_runs": [{"name": "lint", "bucket": "pass"}, {"name": "build", "bucket": "pass"},
                    {"name": "docs check", "bucket": "pass"}, {"name": "link check", "bucket": "fail"}]}),
            )
        })),
        kind: Kind::Row {
            state: "cloud_quiet",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 32_500,
            // Found from its pushes: GitHub's events only, no cloud event (it has no claude.ai id).
            events: &[
                (32_400, "session.discovered", || {
                    jv(stringify!({"repo": "acme/web", "branch": "claude/sync-changelog"}))
                }),
                (31_850, "pr.seen", || {
                    jv(stringify!({"number": 96, "state": "open"}))
                }),
                (31_800, "pr.pushed", || {
                    jv(stringify!({"number": 96, "head_sha": "9f6a3d1c8b02e47f5a19"}))
                }),
                (31_700, "pr.checks_pending", || {
                    jv(stringify!({"number": 96}))
                }),
                (31_100, "pr.checks_passed", || {
                    jv(stringify!({"number": 96}))
                }),
                (30_200, "pr.commented", || {
                    jv(stringify!({"number": 96, "new": 2}))
                }),
                (28_600, "pr.pushed", || {
                    jv(stringify!({"number": 96, "head_sha": "7c2f9a3e51d0b684a2f7"}))
                }),
                (28_500, "pr.checks_pending", || {
                    jv(stringify!({"number": 96}))
                }),
                (27_900, "pr.checks_passed", || {
                    jv(stringify!({"number": 96}))
                }),
                (27_000, "pr.commented", || {
                    jv(stringify!({"number": 96, "new": 1}))
                }),
                (25_000, "pr.pushed", || {
                    jv(stringify!({"number": 96, "head_sha": "b02c8f5a97e3d1640c28"}))
                }),
                (24_900, "pr.checks_pending", || {
                    jv(stringify!({"number": 96}))
                }),
                (24_000, "pr.checks_failed", || {
                    jv(stringify!({"number": 96, "check": "link check"}))
                }),
                (22_400, "pr.pushed", || {
                    jv(stringify!({"number": 96, "head_sha": "e5c1a07d3f9b2846c1a0"}))
                }),
                (22_300, "pr.checks_pending", || {
                    jv(stringify!({"number": 96}))
                }),
                (21_600, "pr.checks_passed", || {
                    jv(stringify!({"number": 96}))
                }),
                (20_400, "pr.commented", || {
                    jv(stringify!({"number": 96, "new": 1}))
                }),
                (19_800, "pr.pushed", || {
                    jv(stringify!({"number": 96, "head_sha": "4d7e1b9f03a6c2580e17"}))
                }),
                (19_700, "pr.checks_pending", || {
                    jv(stringify!({"number": 96}))
                }),
                (18_000, "pr.checks_failed", || {
                    jv(stringify!({"number": 96, "check": "link check"}))
                }),
            ],
        },
    },
    Seed {
        key: "tracing",
        profile: "work",
        cloud: Some("session_01DemoTracing9Hc"),
        parent: None,
        repo: "acme/api",
        title: "Add request tracing",
        unread: 0,
        pr: Some(Pr(471, "draft", &[], || {
            jv(
                stringify!({"review_requested": false, "approved": false, "checks": "pending", "auto_merge": false, "mergeable": "MERGEABLE", "draft": true,
                "title": "Add request tracing with a span per handler", "additions": 233, "deletions": 19,
                "head_ref": "claude/request-tracing",
                "check_runs": [{"name": "lint", "bucket": "pass"}, {"name": "build", "bucket": "pass"},
                    {"name": "unit tests", "bucket": "pending"}, {"name": "integration tests", "bucket": "pending"}]}),
            )
        })),
        kind: Kind::Row {
            state: "cloud_busy",
            light: Light::Green,
            status: SessionStatus::Exited,
            age: 2_520,
            events: &[
                (2_460, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": "claude/request-tracing", "url": "https://claude.ai/code/session_01DemoTracing9Hc", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (2_450, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "", "detail": "", "recap": "", "pending_action": ""}),
                    )
                }),
                (1_860, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/request-tracing", "last_commit_at": 0, "commits": 2, "state": "cloud_busy"}),
                    )
                }),
                (1_500, "pr.seen", || {
                    jv(stringify!({"number": 471, "state": "draft"}))
                }),
                (620, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "",
                        "detail": "Adding spans to the list handlers",
                        "recap": "Added a tracing middleware that opens one span per request and passes the trace id to the handlers. The auth and billing handlers have spans. The list handlers are next.",
                        "pending_action": ""}),
                    )
                }),
                (300, "pr.pushed", || {
                    jv(stringify!({"number": 471, "head_sha": "e81f3a6b70c95d24a1f3"}))
                }),
                (290, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/request-tracing", "last_commit_at": 0, "commits": 4, "state": "cloud_busy"}),
                    )
                }),
                (240, "pr.checks_pending", || jv(stringify!({"number": 471}))),
                (38, "session.cloud_activity", || {
                    jv(
                        stringify!({"branch": "claude/request-tracing", "last_commit_at": 0, "commits": 5, "state": "cloud_busy"}),
                    )
                }),
            ],
        },
    },
];

/// The seeds in the order they are stored: with `watched`, a seed of [`WATCHED_SEEDS`]
/// takes the place of the seed with its key, and the others follow the seeds.
fn with_watched(seeds: &'static [Seed], watched: bool) -> Vec<&'static Seed> {
    let extra: &[Seed] = if watched { WATCHED_SEEDS } else { &[] };
    (seeds.iter())
        .map(|s| extra.iter().find(|w| w.key == s.key).unwrap_or(s))
        .chain((extra.iter()).filter(|w| !seeds.iter().any(|s| s.key == w.key)))
        .collect()
}

#[cfg(feature = "app-handle")]
/// A commit of a watched demo branch: (short sha, subject, seconds ago).
type DemoCommit = (&'static str, &'static str, i64);
#[cfg(feature = "app-handle")]
/// A changed file: (path, status, additions, deletions).
type DemoFile = (&'static str, char, u32, u32);
#[cfg(feature = "app-handle")]
/// The commits (newest first), the files (largest change first) and the totals (files,
/// additions, deletions) of a branch.
type DemoLists = (&'static [DemoCommit], &'static [DemoFile], (u64, u64, u64));

#[cfg(feature = "app-handle")]
/// What GitHub would give for a branch of [`WATCHED_SEEDS`]. The newest sha is the head of
/// the branch's last `pr.pushed` event.
fn watched_lists(branch: &str) -> Option<DemoLists> {
    Some(match branch {
        "claude/rotate-auth-tokens" => (
            &[
                ("a3f91c2", "Dual-read verify, backfill job", 181_800),
                ("5be07d1", "Issue tokens from tokens_v2", 182_880),
                ("91c4a08", "Add backfill for tokens_v2", 184_020),
                ("0d2e6f3", "Create tokens_v2 table", 184_860),
                ("c7a1b94", "Plan: token rotation steps", 185_700),
            ],
            &[
                ("tests/auth/dual_read.rs", 'A', 131, 4),
                ("migrations/0043_backfill_tokens.sql", 'A', 92, 0),
                ("src/auth/issue.rs", 'M', 64, 21),
                ("src/auth/verify.rs", 'M', 48, 17),
                ("migrations/0042_tokens_v2.sql", 'A', 38, 0),
                ("src/auth/tokens.rs", 'M', 22, 9),
                ("src/auth/mod.rs", 'M', 18, 6),
                ("docs/auth.md", 'M', 12, 3),
            ],
            (14, 612, 238),
        ),
        "claude/dark-mode" => (
            &[
                ("7e2b9c4", "Chart tokens, first pass", 29_520),
                ("3c1d8aa", "Theme provider, nav, tables", 69_840),
                ("b4f20e7", "Dark token set", 75_540),
                ("1a9d3c6", "Plan: dark mode steps", 76_800),
                ("e05f7b2", "Init branch", 76_900),
            ],
            &[
                ("src/charts/theme.ts", 'M', 86, 12),
                ("src/theme/tokens.css", 'M', 64, 3),
                ("src/theme/provider.tsx", 'A', 41, 0),
                ("src/charts/palette.ts", 'M', 22, 9),
                ("src/nav/Nav.tsx", 'M', 18, 9),
                ("tests/theme.test.tsx", 'A', 22, 0),
                ("src/components/Table.tsx", 'M', 9, 9),
                ("src/components/Card.tsx", 'M', 4, 4),
                ("src/charts/legend.tsx", 'M', 6, 2),
            ],
            (9, 186, 41),
        ),
        "claude/port-retry-queue" => (
            &[
                ("6a0e4b3", "Shared backoff helper", 76_860),
                ("d91c5e2", "Retry queue: use backoff", 77_700),
                ("2b7f0a8", "Plan: retry queue steps", 79_020),
                ("f3a6c10", "Add retry module", 79_100),
                ("8e1d2b5", "Init branch", 79_130),
            ],
            &[
                ("src/retry/queue.rs", 'M', 44, 31),
                ("src/retry/backoff.rs", 'A', 72, 0),
                ("tests/retry/backoff.rs", 'A', 58, 0),
                ("tests/retry/queue.rs", 'M', 31, 4),
                ("src/retry/config.rs", 'A', 12, 0),
                ("src/retry/mod.rs", 'M', 9, 2),
                ("docs/retry.md", 'M', 9, 0),
                ("Cargo.toml", 'M', 2, 1),
            ],
            (8, 185, 34),
        ),
        "claude/sync-changelog" => (
            &[
                (
                    "4d7e1b9",
                    "Link the release notes from the changelog",
                    19_800,
                ),
                ("e5c1a07", "Fix the dead links in the 2.3 notes", 22_400),
                ("b02c8f5", "Sync the changelog for 2.4", 25_000),
                ("7c2f9a3", "Format the release notes", 28_600),
                ("9f6a3d1", "Add the changelog check", 31_800),
            ],
            &[
                ("CHANGELOG.md", 'M', 52, 9),
                ("docs/releases/2.4.md", 'A', 18, 0),
                ("docs/releases/index.md", 'M', 6, 1),
                ("scripts/check-changelog.sh", 'M', 4, 3),
                (".github/workflows/docs.yml", 'M', 3, 0),
                ("docs/links.toml", 'M', 2, 2),
                ("docs/releases/2.3.md", 'M', 3, 1),
                ("README.md", 'M', 2, 0),
            ],
            (8, 90, 16),
        ),
        "claude/request-tracing" => (
            &[
                ("e81f3a6", "Spans for the billing handlers", 300),
                ("27c9d0b", "Spans for the auth handlers", 900),
                ("5a4e1f8", "Pass the trace id to the handlers", 1_500),
                ("c36b7a2", "Tracing middleware: one span per request", 1_860),
                ("0f9d2e4", "Plan: request tracing steps", 2_400),
            ],
            &[
                ("src/trace/middleware.rs", 'A', 96, 0),
                ("src/trace/span.rs", 'A', 58, 0),
                ("src/handlers/auth.rs", 'M', 27, 8),
                ("src/handlers/billing.rs", 'M', 24, 7),
                ("tests/trace.rs", 'A', 22, 0),
                ("src/server.rs", 'M', 6, 4),
            ],
            (6, 233, 19),
        ),
        _ => return None,
    })
}

#[cfg(feature = "app-handle")]
/// The demo's detail reader (WP6): made-up commits and files, no GitHub, no git. The branch
/// `claude/split-router-tests` answers like a rate-limited GitHub (403) for the failed block.
fn demo_detail(
    t: &neil_ui::brief::DetailTarget,
    _etag: Option<&str>,
) -> neil_core::detail::Outcome {
    use neil_core::detail::{CommitRow, FileRow, Lists, Outcome};
    use neil_ui::brief::DetailTarget;
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let branch = match t {
        DetailTarget::Cloud { branch, .. } => branch.as_str(),
        DetailTarget::Local { .. } => "local",
    };
    if branch == "claude/split-router-tests" {
        return Outcome::Failed {
            cause: neil_github::detail::cause_of(403),
        };
    }
    // A branch of the watched demo sessions (`NEIL_DEMO_WATCHED`) has its own lists.
    if let Some((commits, files, (total_files, additions, deletions))) = watched_lists(branch) {
        let lists = Lists {
            // Oldest first, as the lists below.
            commits: (commits.iter().rev())
                .map(|&(sha, subject, ago)| CommitRow {
                    sha7: sha.into(),
                    subject: subject.into(),
                    at: now - ago,
                })
                .collect(),
            files: (files.iter())
                .map(|&(p, st, a, d)| FileRow {
                    path: p.into(),
                    status: st,
                    additions: a,
                    deletions: d,
                })
                .collect(),
            total_commits: commits.len() as u64,
            total_files,
            additions,
            deletions,
        };
        return Outcome::Fresh {
            lists,
            etag: Some("\"demo\"".into()),
        };
    }
    const SUBJECTS: &[&str] = &[
        "Fix the import paths after the split",
        "Move write handlers to router/write.rs",
        "Move read handlers to router/read.rs",
        "Add a shared error type for both halves",
        "Keep the old module as a re-export",
        "Update the router tests for the new paths",
        "Drop the unused dispatch helper",
        "Rename RouteTable to Routes",
        "Document the module layout",
        "Split the router module",
        "Add a failing test for nested routes",
        "Start the router split",
    ];
    const FILES: &[(&str, char, u32, u32)] = &[
        ("src/router/write.rs", 'A', 140, 0),
        ("src/router/read.rs", 'A', 96, 0),
        ("src/router/mod.rs", 'M', 18, 131),
        ("src/router/error.rs", 'A', 42, 0),
        ("tests/router.rs", 'M', 31, 12),
        ("src/server.rs", 'M', 6, 6),
        ("src/handlers/users.rs", 'M', 4, 4),
        ("src/handlers/teams.rs", 'M', 4, 4),
        ("docs/ARCHITECTURE.md", 'M', 12, 3),
    ];
    let (n_commits, n_files) = match t {
        DetailTarget::Local { .. } => (0, 3),
        _ if branch == "claude/split-router" => (12, 9),
        _ => (2 + branch.len() % 5, 2 + branch.len() % 4),
    };
    let lists = Lists {
        commits: (0..n_commits)
            .map(|i| CommitRow {
                sha7: format!("{:07x}", 0xa41c9e2_u32.wrapping_add(i as u32 * 0x1f3d)),
                subject: SUBJECTS[i % SUBJECTS.len()].into(),
                at: now - 1080 - i as i64 * 1500,
            })
            .rev()
            .collect(),
        files: FILES
            .iter()
            .take(n_files)
            .map(|&(p, st, a, d)| FileRow {
                path: p.into(),
                status: st,
                additions: a,
                deletions: d,
            })
            .collect(),
        total_commits: n_commits as u64,
        total_files: n_files as u64,
        additions: FILES.iter().take(n_files).map(|f| u64::from(f.2)).sum(),
        deletions: FILES.iter().take(n_files).map(|f| u64::from(f.3)).sum(),
    };
    Outcome::Fresh {
        lists,
        etag: Some("\"demo\"".into()),
    }
}

/// `NEIL_DEMO_BRIEF=1` (round-3 brief shots): "Paginate list endpoints" is a cloud row whose
/// CI failed, not a live terminal here; "Fix flaky upload test" (local) has ended.
const BRIEF_PAGE: Kind = Kind::Row {
    state: "cloud_idle",
    light: Light::Yellow,
    status: SessionStatus::Exited,
    age: 420,
    events: &[
        (7200, "session.discovered", || {
            jv(
                stringify!({"repo": "acme/api", "branch": "feat/list-pagination", "url": "https://claude.ai/code/session_01DemoPaginate4Wx"}),
            )
        }),
        (3600, "session.cloud_activity", || {
            jv(
                stringify!({"branch": "feat/list-pagination", "last_commit_at": 0, "commits": 5, "state": "cloud_quiet"}),
            )
        }),
        (420, "pr.checks_failed", || {
            jv(
                stringify!({"number": 479, "check": "test (ubuntu)", "lines": ["FAIL tests/list.spec.ts > cursor > returns next page", "expected 50 items, received 49 (off by one at page edge)"]}),
            )
        }),
    ],
};
const BRIEF_FLAKY: Kind = Kind::Row {
    state: "done",
    light: Light::Grey,
    status: SessionStatus::Exited,
    age: 600,
    events: &[
        (3060, "session.spawned", none),
        (3000, "vt.activity", none),
        (600, "session.exited", || jv(stringify!({"code": 0}))),
    ],
};

#[cfg(feature = "app-handle")]
/// The demo's transcript reader: the waiting docs session asks to run a command locally.
/// Never starts claude.
fn demo_local_request(
    _profile: &str,
    cloud_id: &str,
    _at: Option<i64>,
) -> Option<neil_orchestrator::handoff::LocalRequest> {
    (cloud_id == "session_01DemoApiDocs8Lw").then(|| neil_orchestrator::handoff::LocalRequest {
        question: "The docs build needs the private schema package. Please run this on your machine and paste the output: it checks your npm login and regenerates the API reference.".into(),
        command: "npm whoami --registry https://npm.acme.dev\nnpm run docs:api".into(),
        explicit: true,
    })
}

/// `NEIL_DEMO_CLOUDAPI=1`: a fleet as the `cloud_api` source builds it (the session list of the
/// claude login): a running root with two real children (idle, waiting), a phone session with
/// no commit that waits for the user, a failed one, one with no state, one idle.
const API_SEEDS: &[Seed] = &[
    Seed {
        key: "api-root",
        profile: "work",
        cloud: Some("session_01DemoApiBilling2Hk"),
        parent: None,
        repo: "acme/billing",
        title: "Migrate billing webhooks",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_busy",
            light: Light::Green,
            status: SessionStatus::Exited,
            age: 5400,
            events: &[
                (5380, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/billing", "branch": "claude/billing-webhooks", "url": "https://claude.ai/code/session_01DemoApiBilling2Hk", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": ""}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-kid-tests",
        profile: "work",
        cloud: Some("session_01DemoApiReplay5Tn"),
        parent: Some("api-root"),
        repo: "acme/billing",
        title: "Write webhook replay tests",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_idle",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 3600,
            events: &[
                (3580, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/billing", "branch": "claude/billing-webhooks-tests", "url": "https://claude.ai/code/session_01DemoApiReplay5Tn", "source": "cloud_api", "origin": "claude_code_mcp_seed", "parent": "session_01DemoApiBilling2Hk"}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_idle", "source": "cloud_api", "worker": "idle", "connected": false, "needs_action": false, "category": "review_ready"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-kid-docs",
        profile: "work",
        cloud: Some("session_01DemoApiDocs8Lw"),
        parent: Some("api-root"),
        repo: "acme/billing",
        title: "Update the webhook API docs",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_waiting",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 2700,
            events: &[
                (2680, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/billing", "branch": "claude/billing-webhooks-docs", "url": "https://claude.ai/code/session_01DemoApiDocs8Lw", "source": "cloud_api", "origin": "claude_code_mcp_seed", "parent": "session_01DemoApiBilling2Hk"}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "requires_action", "connected": true, "needs_action": true, "category": "waiting"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-phone",
        profile: "work",
        cloud: Some("session_01DemoApiPhone3Rc"),
        parent: None,
        repo: "acme/deploy",
        title: "Triage the flaky deploy job",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_waiting",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 1500,
            events: &[
                (1480, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/deploy", "branch": null, "url": "https://claude.ai/code/session_01DemoApiPhone3Rc", "source": "cloud_api", "origin": "ios", "parent": null}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "idle", "connected": false, "needs_action": true, "category": "blocked"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-failed",
        profile: "work",
        cloud: Some("session_01DemoApiSdk6Zm"),
        parent: None,
        repo: "acme/sdk",
        title: "Bump the SDK to v5",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_failed",
            light: Light::Red,
            status: SessionStatus::Exited,
            age: 7200,
            events: &[
                (7180, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/sdk", "branch": "claude/sdk-v5", "url": "https://claude.ai/code/session_01DemoApiSdk6Zm", "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_failed", "source": "cloud_api", "worker": "idle", "connected": false, "needs_action": false, "category": "failed"}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-unknown",
        profile: "work",
        cloud: Some("session_01DemoApiCache9Qd"),
        parent: None,
        repo: "acme/api",
        title: "Explore caching options",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_unknown",
            light: Light::Unknown,
            status: SessionStatus::Exited,
            age: 600,
            events: &[
                (580, "session.discovered", || {
                    jv(
                        stringify!({"repo": "acme/api", "branch": null, "url": "https://claude.ai/code/session_01DemoApiCache9Qd", "source": "cloud_api", "origin": "desktop_app", "parent": null}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_unknown", "source": "cloud_api", "worker": "WORKER_STATUS_UNSPECIFIED", "connected": false, "needs_action": false, "category": ""}),
                    )
                }),
            ],
        },
    },
    Seed {
        key: "api-idle",
        profile: "personal",
        cloud: Some("session_01DemoApiKeys4Bv"),
        parent: None,
        repo: "me/tools",
        title: "Rename the config keys",
        unread: 0,
        pr: None,
        kind: Kind::Row {
            state: "cloud_idle",
            light: Light::Blue,
            status: SessionStatus::Exited,
            age: 9000,
            events: &[
                (8980, "session.discovered", || {
                    jv(
                        stringify!({"repo": "me/tools", "branch": "claude/rename-config-keys", "url": "https://claude.ai/code/session_01DemoApiKeys4Bv", "source": "cloud_api", "origin": "claude_code_cli", "parent": null}),
                    )
                }),
                (90, "session.cloud_status", || {
                    jv(
                        stringify!({"state": "cloud_idle", "source": "cloud_api", "worker": "idle", "connected": false, "needs_action": false, "category": "completed"}),
                    )
                }),
            ],
        },
    },
];

/// The one session that runs on this machine (`claude` in a local directory), so the fleet
/// shows the local / cloud badge and the inspector its Where / Directory rows.
const LOCAL: (&str, &str) = ("flaky", "~/code/acme-api");

/// Local sessions of other agents: (key, agent name as stored in `sessions.agent`, directory).
const LOCAL_AGENTS: [(&str, &str, &str); 2] = [
    ("codex-widgets", "codex", "~/code/acme-widgets"),
    ("gemini-widgets", "gemini", "~/code/acme-widgets"),
];

/// The stored agent of a demo seed (`claude` unless [`LOCAL_AGENTS`] names it).
fn seed_agent(key: &str) -> &'static str {
    (LOCAL_AGENTS.iter().find(|a| a.0 == key)).map_or("claude", |a| a.1)
}

/// The directory of a local demo seed (`None`: a cloud row).
fn seed_dir(key: &str) -> Option<&'static str> {
    if key == LOCAL.0 {
        return Some(LOCAL.1);
    }
    (LOCAL_AGENTS.iter().find(|a| a.0 == key)).map(|a| a.2)
}

/// anu identities of the demo's "Work" profile (display only: no key, nothing is posted).
const ANU_TOML: &str = r#"
[[identity]]
name = "acme"
profile = "work"
handle = "acme.dev"

[[identity]]
name = "acme-oss"
profile = "work"
handle = "oss.acme.dev"

[profiles.work]
active = "acme"
default_topics = ["rust", "agents"]
"#;

/// Scheduled workflows the palette lists (the demo runs nothing: "run now" and the
/// toggle only answer with the toast and flip the flag in memory).
fn demo_schedules() -> (
    Arc<neil_ui::handle::SchedulesFn>,
    Arc<neil_ui::handle::ScheduleFn>,
) {
    use neil_ui::{ScheduleLine, ScheduleOp};
    let lines = Arc::new(std::sync::Mutex::new(vec![
        ScheduleLine {
            name: "nightly-deps".into(),
            enabled: true,
            next: "2026-12-03 02:30 Europe/Berlin".into(),
        },
        ScheduleLine {
            name: "weekly-triage".into(),
            enabled: false,
            next: "disabled (would run 2026-12-07 09:00 Europe/Berlin)".into(),
        },
    ]));
    let l = lines.clone();
    let list = Arc::new(move || l.lock().map(|v| v.clone()).unwrap_or_default());
    let act = Arc::new(move |name: &str, op: ScheduleOp| {
        let mut v = lines.lock().map_err(|_| "busy".to_string())?;
        let s = v
            .iter_mut()
            .find(|s| s.name == name)
            .ok_or_else(|| format!("no schedule {name:?}"))?;
        Ok(match op {
            ScheduleOp::RunNow => {
                format!("Demo: {name} would start now (nothing runs in the demo)")
            }
            ScheduleOp::Enable => {
                s.enabled = true;
                format!("Schedule {name} enabled")
            }
            ScheduleOp::Disable => {
                s.enabled = false;
                format!("Schedule {name} disabled")
            }
        })
    });
    (list, act)
}

/// Two logins, so the profile chip, picker, filter and row tags have something to show:
/// "Work" (every repository, the default) and "Personal" (only `acme/web`). No paths are
/// set: the fake backend starts no process. `NEIL_DEMO_GROUP=profile` groups the fleet by
/// profile instead of by repository (for the screenshots).
fn profiles(cfg: &mut neil_core::config::Config, dir: &std::path::Path) {
    use neil_core::config::Profile;
    cfg.profiles.insert(
        "work".into(),
        Profile {
            label: "Work".into(),
            claude_config_dir: Some(dir.join("claude").display().to_string()),
            ..Default::default()
        },
    );
    cfg.profiles.insert(
        "personal".into(),
        Profile {
            label: "Personal".into(),
            claude_config_dir: Some(dir.join("claude").display().to_string()),
            repos: "acme/web".parse().ok().map(|r| vec![r]),
            ..Default::default()
        },
    );
    cfg.global.default_profile = "work".into();
    if std::env::var("NEIL_DEMO_GROUP").as_deref() == Ok("profile") {
        for g in cfg.group.values_mut() {
            g.by = "profile".into();
            g.title = "{profile}".into();
        }
    }
}

/// The scripted agent: what the fake session prints after it received `input`.
/// Earlier output of a long-running session (scrolls off the top of the terminal).
fn history() -> String {
    let mut s = String::from("\x1b[1m● Bash\x1b[0m cargo test -p api\r\n");
    for i in 1..=96 {
        s.push_str(&format!(
            "test routes::list::case_{i:02} ... \x1b[32mok\x1b[0m\r\n"
        ));
    }
    s.push_str("\r\ntest result: \x1b[32mok\x1b[0m. 96 passed; 0 failed\r\n\r\n");
    s
}

fn reply(input: &[u8]) -> String {
    match input {
        b"y\r" | b"\r" | b"1" | b"2" => AFTER_YES.into(),
        b"n\r" | b"3" => AFTER_NO.into(),
        line if String::from_utf8_lossy(line).contains("ask me") => PROMPT_ASK.into(),
        line => format!(
            "\r\n\x1b[90m> {}\x1b[0m\r\n\r\n\x1b[35m✻\x1b[0m Thinking about that… \x1b[90m(1s · esc to interrupt)\x1b[0m\r\n",
            String::from_utf8_lossy(line).trim_end()
        ),
    }
}

/// `<base>/neil-demo-<128-bit random hex>`, created now (never reused) with mode 0700.
fn fresh_demo_dir(base: &std::path::Path) -> Result<std::path::PathBuf> {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("OS random source: {e}"))?;
    let name: String = b.iter().map(|x| format!("{x:02x}")).collect();
    create_private_dir(&base.join(format!("neil-demo-{name}")))
}

/// Create exactly `d` (not its parents), owner-only; fails if anything is already there,
/// so a name planted in the shared temp dir is never used.
fn create_private_dir(d: &std::path::Path) -> Result<std::path::PathBuf> {
    let mut b = std::fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        b.mode(0o700);
    }
    b.create(d)
        .map_err(|e| anyhow::anyhow!("create demo dir {}: {e}", d.display()))?;
    Ok(d.to_path_buf())
}

pub async fn run() -> Result<ExitCode> {
    let dir = fresh_demo_dir(&std::env::temp_dir())?;
    let fake = FakeBackend::new(vec![]);
    // `NEIL_DEMO_WEB=<port>`: also serve the loopback web surface on the demo fleet (for the
    // screenshots), with a second view of every active session and the location field.
    let web_port = std::env::var("NEIL_DEMO_WEB")
        .ok()
        .and_then(|p| p.parse::<u16>().ok());
    let mut cfg = match web_port {
        Some(_) => neil_core::config::load_str(&format!(
            "{CONFIG}{TSUGA_SUB}{PR_WATCH}{WEB_EXTRA}{DEMO_COMMANDS}"
        ))?,
        None => {
            neil_core::config::load_str(&format!("{CONFIG}{TSUGA_SUB}{PR_WATCH}{DEMO_COMMANDS}"))?
        }
    };
    if let Some(port) = web_port {
        let web = &mut cfg.surface.web;
        web.enabled = true;
        web.port = Some(port);
        web.fields = ["id", "title", "light", "state", "repo", "location"]
            .map(String::from)
            .to_vec();
        web.verbs = vec!["view".into()];
    }
    // A second repository, so a follow-up on the web sessions can carry its repo over.
    if let Some(mut web) = cfg.repos.first().cloned() {
        web.slug = "acme/web".parse()?;
        web.match_globs = vec!["acme/web*".into()];
        web.review_flow = None;
        cfg.repos.push(web);
    }
    // The PR watch demo: acme/api allows a confirmed approve and auto-merge, acme/web does
    // not (the view says "policy: approve off"). The demo hub writes nothing anyway.
    if let Some(api) = cfg.repos.first_mut() {
        api.policy = "keelstack".into();
        if let Some(rf) = api.review_flow.as_mut() {
            rf.approve = true;
            rf.auto_merge = true;
        }
    }
    profiles(&mut cfg, &dir);
    // One declared Claude Code project (a made-up link; the demo opens nothing).
    cfg.project = vec![neil_core::config::ProjectEntry {
        name: "Widgets".into(),
        url: "https://claude.ai/code/proj_acme_widgets".into(),
        repos: vec!["acme/widgets".into()],
        dirs: vec![],
    }];
    seed_memory(&dir)?;
    // The demo dir is the one work folder (see the checkout finder below).
    for p in cfg.profiles.values_mut() {
        p.work_dirs = vec![dir.display().to_string()];
    }
    // Browser checks on the scripted Narro adapter (no browser, no network): the web
    // sessions' preview hosts are allowed, nothing else.
    if let Some(n) = cfg.integrations.narro.as_mut() {
        n.enabled = true;
        n.allowed_hosts = vec!["localhost".into(), "*.preview.acme.dev".into()];
    }
    let w = Arc::new(wire::build_wire_in(cfg, &dir, Arc::new(fake.clone()))?);
    let narro = Arc::new(neil_narro::FakeNarro::new([neil_narro::FakeStep::Ok(
        demo_findings(),
    )]));
    w.orchestrator.set_narro(narro, dir.join("narro"));
    // Cloud sessions start in the repository's checkout: every demo repo has one (the demo
    // dir itself), so seeding and the "new session" shots never depend on this machine.
    let checkout = dir.clone();
    w.orchestrator
        .set_checkout_finder(Arc::new(move |_, _, _| Some(checkout.clone())));
    let now = time::OffsetDateTime::now_utc().unix_timestamp();
    let mut ids = HashMap::<&str, SessionId>::new();
    let mut live = vec![];
    // `NEIL_DEMO_SETUP=plan|missing|empty|safe|nogh|partial|broken`: the onboarding screens on fixtures (no
    // detection, nothing outside the demo dir is read or written), on an empty fleet.
    let setup_kind = std::env::var("NEIL_DEMO_SETUP").ok();
    // `NEIL_DEMO_QUEUE=clear|one|filtered|long|ended|unknown` (stage edge-state shots, §17 rows 1, 2, 4, 10, 14):
    // a small fleet with nothing waiting / one ask / an ask in the Personal profile only / one
    // ask with a long question. No pull requests or runs (the hub is not seeded).
    let queue_kind = std::env::var("NEIL_DEMO_QUEUE").ok();
    let seeds: &[Seed] = if setup_kind.is_some() {
        &[]
    } else if let Some(q) = queue_kind.as_deref() {
        match q {
            "clear" => QUEUE_CLEAR,
            "one" => QUEUE_ONE,
            "filtered" => QUEUE_FILTERED,
            "long" => QUEUE_LONG,
            "ended" => QUEUE_ENDED,
            "unknown" => QUEUE_UNKNOWN,
            other => anyhow::bail!("NEIL_DEMO_QUEUE: unknown fleet {other:?}"),
        }
    } else if std::env::var_os("NEIL_DEMO_CLOUDAPI").is_some() {
        API_SEEDS
    } else {
        SEEDS
    };
    let brief = std::env::var_os("NEIL_DEMO_BRIEF").is_some();
    // `NEIL_DEMO_WATCHED=1`: the watched sessions of the stage shots ([`WATCHED_SEEDS`]), on
    // the default fleet only.
    let watched = std::env::var_os("NEIL_DEMO_WATCHED").is_some()
        && setup_kind.is_none()
        && std::env::var_os("NEIL_DEMO_CLOUDAPI").is_none();
    for s in with_watched(seeds, watched) {
        let parent = s.parent.and_then(|p| ids.get(p).cloned());
        let kind = match s.key {
            "page" if brief => &BRIEF_PAGE,
            "flaky" if brief => &BRIEF_FLAKY,
            "status-same" if brief => &BRIEF_SAME,
            _ => &s.kind,
        };
        let id = match kind {
            Kind::Live(screen) => {
                // `NEIL_DEMO_ATTACH=<image>` (attachment screenshots): "Add token expiry
                // tests" runs locally in the demo dir and its output names that image.
                let attach = std::env::var_os("NEIL_DEMO_ATTACH")
                    .filter(|_| s.key == "auth-tests")
                    .map(std::path::PathBuf::from);
                let id = w
                    .orchestrator
                    .spawn(SpawnRequest {
                        repo: Some(s.repo.parse()?),
                        env: None,
                        task: s.title.into(),
                        title: Some(s.title.into()),
                        parent: parent.filter(|_| attach.is_none()),
                        profile: Some(s.profile.into()),
                        location: attach.as_ref().map(|_| neil_core::Location::Local),
                        dir: attach.as_ref().map(|_| dir.clone()),
                        ..Default::default()
                    })
                    .await?;
                if let Some(img) = &attach {
                    let line = format!(
                        "\x1b[1m● Write\x1b[0m {0}\r\n  Saved the coverage chart to {0}\r\n\r\n",
                        img.display()
                    );
                    let _ = fake.push_output(&id, line.as_bytes());
                }
                if let Some(c) = s.cloud {
                    w.db.set_cloud_session_id(&id, c)?;
                }
                if s.key == "dark" {
                    for (ago, kind, data) in DARK_EXTRA {
                        w.db.append_event(
                            &NewEvent {
                                session_id: id.clone(),
                                kind: (*kind).into(),
                                data: data(),
                            },
                            now - ago,
                        )?;
                    }
                }
                // Queued sessions (over the concurrency cap) have no terminal yet.
                // One session has a long log behind it, so scrollback has something to show.
                if *screen == WORKING {
                    let _ = fake.push_output(&id, history().as_bytes());
                }
                if s.key == "dark" && *screen == PROMPT_YN {
                    let _ = fake.push_output(&id, DARK_HISTORY.as_bytes());
                }
                // `NEIL_DEMO_INFO=1` (info panel screenshot): the session printed `/context`.
                if s.key == "page" && std::env::var_os("NEIL_DEMO_INFO").is_some() {
                    let _ = fake.push_output(&id, CONTEXT.as_bytes());
                }
                if fake.push_output(&id, screen.as_bytes()).is_ok() {
                    live.push(id.clone());
                }
                id
            }
            Kind::Row {
                state,
                light,
                status,
                age,
                events,
            } => {
                let id = SessionId::new();
                w.db.insert_session(&SessionRow {
                    id: id.clone(),
                    parent_id: parent,
                    env_id: "default".into(),
                    repo: Some(s.repo.into()),
                    title: s.title.into(),
                    status: *status,
                    state: (*state).into(),
                    light: *light,
                    pid: None,
                    cloud_session_id: s.cloud.map(str::to_string),
                    // Rows seeded as found by discovery carry its marker.
                    prompt_sha: if events.iter().any(|e| e.1 == "session.discovered") {
                        neil_core::cloud_discovery::ADOPTED_MARK.into()
                    } else {
                        String::new()
                    },
                    created_at: now - age,
                    updated_at: now,
                    archived_at: None,
                    profile: s.profile.into(),
                    location: if seed_dir(s.key).is_some() {
                        "local"
                    } else {
                        "cloud"
                    }
                    .into(),
                    work_dir: seed_dir(s.key).map(Into::into),
                    agent: seed_agent(s.key).into(),
                })?;
                for (ago, kind, data) in *events {
                    w.db.append_event(
                        &NewEvent {
                            session_id: id.clone(),
                            kind: (*kind).into(),
                            data: data(),
                        },
                        now - ago,
                    )?;
                }
                id
            }
        };
        if let Some(Pr(number, stage, problems, snapshot)) = &s.pr {
            w.db.upsert_pr(&PrTrackerRow {
                session_id: id.clone(),
                repo: s.repo.into(),
                number: *number,
                stage: (*stage).into(),
                problems: json!(problems),
                snapshot: snapshot(),
                updated_at: now - 340,
            })?;
        }
        if s.unread > 0 {
            w.db.upsert_thread(&ThreadRow {
                session_id: id.clone(),
                bridge: "demo".into(),
                external_id: s.key.into(),
                unread: s.unread,
                updated_at: now,
            })?;
        }
        ids.insert(s.key, id);
    }
    // `NEIL_DEMO_FLEET=<n>`: n extra synthetic sessions on top of the seeds (round-3 rail
    // shots: sections, folds, budget). Deterministic, no randomness. Proportions follow the
    // n=63 mix: 3 needs you (red, 3 + (n-63)/8 above 63), n*2/63 stuck (yellow "stalled"),
    // n*5/63 ready (blue "cloud_pr"), n*8/63 moving (green, newest event minutes old), the
    // rest quiet (grey, events hours/days old). Of the quiet ones 1 in 4 stays unseen (shows
    // as a row), 1 in 4 is unseen but adopted by discovery, the rest were seen after their
    // newest event: the last two kinds fold.
    if let Some(n) = std::env::var("NEIL_DEMO_FLEET")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
    {
        let needs = if n <= 63 { 3 } else { 3 + (n - 63) / 8 };
        let (stuck, ready, moving) = (n * 2 / 63, n * 5 / 63, n * 8 / 63);
        // Titles are verb x object pairs, unique up to 72 sessions and never a seed title.
        // From 72 on, the same base title comes back with a counter (`(2)`, `[3]`, ...): the
        // title key drops both forms, so each base title is one title row (§9.3).
        const VERBS: [&str; 9] = [
            "Add", "Fix", "Speed up", "Clean up", "Document", "Test", "Refactor", "Harden",
            "Profile",
        ];
        const OBJECTS: [&str; 8] = [
            "the billing export",
            "the search index",
            "the login form",
            "the audit log",
            "the image cache",
            "the rate limiter",
            "the email digest",
            "the CSV import",
        ];
        let title_of = |i: usize| {
            // (i % 9, (i % 9 + i / 9) % 8) is a different pair for every i below 72
            let t = format!("{} {}", VERBS[i % 9], OBJECTS[(i % 9 + i / 9) % 8]);
            match i / 72 {
                0 => t,
                k if k % 3 == 2 => format!("{t} [{}]", k + 1),
                k => format!("{t} ({})", k + 1),
            }
        };
        const REPOS: [&str; 5] = ["acme/api", "acme/web", "acme/infra", "acme/docs", "scratch"];
        // One base title lives in one repository (its counters are not split across repos),
        // so the same-title sessions of a repository make title rows at 2,000 sessions.
        let repo_of = |i: usize| REPOS[(i % 72) % REPOS.len()];
        // From 1,000 sessions on (the Sessions lens shots, mockup lens-r1/26) the mix is the
        // one of a real fleet: Needs you is mostly asks on claude.ai (`cloud_waiting`: a
        // question or a permission) and some asks in a local terminal, with a minority
        // of stuck (checks failed on a pull request, a watched session with no event for
        // hours, a local terminal that stalled); waits from minutes to 2 days; most of
        // them have a title of their own, 1 in 11 a base title with its counter (`+1
        // above` on that title row); a base title is local, cloud or both. Below 1,000
        // the fleet is the one of the round-3 rail shots, unchanged.
        let mix = n >= 1_000;
        const NEED_VERBS: [&str; 16] = [
            "Rotate", "Migrate", "Upgrade", "Rename", "Cache", "Trim", "Tidy", "Audit", "Split",
            "Port", "Bump", "Rewrite", "Inline", "Pin", "Drop", "Review",
        ];
        const NEED_OBJECTS: [&str; 20] = [
            "the auth tokens",
            "the cron runner",
            "the sessions table",
            "the avatar route",
            "the Docker image",
            "the CI cache",
            "the retry queue",
            "the billing webhooks",
            "the config loader",
            "the signing keys",
            "the sqlx version",
            "the error codes",
            "the health checks",
            "the feature flags",
            "the upload path",
            "the metric names",
            "the queue workers",
            "the migration scripts",
            "the release notes",
            "the cron schedule",
        ];
        // A different pair for every j below 320; then the pairs come back with a counter.
        let need_title = |j: usize| {
            let v = j % 320 % 16;
            let t = format!(
                "{} {}",
                NEED_VERBS[v],
                NEED_OBJECTS[(v + j % 320 / 16) % 20]
            );
            match j / 320 {
                0 => t,
                k => format!("{t} ({})", k + 1),
            }
        };
        // Waits in s: the first ones are days and hours (2d, 2d, 1d, 1d, 16h, ...), the
        // rest of the asks under 3 h and the rest of the stuck under 6 h.
        let ask_wait = |j: usize| match j {
            0..24 => 172_800 / (1 + j as i64 / 2) + 97 * j as i64,
            _ => (10_800 - 45 * (j as i64 - 24)).max(300),
        };
        let stuck_wait = |s: usize| match s {
            0..8 => 172_800 / (1 + s as i64),
            _ => (21_000 - 300 * (s as i64 - 8)).max(7_800 + 60 * s as i64),
        };
        let mut seen = Vec::new();
        for i in 0..n {
            // (state, light, status, newest event age in s, event kind)
            let (mut state, mut light, status, mut ago, mut kind) = if i < needs {
                (
                    "needs_me",
                    Light::Red,
                    SessionStatus::Running,
                    300 + 240 * i as i64,
                    "vt.decision",
                )
            } else if i < needs + stuck {
                (
                    "stalled",
                    Light::Yellow,
                    SessionStatus::Running,
                    1_800 + 600 * i as i64,
                    "vt.stall",
                )
            } else if i < needs + stuck + ready {
                (
                    "cloud_pr",
                    Light::Blue,
                    SessionStatus::Running,
                    3_600 + 900 * i as i64,
                    "vt.activity",
                )
            } else if i < needs + stuck + ready + moving {
                (
                    "cloud_active",
                    Light::Green,
                    SessionStatus::Running,
                    60 + 90 * (i % 9) as i64,
                    "vt.activity",
                )
            } else {
                let q = i - (needs + stuck + ready + moving);
                let state = ["cloud_quiet", "cloud_stale", "cloud_done"][q % 3];
                let status = if q % 3 == 2 {
                    SessionStatus::Exited
                } else {
                    SessionStatus::Running
                };
                // The mix: a third of the quiet ones are older than the 14 days of the
                // stale fold, not four in five.
                let step = if mix { 1_380 } else { 5_300 };
                (
                    state,
                    Light::Grey,
                    status,
                    7_200 + step * q as i64,
                    "vt.activity",
                )
            };
            let quiet = state.starts_with("cloud_") && light == Light::Grey;
            let mut repo = repo_of(i);
            let mut local = repo == "scratch";
            let mut title = title_of(i);
            let mut data = jv(stringify!({"line": "Which of the two options should I take?"}));
            // The newest event is this much newer than the wait (a stall is recorded
            // after its quiet time).
            let mut event_after = 0;
            let mut failed_pr = None;
            if mix {
                let (base, k) = (i % 72, i / 72);
                local = base % 6 == 0 || (base % 6 == 3 && k % 3 == 0);
                if i < needs + stuck && i % 11 != 2 {
                    title = need_title(i);
                    repo = REPOS[i % 4];
                }
            }
            if mix && i < needs {
                ago = ask_wait(i);
                local = i % 5 == 3;
                let permission = i % 2 == 1;
                if local && permission {
                    data = jv(stringify!({"line": "Allow the edit of src/lib.rs? (y/n)"}));
                } else if !local {
                    state = "cloud_waiting";
                    kind = "session.cloud_status";
                    data = jv(
                        stringify!({"state": "cloud_waiting", "source": "cloud_api", "worker": "requires_action",
                        "connected": true, "needs_action": true, "category": "waiting"}),
                    );
                    if permission {
                        data["pending_action"] = jv(stringify!("Bash"));
                    }
                }
            } else if mix && i < needs + stuck {
                let s = i - needs;
                ago = stuck_wait(s);
                match s % 3 {
                    // The checks of its pull request failed; the session is idle.
                    0 => {
                        (state, light, kind, local) =
                            ("cloud_quiet", Light::Grey, "session.cloud_status", false);
                        data = jv(stringify!({"state": "cloud_quiet", "source": "cloud_api"}));
                        failed_pr = Some(479 + s as u64);
                    }
                    // Watched and silent for longer than the stuck limit.
                    1 => {
                        (state, light, kind, local) =
                            ("cloud_active", Light::Green, "session.cloud_status", false);
                        data = jv(stringify!({"state": "cloud_active", "source": "cloud_api"}));
                    }
                    // A local terminal with no output: the stall was recorded 15 min in.
                    _ => {
                        local = true;
                        data = jv(stringify!({"secs": 900}));
                        event_after = 900;
                    }
                }
            }
            let id = SessionId::new();
            // Two quiet sessions in four carry the discovery marker or a "seen" time.
            let adopted = quiet && i % 4 == 1;
            w.db.insert_session(&SessionRow {
                id: id.clone(),
                parent_id: None,
                env_id: "default".into(),
                repo: Some(repo.into()),
                title,
                status,
                state: state.into(),
                light,
                pid: None,
                cloud_session_id: (!local).then(|| format!("session_fleet{i:04}")),
                prompt_sha: if adopted {
                    neil_core::cloud_discovery::ADOPTED_MARK.into()
                } else {
                    String::new()
                },
                created_at: now - ago - 3_600,
                updated_at: now - ago,
                archived_at: None,
                profile: "work".into(),
                location: if local { "local" } else { "cloud" }.into(),
                work_dir: local.then(|| dir.display().to_string()),
                agent: "claude".into(),
            })?;
            // The mix (Sessions lens shots): a watched session has a branch and the cloud's
            // commit counts before its newest event, so the peek fills Activity, Changed and
            // Facts (task 11.6). Older than the newest event, so no state or age changes.
            if mix && !local {
                let slug: String = (title_of(i).to_lowercase())
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                let branch = format!("claude/{slug}");
                let url = format!("https://claude.ai/code/session_fleet{i:04}");
                let at = now - ago;
                let mut steps: Vec<(i64, &str, serde_json::Value)> = vec![(
                    4_000,
                    "session.discovered",
                    json!({"repo": repo, "branch": branch, "url": url, "source": "cloud_api", "origin": "web_claude_ai", "parent": null}),
                )];
                // 2 to 7 commits seen one after the other, then the state it was in.
                let commits = 2 + (i % 6) as u64;
                for c in 1..=commits {
                    steps.push((
                        3_600 - 450 * c as i64,
                        "session.cloud_activity",
                        json!({"branch": branch, "last_commit_at": 0, "commits": c, "state": "cloud_busy"}),
                    ));
                }
                steps.push((
                    120,
                    "session.cloud_status",
                    jv(stringify!({"state": "cloud_busy", "source": "cloud_api", "worker": "running", "connected": true, "needs_action": false, "category": "", "detail": "", "recap": "", "pending_action": ""})),
                ));
                for (before, k, d) in steps {
                    w.db.append_event(
                        &NewEvent {
                            session_id: id.clone(),
                            kind: k.into(),
                            data: d,
                        },
                        at - before,
                    )?;
                }
            }
            w.db.append_event(
                &NewEvent {
                    session_id: id.clone(),
                    kind: kind.into(),
                    data,
                },
                now - ago + event_after,
            )?;
            if let Some(number) = failed_pr {
                w.db.upsert_pr(&PrTrackerRow {
                    session_id: id.clone(),
                    repo: repo.into(),
                    number,
                    stage: "open".into(),
                    problems: jv(stringify!(["checks_failed"])),
                    snapshot: jv(stringify!({"review_requested": false, "approved": false, "checks": "failure",
                        "auto_merge": false, "checks_failing": 1})),
                    updated_at: now - ago,
                })?;
            }
            if quiet && i % 4 >= 2 {
                seen.push((id, now - ago + 60));
            } else if !quiet && i % 5 == 0 {
                // seen before its newest change: counted in "since you left" (WP10)
                seen.push((id, now - ago - 600));
            }
        }
        w.db.set_last_seen(&seen)?;
    }
    // Seen fold (§9.3): the two quiet sessions the person has looked at since their last
    // change fold ("1 quiet · seen"). Seeded rows carry `updated_at = now`, so "seen" is a
    // little later than now. The "Bump dependencies" sessions stay unseen and show as rows.
    let seen: Vec<(SessionId, i64)> = ["seen-1", "seen-2"]
        .iter()
        .filter_map(|k| ids.get(k).map(|id| (id.clone(), now + 60)))
        .collect();
    w.db.set_last_seen(&seen)?;
    // Two user groups (through the real verb) and a day of usage per session, so the rail
    // shows state bars and sparklines. Usage counts are LLM tokens from transcripts.
    for (title, keys) in [
        ("Auth epic", &["auth", "auth-tests", "page"][..]),
        ("Billing", &["flaky", "deps"][..]),
    ] {
        let sessions: Vec<SessionId> = keys.iter().filter_map(|k| ids.get(k).cloned()).collect();
        if sessions.len() == keys.len() {
            let _ = w.orchestrator.edit_group(
                neil_orchestrator::GroupEdit::Create {
                    title: title.into(),
                    sessions,
                    auto: false,
                },
                neil_board::Surface::Local,
            );
        }
    }
    for (n, key) in ["auth", "auth-tests", "page", "flaky", "deps", "dark"]
        .iter()
        .enumerate()
    {
        let Some(id) = ids.get(key) else { continue };
        let rows: Vec<neil_storage::UsageHourRow> = (0..24i64)
            .filter(|h| (h + n as i64) % 5 != 0)
            .map(|h| {
                let k = 1 + ((h * 7 + n as i64 * 3) % 9) as u64;
                neil_storage::UsageHourRow {
                    profile: "work".into(),
                    hour: (now / 3600 - h) * 3600,
                    model: "claude-sonnet-4-5".into(),
                    input: 900 * k,
                    output: 300 * k,
                    cache_read: 8_000 * k,
                    cache_write_5m: 500 * k,
                    cache_write_1h: 0,
                    messages: k,
                }
            })
            .collect();
        let _ = w.db.replace_session_hours(id.as_str(), "work", &rows);
    }
    // One UI test already ran on the "Dark mode" session (through the real verb, as if
    // the user had started it): a failing result with findings and a screenshot.
    if let Some(id) = ids.get("dark") {
        let _ = w
            .orchestrator
            .narro_check(
                id,
                neil_narro::CheckKind::UiTest,
                "https://pr-212.preview.acme.dev/settings/theme",
                neil_board::Surface::Local,
            )
            .await;
    }
    w.orchestrator.tick().await; // probe the first screens now: prompts become "needs you"
    // `NEIL_DEMO_QUEUE=ended` (stage shot 373, §17 rows 23 and 24): the process of "Update the
    // release notes" ends (code 0) after it printed its last screen.
    if queue_kind.as_deref() == Some("ended")
        && let Some(id) = ids.get("notes")
    {
        let _ = fake.exit(id, 0);
    }
    // The "Dark mode" prompt has been open for a while: the inbox shows different waits.
    if let Some(id) = ids.get("dark") {
        let _ = w.db.append_event(
            &NewEvent {
                session_id: id.clone(),
                kind: "vt.decision".into(),
                data: jv(stringify!({"line": "Update the 2 stale snapshots and re-run? (y/n)"})),
            },
            now - 1500,
        );
    }
    // Personal overlay (a pin and a note), written to storage directly. The orchestrator's
    // `set_overlay` also logs a `user.overlay` event at now, and that event would be the
    // newest change of the stalled row: "stalled · no output for 0s" in the shots.
    // Not with the watched sessions: a pinned ask ranks first, and the oldest watched ask
    // is the queue head of those shots.
    if let Some(id) = ids.get("dark").filter(|_| !watched) {
        w.db.set_overlay(&neil_storage::OverlayRow {
            session_id: id.clone(),
            pinned: true,
            muted: false,
            note: None,
            snooze_until: None,
        })?;
    }
    if let Some(id) = ids.get("flaky") {
        w.db.set_overlay(&neil_storage::OverlayRow {
            session_id: id.clone(),
            pinned: false,
            muted: false,
            note: Some("Sam is looking at the CI runner".into()),
            snooze_until: None,
        })?;
    }

    // The setup screens are on an empty fleet: no pull requests or runs in the queue either.
    if setup_kind.is_none() && queue_kind.is_none() {
        seed_hub(&w.db, &ids, now)?;
    }
    seed_artifacts(&w.db, &ids, now, &dir)?;
    seed_projects(&w.db, now)?;
    seed_services(&w.db, now)?;
    seed_ext_items(&w.db, now)?;
    seed_slack_threads(&w.db, now)?;
    // Enterprise tracks B, C, D (docs/design/enterprise/PLAN.md): their demo rows.
    crate::demo_agents::seed(&w.db, &ids, now)?;
    // Not in the edge-state and setup fleets: its stuck cloud session would be on the stage
    // and hide the clear, filtered, stale and setup states (shots 304, 309, 310, 352).
    if setup_kind.is_none() && queue_kind.is_none() {
        crate::demo_links::seed(&w.db, &ids, now)?;
    }
    crate::demo_scheduled::seed(&w.db, &ids, now)?;
    // The hub views read the seeded rows only: no background task, and Settings uses a config
    // under the demo dir (written below), never the real one.
    let config_home = dir.join("xdg");
    std::fs::create_dir_all(config_home.join("neil"))?;
    std::fs::write(
        config_home.join("neil/neil.toml"),
        format!(
            "{CONFIG}\n[profiles.work]\nlabel = \"Work\"\n\n[profiles.personal]\nlabel = \"Personal\"\nrepos = [\"acme/web\"]\n"
        ),
    )?;
    // The probe's 2,000-session run goes through here: seeding is not app start-up.
    crate::startup::span("demo-seed");
    let hub_hooks = crate::hub::start_demo(
        w.db.clone(),
        w.bus.clone(),
        w.orchestrator.cfg(),
        Arc::new(neil_runner::Redactor::default()),
        w.runner.clone(),
        config_home,
    )
    .hooks_with(
        Some(Arc::new(demo_local_request)),
        Some(Arc::new(demo_detail)),
        Some(crate::hub::review_queue::demo_ports(w.db.clone())),
    );

    let stop = CancellationToken::new();
    tokio::spawn(w.orchestrator.clone().run(stop.clone()));
    // Reminders set in the demo fire (on its throwaway store); no daily digest.
    crate::remind::spawn(&w, "default".into(), stop.clone(), false);
    // The footer's source ages (WP8): the demo's cloud source reads fine every 20 s.
    // `NEIL_DEMO_CLOUD_DOWN=1` (stage shots of §17 rows 5 and 6): its last good read was 6
    // minutes ago and it reads nothing more; GitHub is not touched.
    let cloud_down = std::env::var_os("NEIL_DEMO_CLOUD_DOWN").is_some();
    // `NEIL_DEMO_ALL_DOWN=1` (stage shot 310, §17 row 4): both sources fail with a reason; the
    // cloud's last good read is 6 minutes old and GitHub never answered.
    let all_down = std::env::var_os("NEIL_DEMO_ALL_DOWN").is_some();
    tokio::spawn(neil_core::task::boxed(async move {
        let start = time::OffsetDateTime::now_utc().unix_timestamp();
        loop {
            let now = time::OffsetDateTime::now_utc().unix_timestamp();
            if all_down {
                neil_core::sync_status::ok("cloud", start - 375);
                neil_core::sync_status::failed("cloud", now, "claude.ai did not answer");
                neil_core::sync_status::failed("github", now, "api.github.com is unreachable");
            } else if cloud_down {
                neil_core::sync_status::ok("cloud", start - 375);
            } else {
                neil_core::sync_status::ok("cloud", now);
            }
            // The watched demo has GitHub rows too (stage-spec §7.1): its source reads fine.
            if std::env::var_os("NEIL_DEMO_WATCHED").is_some() {
                neil_core::sync_status::ok("github", now);
            }
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        }
    }));
    #[cfg(feature = "web")]
    if web_port.is_some() {
        tokio::spawn(crate::web::serve(w.clone(), stop.clone()));
    }
    // The scripted agent answers whatever reaches a session's (fake) PTY.
    {
        let (fake, orch, stop) = (fake.clone(), w.orchestrator.clone(), stop.clone());
        let mut seen: HashMap<SessionId, usize> = live
            .iter()
            .map(|id| (id.clone(), fake.inputs(id).len()))
            .collect();
        let input = fake.input_notify();
        tokio::spawn(neil_core::task::boxed(async move {
            // Woken by input, not polled (it slept 120 ms steps: ~8 idle wakeups/s).
            loop {
                tokio::select! {
                    _ = stop.cancelled() => break,
                    _ = input.notified() => {}
                }
                let mut any = false;
                for (id, n) in seen.iter_mut() {
                    let inputs = fake.inputs(id);
                    for i in inputs.iter().skip(*n) {
                        let _ = fake.push_output(id, reply(i).as_bytes());
                        any = true;
                    }
                    *n = inputs.len();
                }
                if any {
                    orch.tick().await;
                }
            }
        }));
    }

    // Probe switches (scripts/stage-probe.sh, PLAN 13.6), demo data only. `NEIL_DEMO_TICKER=1`:
    // "Paginate list endpoints" prints a line every 100 ms, so its terminal keeps changing.
    // `NEIL_DEMO_TICKER=color`: a full-width line of colored runs every 16 ms (a busy agent).
    // `NEIL_DEMO_ARRIVAL=<s>`: after that many seconds "Add token expiry tests" raises an ask.
    if std::env::var_os("NEIL_DEMO_TICKER").is_some()
        && let Some(id) = ids.get("page").cloned()
    {
        let fake = fake.clone();
        let color = std::env::var("NEIL_DEMO_TICKER").as_deref() == Ok("color");
        tokio::spawn(neil_core::task::boxed(async move {
            let mut n = 0u64;
            loop {
                n += 1;
                let ms = if color { 16 } else { 100 };
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                let line = if color {
                    (0..12).fold(String::new(), |l, i| {
                        let c = 31 + (n + i) % 6;
                        l + &format!("\x1b[{c}m{n:06} run {i:02} streaming \x1b[0m")
                    })
                } else {
                    format!("tick {n:06} streaming")
                };
                let _ = fake.push_output(&id, format!("{line}\r\n").as_bytes());
            }
        }));
    }
    if let Some(secs) = std::env::var("NEIL_DEMO_ARRIVAL")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        && let Some(id) = ids.get("auth-tests").cloned()
    {
        let (fake, orch) = (fake.clone(), w.orchestrator.clone());
        tokio::spawn(neil_core::task::boxed(async move {
            tokio::time::sleep(std::time::Duration::from_secs(secs)).await;
            let _ = fake.push_output(&id, PROMPT_ASK.as_bytes());
            orch.tick().await;
        }));
    }
    // Stage shots 374-378 (demo data only). `NEIL_DEMO_TOLD=1`: 2 s after the start the bus
    // carries `storage.degraded` and `detect.untested_version` (two Neil items).
    // `NEIL_DEMO_MISSED=<n>`: the window is "away" for 2 s and n notifications were shown (the all-clear digest).
    // `NEIL_DEMO_ALLOW=1`: yes answers to the same Bash command in 3 sessions on 2 days, so the
    // Allow rules lens has a suggestion.
    if std::env::var_os("NEIL_DEMO_TOLD").is_some() {
        let bus = w.bus.clone();
        tokio::spawn(neil_core::task::boxed(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            for (kind, data) in [
                ("storage.degraded", json!({"reason": "full"})),
                ("detect.untested_version", json!({"version": "2.1.400"})),
            ] {
                bus.publish(neil_core::event::Event {
                    id: 0,
                    session_id: SessionId::new(),
                    ts: time::OffsetDateTime::now_utc(),
                    kind: kind.into(),
                    data,
                });
                // The window loop takes one bus event per wake-up.
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
        }));
    }
    // The window cannot lose its focus under the screenshot display (no window manager), so the
    // demo reports the absence itself: away for 2 s, then back.
    if let Some(n) = std::env::var("NEIL_DEMO_MISSED")
        .ok()
        .and_then(|v| v.parse::<u32>().ok())
    {
        tokio::spawn(neil_core::task::boxed(async move {
            let nap = |s| tokio::time::sleep(std::time::Duration::from_secs(s));
            nap(2).await;
            neil_core::notify_rt::set_focused(false);
            (0..n).for_each(|_| neil_core::notify_rt::note_missed());
            neil_core::activity::data_changed();
            nap(2).await;
            neil_core::notify_rt::set_focused(true);
            neil_core::activity::data_changed();
        }));
    }
    if std::env::var_os("NEIL_DEMO_ALLOW").is_some() {
        let ask = json!({"cwd": "/home/demo/acme-api", "command": "git status"});
        for (k, ago) in [("auth", 90_000), ("auth-tests", 5_000), ("page", 4_000)] {
            if let Some(id) = ids.get(k) {
                let data = json!({"via": "Local", "allow_ask": ask});
                let ev = NewEvent {
                    session_id: id.clone(),
                    kind: "user.answered".into(),
                    data,
                };
                let _ = w.db.append_event(&ev, now - ago);
            }
        }
    }
    // `NEIL_DEMO_FLIP_FILE=<path>` + `NEIL_DEMO_FLIP=elsewhere|question` (stage shots 305, 306):
    // when that file exists, "Dark mode for settings" (the queue head) is answered in its own
    // terminal (`elsewhere`: the ask is gone) or asks another y/n question (`question`). The
    // shot script creates the file at the moment it needs; nothing here is timed.
    if let (Some(file), Some(kind), Some(id)) = (
        std::env::var_os("NEIL_DEMO_FLIP_FILE").map(std::path::PathBuf::from),
        std::env::var("NEIL_DEMO_FLIP").ok(),
        ids.get("dark").cloned(),
    ) {
        let (fake, orch) = (fake.clone(), w.orchestrator.clone());
        tokio::spawn(neil_core::task::boxed(async move {
            while !file.exists() {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            let screen = if kind == "question" {
                PROMPT_YN_OTHER.to_string()
            } else {
                format!("\x1b[2J\x1b[H{AFTER_YES}")
            };
            let _ = fake.push_output(&id, screen.as_bytes());
            orch.tick().await;
        }));
    }
    // `NEIL_DEMO_HANDOFFS=1` (stage shots of an opened item that came back, §7.4): the window's
    // first state has two hand-offs of the past: "Rotate auth tokens" was opened 10 min ago and
    // still waits (it is back in the queue, with its head note), "Dark mode" was opened 100 s ago
    // (it is set aside). The maps are Neil's own state, seeded like the app's prefs; the reducer
    // knows nothing of the demo.
    let stage_seed = std::env::var_os("NEIL_DEMO_HANDOFFS")
        .and_then(|_| Some((ids.get("auth")?.clone(), ids.get("dark-cloud")?.clone())))
        .map(|(back, aside)| -> Arc<neil_ui::handle::StageSeedFn> {
            Arc::new(move |s, now| {
                s.returned.insert(back.clone(), now - 610);
                s.opened.insert(aside.clone(), now - 100);
            })
        });
    // `NEIL_DEMO_SEND_DELAY=<s>` (stage shot 344): the cancel window (`ui.send_delay_s`) in the
    // demo's own prefs, which the app reads at start like the real file. Only 1 to 60 seconds.
    if let Some(s) = std::env::var("NEIL_DEMO_SEND_DELAY")
        .ok()
        .and_then(|v| v.parse::<u8>().ok())
        .filter(|n| (1..=60).contains(n))
    {
        // The first-run card stays off: the file alone would mark an earlier start (§2.3).
        std::fs::write(
            dir.join(neil_ui::prefs::FILE),
            format!("stage_intro = \"false\"\nstage_send_delay_s = {s}\n"),
        )?;
    } else if std::env::var_os("NEIL_DEMO_INTRO").is_some() {
        // `NEIL_DEMO_INTRO=1` (stage shot 369): a prefs file from an earlier start, so the
        // first-run card (§9.7) is due on this one.
        std::fs::write(dir.join(neil_ui::prefs::FILE), "")?;
    }
    // `NEIL_DEMO_NEIL=1` (stage shots of the other queue kinds, stage-spec §6.1, §17 row 9):
    // the window's first state says what the shell would tell the queue's sources
    // (`stage::other_items::Told`): the config file changed 3 h ago and a restart applies it
    // (a Neil item), and "Configure with Claude" left a change 20 min ago that waits for keep
    // or discard (a config item). With it the integrations fixture is on too, so one
    // integration that needs the person is the second Neil item. The failed run of the
    // seeded `wf_runs` is a run item in every stage demo. Demo data only.
    let stage_seed = match (std::env::var_os("NEIL_DEMO_NEIL"), stage_seed) {
        (None, seed) => seed,
        (Some(_), seed) => Some(Arc::new(
            move |s: &mut neil_ui::stage::queue::StageData, now: i64| {
                if let Some(f) = seed.as_ref() {
                    f(s, now);
                }
                s.told.restart = Some(now - 3 * 3600);
                s.told.config = Some(now - 20 * 60);
                // The change the pane of the config item shows (read off the UI thread by
                // the real shell; invented values).
                s.config_diff = Some(neil_ui::stage::other_pane::DiffRead {
                    text: DEMO_CONFIG_DIFF.to_string(),
                    error: None,
                });
            },
        ) as Arc<neil_ui::handle::StageSeedFn>),
    };
    // `NEIL_DEMO_QUEUE=filtered`: the window's first state has the Work profile filter on (the
    // stage's own state, seeded like the app's prefs), so the Personal ask is hidden by it.
    let stage_seed = if queue_kind.as_deref() == Some("filtered") {
        Some(
            Arc::new(move |s: &mut neil_ui::stage::queue::StageData, now: i64| {
                if let Some(f) = stage_seed.as_ref() {
                    f(s, now);
                }
                s.profile = Some("work".into());
            }) as Arc<neil_ui::handle::StageSeedFn>,
        )
    } else {
        stage_seed
    };
    let anu_file = dir.join("anu.toml");
    std::fs::write(&anu_file, ANU_TOML)?;
    let (schedules, schedule) = demo_schedules();
    let (v, b, t, d, y) = (w.clone(), w.clone(), w.clone(), w.clone(), w.clone());
    let n = w.clone();
    crate::startup::span("demo-ready");
    #[allow(unused_mut)]
    let mut h = neil_ui::handle::AppHandle {
        cfg: w.cfg.clone(),
        orch: w.orchestrator.clone(),
        bus: w.bus.clone(),
        rt: tokio::runtime::Handle::current(),
        views: Arc::new(move || v.views()),
        scope_hidden: Arc::new(|| 0),
        build: Arc::new(move |s, f| b.board(s, f)),
        term: Arc::new(move |id, back| t.term(id, back)),
        notices: Arc::new(move || n.notices()),
        // The demo never reads the real tool registry.
        tools: Arc::new(Vec::new),
        // Nor workflows: nothing runs in the demo.
        workflows: Arc::new(Vec::new),
        run_workflow: Arc::new(|_: &str| Err("not available in the demo".into())),
        schedules,
        schedule,
        subs: Arc::new(Vec::new),
        sub_pause: Arc::new(|_: &str, _| Err("not in the demo".into())),
        wf_log: Arc::new(Vec::new),
        detail: Arc::new(move |id| d.detail(id)),
        events: {
            let e = w.clone();
            Arc::new(move |ids: &[neil_core::SessionId]| e.events(ids))
        },
        why: Arc::new(move |id| y.why(id)),
        // The demo starts no process: "open in browser" only checks the link and reports.
        open: Arc::new(|l, _| {
            l.checked_url()
                .map(|_| ())
                .ok_or_else(|| "refused: not a GitHub pull request or claude.ai address".into())
        }),
        switch_profile: wire::profile_switcher(w.orchestrator.clone()),
        // Nor to anu.network: identities from a throwaway anu.toml, previews are local and
        // a post sends nothing.
        anu: Some(crate::anu::demo_handle(anu_file, "work")),
        // View preferences live in the demo's own throwaway dir (fresh on every run, removed
        // below): the demo never reads or writes the real data dir, so shots stay the same.
        prefs_dir: Some(dir.clone()),
        stage_seed,
        // Fixed results so screenshots look the same on every machine.
        find_repos: Some(Arc::new(|q: &str| {
            use neil_core::onboard::pick::{Found, Source, fuzzy_filter};
            let all = [
                ("acme/api-gateway", Source::Local),
                ("acme/payments", Source::Local),
                ("acme/billing-api", Source::GitHub),
                ("tokio-rs/axum", Source::GitHub),
            ];
            fuzzy_filter(q, all.iter().map(|(s, _)| *s))
                .into_iter()
                .filter_map(|s| all.iter().find(|(a, _)| *a == s))
                .filter_map(|(s, src)| {
                    Some(Found {
                        slug: s.parse().ok()?,
                        source: *src,
                        path: None,
                    })
                })
                .collect()
        })),
        plugins: Default::default(),
        setup: None,
        integrations: None,
        // Fixed facts and no browser: the demo's shots are the same everywhere.
        feedback: Some(neil_ui::handle::FeedbackHooks {
            env: Arc::new(|| {
                neil_runner::feedback::EnvFacts::new(&["web", "os-notify", "tui"], Some("2.1.4"))
            }),
            open: Arc::new(|u: &str| {
                if u.starts_with("https://github.com/") {
                    Ok(())
                } else {
                    Err("refused".into())
                }
            }),
            // No model in the demo: a fixed draft, so the shots are the same everywhere.
            draft: Arc::new(|kind, note, _env| {
                let t = neil_runner::feedback::template(kind, &note, None);
                neil_ui::handle::FeedbackDrafted {
                    title: if note.trim().is_empty() {
                        "Palette loses focus after Esc".into()
                    } else {
                        t.title
                    },
                    body: "After pressing Esc twice in the command palette, the keyboard focus is not on the session list any more. Arrow keys do nothing until I click.\n\nExpected: focus returns to the list.".into(),
                    note: "Drafted by AI (7 of 10 drafting runs left today). Edit it, or Ctrl+G to draft again.".into(),
                }
            }),
            // Built once: a new draft per call (fresh id and time) made every board read a
            // change, and every change repaints the window.
            drafts: {
                let d: Vec<_> = neil_runner::feedback::AgentDraft::new(
                    neil_runner::feedback::Kind::Bug,
                    "claude (api-refactor)",
                    "Session list jumps to the top after an answer\nWhen I answer a prompt in the inbox, the rail scrolls to the top and I lose my place.",
                    crate::ledger_cmd::now_unix() - 600,
                    None,
                )
                .into_iter()
                .collect();
                Arc::new(move || d.clone())
            },
            remove: Arc::new(|_| {}),
        }),
        // Canned results: nothing is read or written (`NEIL_DEMO_CLOUDGUIDE` opens a fixture).
        cloud_guide: Some(crate::cloud_guide::demo_hooks(
            crate::cloud_guide::demo_start().flatten(),
        )),
        organize: Some(demo_organize()),
        // Nothing leaves the machine in the demo: a post "reaches" the root and then its
        // thread reply fails once, so the retry path can be shown.
        slack: Some(neil_ui::handle::SlackHooks {
            post: Arc::new(
                |channel, _, _| neil_ui::slack_thread::SlackOutcome::Partial {
                    channel,
                    ts: "1700000000.000100".into(),
                    error: "ratelimited (demo, nothing was sent)".into(),
                },
            ),
            retry: Arc::new(|_, _, _| neil_ui::slack_thread::SlackOutcome::ThreadRetried),
        }),
        hub: None,
    };
    h.integrations = demo_integrations();
    h.setup = setup_kind
        .as_deref()
        .map(|k| demo_setup(k, &dir))
        .transpose()?;
    h.hub = Some(Arc::new(hub_hooks));
    match crate::tui_launch::ui() {
        #[cfg(feature = "tui")]
        crate::tui_launch::Ui::Tui => {
            let quit = CancellationToken::new();
            let q = quit.clone();
            tokio::spawn(neil_core::task::boxed(async move {
                let _ = tokio::signal::ctrl_c().await;
                q.cancel();
            }));
            let store: std::sync::Arc<dyn neil_tui::views::home::store::Store> =
                std::sync::Arc::new(w.db.clone());
            if let Err(e) =
                crate::tui_launch::run(h, Some(store), &dir.join("neil.log"), quit).await
            {
                eprintln!("neil demo: {e:#}");
            }
        }
        _ => {
            drop(h);
            eprintln!("neil demo: needs a terminal");
        }
    }
    stop.cancel();
    let _ = std::fs::remove_dir_all(&dir);
    Ok(ExitCode::SUCCESS)
}

/// "Organize sessions" on fixed suggestions: accepting or dismissing one only drops it from
/// this list (demo data; no session is changed, nothing is stored, no model runs).
fn demo_organize() -> neil_ui::handle::OrganizeHooks {
    use neil_ui::organize::OrgItem;
    use std::sync::Mutex;
    let item = |id: &str, title: &str, reason: &str, sessions: &str| OrgItem {
        id: id.into(),
        title: title.into(),
        reason: reason.into(),
        sessions: sessions.into(),
    };
    let rows = Arc::new(Mutex::new(vec![
        item(
            "g-payments",
            "New group \"payments\"",
            "same repo, 3 sessions",
            "refund job, ledger fix, retry policy",
        ),
        item(
            "m-docs",
            "Move \"docs pass\" into \"billing\"",
            "same repo",
            "docs pass",
        ),
        item(
            "g-infra",
            "New group \"infra\"",
            "terraform in 2 sessions",
            "tf plan, tf apply",
        ),
    ]));
    let (list, apply, dismiss) = (rows.clone(), rows.clone(), rows);
    neil_ui::handle::OrganizeHooks {
        list: Arc::new(move |refresh| {
            let v = list.lock().map(|v| v.clone()).unwrap_or_default();
            Ok((v, refresh.then(|| "The demo asks no model.".to_string())))
        }),
        apply: Arc::new(move |id| {
            let mut v = apply.lock().map_err(|_| "busy".to_string())?;
            let n = v.len();
            match id {
                Some(id) => v.retain(|i| i.id != id),
                None => v.clear(),
            }
            Ok(format!("Accepted {} (demo: nothing changed)", n - v.len()))
        }),
        dismiss: Arc::new(move |id| {
            dismiss
                .lock()
                .map_err(|_| "busy".to_string())?
                .retain(|i| i.id != id);
            Ok("Dismissed".into())
        }),
    }
}

/// Claude's memory files and the repository's `CLAUDE.md` for the memory overlay: the demo
/// profiles' config dir is `<dir>/claude`, and the checkout of every demo repo is `dir`.
/// One project, "Billing rewrite", holding every activity kind a person adds (a session with its
/// terminal, PR and Slack thread, a cloud session, a watched PR, a command watcher, a note), and a few
/// Unsorted activities whose repository suggests it. Demo names only.
fn seed_projects(db: &neil_storage::Db, now: i64) -> Result<()> {
    use neil_core::project::{ActivityKind as K, NewActivity};
    let a = |kind, key: &str, title: &str, parent: Option<(K, &str)>| NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/billing".into()),
        account: None,
        parent: parent.map(|(k, p)| (k, p.into())),
    };
    let own = [
        a(
            K::Local,
            "demo-proj-local",
            "Move invoices to the ledger",
            None,
        ),
        a(
            K::Terminal,
            "demo-proj-local/1",
            "Shell: cargo test",
            Some((K::Local, "demo-proj-local")),
        ),
        a(
            K::Pr,
            "acme/billing#412",
            "Ledger writes behind a flag",
            Some((K::Local, "demo-proj-local")),
        ),
        a(
            K::Slack,
            "demo-proj-slack",
            "Thread: invoice rounding",
            Some((K::Local, "demo-proj-local")),
        ),
        a(K::Cloud, "demo-proj-cloud", "Replay webhook failures", None),
        a(K::WatchPr, "acme/billing#398", "Watch: retry policy", None),
        a(
            K::WatchCmd,
            "demo-proj-cmd",
            "Watch: cargo test -p billing",
            None,
        ),
        NewActivity {
            repo: None,
            ..a(K::Note, "demo-proj-note", "Release checklist", None)
        },
    ];
    let un = [
        a(K::Local, "demo-un-1", "Fix tax rounding", None),
        a(K::Cloud, "demo-un-2", "Draft the migration notes", None),
        NewActivity {
            repo: Some("acme/docs".into()),
            ..a(K::Local, "demo-un-3", "Tidy the docs index", None)
        },
    ];
    let all: Vec<_> = own.iter().chain(un.iter()).cloned().collect();
    db.activities_sync(&all, now)?;
    let p = db.project_create(
        "Billing rewrite",
        "Move billing to the new ledger.",
        None,
        &["acme/billing".to_string()],
        now,
    )?;
    for x in own.iter().filter(|x| x.parent.is_none()) {
        if let Some(r) = db.activity_by_key(x.kind, &x.key)? {
            db.activity_file(r.id, Some(p), now)?;
        }
    }
    // The note's text is its work spec (local, at most 4 KiB): a checklist with a link.
    if let Some(r) = db.activity_by_key(K::Note, "demo-proj-note")? {
        let text = "Release checklist\n- [x] bump the version\n- [ ] write the changelog https://acme.example/billing/changelog\n- [ ] tag and publish\nAsk finance about the rounding rule.";
        db.activity_spec_put(r.id, &serde_json::json!({ "text": text }).to_string())?;
    }
    // The run rows belong to the Widgets project (acme/widgets), not to Billing.
    let widgets = seed_issues(db, now)?;
    seed_run_rows(db, widgets, now)?;
    Ok(())
}

/// Lane `tui10-issue` (H22): a project on `acme/widgets` with three issue rows (open with a
/// session filed under it, done, not planned) and their stored states.
fn seed_issues(db: &neil_storage::Db, now: i64) -> Result<i64> {
    use neil_core::kind::{ItemState, State};
    use neil_core::project::{ActivityKind as K, NewActivity};
    let a = |kind, key: &str, title: &str, parent: Option<(K, &str)>| NewActivity {
        kind,
        key: key.into(),
        title: title.into(),
        repo: Some("acme/widgets".into()),
        account: None,
        parent: parent.map(|(k, p)| (k, p.into())),
    };
    let rows = [
        a(K::Issue, "acme/widgets#12", "#12 Login times out", None),
        a(
            K::Local,
            "demo-issue-local",
            "Fix the login timeout",
            Some((K::Issue, "acme/widgets#12")),
        ),
        a(K::Issue, "acme/widgets#9", "#9 Dark mode toggle", None),
        a(K::Issue, "acme/widgets#7", "#7 Port to the old API", None),
    ];
    db.activities_sync(&rows, now)?;
    let p = widgets_project(db, now)?;
    let fact = |k: &str, v: &str| (k.to_string(), v.to_string());
    let states = [
        (
            "acme/widgets#12",
            State::Open,
            "3 comments",
            vec![
                fact("labels", "bug"),
                fact("assignees", "alice"),
                fact("comments", "3"),
                fact("body", "Login waits 30 s, then fails."),
            ],
        ),
        (
            "acme/widgets#9",
            State::Done,
            "1 linked PR",
            vec![fact("linked PRs", "#10"), fact("comments", "0")],
        ),
        (
            "acme/widgets#7",
            State::Closed,
            "no comments",
            vec![fact("comments", "0")],
        ),
    ];
    for x in rows.iter().filter(|x| x.parent.is_none()) {
        if let Some(r) = db.activity_by_key(x.kind, &x.key)? {
            db.activity_file(r.id, Some(p), now)?;
        }
    }
    for (key, state, text, facts) in states {
        if let Some(r) = db.activity_by_key(K::Issue, key)? {
            let n = key.rsplit_once('#').map_or("", |(_, n)| n);
            db.activity_state_put(
                r.id,
                &ItemState {
                    state,
                    needs: false,
                    text: text.into(),
                    url: Some(format!("https://github.com/acme/widgets/issues/{n}")),
                    facts,
                    read_at: now,
                },
            )?;
        }
    }
    Ok(p)
}

/// The demo's one "Widgets" project (acme/widgets): made by the first seed that needs it,
/// found again by the others.
fn widgets_project(db: &neil_storage::Db, now: i64) -> Result<i64> {
    if let Some(p) = db.projects_all()?.into_iter().find(|p| p.name == "Widgets") {
        return Ok(p.id);
    }
    Ok(db.project_create(
        "Widgets",
        "The widgets app: issues, runs and its dev server.",
        None,
        &["acme/widgets".to_string()],
        now,
    )?)
}

/// Run rows (acme/widgets only): `CI · main` green, `deploy · main` running, `nightly · main`
/// failed, each with the state a read would have stored.
fn seed_run_rows(db: &neil_storage::Db, project: i64, now: i64) -> Result<()> {
    use neil_core::project::{ActivityKind as K, NewActivity};
    use neil_core::run::{RunLine, RunSpec, item_state};
    let run = |id: u64, status: &str, conclusion: &str, ago: i64, event: &str| RunLine {
        id,
        status: status.into(),
        conclusion: conclusion.into(),
        branch: "main".into(),
        sha: format!("{id:07x}{:033}", 0),
        event: event.into(),
        created_at: time::OffsetDateTime::from_unix_timestamp(now - ago)
            .ok()
            .and_then(|t| {
                t.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            })
            .unwrap_or_default(),
        url: format!("https://github.com/acme/widgets/actions/runs/{id}"),
        ..Default::default()
    };
    let rows = [
        (
            "CI",
            vec![
                run(9012, "completed", "success", 600, "push"),
                run(9008, "completed", "success", 7_200, "pull_request"),
            ],
            None,
        ),
        (
            "deploy",
            vec![
                run(9013, "in_progress", "", 120, "workflow_dispatch"),
                run(9001, "completed", "success", 86_400, "workflow_dispatch"),
            ],
            None,
        ),
        (
            "nightly",
            vec![
                run(9010, "completed", "failure", 14_400, "schedule"),
                run(9002, "completed", "success", 100_800, "schedule"),
            ],
            Some("test · cargo test"),
        ),
    ];
    for (name, runs, step) in rows {
        let spec = RunSpec {
            workflow: Some(name.into()),
            branch: "main".into(),
        };
        let a = NewActivity {
            kind: K::Run,
            key: spec.key("acme/widgets"),
            title: spec.title(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        };
        db.activities_sync(std::slice::from_ref(&a), now)?;
        if let Some(r) = db.activity_by_key(a.kind, &a.key)? {
            db.activity_file(r.id, Some(project), now)?;
            db.activity_spec_put(r.id, &spec.to_json().to_string())?;
            db.activity_state_put(r.id, &item_state(&runs, step, None, now))?;
        }
    }
    Ok(())
}

/// Services (lane `tui10-service`, H22): a "Widgets" project of acme/widgets with a dev
/// server and a one-shot test run, stopped (the demo starts nothing). Demo names only.
fn seed_services(db: &neil_storage::Db, now: i64) -> Result<()> {
    use neil_core::project::{ActivityKind as K, NewActivity};
    use neil_orchestrator::service::Spec;
    let rows = [
        ("npm run dev", "npm run dev"),
        ("once: cargo test -p widgets", "cargo test -p widgets"),
    ];
    let p = widgets_project(db, now)?;
    for (text, title) in rows {
        let spec =
            Spec::from_text(text, Some("acme/widgets".into())).map_err(anyhow::Error::msg)?;
        let key = format!("demo-service {title}");
        db.activities_sync(
            &[NewActivity {
                kind: K::Service,
                key: key.clone(),
                title: title.into(),
                repo: Some("acme/widgets".into()),
                account: None,
                parent: None,
            }],
            now,
        )?;
        if let Some(r) = db.activity_by_key(K::Service, &key)? {
            db.activity_spec_put(r.id, &spec.to_json().to_string())?;
            db.activity_file(r.id, Some(p), now)?;
        }
    }
    // A saved command's row (docs/WATCHES.md): `!` then Enter runs it again.
    let cfg = neil_core::config::load_str(&format!("{CONFIG}{DEMO_COMMANDS}"))?;
    for c in neil_core::commands::user(&cfg)
        .into_iter()
        .filter(|c| c.name == "pods")
    {
        let spec = Spec::of_command(&c, Some("acme/widgets".into()));
        let key = c.key(p);
        db.activities_sync(
            &[NewActivity {
                kind: K::Service,
                key: key.clone(),
                title: c.name.clone(),
                repo: Some("acme/widgets".into()),
                account: None,
                parent: None,
            }],
            now,
        )?;
        if let Some(r) = db.activity_by_key(K::Service, &key)? {
            db.activity_spec_put(r.id, &spec.to_json().to_string())?;
            db.activity_file(r.id, Some(p), now)?;
        }
    }
    Ok(())
}

/// External items (`a e`, lane `tui10-ext`): three tickets of the demo plugin
/// `acme-tracker` in a project of their own, each with the state its poll would report
/// (open, waiting, done). acme/widgets only; no plugin runs in the demo.
fn seed_ext_items(db: &neil_storage::Db, now: i64) -> Result<()> {
    use neil_core::kind::{ItemState, State};
    use neil_core::project::{ActivityKind as K, NewActivity};
    let t = [
        (
            "T-1",
            "Flaky export test",
            State::Open,
            false,
            "open in acme/widgets",
        ),
        (
            "T-2",
            "Docs for v2",
            State::Waiting,
            true,
            "waiting for your answer",
        ),
        (
            "T-4",
            "Dark theme",
            State::Done,
            false,
            "closed by acme/widgets",
        ),
    ];
    let rows: Vec<NewActivity> = (t.iter())
        .map(|(id, title, ..)| NewActivity {
            kind: K::Ext,
            key: format!("acme-tracker.ticket#{id}"),
            title: (*title).into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&rows, now)?;
    let p = db.project_create(
        "Widgets tickets",
        "Tickets of the acme-tracker demo plugin.",
        None,
        &["acme/widgets".to_string()],
        now,
    )?;
    for ((id, _, state, needs, text), r) in t.iter().zip(&rows) {
        let Some(a) = db.activity_by_key(K::Ext, &r.key)? else {
            continue;
        };
        db.activity_file(a.id, Some(p), now)?;
        db.activity_state_put(
            a.id,
            &ItemState {
                state: *state,
                needs: *needs,
                text: (*text).into(),
                url: Some(format!("https://tracker.example/acme/widgets/{id}")),
                facts: vec![],
                read_at: now,
            },
        )?;
    }
    Ok(())
}

/// Slack threads (`@`, lane `tui17-mention`): three mentions in `#reviews` (channel
/// `C0DEMO1`, author `U0DEMO1`): one new and verified, one unverified, one done; each row's
/// key is `<channel>:<thread_ts>`. acme/widgets only; nothing is read from Slack.
fn seed_slack_threads(db: &neil_storage::Db, now: i64) -> Result<()> {
    use neil_core::project::{ActivityKind as K, NewActivity};
    use neil_storage::{MentionIn, MentionState};
    let m = [
        (
            "1700000100.000100",
            "Review of acme/widgets#42",
            "<@U0DEMO0> can you review acme/widgets#42 before the release?",
            true,
            MentionState::New,
        ),
        (
            "1700000200.000100",
            "Thread about the login timeout",
            "someone said you might know why the login times out",
            false,
            MentionState::New,
        ),
        (
            "1700000300.000100",
            "Release notes for 1.4",
            "<@U0DEMO0> release notes are in, thanks",
            true,
            MentionState::Done,
        ),
    ];
    let rows: Vec<NewActivity> = (m.iter())
        .map(|(ts, title, ..)| NewActivity {
            kind: K::Slack,
            key: format!("C0DEMO1:{ts}"),
            title: (*title).into(),
            repo: Some("acme/widgets".into()),
            account: None,
            parent: None,
        })
        .collect();
    db.activities_sync(&rows, now)?;
    let p = db.project_create(
        "Widgets threads",
        "Slack threads in #reviews (demo).",
        None,
        &["acme/widgets".to_string()],
        now,
    )?;
    for ((ts, _, text, verified, state), r) in m.iter().zip(&rows) {
        db.mention_upsert(
            &MentionIn {
                channel: "C0DEMO1".into(),
                ts: (*ts).into(),
                thread_ts: Some((*ts).into()),
                author: "U0DEMO1".into(),
                excerpt: (*text).into(),
                verified: *verified,
            },
            now,
        )?;
        if *state != MentionState::New {
            db.mention_set_state("C0DEMO1", ts, *state)?;
        }
        if let Some(a) = db.activity_by_key(K::Slack, &r.key)? {
            db.activity_file(a.id, Some(p), now)?;
        }
    }
    Ok(())
}

fn seed_memory(dir: &std::path::Path) -> Result<()> {
    let mem =
        neil_core::ledger::paths::project_dir(&dir.join("claude"), &dir.display().to_string())
            .join("memory");
    std::fs::create_dir_all(&mem)?;
    std::fs::write(
        mem.join("MEMORY.md"),
        "# Memory index\n- [Release flow](release_flow.md)\n- [Auth conventions](auth_conventions.md)\n",
    )?;
    std::fs::write(
        mem.join("release_flow.md"),
        "Releases are cut from `main` on Thursdays; the changelog is generated by `cargo xtask changelog`.\n",
    )?;
    std::fs::write(
        mem.join("auth_conventions.md"),
        "Refresh tokens rotate with a 60 s grace window. Never log token values.\n",
    )?;
    std::fs::write(
        dir.join("CLAUDE.md"),
        "# acme\n\nRun `cargo test -p auth` before touching `src/auth`. Keep handlers under 40 lines.\n",
    )?;
    Ok(())
}

/// `YYYY-MM-DD` of `now - days` (UTC; the demo's ledger uses fixed offsets from today).
fn day(now: i64, days: i64) -> String {
    let d = time::OffsetDateTime::from_unix_timestamp(now - days * 86_400)
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!("{}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
}

/// Finished, failed and running workflow runs (`wf_runs` / `wf_steps`), demo names only. One
/// run's `claude` step started the "page" session: its result shows in that inspector.
fn seed_runs(db: &neil_storage::Db, ids: &HashMap<&str, SessionId>, now: i64) -> Result<()> {
    use neil_workflow::history::{NewRun, StepRow};
    let h = neil_workflow::History::new(db.clone()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let page = ids.get("page").map(|i| i.as_str().to_string());
    // id, workflow, trigger, started (secs ago), ended (secs ago), status, outputs, error
    type Run<'a> = (
        &'a str,
        &'a str,
        &'a str,
        i64,
        Option<i64>,
        &'a str,
        Value,
        Option<&'a str>,
    );
    let runs: [Run; 5] = [
        (
            "demo-run-1",
            "nightly-docs",
            "schedule",
            7200,
            Some(7080),
            "ok",
            jv(stringify!({"pages": 12, "links_checked": 184, "broken": 0})),
            None,
        ),
        (
            "demo-run-2",
            "review-pagination",
            "palette",
            2700,
            Some(1500),
            "ok",
            json!({"session_id": page, "status": "done", "summary": "Cursor pagination on 4 endpoints; 38 tests pass"}),
            None,
        ),
        (
            "demo-run-3",
            "release-notes",
            "event",
            900,
            Some(420),
            "failed",
            jv(stringify!({})),
            Some("step publish: gh release edit exited 1 (permission denied)"),
        ),
        (
            "demo-run-4",
            "weekly-metrics",
            "schedule",
            300,
            Some(240),
            "ok",
            jv(stringify!({"sessions": 41, "merged_prs": 17, "report": "metrics/week-49.md"})),
            None,
        ),
        (
            "demo-run-5",
            "dependency-audit",
            "palette",
            60,
            None,
            "running",
            jv(stringify!({})),
            None,
        ),
    ];
    for (id, wf, trigger, ago, ended_ago, status, out, err) in runs {
        h.start(&NewRun {
            id,
            workflow: wf,
            sha256: "demo",
            trigger,
            dedupe: None,
            inputs: &jv(stringify!({})),
            dry_run: false,
            now: now - ago,
        })
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        seed_run_output(&h, id, wf, now - ago)?;
        h.step(
            id,
            &StepRow {
                step_id: "main".into(),
                attempt: 1,
                status: if err.is_some() { "failed" } else { "ok" }.into(),
                started: now - ago + 5,
                ended: ended_ago.map(|a| now - a),
                outputs: Some(out),
                error: err.map(String::from),
            },
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
        if let Some(a) = ended_ago {
            h.finish(id, status, err, now - a)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        } else {
            h.heartbeat(id, now).map_err(|e| anyhow::anyhow!("{e}"))?;
        }
    }
    // The oldest result was read already.
    db.ui_kv_set(neil_ui::updates::WF_READ_KEY, &(now - 7080).to_string())?;
    Ok(())
}

/// The first step of a demo run and the output lines of its steps (`wf_log`), for the Workflows
/// lens (stage-spec §9.5): invented text, a long log for `nightly-docs` so the output window
/// pages. The `main` step is the one `seed_runs` writes; it starts 5 s after `started`.
fn seed_run_output(h: &neil_workflow::History, id: &str, wf: &str, started: i64) -> Result<()> {
    use neil_workflow::history::{LogRow, StepRow};
    let e = |e: String| anyhow::anyhow!("{e}");
    h.step(
        id,
        &StepRow {
            step_id: "prepare".into(),
            attempt: 1,
            status: "ok".into(),
            started,
            ended: Some(started + 4),
            outputs: None,
            error: None,
        },
    )
    .map_err(e)?;
    let mut seq = 0;
    let mut put = |step: &str, off: i64, line: String| {
        seq += 1;
        h.log(
            id,
            &LogRow {
                seq,
                ts: started + off,
                step: Some(step.into()),
                line,
            },
        )
    };
    put("prepare", 0, "checked out main at 4f2a9c1".into()).map_err(e)?;
    put("prepare", 2, format!("loaded inputs for {wf}")).map_err(e)?;
    let main: Vec<String> = match wf {
        "nightly-docs" => (1..=44)
            .map(|i| format!("page {i:02}/44 built, links ok"))
            .chain(["184 links checked, 0 broken".into()])
            .collect(),
        "release-notes" => vec![
            "collected 14 merged pull requests since v0.9.2".into(),
            "drafted notes: 3 features, 9 fixes, 2 chores".into(),
            "gh release edit v0.9.3 --notes-file notes.md".into(),
            "error: permission denied".into(),
        ],
        "weekly-metrics" => vec![
            "41 sessions, 17 merged pull requests".into(),
            "wrote metrics/week-49.md".into(),
        ],
        "dependency-audit" => vec![
            "reading Cargo.lock: 312 packages".into(),
            "reading package-lock.json: 87 packages".into(),
        ],
        _ => vec![
            "started a session on the pagination branch".into(),
            "the session finished: 38 tests pass".into(),
        ],
    };
    for (i, l) in main.into_iter().enumerate() {
        put("main", 6 + i as i64, l).map_err(e)?;
    }
    Ok(())
}

/// Runs of cloud routines (docs/design/cloud-routines.md), as the `cloud_api` poll would cache
/// them. Invented names and ids; the newest failure is unread.
fn seed_routines(db: &neil_storage::Db, now: i64) -> Result<()> {
    use neil_core::cloud_routines::Run;
    let routines = [
        (
            "trig_01DemoNightlyDeps",
            "Nightly dependency bump",
            &[(360, "ok"), (86_760, "ok"), (173_160, "failed")][..],
        ),
        (
            "trig_01DemoFlakyTriage",
            "Flaky test triage",
            &[(2_400, "failed"), (88_800, "ok")][..],
        ),
        (
            "trig_01DemoLinkCheck",
            "Docs link check",
            &[(180, "running")][..],
        ),
        (
            "trig_01DemoWeeklyNotes",
            "Weekly changelog draft",
            &[(190_000, "ok")][..],
        ),
    ];
    let mut runs = vec![];
    let mut n = 0;
    for (trigger, title, list) in routines {
        for (ago, verdict) in list {
            n += 1;
            runs.push(Run {
                profile: "default".into(),
                session_id: format!("session_01DemoRoutineRun{n:04}"),
                trigger_id: trigger.into(),
                title: title.into(),
                verdict: (*verdict).into(),
                started: now - ago - 300,
                ended: (*verdict != "running").then_some(now - ago),
            });
        }
    }
    db.put_routine_runs("default", &runs, now - 240)?;
    // The failure 40 minutes ago is new; the older ones were read.
    db.ui_kv_set(neil_ui::routines::READ_KEY, &(now - 3_000).to_string())?;
    Ok(())
}

/// Rows for the hub views: ledger usage (cloud sessions have none: their cost is "unknown"),
/// external PRs to review and your own, feed events, topics, summaries and learnings. All ids,
/// names and numbers are invented.
/// Demo artifacts: neutral titles, fake ids; one published local one points to a markdown file
/// written under the demo dir.
fn seed_artifacts(
    db: &neil_storage::Db,
    ids: &HashMap<&str, SessionId>,
    now: i64,
    dir: &std::path::Path,
) -> Result<()> {
    use neil_storage::ArtifactRow;
    let file = dir.join("demo-release-checklist.md");
    std::fs::write(
        &file,
        "# Release checklist\n\n- [x] Changelog updated\n- [x] Tests green\n- [ ] Tag the release\n",
    )?;
    let file = file.display().to_string();
    let sid = |k: &str| ids.get(k).map(|i| i.as_str().to_string());
    let rows = [
        (
            "demoArt0001aa",
            "Release checklist",
            "published",
            "docs",
            "local",
            Some(file),
            600,
        ),
        (
            "demoArt0002bb",
            "Latency report",
            "published",
            "auth",
            "cloud",
            None,
            3_000,
        ),
        (
            "demoArt0003cc",
            "Migration plan",
            "published",
            "page",
            "local",
            None,
            7_200,
        ),
        (
            "demoArt0004dd",
            "Roadmap sketch",
            "linked",
            "docs",
            "local",
            None,
            9_000,
        ),
        (
            "demoArt0005ee",
            "Test matrix",
            "linked",
            "auth",
            "cloud",
            None,
            26_000,
        ),
        (
            "demoArt0006ff",
            "Onboarding notes",
            "linked",
            "flaky",
            "local",
            None,
            90_000,
        ),
    ];
    let out: Vec<ArtifactRow> = rows
        .into_iter()
        .map(
            |(id, title, rel, sess, source, local_file, ago)| ArtifactRow {
                profile: "work".into(),
                id: id.into(),
                url: format!("https://claude.ai/code/artifact/{id}"),
                title: Some(title.into()),
                rel: rel.into(),
                session_id: sid(sess),
                source: source.into(),
                local_file,
                first_seen: now - ago,
                updated_at: now - ago,
                seen_at: now,
            },
        )
        .collect();
    db.upsert_artifacts(&out)?;
    // The GUI hub's artifact scan mark (the TUI reads artifacts in phase 3.6).
    #[cfg(feature = "app-handle")]
    db.set_scan_mark(crate::hub::artifacts::PASS_KEY, &(now - 60).to_string())?;
    Ok(())
}

fn seed_hub(db: &neil_storage::Db, ids: &HashMap<&str, SessionId>, now: i64) -> Result<()> {
    use neil_storage::{ExtPrRow, SessionSummaryRow, SubRow, UsageDayRow};
    let sid = |k: &str| ids.get(k).map(|i| i.as_str().to_string());
    // The selected demo session has been at it for a while: a wait for the user, an idle
    // stretch, then work again (the Vitals activity strip). Written after its spawn event,
    // with older times; readers order by time.
    if let Some(id) = ids.get("page") {
        for (ago, kind, data) in [
            (6600, "vt.working", jv(stringify!({}))),
            (
                5400,
                "vt.decision",
                jv(stringify!({"line": "Apply the cursor migration? (y/n)"})),
            ),
            (
                4300,
                "user.answered",
                jv(stringify!({"via": "Local", "answer": "Yes"})),
            ),
            (3200, "vt.idle", jv(stringify!({}))),
            (1500, "vt.working", jv(stringify!({}))),
        ] {
            db.append_event(
                &NewEvent {
                    session_id: id.clone(),
                    kind: kind.into(),
                    data,
                },
                now - ago,
            )?;
        }
    }
    // --- tokens per hour of the live sessions (the inspector's Vitals sparkline). Written to
    // `usage_hour_session` directly: `replace_session_hours` would rebuild the profile's
    // `usage_hour` rows and change the Ledger charts seeded below.
    for (key, scale) in [("page", 3u64), ("auth", 2), ("auth-tests", 1)] {
        let Some(id) = sid(key) else { continue };
        for h in 0..24i64 {
            // Quiet overnight, a morning burst, a lull, and the current hour busy.
            let k = match h {
                0..=2 | 6..=9 | 13..=14 => 0,
                3..=5 => 2 + (h as u64 % 3),
                10..=12 => 6 + (h as u64 * 5 % 7),
                15..=20 => 3 + (h as u64 * 3 % 5),
                _ => 9 + h as u64 % 4,
            };
            if k == 0 {
                continue;
            }
            let (input, output) = (2_500 * k * scale, 700 * k * scale);
            db.with_conn(|c| {
                c.execute(
                    "INSERT OR REPLACE INTO usage_hour_session(session_id,profile,hour,model,input,output,cache_read,cache_write_5m,cache_write_1h,messages) VALUES (?1,'work',?2,'claude-sonnet-4-5',?3,?4,?5,?6,0,?7)",
                    (id.as_str(), (now / 3600 - 23 + h) * 3600, input as i64, output as i64, (30_000 * k) as i64, (1_500 * k) as i64, (3 * k) as i64),
                )
            })?;
        }
    }
    // --- plan limits (the top-bar usage pill): as the status line reports them.
    for (window, pct, resets) in [("five_hour", 62.0, 6000), ("seven_day", 31.0, 3 * 86_400)] {
        db.put_limit(&neil_storage::LimitRow {
            profile: "work".into(),
            window: window.into(),
            used_pct: Some(pct),
            status: "allowed".into(),
            resets_at: Some(now + resets),
            source: "status_line".into(),
            seen_at: now - 120,
            raw: String::new(),
        })?;
    }
    // --- ledger: local sessions only (cloud sessions have no usage: their cost is "unknown").
    // Three finished local sessions sit in the archive; "Fix flaky upload test" is running.
    let mut owners = vec![];
    if let Some(id) = sid("flaky") {
        owners.push(id);
    }
    for (title, repo) in [
        ("Migrate logging to tracing", "acme/api"),
        ("Tune the DB connection pool", "acme/api"),
        ("Trim the web bundle", "acme/web"),
    ] {
        let id = SessionId::new();
        db.insert_session(&SessionRow {
            id: id.clone(),
            parent_id: None,
            env_id: "default".into(),
            repo: Some(repo.into()),
            title: title.into(),
            status: SessionStatus::Archived,
            state: "done".into(),
            light: Light::Grey,
            pid: None,
            cloud_session_id: None,
            prompt_sha: String::new(),
            created_at: now - 9 * 86_400,
            updated_at: now - 3 * 86_400,
            archived_at: Some(now - 3 * 86_400),
            profile: "work".into(),
            location: "local".into(),
            work_dir: Some("~/code/acme-api".into()),
            agent: "claude".into(),
        })?;
        owners.push(id.as_str().to_string());
    }
    for back in 0..14i64 {
        for (n, id) in owners.iter().enumerate() {
            // The archived ones stopped three days ago; the running one never skips today.
            if (n > 0 && back < 3) || (n == 0 && back > 0 && (back + 1) % 4 == 0) {
                continue;
            }
            let k = 1 + ((back * 7 + n as i64 * 3) % 5) as u64;
            for (model, scale) in [("claude-sonnet-4-5", 1u64), ("claude-haiku-4-5", 2)] {
                db.add_usage(&UsageDayRow {
                    owner_kind: "session".into(),
                    owner_id: id.clone(),
                    day: day(now, back),
                    model: model.into(),
                    sidechain: scale == 2,
                    input: 9_000 * k / scale,
                    output: 1_400 * k / scale,
                    cache_read: 190_000 * k / scale,
                    cache_write_5m: 16_000 * k / scale,
                    cache_write_1h: 0,
                    messages: 20 * k,
                    usd_actual: None,
                })?;
            }
        }
    }
    // One day of a session with a cost the transcript itself reported.
    if let Some(id) = owners.get(1) {
        db.add_usage(&UsageDayRow {
            owner_kind: "session".into(),
            owner_id: id.clone(),
            day: day(now, 5),
            model: "claude-opus-4-1".into(),
            sidechain: false,
            input: 4_000,
            output: 900,
            cache_read: 60_000,
            cache_write_5m: 7_000,
            cache_write_1h: 0,
            messages: 18,
            usd_actual: Some(1.37),
        })?;
    }
    // --- PRs: yours and review requests (the session PRs come from the seeds) -------------
    let pr = |repo: &str, number, role: &str, title: &str, author: &str, draft, ago| ExtPrRow {
        repo: repo.into(),
        number,
        role: role.into(),
        title: title.into(),
        url: format!("https://github.com/{repo}/pull/{number}"),
        author: author.into(),
        state: "open".into(),
        draft,
        updated_at: now - ago,
        fetched_at: now,
    };
    for p in [
        pr(
            "acme/api",
            491,
            "review",
            "Add idempotency keys to POST /payments",
            "jo-lin",
            false,
            1_800,
        ),
        pr(
            "acme/web",
            130,
            "review",
            "Move theme tokens to CSS variables",
            "priya",
            false,
            9_400,
        ),
        pr(
            "acme/payments",
            57,
            "review",
            "Retry webhooks with backoff",
            "sam",
            true,
            26_000,
        ),
        pr(
            "acme/api",
            488,
            "author",
            "Fix pagination cursor off-by-one",
            "you",
            false,
            3_100,
        ),
        pr(
            "acme/web",
            127,
            "author",
            "Docs: release flow diagram",
            "you",
            true,
            61_000,
        ),
        // The review queue lens's demo row: an own PR on acme/widgets without a loop (`s`).
        pr(
            "acme/widgets",
            42,
            "author",
            "Cache widget thumbnails",
            "you",
            false,
            2_400,
        ),
    ] {
        db.upsert_ext_pr(&p)?;
    }
    // --- PR watch: made-up pull requests of a made-up watch (nothing real) -----------------
    let wp = |repo: &str, number, title: &str, author: &str, mine, ready, reasons: &str| {
        neil_storage::WatchPrRow {
            repo: repo.into(),
            number,
            source: "team-prs".into(),
            title: title.into(),
            url: format!("https://github.com/{repo}/pull/{number}"),
            author: author.into(),
            mine,
            draft: false,
            head_sha: format!("{:07x}{:033x}", number * 7919 + 4242, number),
            ready,
            reasons: reasons.into(),
            updated_at: now - 3_000,
            fetched_at: now,
        }
    };
    for p in [
        wp(
            "acme/api",
            301,
            "Add pagination to the sessions list",
            "alice",
            false,
            true,
            "",
        ),
        wp(
            "acme/api",
            302,
            "Cache the repo lookups",
            "me",
            true,
            true,
            "",
        ),
        wp(
            "acme/web",
            88,
            "Dark mode for the settings page",
            "bob",
            false,
            false,
            "behind base; 1 required check(s) pending",
        ),
        wp(
            "acme/api",
            303,
            "Rename the retry knob",
            "bob",
            false,
            false,
            "changes requested",
        ),
    ] {
        db.upsert_watch_pr(&p)?;
    }
    // --- feed: what the subscriptions saw, under the hidden host session ------------------
    let host = db.sub_host(now)?;
    let ev = |ago: i64, kind: &str, data: Value| {
        db.append_event(
            &NewEvent {
                session_id: host.clone(),
                kind: kind.into(),
                data,
            },
            now - ago,
        )
    };
    // --- charts: PR flow / CI / time to merge over 14 days, tokens per hour over 7 days, feed
    // events over 48 h, and a day of `tsuga-metrics.metric` points (as a plugin poll stores them).
    for n in 0..14i64 {
        let day_ago = (13 - n) * 86_400;
        for k in 0..(1 + n % 3) {
            let num = 100 + n * 3 + k;
            let seen = day_ago + 6 * 3600 + k * 1800;
            ev(seen, "pr.seen", json!({"number": num}))?;
            ev(seen - 600, "pr.checks_passed", json!({"number": num}))?;
            if (n + k) % 4 == 0 {
                ev(seen - 300, "pr.checks_failed", json!({"number": num}))?;
            }
            if (n + k) % 5 != 4 && day_ago > 3600 * 12 {
                ev(
                    seen - (2 + (n * 7 + k * 3) % 20) * 3600,
                    "pr.merged",
                    json!({"number": num}),
                )?;
            }
        }
    }
    for h in 0..7 * 24i64 {
        let k = 1 + (h * 37 % 11) as u64;
        db.add_usage_hour(&neil_storage::UsageHourRow {
            profile: "work".into(),
            hour: (now / 3600 - h) * 3600,
            model: "claude-sonnet-4-5".into(),
            input: 4_000 * k,
            output: 900 * k,
            cache_read: 60_000 * k,
            cache_write_5m: 3_000 * k,
            cache_write_1h: 0,
            messages: 5 * k,
        })?;
    }
    for h in 0..48i64 {
        for k in 0..(h * 5 % 4) {
            ev(
                h * 3600 + k * 120 + 60,
                "gh.push",
                jv(
                    stringify!({"sub": "acme-deploys", "repo": "acme/api", "actor": "jo-lin", "title": "push"}),
                ),
            )?;
        }
    }
    for h in 0..24i64 {
        for (series, base) in [("errors", 3), ("warnings", 9)] {
            ev(
                h * 3600,
                "tsuga-metrics.metric",
                json!({"plugin": "tsuga-metrics", "sub": "tsuga", "chart": "log levels",
                    "series": series, "value": base + (h * 7 + base) % 6, "unit": "logs"}),
            )?;
        }
    }
    ev(
        240,
        "gh.review_requested",
        jv(
            stringify!({"sub": "acme-deploys", "repo": "acme/api", "number": 491, "actor": "jo-lin", "title": "Add idempotency keys to POST /payments"}),
        ),
    )?;
    ev(
        1_300,
        "gh.ci_failed",
        jv(
            stringify!({"sub": "acme-deploys", "repo": "acme/api", "number": 479, "title": "Paginate list endpoints", "body": "7 checks failing: unit (ubuntu), clippy, e2e-auth"}),
        ),
    )?;
    ev(
        4_000,
        "gh.label_added",
        jv(
            stringify!({"sub": "acme-deploys", "repo": "acme/api", "number": 482, "label": "deploy", "actor": "sam"}),
        ),
    )?;
    ev(
        9_000,
        "gh.pr_merged",
        jv(
            stringify!({"sub": "acme-deploys", "repo": "acme/web", "number": 88, "actor": "priya", "title": "Document the release flow"}),
        ),
    )?;
    ev(
        20_000,
        "claude.message",
        jv(
            stringify!({"sub": "deploys-channel", "author": "ops-bot", "target": "#deploys", "text": "Deploy of api v2.14 finished; error rate steady at 0.2%."}),
        ),
    )?;
    ev(
        50_000,
        "sub.failed",
        jv(stringify!({"sub": "deploys-channel", "error": "connector slack: not signed in"})),
    )?;
    ev(
        51_000,
        "sub.recovered",
        jv(stringify!({"sub": "deploys-channel"})),
    )?;
    db.put_sub(&SubRow {
        id: "acme-deploys".into(),
        day: day(now, 0),
        runs_today: 12,
        last_run: Some(now - 60),
        events_total: 214,
        ..Default::default()
    })?;
    db.put_sub(&SubRow {
        id: "deploys-channel".into(),
        day: day(now, 0),
        runs_today: 3,
        last_run: Some(now - 800),
        events_total: 9,
        ..Default::default()
    })?;
    // Three of the events are read.
    db.ui_kv_set(
        "feed.read_upto",
        &db.recent_events(&["gh.pr_merged"], 1)?
            .first()
            .map_or(0, |e| e.id)
            .to_string(),
    )?;
    // --- workflow runs: results for the Updates drawer and the inspector ---------------------
    seed_runs(db, ids, now)?;
    seed_routines(db, now)?;
    // --- diary: areas, topics, summaries, learnings ------------------------------------------
    let auth = db.create_topic(None, "Auth and tokens", now - 5 * 86_400)?;
    let rot = db.create_topic(Some(auth), "Token rotation", now - 5 * 86_400)?;
    let perf = db.create_topic(None, "API performance", now - 4 * 86_400)?;
    let page = db.create_topic(Some(perf), "Pagination", now - 4 * 86_400)?;
    let web = db.create_topic(None, "Web frontend", now - 3 * 86_400)?;
    let docs = db.create_topic(None, "Release and docs", now - 2 * 86_400)?;
    for (k, t, o) in [
        ("auth", rot, "user"),
        ("auth-tests", rot, "inherited"),
        ("page", page, "accepted"),
        ("flaky", auth, "proposed"),
        ("dark", web, "accepted"),
        ("deps", web, "proposed"),
        ("docs", docs, "user"),
    ] {
        if let Some(id) = sid(k) {
            db.set_session_topic(&id, t, o)?;
        }
    }
    for (k, text, origin) in [
        (
            "auth",
            "Moved refresh tokens to a rotating family with a 60 s grace window; old tokens stay valid during the window so mobile clients on a slow network do not log out.",
            "user",
        ),
        (
            "page",
            "Switched list endpoints from offset to opaque cursors. Checks fail on the e2e suite, which still passes `offset=`.",
            "accepted",
        ),
        (
            "dark",
            "Theme tokens now come from CSS variables; two snapshots are stale after the change.",
            "proposed",
        ),
        (
            "flaky",
            "The upload test races the temp-dir cleanup; waiting on the writer handle makes it stable.",
            "proposed",
        ),
    ] {
        if let Some(id) = sid(k) {
            db.put_session_summary(&SessionSummaryRow {
                session_id: id,
                text: text.into(),
                origin: origin.into(),
                model: if origin == "user" {
                    String::new()
                } else {
                    "claude-haiku-4-5".into()
                },
                created_at: now - 600,
            })?;
        }
    }
    db.add_learning(
        sid("auth").as_deref(),
        Some(rot),
        "rule",
        "Never rotate a refresh token without a grace window for in-flight requests.",
        "accepted",
        "user",
        now - 3 * 86_400,
    )?;
    db.add_learning(
        sid("page").as_deref(),
        Some(page),
        "learning",
        "The e2e client still sends `offset=`; check consumers before dropping a query parameter.",
        "proposed",
        "summariser",
        now - 3_600,
    )?;
    db.add_learning(
        sid("flaky").as_deref(),
        Some(auth),
        "todo",
        "Add a retry-free CI job for the upload suite to catch races early.",
        "proposed",
        "summariser",
        now - 7_200,
    )?;
    db.add_learning(sid("dark").as_deref(), Some(web), "learning", "Snapshots under web/tests/__snapshots__ must be regenerated with `npm run snap`, not by hand.", "accepted", "summariser", now - 86_400)?;
    Ok(())
}

/// `NEIL_DEMO_INTEGRATIONS=mixed` (or `=<id>`: the hub opens on that card): the hub on fixed
/// reports covering every status, a fake test (one fails), fake writes. Nothing is stored,
/// written, opened or sent; no keychain, no network.
#[cfg(feature = "app-handle")]
fn demo_integrations() -> Option<neil_ui::handle::IntegrationsHooks> {
    // `NEIL_DEMO_NEIL` turns the fixture on as well: its reports give the stage a Neil item.
    // In the terminal the hub is always there (no env var needed).
    let v = std::env::var("NEIL_DEMO_INTEGRATIONS")
        .ok()
        .or_else(|| std::env::var_os("NEIL_DEMO_NEIL").map(|_| "mixed".to_string()))
        .or_else(|| {
            (crate::tui_launch::ui() == crate::tui_launch::Ui::Tui).then(|| "mixed".into())
        })?;
    let start = match v.as_str() {
        "mixed" | "" => None,
        id => Some(Some(neil_core::integrations::Id::parse(id)?)),
    };
    Some(crate::connect::gui_hooks(
        crate::connect::Hooks::fixture(),
        Arc::new(crate::connect::card_fixture),
        // The demo opens nothing: the page is only named in the toast.
        Arc::new(|_| Ok(())),
        Arc::new(|_, _| Err("the demo opens nothing".into())),
        start,
    ))
}

/// The diff of the config change by Claude the demo's stage shows (`NEIL_DEMO_NEIL`).
#[cfg(feature = "app-handle")]
const DEMO_CONFIG_DIFF: &str = "--- ~/.config/neil/neil.toml\n+++ ~/.config/neil/neil.toml\n@@ -12,9 +12,14 @@\n [ui]\n layout = \"stage\"\n-advance = \"auto\"\n+advance = \"manual\"\n stuck_after_h = 2\n \n [overlay]\n-allow = [\"pin\", \"mute\"]\n+allow = [\"pin\", \"mute\", \"snooze\", \"note\"]\n \n+[sessions.local]\n+default_model = \"sonnet\"\n+max_parallel = 4\n+\n [notify]\n channel = \"desktop\"\n";

/// Setup hooks on fixtures for `NEIL_DEMO_SETUP` (screenshots): detection is a fixture,
/// writes go to the demo dir, the target is shown as the usual user path, nothing is opened
/// or sent. `safe` loads two broken layers from the demo dir and shows them under the
/// usual names. `partial` starts on a valid file with a local profile without work folders
/// and a repository whose clone is found; `broken` on a file with an unknown key and a
/// removed notification bridge (safe mode until setup repairs it).
fn demo_setup(kind: &str, dir: &std::path::Path) -> Result<neil_ui::handle::SetupHooks> {
    use neil_core::onboard::{Answers, Detected, State, SystemProbe, write};
    use neil_ui::handle::ConfigStatus;
    use std::path::{Path, PathBuf};
    const SHOWN: &str = "~/.config/neil/neil.toml";
    let det = match kind {
        "missing" => Detected::fixture_claude_missing(),
        // gh installed but not logged in: the repositories page says how to sign in.
        "nogh" => Detected {
            gh: neil_core::onboard::Gh::NotLoggedIn,
            ..Detected::fixture_all_found()
        },
        _ => Detected::fixture_all_found(),
    };
    let written = dir.join("neil.toml");
    match kind {
        "partial" => std::fs::write(
            &written,
            "# My Neil settings\n\n[profiles.work]\nlabel = \"Work\"\ndefault_location = \"local\"\nwork_dirs = [\"~/src\"]\n\n\
             # The API, cloned locally\n[[repos]]\nslug = \"acme/api\"\n",
        )?,
        "broken" => std::fs::write(
            &written,
            "# My Neil settings\n[global]\nclaude_bni = \"claude\"\n\n[profiles.work]\n\
             default_location = \"local\"\nwork_dirs = [\"~/src\"]\n\
             notify = [\"os\", \"slack\"]  # slack was removed\n",
        )?,
        _ => {}
    }
    let validator = neil_ui::setup::Validator::new(|c| {
        neil_core::config::validate(
            c,
            &neil_core::config::ValidateCtx {
                ceiling: &wire::GUARD_CEILING,
                compile_expr: &neil_rules::compile_check,
            },
        )
    });
    let fixed = match kind {
        "safe" => {
            let a = dir.join("user.toml");
            let b = dir.join("local.toml");
            std::fs::write(
                &a,
                "[global]\nmax_concurrent_sessions = 4\nclaude_bni = \"claude\"\n",
            )?;
            std::fs::write(
                &b,
                "[global]\nclaude_bin = \"claude\"\n\n[notify]\nsound = \"yes\"\n",
            )?;
            let problems = match wire::startup(&[a.clone(), b.clone()]) {
                wire::Startup::Safe(p) => p,
                wire::Startup::Ready(..) => vec![],
            };
            // The demo dir has a random name: show the paths a user would have.
            let problems = problems
                .into_iter()
                .map(|mut p| {
                    p.file = p.file.map(|f| {
                        if f == a {
                            SHOWN.into()
                        } else if f == b {
                            "./neil.toml".into()
                        } else {
                            f
                        }
                    });
                    p
                })
                .collect();
            Some(ConfigStatus {
                safe: true,
                problems,
                ..Default::default()
            })
        }
        "partial" | "broken" => None,
        _ => Some(ConfigStatus {
            defaults: true,
            ..Default::default()
        }),
    };
    if kind != "plan" && kind != "missing" && kind != "nogh" {
        let mut st = State::default();
        st.seen_plan = true;
        st.save(dir)?;
    }
    // `partial` / `broken`: the status follows the file, like the real watch does.
    let read_file = written.clone();
    let v = validator.clone();
    let status = move || {
        fixed.clone().unwrap_or_else(|| {
            let text = std::fs::read_to_string(&read_file).unwrap_or_default();
            let (_, problems) =
                neil_core::onboard::status::load(Path::new(SHOWN), &text, &|c| v.check(c));
            ConfigStatus {
                safe: !problems.is_empty(),
                problems,
                ..Default::default()
            }
        })
    };
    let check_status = status.clone();
    let read_from = written.clone();
    Ok(neil_ui::handle::SetupHooks {
        status: Arc::new(status),
        detect: Arc::new(move || det.clone()),
        check: Arc::new(|f, t| Answers::default().check(f, t, &SystemProbe)),
        validator,
        target: Some(SHOWN.into()),
        write_config: Arc::new(move |t: &str| write::write(&written, t).map_err(|e| e.to_string())),
        open_file: Arc::new(|_, _| Err("the demo opens nothing".into())),
        check_config: Arc::new(move || {
            let s = check_status();
            match s.problems.is_empty() {
                true => Ok(()),
                false => Err(s.problems),
            }
        }),
        test_notify: Arc::new(|| Err("the demo sends nothing".into())),
        state_dir: Some(dir.to_path_buf()),
        no_setup: false,
        paths: vec![
            ("config".into(), "none, using defaults (demo)".into()),
            ("log".into(), "this terminal".into()),
        ],
        // Fixed answers so screenshots look the same on every machine.
        complete: Arc::new(|t: &str| {
            [
                "~/src/",
                "~/src/acme/",
                "~/src/oss/",
                "~/Documents/",
                "~/Downloads/",
            ]
            .iter()
            .filter(|c| t.len() > 1 && c.starts_with(t) && **c != t)
            .map(|c| (*c).to_string())
            .collect()
        }),
        gh_repos: Arc::new(|| {
            Some(
                [
                    "acme/api",
                    "acme/billing",
                    "acme/design-system",
                    "acme/docs",
                    "acme/mobile",
                ]
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            )
        }),
        pick_folder: Arc::new(|| Ok(Some(PathBuf::from("~/clients/acme")))),
        read_config: Arc::new(move || {
            let text = std::fs::read_to_string(&read_from).ok()?;
            Some((PathBuf::from(SHOWN), text))
        }),
        probe: Arc::new(DemoProbe),
        home: None,
        find_checkout: Arc::new(|slug: &str| {
            (slug == "acme/billing").then(|| PathBuf::from("~/src/billing"))
        }),
    })
}

/// The demo's machine: every folder a config names exists, except ones named `gone`.
struct DemoProbe;

impl neil_core::onboard::Probe for DemoProbe {
    fn env(&self, _: &str) -> Option<String> {
        None
    }
    fn is_file(&self, _: &std::path::Path) -> bool {
        false
    }
    fn is_dir(&self, p: &std::path::Path) -> bool {
        !p.to_string_lossy().contains("gone")
    }
    fn read_dir_names(&self, _: &std::path::Path, _: usize) -> Vec<String> {
        vec![]
    }
    fn which(&self, _: &str) -> Option<std::path::PathBuf> {
        None
    }
    fn run(
        &self,
        _: &std::path::Path,
        _: &[&str],
        _: std::time::Duration,
    ) -> Option<(i32, String)> {
        None
    }
}

/// What the scripted UI test on the "Dark mode" session finds.
fn demo_findings() -> Vec<neil_narro::Finding> {
    use neil_narro::{Finding, Severity::*};
    let f = |rule: &str, severity, step, evidence: &str| Finding {
        rule: rule.into(),
        severity,
        step,
        url: "https://pr-212.preview.acme.dev/settings/theme".into(),
        evidence: evidence.into(),
    };
    vec![
        f(
            "console-error",
            Error,
            0,
            "TypeError: Cannot read properties of undefined (reading 'surface')",
        ),
        f(
            "a11y:color-contrast",
            Warning,
            0,
            "button.secondary: contrast 3.1:1 (needs 4.5:1)",
        ),
        f(
            "layout-shift",
            Warning,
            0,
            "CLS 0.18 after the theme toggle",
        ),
    ]
}

#[cfg(test)]
mod tests {
    /// The demo has a local codex and a local gemini session (`sessions.agent`).
    #[test]
    fn demo_has_codex_and_gemini_local_sessions() {
        let agents: Vec<&str> = SEEDS.iter().map(|s| seed_agent(s.key)).collect();
        for a in ["claude", "codex", "gemini"] {
            assert!(agents.contains(&a), "{a}");
        }
        for (k, ..) in LOCAL_AGENTS {
            let s = SEEDS.iter().find(|s| s.key == k).unwrap();
            assert!(seed_dir(s.key).is_some() && s.cloud.is_none());
        }
    }

    use super::*;

    /// The run rows are acme/widgets rows: they sit under Widgets, never under Billing.
    #[test]
    fn run_rows_sit_under_widgets() {
        use neil_core::project::ActivityKind as K;
        let db = neil_storage::Db::open_in_memory().unwrap();
        seed_projects(&db, 1_000).unwrap();
        let name_of = |id| {
            db.projects_all()
                .unwrap()
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.name)
        };
        let key = "acme/widgets";
        let runs: Vec<_> = db
            .activities(neil_storage::ActivityScope::All)
            .unwrap()
            .into_iter()
            .filter(|a| a.kind == K::Run && a.repo.as_deref() == Some(key))
            .collect();
        assert_eq!(runs.len(), 3);
        for r in runs {
            assert_eq!(r.project_id.and_then(name_of).as_deref(), Some("Widgets"));
        }
        let n = db
            .projects_all()
            .unwrap()
            .iter()
            .filter(|p| p.name == "Widgets")
            .count();
        assert_eq!(n, 1);
    }

    /// Every seed's literal JSON (parsed at use by `jv`) is valid, and an object.
    #[test]
    fn seed_json_literals_parse() {
        let mut n = 0;
        let mut check = |events: &[SeedEvent], pr: &Option<Pr>| {
            for (_, _, data) in events {
                assert!(data().is_object());
                n += 1;
            }
            if let Some(Pr(_, _, _, snap)) = pr {
                assert!(snap().is_object());
                n += 1;
            }
        };
        for s in SEEDS.iter().chain(WATCHED_SEEDS).chain(API_SEEDS) {
            let events = match &s.kind {
                Kind::Row { events, .. } => *events,
                Kind::Live(_) => &[],
            };
            check(events, &s.pr);
        }
        for k in [&BRIEF_SAME, &BRIEF_PAGE, &BRIEF_FLAKY] {
            if let Kind::Row { events, .. } = k {
                check(events, &None);
            }
        }
        check(DARK_EXTRA, &None);
        assert!(n > 100, "{n}");
    }

    /// The stored events of a row seed, oldest first, as the demo appends them.
    fn seed_events(s: &Seed, now: i64) -> Vec<neil_core::Event> {
        let Kind::Row { events, .. } = &s.kind else {
            panic!("{} is not a row", s.key)
        };
        (events.iter().enumerate())
            .map(|(i, (ago, kind, data))| neil_core::Event {
                id: i as i64,
                session_id: "s1".parse().unwrap(),
                ts: time::OffsetDateTime::from_unix_timestamp(now - ago).unwrap(),
                kind: (*kind).into(),
                data: data(),
            })
            .collect()
    }

    fn watched_seed(key: &str) -> &'static Seed {
        WATCHED_SEEDS.iter().find(|s| s.key == key).unwrap()
    }

    /// Without `NEIL_DEMO_WATCHED` the fleet is the seeds, in their order. With it, the
    /// watched "Rotate auth tokens" takes the place of the hosted one and the others follow.
    #[test]
    fn watched_seeds_add_to_the_fleet_and_keep_its_order() {
        let plain: Vec<&str> = (with_watched(SEEDS, false).iter()).map(|s| s.key).collect();
        let seed_keys: Vec<&str> = SEEDS.iter().map(|s| s.key).collect();
        assert_eq!(plain, seed_keys);
        assert!(matches!(with_watched(SEEDS, false)[0].kind, Kind::Live(_)));
        let all = with_watched(SEEDS, true);
        let keys: Vec<&str> = all.iter().map(|s| s.key).collect();
        assert_eq!(keys[..SEEDS.len()], seed_keys[..]);
        assert_eq!(
            keys[SEEDS.len()..],
            ["dark-cloud", "retry-queue", "changelog", "tracing"]
        );
        // Only "auth" is replaced.
        for (s, was) in all.iter().zip(SEEDS) {
            let row = |k: &Kind| matches!(k, Kind::Row { .. });
            assert_eq!(row(&s.kind) != row(&was.kind), s.key == "auth", "{}", s.key);
        }
        // No title twice in the fleet.
        let mut titles: Vec<&str> = all.iter().map(|s| s.title).collect();
        titles.sort_unstable();
        titles.dedup();
        assert_eq!(titles.len(), all.len());
    }

    /// Every watched seed is a cloud row found by a cloud source, with its events oldest
    /// first, and the head of its last push is the newest commit of its branch.
    #[test]
    fn watched_seeds_are_whole() {
        let now = 1_800_000_000;
        for s in WATCHED_SEEDS {
            let Kind::Row {
                state, age, events, ..
            } = &s.kind
            else {
                panic!("{} is hosted", s.key)
            };
            assert!(state.starts_with("cloud_"), "{}", s.key);
            assert_eq!(events[0].1, "session.discovered", "{}", s.key);
            assert!(*age >= events[0].0, "{}", s.key);
            assert!(events.windows(2).all(|w| w[0].0 > w[1].0), "{}", s.key);
            let found = (events[0].2)();
            let branch = found["branch"].as_str().unwrap();
            let (commits, files, (total, add, del)) = watched_lists(branch).expect(branch);
            assert!(commits.windows(2).all(|w| w[0].2 < w[1].2), "{branch}");
            assert!(files.len() as u64 <= total && add > 0 && del > 0);
            let evs = seed_events(s, now);
            let last_push = (evs.iter().rev())
                .find(|e| e.kind == "pr.pushed")
                .and_then(|e| e.data["head_sha"].as_str().map(str::to_string))
                .expect("a push event");
            assert!(last_push.starts_with(commits[0].0), "{branch}: {last_push}");
            // The link is the session's own, or there is none.
            match s.cloud {
                Some(id) => assert!(found["url"].as_str().unwrap().ends_with(id)),
                None => assert!(found.get("url").is_none(), "{}", s.key),
            }
            let pr = s.pr.as_ref().expect("a pull request");
            assert_eq!((pr.3)()["head_ref"], branch);
        }
    }

    /// What the stage reads from the stored events of the watched seeds (stage-spec §7.2,
    /// §7.6, §17 row 18).
    #[test]
    fn watched_seeds_carry_what_the_stage_reads() {
        use neil_ui::stage::watched::{self, Unread};
        let now = 1_800_000_000;
        // An ask with its last message: the question is a sentence of it.
        let auth = seed_events(watched_seed("auth"), now);
        let m = watched::last_message(Some(&auth)).unwrap();
        assert!(
            m.text
                .starts_with("Every active token now reads from tokens_v2.")
        );
        assert!(m.text.chars().count() <= watched::MESSAGE_CHARS);
        assert_eq!(m.read_at, now - 180_960);
        let ask = watched::away_ask(Some(&auth));
        assert_eq!(ask.title(), "Drop the legacy token table?");
        assert_eq!(ask.head(), watched::HEAD_ANSWER);
        assert_eq!(watched::recap(&auth).unwrap().at, now - 180_960);
        // An ask claude.ai reports no question for; the login cannot attach.
        let dark = seed_events(watched_seed("dark-cloud"), now);
        assert_eq!(watched::last_message(Some(&dark)), Err(Unread::NotReported));
        let ask = watched::away_ask(Some(&dark));
        assert_eq!(ask.title(), watched::QUESTION_UNKNOWN);
        assert_eq!(ask.question, Err(Unread::NotReported));
        assert!(watched::recap(&dark).is_some());
        let off = (dark.iter()).find(|e| e.kind == "session.cloud_attach_unavailable");
        assert_eq!(
            off.unwrap().data["profile"],
            watched_seed("dark-cloud").profile
        );
        // A failed session: the status detail is the reason.
        let failed = seed_events(watched_seed("retry-queue"), now);
        let f = watched::failure("cloud_failed", Some(&failed)).unwrap();
        assert_eq!(
            f.reason.unwrap().text,
            "git push rejected: non-fast-forward on claude/port-retry-queue. Fetch first."
        );
        // Found on GitHub only: no link, no status from claude.ai.
        let gh = watched_seed("changelog");
        assert_eq!(gh.cloud, None);
        let gh = seed_events(gh, now);
        assert_eq!(watched::last_message(Some(&gh)), Err(Unread::NoStatus));
        // The cloud never saw it: its seed carries GitHub's events and Neil's own, no cloud one.
        assert!(
            gh.iter().all(|e| !e.kind.starts_with("session.cloud")),
            "a cloud event on a session with no claude.ai link"
        );
        assert!(gh.iter().filter(|e| e.kind == "pr.pushed").count() >= 3);
        // A working session has a recap and no card.
        let busy = seed_events(watched_seed("tracing"), now);
        assert_eq!(watched::recap(&busy).unwrap().at, now - 620);
        assert_eq!(watched::failure("cloud_busy", Some(&busy)), None);
    }

    /// Every hub view has something to show on the seeded demo database.
    #[test]
    fn seeded_demo_fills_every_hub_view() {
        let db = neil_storage::Db::open_in_memory().unwrap();
        let now = 1_800_000_000;
        let mut ids = HashMap::new();
        for k in [
            "flaky",
            "deps",
            "auth-tests",
            "docs",
            "auth",
            "page",
            "dark",
        ] {
            let id = SessionId::new();
            db.insert_session(&SessionRow {
                id: id.clone(),
                parent_id: None,
                env_id: "default".into(),
                repo: Some("acme/api".into()),
                title: k.into(),
                status: SessionStatus::Running,
                state: "working".into(),
                light: Light::Grey,
                pid: None,
                cloud_session_id: None,
                prompt_sha: String::new(),
                created_at: now - 100,
                updated_at: now,
                archived_at: None,
                profile: "work".into(),
                location: "local".into(),
                work_dir: None,
                agent: "claude".into(),
            })
            .unwrap();
            ids.insert(k, id);
        }
        seed_hub(&db, &ids, now).unwrap();
        let cfg = Arc::new(
            neil_core::config::load_str(&format!("{CONFIG}{TSUGA_SUB}{PR_WATCH}")).unwrap(),
        );
        let runner = Arc::new(neil_runner::Runner::new(
            neil_runner::ProcessExec::new(),
            neil_runner::RunnerPolicy::with_writes(&[]).unwrap(),
            neil_runner::Redactor::default(),
        ));
        let hub = crate::hub::start_demo(
            db.clone(),
            neil_core::EventBus::new(8),
            cfg,
            Arc::new(neil_runner::Redactor::default()),
            runner,
            std::env::temp_dir().join("neil-demo-test-nonexistent"),
        );
        use neil_ui::registry::ViewId;
        use neil_ui::views::ViewData;
        let Some(ViewData::Prs(p)) = hub.load(ViewId::Prs) else {
            panic!()
        };
        assert!(!p.ext.is_empty());
        let Some(ViewData::Feed(f)) = hub.load(ViewId::Feed) else {
            panic!()
        };
        assert!(f.events.len() >= 5 && !f.subs.is_empty());
        let Some(ViewData::Ledger(l)) = hub.load(ViewId::Ledger) else {
            panic!()
        };
        assert!(!l.rows.is_empty() && !l.sessions.is_empty());
        assert!(l.charts.iter().any(|c| !c.is_empty()));
        assert!(p.charts.iter().any(|c| !c.is_empty()));
        assert!(f.charts.iter().any(|c| !c.is_empty()));
        assert!(
            f.charts
                .iter()
                .any(|c| c.key == "plugin.tsuga-metrics.log levels")
        );
        let Some(ViewData::Diary(d)) = hub.load(ViewId::Diary) else {
            panic!()
        };
        assert!(!d.topics.is_empty() && !d.learnings.is_empty());
        let Some(ViewData::Settings(_)) = hub.load(ViewId::Settings) else {
            panic!()
        };
    }

    #[test]
    fn demo_dir_is_fresh_private_and_never_reused() {
        let t = tempfile::tempdir().unwrap();
        let a = fresh_demo_dir(t.path()).unwrap();
        let b = fresh_demo_dir(t.path()).unwrap();
        assert_ne!(a, b);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let m = std::fs::metadata(&a).unwrap().permissions().mode() & 0o777;
            assert_eq!(m, 0o700);
        }
        // a pre-existing (possibly planted) dir or symlink is refused, not reused
        let planted = t.path().join("neil-demo-planted");
        std::fs::create_dir(&planted).unwrap();
        assert!(create_private_dir(&planted).is_err());
        #[cfg(unix)]
        {
            let link = t.path().join("neil-demo-link");
            std::os::unix::fs::symlink(&planted, &link).unwrap();
            assert!(create_private_dir(&link).is_err());
        }
    }

    /// The status demo: a busy root with a running and a done subagent, a true child named by
    /// the root's status and a same-branch child that is not.
    #[test]
    fn demo_has_status_root_with_subagents_true_and_inferred_children() {
        let by = |k: &str| SEEDS.iter().find(|s| s.key == k).unwrap();
        let Kind::Row { state, events, .. } = &by("status").kind else {
            panic!()
        };
        assert_eq!(*state, "cloud_busy");
        let st = events
            .iter()
            .find(|e| e.1 == "session.cloud_status")
            .map(|e| (e.2)())
            .unwrap();
        let subs = crate::wire::subagents_of(&st);
        assert_eq!(
            subs.iter().map(|a| a.running).collect::<Vec<_>>(),
            [true, false]
        );
        let kid = by("status-kid");
        let same = by("status-same");
        assert_eq!((kid.parent, same.parent), (Some("status"), Some("status")));
        // the true child is named by the root's status; the other has no status ref
        assert_eq!(st["children"], json!([kid.cloud.unwrap()]));
        let Kind::Row {
            state: ks,
            events: ke,
            ..
        } = &kid.kind
        else {
            panic!()
        };
        assert_eq!(*ks, "cloud_idle");
        assert!(ke.iter().any(|e| e.1 == "session.cloud_status"));
        let Kind::Row { events: se, .. } = &same.kind else {
            panic!()
        };
        assert!(se.iter().all(|e| e.1 != "session.cloud_status"));
    }
}
