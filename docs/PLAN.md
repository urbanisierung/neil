# Neil — Implementation Plan

Pure-Rust mission control orchestrating Claude Code cloud sessions.

> Historical build plan. It was written for a GUI window (dioxus/blitz), which was removed in TUI plan phase 5: the UI is now a terminal UI, see `docs/design/tui/` and `docs/UX.md`. GUI statements below describe the history, not the current product.
Branch: `claude/adoring-franklin-auyz4s`. Work packages (WP) run **sequentially**, one child session each.

## 0. Rules for every WP executor

1. `git pull --rebase origin claude/adoring-franklin-auyz4s` first. Read this file + the WP section only.
2. TDD: write the listed tests first, see them fail, implement, see them pass.
3. Stay inside the WP's file list. Do not refactor earlier WPs except to fix a compile break (note it in commit body).
4. Acceptance gate (all must pass before commit):
   ```
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```
   Default features only. Never require Zig, GPU, display server, network, or a real `claude` binary in tests.
5. Commit per crate (`feat(neil-core): ...`), push `git push -u origin claude/adoring-franklin-auyz4s`. No PR.
6. Dependency versions: use the pins in §2. For unpinned helpers use `cargo add` (latest). All versions live in root `[workspace.dependencies]`; crates use `foo.workspace = true`.
7. `#![forbid(unsafe_code)]` in every crate except `neil-vt` (only under `ghostty` feature).
8. Tick the WP checkbox in §9 in your last commit.

## 1. Scope of this PR

| Roadmap | Content | In this PR |
|---|---|---|
| v0.1 | workspace, config, storage, VT, backend, spawn CLI, minimal UI | full (GUI behind feature) |
| v0.2 | rules (state/flow/attention/queue), board, orchestrator, watchdog, `explain` | full |
| v0.3 | runner + write verifier, github policy, bridges, surfaces/gate, wizard/binds | full (network I/O behind traits, mocked in tests) |
| v0.4 | generic source engine, Vello VT, DirectApiBackend, packaging | **trait stubs only** (`unimplemented` returns `Err(NotSupported)`) |

Phase mapping above is this plan's interpretation of the spec roadmap; it is binding for this PR.

## 2. Verified dependency decisions (crates.io, 2026-12-01; cargo 1.97, no Zig, x11 dev libs present, no GPU/display)

| Spec dep | crates.io reality | Decision |
|---|---|---|
| dioxus-native / blitz | `dioxus-native 0.8.0-alpha.4`, `dioxus 0.8.0-alpha.4`, `blitz 0.3.0-beta.6` (pre-release, heavy, vello-gpu default) | Optional. `neil-ui` feature `gui` (default **off**) pulls `dioxus = "=0.8.0-alpha.4"` + `dioxus-native = "=0.8.0-alpha.4"`. If a stable 0.7.x of both exists and builds, WP6 may pin that instead and record it here. All UI logic lives in feature-free view-model code. |
| cascivo `--target blitz` | no `cascivo` crate; only `cascivo-html 0.4.0`, `cascivo-html-cli 0.4.0`, `cascivo-tui 0.2.0`, `cascivo-web 0.2.1` | Commit generated/hand-written stylesheet `crates/neil-ui/assets/neil.css` (blitz-safe CSS subset: flexbox, no grid-subgrid/filters/animations). WP6 tries `cargo install cascivo-html-cli` and a `--target blitz` render; if it works, add `scripts/gen-css.sh` + source `.cv`; else keep hand-written CSS with cascivo-style token names (`--cv-*`). No build-time dep either way. |
| libghostty-vt | `libghostty-vt 0.2.2` (+ `-sys 0.2.2`, MSRV 1.90, needs Zig to build) | `neil-vt` feature `ghostty` (default **off**) → `GhosttyEngine`. Default engine: `vt100 = "0.18"` (`Vt100Engine`). Both behind one `VtEngine` trait; shared conformance tests. |
| cel-interpreter | `cel-interpreter 0.10.0` (successor crate `cel 0.16.1` exists) | Use `cel-interpreter = "0.10"` as spec says. Wrap in `neil-rules::expr` so a later swap to `cel` touches one module. |
| portable-pty | `0.9.0` | Use. PTY tests spawn `/bin/sh -c ...`, `#[cfg(unix)]`. |
| rusqlite | `0.43.0` | `features = ["bundled"]` (no system sqlite). |
| tokio / async-trait | current 1.x / 0.1 | Use. |

Other workspace deps (latest via `cargo add`): `serde`(derive), `serde_json`, `toml`, `thiserror`, `anyhow` (bins/tests only), `tracing`, `tracing-subscriber`, `clap`(derive), `regex`, `sha2`, `hex`, `uuid`(v7), `time`(serde), `tempfile`(dev), `reqwest`(rustls, json; optional), `tokio-tungstenite`(rustls; optional), `axum`(optional), `keyring`(optional), `notify-rust`(optional), `proptest`(dev).

Feature summary (all default-off unless noted):

| Crate | Feature | Effect |
|---|---|---|
| neil-vt | `ghostty` | libghostty-vt engine |
| neil-bridge | `slack-net` | real reqwest/tungstenite transport (default: trait + mock only) |
| neil-bridge | `os-notify` | notify-rust |
| neil-runner | `keychain` | keyring secret source |
| neil-ui | `gui` | dioxus-native components |
| neil-desktop | `gui` → `neil-ui/gui`; `ghostty` → `neil-vt/ghostty`; `web` (default **on**) axum loopback surface; `full` = all | |

## 3. File tree (target state)

```
Cargo.toml  rust-toolchain.toml  rustfmt.toml  clippy.toml  .gitignore  README.md
.github/workflows/ci.yml
docs/PLAN.md  docs/CONFIG.md  docs/SECURITY.md
examples/neil.toml
crates/
  neil-core/src/{lib,ids,light,event,bus,error}.rs
            src/config/{mod,schema,load,validate,narrow}.rs
            src/prompt.rs            tests/{config_load,config_narrow,prompt}.rs
  neil-storage/src/{lib,db,migrate,sessions,events,prs,threads,overlay}.rs
               migrations/0001_init.sql   tests/storage.rs
  neil-vt/src/{lib,engine,vt100_engine,ghostty_engine,html,probe}.rs   tests/{conformance,html,probe}.rs
  neil-backend/src/{lib,backend,pty,cloud_cli,direct_api,fake}.rs      tests/{pty,cloud_cli}.rs
  neil-rules/src/{lib,expr,state,flow,attention,queue,explain}.rs      tests/{state,flow,attention,explain}.rs
  neil-board/src/{lib,board,group,overlay,gate}.rs                     tests/{board,gate}.rs
  neil-runner/src/{lib,shape,runner,exec,write,guard,redact,secret}.rs tests/{shape,write_cas,guard,redact}.rs
  neil-github/src/{lib,routing,review_flow,policy,gh,tracker}.rs       tests/{routing,policy,review_flow}.rs
  neil-orchestrator/src/{lib,tree,queue,watchdog,archive,orchestrator}.rs tests/{tree,queue,watchdog,e2e_fake}.rs
  neil-bridge/src/{lib,bridge,slack,notify,mock}.rs                    tests/slack.rs
  neil-ui/src/{lib,model,keymap,wizard,actions,render}.rs  src/gui/{mod,app,fleet,terminal,inspector}.rs
          assets/neil.css   tests/{model,keymap,wizard}.rs
apps/neil-desktop/src/{main,cli,wire,web,source}.rs   tests/cli.rs
```

## 4. Crate dependency graph (arrows = depends on)

```
neil-core  ← everything
neil-storage      → core
neil-vt           → core
neil-backend      → core
neil-rules        → core
neil-board        → core, rules
neil-runner       → core
neil-github       → core, runner
neil-bridge       → core
neil-orchestrator → core, storage, vt, backend, rules, bridge
neil-ui           → core, board, rules, vt, orchestrator, runner
neil-desktop      → all
```
No cycles. `neil-core` has no I/O besides reading the config file and no async runtime dep except `tokio::sync::broadcast` (tokio `sync` feature only).

## 5. Shared contracts (defined in WP1, used everywhere)

```rust
// ids.rs — newtypes over String/uuid v7, serde transparent, Display, FromStr
pub struct SessionId; pub struct EnvId; pub struct RepoSlug /* "owner/name", validated */; pub struct PrRef { pub repo: RepoSlug, pub number: u64 }

// light.rs
#[derive(Copy, Clone, Eq, PartialEq, Hash, Debug, Serialize, Deserialize)] #[serde(rename_all="lowercase")]
pub enum Light { Red, Blue, Yellow, Unknown, Pending, Green, Grey }
pub struct LightRank(/* [Light;7] worst→best */);
impl LightRank { pub fn default_rank() -> Self /* red,blue,yellow,unknown,pending,green,grey */;
                 pub fn from_config(order: &[Light]) -> Result<Self, ConfigError> /* must be a permutation */;
                 pub fn worst(&self, it: impl IntoIterator<Item = Light>) -> Light /* empty → Grey */; }

// event.rs — append-only log entry; `kind` is a dotted string ("session.spawned", "vt.stall", "pr.checks_failed", "user.answered")
pub struct Event { pub id: i64, pub session_id: SessionId, pub ts: OffsetDateTime, pub kind: String, pub data: serde_json::Value }
pub struct NewEvent { pub session_id: SessionId, pub kind: String, pub data: serde_json::Value }

// bus.rs
#[derive(Clone)] pub struct EventBus(tokio::sync::broadcast::Sender<Arc<Event>>);
impl EventBus { pub fn new(cap: usize) -> Self; pub fn publish(&self, e: Event); pub fn subscribe(&self) -> broadcast::Receiver<Arc<Event>>; }

// error.rs
pub enum ConfigError { Io, Parse{line,col,msg}, Invalid{path:String,msg:String}, WidensGuard{path:String,msg:String} }
```

Session lifecycle (`SessionStatus`): `Queued → Spawning → Running → {Exited, Failed, Terminated} → Archived`. The *rule state* (`[[state]]` name, e.g. `needs_me`) is separate and derived from the event log.

## 6. `neil.toml` schema (binding interpretation; `examples/neil.toml` must contain exactly this, and must load + validate)

```toml
[global]
data_dir = "~/.local/share/neil"       # sqlite lives here
max_concurrent_sessions = 4            # FIFO queue beyond this
claude_bin = "claude"
default_environment = "default"

[light]
rank = ["red","blue","yellow","unknown","pending","green","grey"]   # worst → best, must be permutation

[thresholds]
watchdog_secs = 900        # no VT change for this long → vt.stall
context_warn_pct = 80      # context% ≥ → vt.context_high
poll_secs = 5
auto_archive_after_secs = 3600

[overlay]                  # user_overlay defaults: pins/mutes/notes allowed
allow = ["pin","mute","note","snooze"]

[prompts]                  # layered: base < environment < repo < spawn-time
base = "You are a child session managed by Neil."
layers = ["base","environment","repo","task"]

[[environments]]
id = "default"
cloud_env_id = "env_xxx"   # passed to claude --cloud
prompt = ""

[[repos]]
slug = "acme/api"
environment = "default"
match = ["acme/api*"]      # routing globs
prompt = "Follow CONTRIBUTING.md."
policy = "keelstack"       # keelstack | bosun | none
[repos.review_flow]
steps = ["self_review","request_review","address_comments","enable_auto_merge"]
reviewers = ["octo"]
auto_merge = true          # only sets auto-merge flag

[[source]]                 # v0.4 generic source engine; parsed + validated, only kind="github_pr" active
id = "prs"; kind = "github_pr"; every_secs = 60

[[state]]                  # event-log state machine; first matching rule per event wins, top-down
name = "needs_me"; light = "red"
enter = 'event.kind == "vt.decision"'
exit  = 'event.kind == "user.answered"'
# also shipped in example: stalled(yellow), working(green), pending, done(grey), unknown

[flow.pr]
stages = ["draft","open","review","approved","merged"]
[flow.pr.stage.review]  when = 'pr.review_requested && !pr.approved'
[[flow.pr.problems]]    name = "checks_failed"; when = 'pr.checks == "failure"'; light = "red"

[[attention]]  name = "decision"; when = 'session.state == "needs_me"'; priority = 100; notify = ["slack","os"]
[[queue]]      name = "needs-me"; filter = 'session.light == "red"'; order = "oldest"

[group.by_repo]   by = "repo"; title = "{repo}"; order = 1      # placement in fleet tree

[surface.web]     enabled = false; port = 7341; fields = ["title","light","state","repo"]; verbs = []
[surface.remote]  enabled = false; fields = ["title","light"]; verbs = ["answer"]
[[web.view]]      id = "fleet"; title = "Fleet"; queue = "needs-me"

[[bind]]    key = "g"; action = "next_needs_me"
[[wizard]]  id = "spawn"; key = "ctrl+k"; steps = [{ask="repo",kind="choice",from="repos"},{ask="task",kind="text"}]; run = "spawn"

[write.pr_comment]         # CAS-verified write
shape = "gh_pr_comment"    # must name a compiled shape
verify = "gh_pr_last_comment_matches"
[write.enable_auto_merge]  shape = "gh_pr_auto_merge"; verify = "gh_pr_auto_merge_enabled"

[bridges.slack]  enabled = false; mode = "webhook"   # webhook | socket; secrets come from keychain/stdin, never from this file
channel = "#neil"
```

Validation rules (`validate.rs`): unknown keys rejected (`deny_unknown_fields`); ids unique; references resolve (repo→environment, wizard `from`, queue in web.view, write→shape name from a list supplied by caller); every CEL string compiles (compile hook injected as `&dyn Fn(&str)->Result<(),String>` so core does not depend on cel); `[light].rank` permutation; any key named like `token|secret|password|api_key` anywhere in the file → `Invalid` (secrets never in config); `surface.web` has no bind-address key at all.

Narrowing (`narrow.rs`): compiled-in `GuardCeiling { verbs: &[..], shapes: &[..], fields: &[..] }`. Config sets must be **subsets** → else `ConfigError::WidensGuard`. Layered files (`/etc/neil/neil.toml` < `~/.config/neil/neil.toml` < `./neil.toml` < `--config`) merge with **intersection** for allowlists (verbs, fields, write shapes, overlay.allow) and min for numeric limits (`max_concurrent_sessions`); other scalars last-wins.

## 7. Hard invariants → where enforced → test

| Invariant | Enforced in | Test |
|---|---|---|
| Config can only narrow guards | `neil-core::config::narrow` | `config_narrow.rs`: superset → `WidensGuard`; layer merge intersects |
| No writes outside compiled shapes | `neil-runner::shape` (closed enum, no string exec) | `shape.rs`: proptest arbitrary argv never accepted unless equals a shape rendering |
| Fresh PTY guard (session_id+pid+state) | `neil-runner::guard` | `guard.rs`: stale pid / changed state / other session → `GuardError::Stale` |
| Never `--force`, `--delete-branch`, direct merge, tags, release | `shape` has no such variants + `runner::deny_scan` rejects forbidden tokens in any rendered argv/arg value | `shape.rs`, `policy.rs` |
| Fail closed | every guard/gate/verify error → deny; `Gate::default()` denies all | `gate.rs`, `write_cas.rs` |
| `checking` state never auto-retried | `neil-runner::write` state machine | `write_cas.rs` |
| Secrets only stdin/keychain; never logged/stored/serialized | `secret::Secret` (no `Debug`/`Display`/`Serialize`/`Clone`; zeroize on drop), `redact::Redactor` applied to all event data + logs | `redact.rs`; compile-fail doc test for `Serialize` |
| Answers are judged on the live screen, once; "once" is per prompt (hash of the prompt's own rows, `DecisionPrompt::fp`), so a ticking status line below it does not make it new | `Orchestrator::answer` (one lock: pump, generation, probe, fingerprint, not-yet-answered) | `e2e_lifecycle.rs` |
| `y` / `n` only into a yes / no prompt (never a menu or a free-text question), from any surface; Enter into any pending prompt | `Orchestrator::answer` | `e2e_lifecycle.rs` |
| Any answer (`y` / `n` / `Enter` / digit) only into a *pending* prompt: prompt-shaped, last content on screen (only blank / border / known hint / status lines below), cursor at it; a menu needs the `❯` cursor, ≥ 2 options and a question directly above (no rule between); a y/n or free-text row is not the wrapped tail of a longer line and not behind a line number + quote mark | `neil_vt::decision::locate` (the one parser) → `neil_vt::probe` → `Orchestrator::answer` / `issue_guard` | `neil-vt/tests/probe.rs`, `anchoring_prop.rs` (proptest), `e2e_lifecycle.rs` |
| Numbered answers: one ASCII digit, anchored menu (below it only borders, exact known footer lines, the context line; hidden cursor only at / below the question; label continuation only with the engine wrap flag on a full row or inside one closed box), local only | `runner::MenuDigit`, `neil_vt::decision::Decision::has_option`, `Orchestrator::answer` | `e2e_lifecycle.rs`, `neil-vt/tests/decision.rs`, `real_screens.rs`, `neil-orchestrator/tests/iter5.rs` |
| Overlay edits: local only, `overlay.allow`, note redacted, no PTY | `Orchestrator::set_overlay` | `e2e_lifecycle.rs` |
| Unarchive: archive gate, archived rows only, restores an ended status, no PTY, never auto-re-archived | `Orchestrator::unarchive_by`, `Db::unarchive` | `e2e_lifecycle.rs`, `storage.rs` |
| Scrollback is a frozen copy; probes / guards / answers see only the live screen | `VtEngine::scrollback_view`, `Orchestrator::vt_html_at` | `neil-vt/tests/scrollback.rs`, `e2e_lifecycle.rs` |
| Question in a notification: redacted then cut (140), local bridges only; trace logs bridge + rule only | `Orchestrator::notify` / `pending_question`, `CommBridge::local` | `e2e_lifecycle.rs`, `slack.rs` |
| Browser only ever gets a GitHub pull URL or a claude.ai URL from `neil_core::claude_ai` | `neil_ui::PrLink` / `neil_ui::ClaudeLink` (private fields, validating constructors only), `BrowserLink::checked_url` re-checked in `wire::open_in_browser` (refuses otherwise; argv only, fixed program) | `neil-ui/tests/iter3.rs`, `iter7_profiles.rs`, `neil-core` `claude_ai` unit tests |
| Workflows fail closed: untrusted repo file / validation error ⇒ no step runs; no implicit shell; write steps never retried; secrets never stored | `neil_workflow::{discover, validate, engine}`, `kinds::Run`, `proc` | `neil-workflow/tests/engine.rs`, `discover_sched.rs`, `neil-desktop/tests/wf_cli.rs` |
| Scheduled runs use the schedule's explicit, configured profile (no default fallback), the same trust / validation / guards as manual runs, and run each slot at most once across processes | `neil_workflow::{schedule::Spec::compile, sched::Scheduler::tick_schedules}`, `neil-desktop::workflows::{engines, check_profiles}` | `neil-workflow/tests/schedule.rs` |
| Local web binds 127.0.0.1 only | `neil-desktop::web::LoopbackAddr` (only ctor: `LoopbackAddr::new(port)`) | `cli.rs` / unit test |
| Local sessions: working dir canonicalized inside the profile's `work_dirs` (no `..` / symlink escape); never `--dangerously-skip-permissions`; `permission_mode` only stricter in later layers; env = allowlist + profile `local_env` (never login-bearing); stop kills the process tree | `neil_core::local::resolve_local_dir`, `neil_backend::LocalClaudeBackend` (`LOCAL_FORBIDDEN_ARGS`), `config::narrow`, `PtyHost::terminate` | `neil-core/tests/local.rs`, `neil-backend/tests/local_claude.rs`, `neil-orchestrator/tests/local.rs` |
| Registered CLI tools run only within allow/deny argv patterns, without a shell, with secrets resolved only into the child env | `neil-tools`, `neil-desktop::tools` | `neil-tools/tests/{pattern,run,mcp,claude}.rs`, `tools_cli.rs` |
| anu: keys only in the keychain (never `anu.toml`/sqlite/backups/argv); nothing is posted without a confirmed preview (code = hash of the redacted body) or an explicit per-workflow opt-in; the session MCP proxy is opt-in, keychain-only, read-only unless `mcp_write`, and fails closed on unknown methods/tools; API host pinned (loopback only for tests), no redirects | `neil-anu::{draft::Confirmed, mcp::Proxy, client::Base}`, `neil-desktop::anu` | `neil-anu/tests/anu.rs`, `anu_cli.rs` |

---

## 8. Work packages

### WP1 — Scaffold, CI, `neil-core`, `neil-storage` · model: **sonnet**

**Files:** root `Cargo.toml` (workspace, resolver 3, `[workspace.package]` edition 2024, license MIT OR Apache-2.0, `[workspace.dependencies]`, `[workspace.lints.clippy] all="warn"`), `rust-toolchain.toml` (stable, components rustfmt+clippy), `rustfmt.toml`, `.gitignore`, `.github/workflows/ci.yml`, `examples/neil.toml`, **empty-but-compiling `lib.rs` + `Cargo.toml` for all 11 crates and `apps/neil-desktop` (`fn main(){}`)** so later WPs only fill in, `crates/neil-core/**`, `crates/neil-storage/**`.

**CI (`ci.yml`):** on push + pull_request; ubuntu-latest; `actions/checkout@v4`, `dtolnay/rust-toolchain@stable` (rustfmt, clippy), `Swatinem/rust-cache@v2`; steps = the three acceptance commands in §0.4. Second job `features` (`continue-on-error: true`): install Zig via `mlugg/setup-zig@v2` + `apt-get install -y libwayland-dev libxkbcommon-dev libx11-dev libgtk-3-dev`, then `cargo check -p neil-desktop --features full`.

**neil-core public API** (plus §5):
```rust
// config/schema.rs — serde structs mirroring §6, all #[serde(deny_unknown_fields)]
pub struct Config { pub global: Global, pub light: LightCfg, pub thresholds: Thresholds, pub overlay: OverlayCfg,
  pub prompts: Prompts, pub environments: Vec<Environment>, pub repos: Vec<Repo>, pub source: Vec<Source>,
  pub state: Vec<StateRule>, pub flow: BTreeMap<String, Flow>, pub attention: Vec<Attention>, pub queue: Vec<Queue>,
  pub group: BTreeMap<String, Group>, pub surface: Surfaces, pub web: WebCfg, pub bind: Vec<Bind>,
  pub wizard: Vec<Wizard>, pub write: BTreeMap<String, WriteCfg>, pub bridges: Bridges }
// config/load.rs
pub fn load_str(toml: &str) -> Result<Config, ConfigError>;
pub fn load_layered(paths: &[PathBuf]) -> Result<Config, ConfigError>;      // missing files skipped, ≥1 required
pub fn default_paths(explicit: Option<&Path>) -> Vec<PathBuf>;
// config/validate.rs
pub struct ValidateCtx<'a> { pub ceiling: &'a GuardCeiling, pub compile_expr: &'a dyn Fn(&str) -> Result<(), String> }
pub fn validate(cfg: &Config, ctx: &ValidateCtx) -> Result<(), Vec<ConfigError>>;   // collects all errors
// config/narrow.rs
pub struct GuardCeiling { pub verbs: &'static [&'static str], pub shapes: &'static [&'static str], pub fields: &'static [&'static str], pub overlay: &'static [&'static str] }
pub fn merge_narrowing(base: Config, over: Config) -> Config;
// prompt.rs — layered prompt compiler
pub struct PromptInput<'a> { pub cfg: &'a Config, pub env: &'a EnvId, pub repo: Option<&'a RepoSlug>, pub task: &'a str, pub parent: Option<&'a SessionId> }
pub fn compile_prompt(i: &PromptInput) -> Result<CompiledPrompt, ConfigError>;
pub struct CompiledPrompt { pub text: String, pub layers: Vec<(String /*layer*/, String /*sha256 hex*/)> }
```
Prompt compile: concat layers in `[prompts].layers` order, each as `## <layer>\n<text>\n`, skip empty, deterministic; task text is inserted verbatim last and can never override earlier layers' ordering.

**neil-storage:** `rusqlite` bundled; `Db::open(path)` sets `journal_mode=WAL`, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5000`; `Db::open_in_memory()` for tests. Sync API behind `Arc<Mutex<Connection>>`; callers use `spawn_blocking`.
```sql
-- 0001_init.sql (schema_version tracked via PRAGMA user_version)
sessions(id TEXT PK, parent_id TEXT NULL REFERENCES sessions(id), env_id TEXT NOT NULL, repo TEXT NULL, title TEXT NOT NULL,
  status TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'unknown', light TEXT NOT NULL DEFAULT 'unknown', pid INTEGER NULL,
  cloud_session_id TEXT NULL, prompt_sha TEXT NOT NULL, created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, archived_at INTEGER NULL);
session_events(id INTEGER PK AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id), ts INTEGER NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL);  -- + index(session_id,id)
pr_trackers(id INTEGER PK, session_id TEXT NOT NULL REFERENCES sessions(id), repo TEXT NOT NULL, number INTEGER NOT NULL, stage TEXT NOT NULL,
  problems TEXT NOT NULL DEFAULT '[]', snapshot TEXT NOT NULL DEFAULT '{}', updated_at INTEGER NOT NULL, UNIQUE(repo,number));
comm_threads(id INTEGER PK, session_id TEXT NOT NULL REFERENCES sessions(id), bridge TEXT NOT NULL, external_id TEXT NOT NULL, unread INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL, UNIQUE(bridge,external_id));
user_overlay(session_id TEXT PK REFERENCES sessions(id), pinned INTEGER NOT NULL DEFAULT 0, muted INTEGER NOT NULL DEFAULT 0, note TEXT NULL, snooze_until INTEGER NULL);
```
```rust
pub struct Db; pub enum StorageError { Sqlite(..), Migration{from:u32,to:u32,msg:String}, NotFound, Conflict }
pub fn migrate(conn: &mut Connection) -> Result<u32, StorageError>;   // idempotent, transactional, refuses newer user_version
impl Db {  // sessions.rs / events.rs / prs.rs / threads.rs / overlay.rs
  pub fn insert_session(&self, s: &SessionRow) -> Result<()>;  pub fn get_session(&self, id:&SessionId) -> Result<SessionRow>;
  pub fn list_sessions(&self, f: SessionFilter /* include_archived, parent */) -> Result<Vec<SessionRow>>;
  pub fn update_status(&self, id:&SessionId, expect: SessionStatus, new: SessionStatus) -> Result<()>;  // CAS → Conflict
  pub fn set_rule_state(&self, id:&SessionId, state:&str, light: Light) -> Result<()>;
  pub fn set_pid(&self, id:&SessionId, pid: Option<u32>) -> Result<()>;  pub fn archive(&self, id:&SessionId, now:i64) -> Result<()>;
  pub fn append_event(&self, e:&NewEvent, now:i64) -> Result<Event>;   pub fn events_since(&self, id:&SessionId, after:i64) -> Result<Vec<Event>>;
  pub fn upsert_pr(&self, p:&PrTrackerRow) -> Result<()>;  pub fn prs_for(&self, id:&SessionId) -> Result<Vec<PrTrackerRow>>;
  pub fn upsert_thread(..); pub fn mark_read(..); pub fn unread_count(&self, id:&SessionId) -> Result<u32>;
  pub fn get_overlay(..) -> Result<OverlayRow>; pub fn set_overlay(&self, o:&OverlayRow) -> Result<()>; }
```
**Tests:** `config_load` (example loads; unknown key rejected; secret-like key rejected; dangling refs; rank non-permutation; bad CEL via stub compile hook; multi-error collection), `config_narrow` (§7), `prompt` (layer order, empty skipped, deterministic sha, unknown env error), `light` unit (worst with custom rank; empty→Grey), `bus` (2 subscribers), `storage` (WAL pragma is `wal` on file db; migrate idempotent; newer version refused; CRUD each table; status CAS conflict; FK enforced; events ordered; parent/child listing).

**Accept:** §0.4 + `cargo test -p neil-core -p neil-storage`.

### WP2 — `neil-vt`, `neil-backend` · model: **sonnet**

**neil-vt:**
```rust
pub struct Size { pub rows: u16, pub cols: u16 }
pub struct Cell { pub ch: String, pub fg: Color, pub bg: Color, pub bold: bool, pub italic: bool, pub underline: bool, pub inverse: bool }
pub enum Color { Default, Idx(u8), Rgb(u8,u8,u8) }
pub trait VtEngine: Send {
  fn feed(&mut self, bytes: &[u8]);  fn resize(&mut self, size: Size);  fn size(&self) -> Size;
  fn cursor(&self) -> (u16,u16);     fn cell(&self, row:u16, col:u16) -> Option<Cell>;
  fn row_text(&self, row:u16) -> String;  fn screen_text(&self) -> String;  /* rows joined by \n, trailing blanks trimmed */
  fn title(&self) -> Option<String>;  fn generation(&self) -> u64;  /* ++ on any feed that changes screen */ }
pub fn new_engine(size: Size) -> Box<dyn VtEngine>;          // ghostty if feature on, else vt100
// html.rs — snapshot renderer consumed by blitz
pub struct HtmlOpts { pub class_prefix: &'static str /* "vt" */, pub show_cursor: bool }
pub fn render_html(vt: &dyn VtEngine, o: &HtmlOpts) -> String;   // <pre class="vt"><div class="vt-row"><span class="vt-fg-1 vt-b">..</span></div>..</pre>; runs coalesced; text HTML-escaped; rgb via style attr
// probe.rs — pure heuristics over screen text, used by watchdog
pub struct Probe { pub decision: Option<DecisionPrompt>, pub context_pct: Option<u8>, pub fingerprint: [u8;32] /* sha256(screen_text) */ }
pub struct DecisionPrompt { pub kind: DecisionKind /* YesNo | Numbered(u8) | FreeText */, pub line: String }
pub fn probe(vt: &dyn VtEngine, patterns: &ProbePatterns) -> Probe;
pub struct ProbePatterns { pub decision: Vec<Regex>, pub context: Regex }  impl Default /* "(y/n)", "❯ 1. Yes", "Do you want to", r"(\d{1,3})% context" etc. */
```
`ghostty_engine.rs` is `#[cfg(feature="ghostty")]`; implement against `libghostty-vt 0.2.2` docs.rs API; if the executor cannot build it locally (no Zig) it must still be written from docs, compile-gated, and covered by the CI `features` job (allowed-to-fail).
**Tests:** `conformance` (generic fn run on `new_engine`: plain text, CRLF, CUP `\x1b[5;10H`, SGR 31/1/38;2, erase `\x1b[2J`, resize keeps content, wide char, generation increments only on change), `html` (escaping `<&>`, run coalescing, cursor span, golden string), `probe` (y/n detected, numbered menu, context 87%, no false positive on plain log, fingerprint stable).

**neil-backend:**
```rust
pub struct SpawnSpec { pub session_id: SessionId, pub env: EnvId, pub cloud_env_id: String, pub prompt: String, pub cwd: Option<PathBuf>, pub size: Size /* re-export rows/cols as own type; no neil-vt dep */ , pub claude_bin: String }
pub struct SpawnedSession { pub pid: u32, pub output: mpsc::Receiver<Bytes>, pub exit: oneshot::Receiver<ExitStatus> }
pub enum BackendError { Spawn(String), NotFound(SessionId), Io(String), NotSupported(&'static str), Closed }
#[async_trait] pub trait SessionBackend: Send + Sync {
  async fn spawn(&self, spec: SpawnSpec) -> Result<SpawnedSession, BackendError>;
  async fn send_input(&self, id: &SessionId, bytes: &[u8]) -> Result<(), BackendError>;
  async fn resize(&self, id: &SessionId, rows: u16, cols: u16) -> Result<(), BackendError>;
  async fn terminate(&self, id: &SessionId) -> Result<(), BackendError>;
  fn pid(&self, id: &SessionId) -> Option<u32>; }
pub struct PtyHost;            // pty.rs: portable-pty wrapper; reader thread → mpsc; writer behind Mutex; kill = SIGHUP then SIGKILL after 2s
pub struct CloudCliBackend;    // cloud_cli.rs
impl CloudCliBackend { pub fn new() -> Self; pub fn command_for(spec: &SpawnSpec) -> CommandLine /* program + argv + env; pure, testable */ }
pub struct DirectApiBackend;   // v0.4 stub: every method → NotSupported("direct api backend: v0.4")
pub struct FakeBackend;        // fake.rs (pub, not cfg(test)): scripted output, records inputs; used by WP5/WP6 tests
```
`command_for`: `[claude_bin, "--cloud"]` plus `--settings '{"remote":{"defaultEnvironmentId":"<cloud_env_id>"}}'` (merged into the tooling's one `--settings` object), env `NEIL_SESSION_ID`; prompt is **written to PTY stdin after spawn**, never placed in argv/env. Exact CLI flag for env id is unverified: keep it in one const block with a `// VERIFY against claude --help` note and expose `[global].claude_args` passthrough? **No** — passthrough would widen guards; instead constant only.
**Tests:** `pty` (unix: spawn `sh -c 'printf hi; read x; printf "got:%s" "$x"'`, assert output, send_input, exit code; resize ok; terminate kills `sleep 100` and exit resolves; unknown id → NotFound), `cloud_cli` (command_for golden; prompt absent from argv/env; spawn with `claude_bin` pointing at a temp shell script echoing its env id), fake backend unit, DirectApi → NotSupported.

**Accept:** §0.4 + `cargo test -p neil-vt -p neil-backend`.

### WP3 — `neil-rules`, `neil-board` · model: **sonnet**

**neil-rules:**
```rust
// expr.rs — only place importing cel_interpreter
pub struct Expr { src: String, prog: cel_interpreter::Program }
impl Expr { pub fn compile(src:&str) -> Result<Self, RuleError>; pub fn eval_bool(&self, vars:&Vars) -> Result<bool, RuleError>; pub fn src(&self)->&str; }
pub struct Vars(BTreeMap<String, serde_json::Value>);          // json → cel Value conversion here
pub fn compile_check(src:&str) -> Result<(), String>;          // plugs into core ValidateCtx.compile_expr
// state.rs
pub struct StateMachine { /* compiled [[state]] in file order */ }
impl StateMachine { pub fn compile(cfg:&Config) -> Result<Self, RuleError>;
  pub fn step(&self, cur:&str, ev:&Event, session:&SessionFacts) -> Result<Transition, RuleError>;
  pub fn replay(&self, events:&[Event], session:&SessionFacts) -> Result<(String, Light, Vec<Transition>), RuleError>;
  pub fn light_of(&self, state:&str) -> Light /* undefined → Unknown */ }
pub struct Transition { pub from:String, pub to:String, pub event_id:i64, pub rule:String, pub expr:String }
pub struct SessionFacts { pub id:SessionId, pub repo:Option<String>, pub status:String, pub state:String, pub light:Light, pub age_secs:u64, pub unread:u32, pub context_pct:Option<u8> }
// flow.rs
pub struct FlowEngine; impl FlowEngine { pub fn compile(cfg:&Config)->Result<Self,RuleError>;
  pub fn evaluate(&self, flow:&str, subject:&serde_json::Value /* bound as `pr` */) -> Result<FlowResult, RuleError> }
pub struct FlowResult { pub stage:String, pub problems:Vec<Problem>, pub light:Light }  pub struct Problem { pub name:String, pub light:Light }
// attention.rs / queue.rs
pub struct AttentionHit { pub name:String, pub priority:i64, pub notify:Vec<String> }
pub fn attention(&self, s:&SessionFacts) -> Result<Vec<AttentionHit>, RuleError>;       // on Rules
pub fn queue(&self, name:&str, all:&[SessionFacts]) -> Result<Vec<SessionId>, RuleError>; // filter + order (oldest|newest|priority)
pub struct Rules { pub states: StateMachine, pub flows: FlowEngine, /* attention, queues */ }  impl Rules { pub fn compile(cfg:&Config)->Result<Self,RuleError> }
// explain.rs — `neil explain <session>`
pub struct Explanation { pub state:String, pub light:Light, pub trace:Vec<Transition>, pub attention:Vec<AttentionHit>, pub queues:Vec<String>, pub considered: Vec<RuleEval /* rule, expr, result|error */> }
pub fn explain(rules:&Rules, events:&[Event], s:&SessionFacts) -> Explanation;   impl Display for Explanation
```
Semantics: initial state `unknown`. Per event: first check current state's `exit` (→ falls to `unknown` then continues), then first `[[state]]` whose `enter` is true wins. Expression runtime error ⇒ rule treated as **false**, recorded in explain, state → `unknown` light `Unknown` only if *all* rules errored (fail closed to "?"). Flow stage = last stage in `stages` order whose `when` is true (stage without `when` only as first/default). Flow light = worst of problem lights via `LightRank`, else Green.
**Tests:** `state` (needs_me enter/exit; ordering precedence; replay == fold of step; erroring expr → false + explained; undefined var → error not panic), `flow` (stage pick; problems; worst light), `attention` (priority sort; queue filter+order), `explain` (golden Display), proptest: replay never panics on arbitrary event kinds.

**neil-board** (pure, no I/O, no async):
```rust
pub struct BoardInput<'a> { pub cfg:&'a Config, pub rank:&'a LightRank, pub sessions:&'a [SessionView], pub now:i64, pub filter: BoardFilter /* unread_only, show_archived */ }
pub struct SessionView { pub facts: SessionFacts, pub parent: Option<SessionId>, pub title:String, pub overlay: Overlay, pub prs: Vec<PrView>, pub archived: bool, pub attention: Vec<AttentionHit> }
pub struct Board { pub groups: Vec<GroupNode>, pub needs_me: Vec<SessionId> /* attention priority desc, then age */ }
pub struct GroupNode { pub key:String, pub title:String, pub light:Light, pub roots: Vec<TreeNode> }
pub struct TreeNode { pub id:SessionId, pub title:String, pub own_light:Light, pub light:Light /* worst(own, children) */, pub state:String, pub unread:u32, pub pinned:bool, pub children:Vec<TreeNode> }
pub fn build(i:&BoardInput) -> Board;                          // deterministic; children follow parent's group; orphans → root
impl Board { pub fn next_needs_me(&self, after:Option<&SessionId>) -> Option<&SessionId>; pub fn find(&self,id:&SessionId)->Option<&TreeNode> }
// overlay.rs: muted ⇒ node excluded from rollup + needs_me; snooze_until>now ⇒ same; pinned sorts first; only kinds in [overlay].allow apply
// gate.rs
pub enum Surface { Local, Web, Remote }      pub enum Verb { View, Answer, SendLine, Compact, Archive, Spawn, Terminate }
pub struct Gate { /* per surface: allowed fields, verbs */ }
impl Gate { pub fn from_config(cfg:&Config, ceiling:&GuardCeiling) -> Result<Self, ConfigError>;
  pub fn allow(&self, s:Surface, v:Verb) -> bool;                    // Local: all; Web/Remote: only listed; disabled surface: nothing
  pub fn redact(&self, s:Surface, board:&Board) -> serde_json::Value /* only allowlisted fields emitted; everything else absent, not null */ }
impl Default for Gate /* denies everything on Web/Remote */
```
**Tests:** `board` (grouping by repo; rollup worst-light 3 levels with custom rank; muted child excluded; snooze expiry; unread filter; archived hidden unless flag; pinned first; determinism under input shuffle — proptest), `gate` (disabled surface denies all; field not listed never appears in JSON incl. nested children; verb not in ceiling → `WidensGuard`; default denies).

**Accept:** §0.4 + `cargo test -p neil-rules -p neil-board`. Also wire `neil_rules::compile_check` nowhere yet (WP6 does).

### WP4 — `neil-runner`, `neil-github` · model: **opus** (security-critical; sonnet acceptable only with the full test list green)

**neil-runner:**
```rust
// shape.rs — the ONLY commands Neil may execute besides the session PTY itself
pub enum Shape {
  GhPrView { repo: RepoSlug, number: u64 },                    // gh pr view N -R o/r --json <FIXED_FIELDS>
  GhPrChecks { repo: RepoSlug, number: u64 },                  // gh pr checks N -R o/r --json name,state,bucket
  GhPrList { repo: RepoSlug, head: BranchName },               // gh pr list -R o/r --head B --json number,url,state
  GhPrComment { repo: RepoSlug, number: u64, body: Body },     // gh pr comment N -R o/r --body-file -   (body via stdin)
  GhPrReviewRequest { repo: RepoSlug, number: u64, reviewers: Vec<Login> }, // gh pr edit N -R o/r --add-reviewer a,b
  GhPrReady { repo: RepoSlug, number: u64 },                   // gh pr ready N -R o/r
  GhPrAutoMerge { repo: RepoSlug, number: u64 },               // gh pr merge N -R o/r --auto --squash
  GhPrLastComment { repo: RepoSlug, number: u64 },             // gh pr view N -R o/r --json comments
  GitRevParse { dir: SafeDir }, GitStatus { dir: SafeDir },    // read-only
}
impl Shape { pub const NAMES: &'static [&'static str]; pub fn name(&self)->&'static str; pub fn is_write(&self)->bool;
             pub fn render(&self) -> Rendered /* program, argv: Vec<String>, stdin: Option<Vec<u8>> */ }
// validated newtypes: BranchName (^[A-Za-z0-9._/-]{1,200}$, no leading '-', no ".."), Login (^[A-Za-z0-9-]{1,39}$), Body (≤64KiB, no NUL), SafeDir (canonical, under an allowed root)
pub fn deny_scan(r:&Rendered) -> Result<(), RunnerError>;  // defence in depth: argv containing --force, -f, --force-with-lease, --delete-branch, -d, --admin, "release", "tag", "push", or `merge` without `--auto` ⇒ Denied
// runner.rs
#[async_trait] pub trait Exec: Send + Sync { async fn run(&self, r:&Rendered, timeout:Duration) -> Result<Output, RunnerError>; }
pub struct ProcessExec;  /* tokio::process, env_clear + allowlist (PATH,HOME,GH_*) , no shell */   pub struct MockExec; /* scripted, records calls */
pub struct Runner<E: Exec> { .. }
impl<E:Exec> Runner<E> { pub fn new(exec:E, policy:RunnerPolicy /* enabled shape names ⊆ Shape::NAMES; default = read-only shapes */, redactor:Redactor)->Self;
  pub async fn run(&self, s:Shape) -> Result<Output, RunnerError>; }   // order: policy → deny_scan → exec → redact output
pub enum RunnerError { Denied{shape:&'static str, why:String}, Timeout, Exit{code:i32, stderr:String /*redacted*/}, Io(String), Guard(GuardError) }
// write.rs — CAS verifier for [write.*]
pub enum WriteState { Idle, Writing, Checking, Verified, Failed{reason:String}, Unknown }
pub struct WriteOp { pub name:String, pub shape:Shape, pub verify:Verify, pub expect: Precondition /* e.g. head sha / comment count / auto-merge off */ }
pub enum Verify { GhPrLastCommentMatches{sha256:String}, GhPrAutoMergeEnabled }
impl<E:Exec> Runner<E> { pub async fn write(&self, op:WriteOp, journal:&dyn WriteJournal) -> WriteOutcome; }
pub trait WriteJournal: Send+Sync { fn record(&self, op:&str, key:&str, st:&WriteState); fn last(&self, op:&str, key:&str)->Option<WriteState>; }
// guard.rs — PTY guard for anything typed into a session
pub struct PtyGuard { pub session_id:SessionId, pub pid:u32, pub state:String, pub generation:u64, pub issued_at:Instant }
pub trait GuardSource { fn current(&self, id:&SessionId) -> Option<(u32 /*pid*/, String /*state*/, u64 /*vt gen*/)>; }
pub fn check_guard(g:&PtyGuard, src:&dyn GuardSource, max_age:Duration) -> Result<(), GuardError>;   // any mismatch/None/too old ⇒ Stale
pub fn sanitize_line(s:&str) -> Result<Vec<u8>, GuardError>;  // rejects control chars (incl. ESC, \x03, \x04), ≤4KiB, appends single \r
pub enum Answer { Yes, No, Enter }  impl Answer { pub fn bytes(&self)->&'static [u8] }
// redact.rs / secret.rs
pub struct Redactor; impl Redactor { pub fn new(extra:&[&Secret])->Self; pub fn redact(&self,s:&str)->String; pub fn redact_json(&self,v:&mut serde_json::Value); }
  // patterns: ghp_/gho_/github_pat_, xox[baprs]-, sk-ant-, sk-, AKIA…, `Bearer <tok>`, hooks.slack.com/services/…, PEM blocks, key=value where key ~ token|secret|password; + exact registered secrets
pub struct Secret(/* zeroizing */); impl Secret { pub fn from_stdin_line()->io::Result<Self>; #[cfg(feature="keychain")] pub fn from_keychain(service:&str,user:&str)->Result<Self,..>; pub fn expose(&self)->&str; }
```
Write state machine: precondition read (CAS compare; mismatch ⇒ `Failed`, nothing executed) → journal `Writing` → exec → journal `Checking` → verify read → `Verified` | `Failed`. If the process dies or verify read errors while `Checking`, state stays `Checking`/`Unknown`; `write()` called again with journal state `Checking` **must not execute the write shape** — it only re-runs the verify read; if still inconclusive returns `WriteOutcome::NeedsHuman`. `Writing` found in journal on entry is treated the same as `Checking`.
**Tests:** `shape` (golden argv for every variant; `NAMES` covers all variants; newtype rejection: `--force` as branch, `;rm`, leading dash, `..`; proptest: random strings into newtypes never yield argv tripping deny_scan *and* passing; deny_scan catches each forbidden token; no variant renders bare `merge` w/o `--auto`), `write_cas` (happy path; precondition mismatch → no exec recorded; verify fail → Failed; journal Checking → zero write execs, verify only; inconclusive → NeedsHuman; body goes to stdin not argv), `guard` (each mismatch → Stale; expiry; sanitize rejects ESC/ctrl-c; Answer bytes), `redact` (each pattern; json deep; registered secret; `Secret` has no Debug — `static_assertions::assert_not_impl_any!(Secret: Debug, Display, Clone, Serialize)`), runner policy (write shape denied by default policy; output redacted; env cleared).

**neil-github:**
```rust
// routing.rs
pub fn route_repo<'a>(cfg:&'a Config, slug_or_path:&str) -> Option<&'a Repo>;      // first [[repos]] whose slug/match glob hits; deterministic
// policy.rs — keelstack / bosun
pub enum PolicyKind { Keelstack, Bosun, None }
pub enum GhAction { Comment, RequestReview, MarkReady, EnableAutoMerge, DirectMerge, ForcePush, DeleteBranch, CreateTag, CreateRelease }
pub fn permits(kind:PolicyKind, a:GhAction) -> bool;   // DirectMerge/ForcePush/DeleteBranch/CreateTag/CreateRelease ⇒ false for ALL kinds; None ⇒ read-only (all false); Keelstack: Comment,RequestReview,MarkReady,EnableAutoMerge; Bosun: Comment,RequestReview,EnableAutoMerge only if repo.review_flow.auto_merge
pub fn shape_for(a:GhAction, pr:&PrRef, args:ActionArgs) -> Result<Shape, PolicyError>;  // forbidden actions have no mapping → Err
// gh.rs
pub struct PrSnapshot { pub number:u64, pub url:String, pub state:String, pub is_draft:bool, pub review_decision:Option<String>, pub review_requested:bool, pub approved:bool, pub checks:String /* success|failure|pending|none */, pub auto_merge:bool, pub mergeable:Option<String>, pub head_sha:String, pub comments:u32 }
pub fn parse_pr_view(json:&str)->Result<PrSnapshot,GhError>;  pub fn parse_checks(json:&str)->Result<String,GhError>;
pub struct GhClient<E:Exec> { runner: Arc<Runner<E>> }  impl { pub async fn snapshot(&self, pr:&PrRef)->Result<PrSnapshot,GhError>; pub async fn find_pr(&self, repo:&RepoSlug, head:&BranchName)->Result<Option<u64>,GhError> }
// review_flow.rs
pub enum ReviewStep { SelfReview, RequestReview, AddressComments, EnableAutoMerge }
pub fn next_step(flow:&ReviewFlow, snap:&PrSnapshot, done:&[ReviewStep]) -> Option<ReviewStep>;
pub async fn advance<E:Exec>(c:&GhClient<E>, repo:&Repo, pr:&PrRef, journal:&dyn WriteJournal) -> Result<Advance, GhError>;  // uses Runner::write for auto-merge; SelfReview/AddressComments emit an event for the session, no gh write
// tracker.rs
pub fn to_tracker_event(prev:Option<&PrSnapshot>, cur:&PrSnapshot) -> Vec<(String /*kind e.g. "pr.checks_failed"*/, serde_json::Value)>;
```
**Tests:** `routing` (glob precedence, no match), `policy` (table test: forbidden five false for all kinds; `shape_for` errs on them; Bosun auto-merge flag gating), `review_flow` (next_step sequence; with MockExec: advance enables auto-merge via `--auto` exactly once, verified; never emits a shape named merge without auto), gh parse golden fixtures (`tests/fixtures/*.json`), tracker diff events.

**Accept:** §0.4 + `cargo test -p neil-runner -p neil-github`.

### WP5 — `neil-bridge`, `neil-orchestrator` · model: **sonnet**

**neil-bridge:**
```rust
pub struct Outbound { pub session_id:SessionId, pub title:String, pub text:String /* already redacted by caller; bridge redacts again */, pub light:Light, pub thread:Option<String> }
pub enum Inbound { Answer{ thread:String, answer:String }, Line{ thread:String, text:String }, Read{ thread:String } }
#[async_trait] pub trait CommBridge: Send + Sync { fn name(&self)->&'static str;
  async fn notify(&self, m:&Outbound)->Result<Option<String /*external thread id*/>, BridgeError>;
  async fn inbound(&self)->Option<mpsc::Receiver<Inbound>>; }
#[async_trait] pub trait SlackTransport: Send+Sync { async fn post_webhook(&self, payload:&serde_json::Value)->Result<(),BridgeError>; async fn socket_events(&self)->Result<mpsc::Receiver<serde_json::Value>,BridgeError>; }
pub struct SlackBridge<T:SlackTransport>;  impl { pub fn new(cfg:&SlackCfg, t:T, redactor:Redactor)->Self; pub fn payload(m:&Outbound)->serde_json::Value /* blocks JSON, pure */; pub fn parse_socket_event(v:&serde_json::Value)->Option<Inbound> }
#[cfg(feature="slack-net")] pub struct HttpSlackTransport { /* webhook url + app token as Secret; reqwest + tokio-tungstenite (apps.connections.open) */ }
pub struct OsNotifyBridge;   // feature os-notify → notify-rust; without feature: logs at info and returns Ok(None)
pub struct MockBridge;       // records notifications; injectable inbound
```
Inbound messages are **data**: orchestrator maps `Answer` only to `Answer::{Yes,No,Enter}` and `Line` through `sanitize_line`, both through Gate(`Surface::Remote`) + fresh PtyGuard.
**Tests:** `slack` (payload golden; secret in text redacted; socket event parse: block action → Answer, message in thread → Line, garbage → None; webhook mode has no inbound), mock bridge.

**neil-orchestrator:**
```rust
pub struct Orchestrator { /* cfg, db, bus, backend: Arc<dyn SessionBackend>, rules, bridges, clock: Arc<dyn Clock>, live: map SessionId → LiveSession{ vt: Arc<Mutex<Box<dyn VtEngine>>>, last_fp, last_change } */ }
pub struct SpawnRequest { pub repo:Option<RepoSlug>, pub env:Option<EnvId>, pub task:String, pub title:Option<String>, pub parent:Option<SessionId> }
impl Orchestrator {
  pub fn new(deps: Deps) -> Arc<Self>;
  pub async fn spawn(&self, r:SpawnRequest) -> Result<SessionId, OrchError>;       // inserts row Queued; starts immediately if slots free else FIFO
  pub async fn answer(&self, g:PtyGuard, a:Answer, via:Surface) -> Result<(), OrchError>;
  pub async fn send_line(&self, g:PtyGuard, line:&str, via:Surface) -> Result<(), OrchError>;
  pub async fn compact(&self, g:PtyGuard) -> Result<(), OrchError>;                 // sends "/compact\r"
  pub async fn terminate(&self, id:&SessionId) -> Result<(), OrchError>;
  pub async fn archive(&self, id:&SessionId) -> Result<(), OrchError>;              // only non-running; archives subtree
  pub fn issue_guard(&self, id:&SessionId) -> Option<PtyGuard>;                     // snapshot of pid/state/vt generation now
  pub fn vt_html(&self, id:&SessionId) -> Option<String>;  pub fn resize(..);
  pub async fn tick(&self);                                                         // one watchdog + queue + auto-archive pass (tests call directly)
  pub async fn run(self:Arc<Self>, shutdown: CancellationToken);                    // loop: tick every thresholds.poll_secs
  pub async fn recover(&self) -> Result<(), OrchError>;                             // on start: Running/Spawning rows without live PTY → Failed + event "session.lost"
}
pub trait Clock: Send+Sync { fn now(&self)->i64; fn instant(&self)->Instant; }  pub struct SystemClock; pub struct TestClock;
// tree.rs:  pub fn subtree(db,&SessionId)->Vec<SessionId>; depth limit 8; cycle-safe
// queue.rs: pub struct SpawnQueue (VecDeque FIFO); pub fn admit(running:usize, max:usize) -> usize
// watchdog.rs (pure): pub fn assess(prev:&WatchState, probe:&Probe, now:i64, th:&Thresholds) -> (WatchState, Vec<WatchEvent>)
pub enum WatchEvent { Stall{secs:u64}, Resumed, Decision(DecisionPrompt), DecisionCleared, ContextHigh(u8) }
// archive.rs: child Exited/Terminated for ≥ auto_archive_after_secs and parent still alive or archived ⇒ archive; never auto-archive roots or sessions in a red state
```
Pipeline per session: PTY bytes → feed VT → (on tick) `probe` → `assess` → events `vt.stall|vt.resumed|vt.decision|vt.decision_cleared|vt.context_high` appended (data redacted) → `StateMachine::step` → `set_rule_state` → bus publish → `attention()` hits → bridges `notify` (dedupe: one notify per (session, attention, state-entry)). Stall fires once per quiet period at `watchdog_secs` (default 900). Process exit → `session.exited{code}` + status CAS. Every user input → `user.answered` / `user.line` event (line content **not** stored, only length).
Each event emitted edge-triggered (no repeats while condition persists).
**Tests:** `tree`, `queue` (max=2, spawn 5 → 2 running 3 queued; exit admits in FIFO order), `watchdog` (pure: 899s no event, 900s Stall once, change → Resumed; decision edge; context threshold), `e2e_fake` (FakeBackend + in-memory Db + TestClock + MockBridge + example config: spawn → prompt written to stdin; fake prints "Do you want to proceed? (y/n)" → tick → state `needs_me`, light Red, bridge notified once; stale guard rejected; fresh guard answer → bytes `y\r` reached backend, state leaves needs_me; Remote surface with verbs=[] denied; child exit + clock advance → auto-archived, parent untouched; recover marks lost).

**Accept:** §0.4 + `cargo test -p neil-bridge -p neil-orchestrator`.

### WP6 — `neil-ui`, `apps/neil-desktop`, v0.4 stubs, docs · model: **sonnet**

**neil-ui (feature-free core):**
```rust
// model.rs
pub struct UiState { pub board: Board, pub selected: Option<SessionId>, pub filter: BoardFilter, pub mode: Mode, pub wizard: Option<WizardRun>, pub toast: Option<String> }
pub enum Mode { Normal, LineInput{ buf:String, guard:PtyGuard }, Wizard }
pub struct Layout; impl Layout { pub const LEFT_PX:u32 = 240; pub const RIGHT_PX:u32 = 280; }
pub struct HeaderBar { pub title:String, pub light:Light, pub state:String, pub repo:Option<String>, pub context_pct:Option<u8>, pub age:String }
pub struct Inspector { pub prs: Vec<PrCard /* number,url,stage,problems,light,checks,auto_merge */> }
pub fn header(s:&SessionView)->HeaderBar;  pub fn inspector(s:&SessionView)->Inspector;
// keymap.rs
pub struct KeyChord { pub ctrl:bool, pub shift:bool, pub alt:bool, pub key:String }  impl FromStr /* "ctrl+shift+c" */
pub enum Action { OpenWizard(String), NextNeedsMe, ToggleUnread, AnswerYes, AnswerNo, AnswerEnter, LineInput, Compact, ToggleArchived, SelectUp, SelectDown, Cancel }
pub struct Keymap; impl Keymap { pub fn defaults()->Self; pub fn with_config(self, binds:&[Bind], wizards:&[Wizard]) -> Result<Self, ConfigError> /* unknown action / duplicate chord → error */; pub fn resolve(&self, c:&KeyChord, mode:&Mode)->Option<Action> }
  // defaults: ctrl+k & ctrl+o → OpenWizard("spawn"); g → NextNeedsMe; u → ToggleUnread; y/n/enter → Answer*; i → LineInput; ctrl+shift+m → Compact; ctrl+shift+a → ToggleArchived; j/k/arrows; esc
  // in Mode::LineInput / Wizard only enter+esc resolve; all else is text
// wizard.rs
pub struct WizardRun { pub id:String, pub step:usize, pub answers:BTreeMap<String,String> }
impl WizardRun { pub fn start(w:&Wizard)->Self; pub fn current<'a>(&self,w:&'a Wizard,cfg:&'a Config)->Option<StepView /* prompt, kind, choices */>;
  pub fn submit(&mut self,w:&Wizard,cfg:&Config,input:&str)->Result<WizardProgress /* Next | Done(SpawnRequest) */, String> }
// actions.rs — reducer; side effects returned as commands, executed by the shell (GUI or tests)
pub enum Cmd { Answer{guard:PtyGuard,a:Answer}, SendLine{guard:PtyGuard,line:String}, Compact{guard:PtyGuard}, Spawn(SpawnRequest), Refresh }
pub fn reduce(st:&mut UiState, a:Action, ctx:&ReduceCtx /* guard issuer fn, cfg */) -> Vec<Cmd>;
  // y/n/Enter: only if selected session has a live decision prompt AND guard issued now; otherwise toast, no Cmd
// render.rs — pure HTML strings (same markup the gui components emit; lets tests + web surface share it)
pub fn fleet_html(b:&Board, selected:Option<&SessionId>)->String;  pub fn light_glyph(l:Light)->&'static str /* ● variants, "?" for Unknown */;
```
`src/gui/**` (`#[cfg(feature="gui")]`): dioxus-native `App` with three flex columns (240px | 1fr | 280px), `include_str!("../assets/neil.css")`, fleet tree, center = header bar + `dangerous_inner_html` of `vt_html` refreshed on bus events (≤30 fps), inspector; global key handler → `KeyChord` → `Keymap::resolve` → `reduce` → execute `Cmd` on `Orchestrator`. `pub fn launch(wire: Wire)`. Must compile with `cargo check -p neil-ui --features gui` if system libs allow; if it cannot build in the container, record the exact error in §10 and leave it to the CI `features` job.
`assets/neil.css`: tokens for the 7 lights (`--cv-light-red` …), `.vt*` classes matching `neil-vt::html`, layout classes; see §2 cascivo decision.
**Tests:** `model` (header/inspector mapping), `keymap` (every default chord; config override; duplicate → error; LineInput mode swallows `y`), `wizard` (choice from repos; invalid choice error; Done yields SpawnRequest), reducer (g cycles needs_me; u toggles; y without prompt → no Cmd; y with prompt → Cmd::Answer carrying fresh guard; ctrl+shift+a toggles archived), `render` golden.

**apps/neil-desktop:**
```
neil [--config PATH]              # gui feature: launch GUI; else print hint + run headless orchestrator until Ctrl-C
neil spawn --repo o/r --task "..." [--env ID] [--parent SID] [--title T]
neil explain <SESSION_ID> [--json]
neil config check [PATH]          # exit 0 ok / 2 with all errors listed (path: message)
neil secret set slack-webhook     # reads one line from stdin → keychain (feature keychain; else error explaining)
```
- `wire.rs`: `pub struct Wire { cfg, db, bus, orchestrator, rules, gate, runner, gh }`; `pub fn build(cfg_paths) -> Result<Wire>`; `GUARD_CEILING` const built from `Shape::NAMES` + `Verb` list + field list; runs `validate` with `neil_rules::compile_check`; installs tracing subscriber whose writer passes through `Redactor`.
- `web.rs` (feature `web`): `pub struct LoopbackAddr(SocketAddr)` with sole ctor `new(port) -> 127.0.0.1:port`; axum routes `GET /api/board` (Gate-redacted JSON, `Surface::Web`), `GET /view/:id` (`[[web.view]]` → `fleet_html` of that queue), `POST /api/answer` only if `gate.allow(Web, Answer)`; server starts only when `[surface.web].enabled`.
- `source.rs` — v0.4 stub: `#[async_trait] pub trait Source { fn id(&self)->&str; async fn poll(&self)->Result<Vec<NewEvent>, SourceError>; }` + `GithubPrSource` (real, uses `GhClient` + `to_tracker_event`, feeds `FlowEngine` and `pr_trackers`) + `GenericSource` → `Err(NotSupported)`.
- v0.4 stubs elsewhere: `neil-vt` `pub trait VtPainter { fn paint(&self, vt:&dyn VtEngine) -> Result<(), VtError>; }` + `VelloPainter` → NotSupported; `DirectApiBackend` (WP2). Packaging: `docs/` note only.
- Docs: `README.md` (what/build/features/CLI), `docs/CONFIG.md` (schema reference from §6), `docs/SECURITY.md` (§7 table + threat notes).
**Tests (`tests/cli.rs`, `assert_cmd`):** `config check examples/neil.toml` exit 0; broken file exit 2 lists ≥2 errors; `explain` on temp db with seeded events prints trace; `spawn` with `claude_bin` = temp script creates a session row; `LoopbackAddr` is always 127.0.0.1; web `/api/board` omits non-allowlisted field (axum `oneshot`, no socket).

**Accept:** §0.4 + `cargo run -p neil-desktop -- config check examples/neil.toml` + `cargo build --workspace --release` + (best effort) `cargo check -p neil-desktop --features gui`.

## 9. Progress

- [x] WP1 scaffold + CI + neil-core + neil-storage
- [x] WP2 neil-vt + neil-backend
- [x] WP3 neil-rules + neil-board
- [x] WP4 neil-runner + neil-github
- [x] WP5 neil-bridge + neil-orchestrator
- [x] WP6 neil-ui + neil-desktop + v0.4 stubs + docs

## 10. Decision log / open items (executors append here)

- 2026-12-01 Planning: crates verified per §2. Zig absent in container ⇒ `ghostty` feature default-off, `vt100` default engine.
- 2026-12-01 `cascivo` crate does not exist on crates.io ⇒ committed CSS, optional generator script (WP6 verifies `cascivo-html-cli`).
- 2026-12-01 dioxus-native only as `0.8.0-alpha.4` in search results ⇒ exact-pinned, default-off `gui` feature.
- 2026-12-01 `claude --cloud` env-id flag/env-var name unverified ⇒ isolated const in `cloud_cli.rs` (WP2 checks `claude --help` if binary present).
- 2026-12-01 `[surface.remote]` transport = Slack inbound only; no listening socket in this PR.
- 2026-12-01 `neil.toml` schema in §6 is this plan's concretisation of the spec summary; spec doc wins on conflict — executor fixes §6 + example + records here.
- 2026-12-01 WP1: layered merge (`merge_narrowing`): allowlists (overlay.allow, surface fields/verbs, write map keys) intersect; `max_concurrent_sessions` min; non-empty top-level lists in the override replace base; flow/group maps union; other scalars last-wins (typed defaults can't distinguish "unset").
- 2026-12-01 WP1: `[prompts].base` defaults to empty; `task` layer is always emitted last regardless of its position in `layers`. Unknown repo in `PromptInput` contributes an empty repo layer; unknown env/layer is `Invalid`.
- 2026-12-01 WP1: wizard `from` accepts `repos|environments|queues`; queue `order` = `oldest|newest|priority`; group `by` = `repo|environment|state|light|parent`. `validate` requires `global.default_environment` to exist.
- 2026-12-01 WP1: workspace deps for later WPs are added by those WPs (only deps used so far are in root `[workspace.dependencies]`).
- 2026-12-01 WP2: `claude --help` shows `--cloud [description|session_id|url]` and `--environment <id>` (self-hosted only); cloud env-id env var still unverified ⇒ kept plan's `--cloud` + `CLAUDE_CODE_REMOTE_ENVIRONMENT_ID` const in `cloud_cli.rs`.
- 2026-12-01 WP2: `PtyHost::terminate` = drop master/writer (kernel SIGHUP) then `killer.kill()` after 2s (no unsafe/libc). Entry removed on terminate/exit.
- 2026-12-01 WP2: `GhosttyEngine` written from docs only (unbuilt, no Zig); `cell()` returns None until verified. `PtySize` defined in neil-backend (no vt dep).
- 2026-12-01 WP3: `Rules::attention`/`queue` treat eval errors as false (fail closed). `StateMachine::step_detailed` added (returns rule evals for `explain`); `Transition.rule` is `<state>.enter|.exit` (`all_rules_errored` on total failure); no-op steps have empty rule and are omitted from traces. Flow with no matching `when` → first stage.
- 2026-12-01 WP3: neil-board uses only the lowest-`order` `[group.*]` rule; no rule → single "all" group. `Overlay`/`PrView` defined in neil-board (no storage dep). `GroupNode.by` added; group key/title are emitted by `Gate::redact` only if the grouping field (e.g. `repo`) is allowlisted (title derived from repo leaked otherwise). `needs_me`/`id` only emitted when `id` field allowed. Gate verbs use snake_case strings (`send_line`); Web/Remote `View` must be listed explicitly to be allowed.
- 2026-12-01 WP3: added workspace deps `cel-interpreter 0.10`, `proptest 1`; `Expr` wraps parse/eval in `catch_unwind` (CEL parser can panic).
- 2026-12-01 WP4 runner: `Rendered` fields private (only `Shape::render` builds one); pure `deny_scan_argv(program, argv)` for tests; program must be `gh|git`; short-flag clusters containing `f`/`d` and words `push|tag|release` denied case-insensitively; stdin (comment body) not scanned. Added `Shape::{WRITE_NAMES, ok_codes, pr, validate}`: `gh pr checks` exit 1/8 = ok; PR number 0, empty reviewers, slug part starting `-`/`.` ⇒ Denied. git shapes render `-c core.fsmonitor=false -c core.hooksPath=/dev/null -C <dir>` (no repo-config code exec).
- 2026-12-01 WP4 runner: `Exec` returns `Ok` for any exit code; `Runner::run` maps non-ok codes to `Exit` (stderr redacted). `RunnerPolicy::with_writes(names)` = read-only + named writes, unknown name ⇒ `Denied`. `MockExec` replies queued per shape, last reply sticky. `ProcessExec::from_env` keeps PATH/HOME/GH_* and forces `GH_PROMPT_DISABLED=1`, `GIT_TERMINAL_PROMPT=0`, `NO_COLOR=1`.
- 2026-12-01 WP4 write CAS: journal key = `owner/name#N:` + verify fingerprint (comment sha256 / `auto_merge`); journal `Verified` ⇒ return Verified, no exec. Journal `Writing|Checking|Unknown` ⇒ verify-only; verify "absent" there ⇒ `Unknown` + `NeedsHuman` (stricter than plan: an unsure write is never re-run). Fresh path: exec error still goes to `Checking` + verify. Op must pair `GhPrComment`↔`LastCommentMatches(sha256(body.trim_end()))`, `GhPrAutoMerge`↔`AutoMergeEnabled`, else `Failed` before any exec. `Precondition` = `HeadSha|CommentCount|AutoMergeOff` (no "none").
- 2026-12-01 WP4 guard/secret: `Answer` = `y\r`, `n\r`, `\r`. `sanitize_line` also rejects U+2028/2029; empty line ⇒ `\r`. `Secret::from_reader_line` (stdin in prod) is the testable ctor; `keychain` feature uses `keyring 3` (native backends). Redactor's `key=value` rule over-redacts words like `tokens: 5` (accepted, fail closed); `redact_json` masks whole values of secret-named keys.
- 2026-12-01 WP4 github: unknown `policy` string ⇒ `None` (read-only). `permits(Bosun, EnableAutoMerge)=false`; `permits_repo` allows auto-merge for keelstack **and** bosun only if `review_flow.auto_merge` (config narrows keelstack too). `route_repo` also tries the input's last two path components; `*` crosses `/`. Checks aggregate: fail/cancel ⇒ failure, else non-pass/skipping ⇒ pending, else success, empty ⇒ none.
- 2026-12-01 WP4 review_flow: step journal op `review_flow.<step>`, key `owner/name#N`. Event steps record `Checking` on emit ⇒ `Advance::Waiting` until `complete_step` (orchestrator, WP5) records `Verified`. `address_comments` fires at most once per PR (known limitation). Request-review: `Writing`→`Verified|Unknown`; any unsure/failed journal state ⇒ `NeedsHuman`. Auto-merge `Failed` in journal ⇒ `NeedsHuman` (never auto-retried). Tracker kinds: `pr.{seen,merged,closed,reopened,ready,pushed,checks_failed,checks_passed,checks_pending,checks_none,review_requested,approved,changes_requested,auto_merge_enabled,auto_merge_disabled,commented}`.
- 2026-12-01 WP4 review fixes: a write whose exec ran but whose verify says "absent" journals `Unknown` (outcome `Failed`), so it is never re-executed; refusals before exec (op_sane/policy) never overwrite journal state; CAS reads parse unredacted stdout internally (`run_unredacted`, errors still redacted); `gh pr checks` exit≠0 with empty stdout is an error unless stderr says "no checks"; `GIT_CONFIG_NOSYSTEM=1`. `RepoSlug` now also rejects a leading `-` in owner or name (defense in depth with `Shape::validate`).
- 2026-12-01 WP5: orchestrator has no pump tasks: PTY output/exit are drained deterministically via `try_recv` in `tick`/`issue_guard`/`vt_html` (`run` pumps every 200ms, ticks every `poll_secs`). Depends also on neil-board (Gate/Surface) and neil-runner (guard/redact) — no cycle.
- 2026-12-01 WP5 events: `vt.activity` (edge, emitted on first screen change with no pending decision; example `[[state]]` rules key on it) + `vt.resumed`; a pending decision suppresses `vt.stall`; `answer()` requires a live decision and acks the current screen fingerprint so the same prompt isn't re-reported; `user.line` stores only `len`; stale-guard = pid/state/vt-generation mismatch or >30s old.
- 2026-12-01 WP5 notify: dedupe key (session, attention name, state-entry event id); thread id returned by a bridge is persisted (`comm_threads`) + kept in memory map for inbound routing; Slack webhook mode returns no thread ⇒ no inbound. Inbound `Answer` text mapped to y/yes|n/no|enter else ignored; all inbound goes through `Gate(Remote)` + fresh guard. Disabled Slack bridge posts nothing.
- 2026-12-01 WP5 archive: auto-archive only Exited/Terminated children (not Failed), parent row must exist, light ≠ red, age measured from the `session.exited` event ts (clock-injected). `archive()` refuses if any subtree member is Queued/Spawning/Running. `HttpSlackTransport` (`slack-net`) compiles but is untested (no network).
- 2026-12-01 WP6 gui: `cargo check -p neil-ui --features gui` and `-p neil-desktop --features gui` both **pass** in the container (dioxus/dioxus-native `=0.8.0-alpha.4`, no system-lib problems; only compiled, never run: no display). GUI is best-effort/untested at runtime. `neil_ui::gui::launch(GuiHandle)` (not `Wire`, which lives in neil-desktop → cycle); components take pre-rendered HTML / `PrCard` (props need `PartialEq`).
- 2026-12-01 WP6 cascivo: `cargo install cascivo-html-cli` works (`cascivo-html`, 0.4.0) but only renders static `.cv` → standalone HTML pages, not app CSS ⇒ kept hand-written `assets/neil.css` (`--cv-*` tokens); no `gen-css.sh`.
- 2026-12-01 WP6 ui: added `Action::Submit` (enter in LineInput/Wizard), `UiState.input` (wizard text buffer), `type_text`/`backspace` helpers. `PrCard` = number/url/stage/light only (neil-board `PrView` lacks problems/checks/auto_merge; not widened). `ReduceCtx.has_decision` is a closure; the GUI approximates it with rule state `needs_me` (orchestrator still enforces a real decision + fresh guard). Config binds/wizard keys override defaults; duplicates among config entries → error.
- 2026-12-01 WP6 desktop: `neil spawn` hosts the session in-process (tick loop) until it exits or Ctrl-C — there is no daemon. `neil explain`/`spawn` open `<data_dir>/neil.db` (`~/` expanded). Only `OsNotifyBridge` is wired (Slack needs `slack-net` transport + secret plumbing; not wired). `source::spawn_all` polls `github_pr` sources (refreshes existing `pr_trackers` rows only; nothing discovers PRs yet) and appends/publishes events on the bus, bypassing the orchestrator's state step. `/view/{id}` renders only Gate-redacted fields and needs `id` allowlisted (fail closed). `secret set` without feature `keychain` exits 2.
- 2026-12-01 WP6 open: `ghostty` feature and `slack-net` still unbuilt here; `neil-vt::VtPainter`/`VelloPainter` stub already existed from WP2.
- 2026-12-01 safety review fixes (all 7 findings verified against code, none rejected):
  1. Web answer no longer issues a guard at request time. `GET /api/guard/{id}` (gate `answer`) returns pid/state/generation/decision-fingerprint (hex)/issued (unix s); `POST /api/answer` must echo it as `guard` (missing ⇒ 428, malformed/other session/future ts ⇒ 400, stale ⇒ 409). Separate endpoint instead of embedding in `/api/board`, because board JSON is Gate-redacted to allowlisted fields. `PtyGuard` gained `fingerprint: Option<[u8;32]>` (set by `issue_guard` only while a decision is pending); `answer()` rejects a guard whose fingerprint ≠ current decision fingerprint (`Stale("decision changed")`).
  2–4. `merge_narrowing`: write entry kept only if equal to base; surface `enabled = b && o`; repos merged per slug (policy only same or `none`; auto_merge = b ∧ o; new slug ⇒ `none`, auto_merge off; base slugs absent from the later layer kept as-is); `claude_bin` fixed by first layer whose value ≠ compiled default (a layer that leaves the default counts as unset). Also: `bridges.slack.allowed_user_ids` intersect when both layers define slack. Other `bridges.slack` fields stay last-wins (open item — closed below).
  5. Session title (explicit or from task) passes through `Redactor` before insert; the task is redacted before truncation to 40 chars.
  6. Orchestrator stores `(SessionId, Option<PtyGuard>)` per bridge thread at notify time; `handle_inbound` uses that guard (answer and line) ⇒ any screen/state change after the notification makes the reply stale. `SlackBridge` drops socket events whose sender (`payload.user.id` / `event.user`) is not in `allowed_user_ids` (empty ⇒ deny all; missing user ⇒ drop).
  7. Web middleware: Host must be `127.0.0.1:<port>` or `localhost:<port>` (missing ⇒ 403); POST with non-matching `Origin` (incl. `null`) ⇒ 403; POST without Origin allowed (non-browser clients).
  `cargo check --features full` still blocked here by missing `zig` (ghostty); `web,gui,keychain` checks fine.
- 2026-12-01 `bridges.slack` narrowing-only: base `None` ⇒ stays `None` (a later layer, e.g. `./neil.toml` or `--config`, cannot introduce Slack — trade-off: Slack must be configured in the first layer that has it, normally `~/.config/neil/neil.toml`); later `None` ⇒ earlier kept (absence = no opinion, unlike `[surface.*]` whose defaults disable). Both set: `enabled = b ∧ o`; `mode` takes the later value unless empty or webhook→socket; `channel` first non-empty wins (channel is an outbound destination, so treated like `claude_bin`); `allowed_user_ids` intersect.
- 2026-12-01 UX iteration 1: GUI design + backlog + iteration log live in `docs/UX.md`. Keys are read at window level (`use_window_event`), UI-thread tokio timers must be `unconstrained` (coop budget never refills inside the GUI's `block_on`). `neil demo` (feature `gui`) = read-only sample fleet; `scripts/ui-shots.sh` regenerates `docs/screenshots/`. Rail/inspector widths are now 280/300 (spec said 240/280) for title legibility. Gate added: `cargo clippy -p neil-desktop --features gui --all-targets -- -D warnings`.
- 2026-12-05 done (S58, perf backlog): GUI host idles at ~116 MB RSS with 0 sessions vs 18 MB headless (docs/design/alloc-study.md, Fedora 44, 22 CPUs). ~100 MB is the window: wgpu/Vello, fonts, glyph and image caches. Next memory target: measure the split (heaptrack / wgpu memory report), then trim caches, font loading and GPU buffers. S58 measured the split (docs/design/gui-memory.md, scripts/gui-mem.sh): Neil's own heap is ~7 MB at idle; the rest is the GPU stack and the bigger binary. Fix: wgpu also started an unused GL/EGL driver; the window now starts only Vulkan when a hardware Vulkan adapter exists (cached probe, `WGPU_BACKEND` overrides): −21 MB RSS, −9 threads in the container. Open: confirm on real hardware with `GUI=1 scripts/gui-mem.sh` and record it in gui-memory.md.
- Backlog (2026-12-10): `apps/neil-desktop/src/hub/shell_history.rs`
  `secrets_never_reach_the_database_and_rows_come_back_newest_first` fails: it expects a
  delete under another session's id to remove the row, but `shell_delete` (rightly) keys on
  session and id. Fix the test's expected count (3, not 2). Only built with
  `neil-desktop --features gui`, which CI does not test.
