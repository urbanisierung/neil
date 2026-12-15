# Neil — Architecture & Implementation Plan

> **Document Purpose:** Complete technical specification, architecture, configuration schema, safety invariants, and phased implementation roadmap for **Neil**—a pure-Rust, cross-platform, cloud-first orchestrator for Claude Code. Designed to be handed directly to an engineering agent for execution.

---

## 1. Product Vision & Core Tenets

**Neil** is an opinionated, lightweight terminal mission control (a TUI) for orchestrating **Claude Code cloud sessions**.

* **Cloud-Only Execution (Zero Local Checkouts):** All repository cloning, branching, testing, and PR creation happen inside Claude Code cloud environments. The local machine runs only the pure-Rust supervisor and UI—no local git worktrees, no `node_modules`, no local Docker containers.
* **Pure Rust Stack:** Terminal UI on `ratatui` / `cascivo-tui` (`neil-tui`), in-process terminal emulation (`neil-vt`, optionally `libghostty-vt`), async runtime via `tokio`, local persistence via `rusqlite` (WAL mode), and rule evaluation via `cel-interpreter`.
* **Token-Efficient Orchestration:** A root orchestrator session decomposes large goals into dedicated child sessions with right-sized models (`opus`/`sonnet`/`haiku`), folds completed work into a single shared branch, archives finished child sessions immediately, and converges everything into **one cohesive PR**.
* **Zero-Token Supervision:** Health checks, 15-minute child session sweeps, stall detection, context-window `/compact` warnings, and child auto-archiving are driven by deterministic Rust timers and VT screen-buffer inspection—never by polling loops inside an LLM.
* **Declarative, Data-Driven Pipeline:** Sources, state machines, PR/review stages, attention queues, grouping, user overlays, keybindings, and multi-surface projections are configured in `neil.toml` rather than hardcoded.
* **Fail-Closed Safety:** Every external mutation (GitHub, Slack, PTY keystrokes) passes through a deny-by-default guarded runner and Compare-and-Set (CAS) verification.

---

## 2. Core System Loop & Pipeline

Neil runs a single deterministic four-stage pipeline that ingests external signals (Claude cloud sessions, GitHub PRs, Slack threads, CI/governance checks, quotas) into one unified **`Board`** model, projected across every surface:

```mermaid
flowchart LR
  S["Stage 1: Sources\n(poll or push)"] --> N["Normalize\n(typed items + joins)"]
  N --> ST["SQLite Store\n+ User Overlay"]
  ST --> R["Stage 2: CEL Rules\n(state, stage, light)"]
  R --> A["Attention\n(needs-me queue)"]
  A --> G["Stage 3: Group + Roll-up\n(worst light wins)"]
  G --> B["Board\n(single JSON model)"]
  B --> V["Surfaces\n(Terminal UI, Web, Mobile, Explain)"]
  V --> K["Stage 4: Bindings & Wizards\n(key to verb)"]
  K --> GD["CAS Guards & Runner\n(re-read, compare, one write)"]
  GD --> O["Outside World\n(Cloud PTY, GitHub, Slack)"]
  O -. next poll / event .-> S
```

### Traffic-Light Signal Model
Every item and group resolves to a configurable priority light:
* `red` — Needs you (permission prompt, decision required, CI failure, stall).
* `blue` — Unread / advisory (context `/compact` recommended, new mention).
* `yellow` — Working (active session, checks running).
* `green` — Fine (checks green, PR ready, completed).
* `grey` — Idle / archived.
* `?` — Unknown (source unreachable past freshness window).

Parent groups roll up the **worst light** of their active children according to the configured `[light].rank`.

---

## 3. The 4-Stage Configurable Architecture

### Stage 1 · Ingest
1. **Sources with Freshness Policies (`[[source]]`):** Each input (cloud PTY event hooks, `gh api graphql`, Slack threads, governance checks) declares its cadence, timeout, required auth/login, and error policy (`keep` last good state for `N`, show `?` unknown, or `hide`).
2. **Normalizer (`[item.*]`):** Maps raw source payloads into typed items with stable keys (e.g., `{repo}#{number}`) and declarative joins (e.g., linking a PR item to its Slack thread and parent cloud session).
3. **Event-Log State Machine (`[[state]]`):** Folds ordered Claude session events and 15-minute watchdog observations into a single state and light per session (e.g., `permission` → `red`, `compact_recommended` → `blue`, `working` → `yellow`, `idle` → `grey`).

### Stage 2 · Decide
4. **CEL Classifier Rules (`[flow.*]`):** Computes facts, assigns free-form stages (e.g., `draft`, `review`, `approved`, `merged`, `done`), flags problems (`ci_red`, `bosun_pending`, `stalled`), and assigns lights and short status text.
5. **Unified Needs-Me Query (`[[attention]]` & `[[queue]]`):** One named CEL predicate defines what waits on the user—driving the unread filter, jump-to-next key, header counts, Slack alerts, and web "Your Turn" view, with automatic re-arm rules (e.g., re-arm when `head_sha` changes or a new mention arrives).
6. **Worst-Wins Roll-Up & Thresholds (`[light]` & `[thresholds]`):** Configures light priority order, parent-child roll-up rules, sleep overrides, and time/quota thresholds (15-min watchdog stall, thread stale age, context `/compact` %, budget warnings).

### Stage 3 · Present
7. **Declarative Placement (`[group.*]`):** Places items into groups via an ordered key list (e.g., `pinned_move` → `parent_session` → `repo` → `branch`). Unmatched items go to virtual groups (e.g., `"Other PRs"`, `"Slack Threads"`). Finished child sessions fold/archive automatically.
8. **Persistent User Overlay (`[overlay]`):** Stores personal state (`sleep`, `pin`, `hide`, `fold`, `seen`, `follow`) on disk separately from live lights, with configurable retention windows and wake triggers (e.g., wake snoozed items on `red` or `new_mention`).
9. **One Model, Many Surfaces (`[surface.*]` & `[[web.view]]`):** The single `Board` model is projected through one unified security `Gate` (transport, Host, auth, method, CSRF, verb allow-list, field redaction) to:
   * **Terminal UI (`neil-tui`, `neil-vt`):** Full interactive mission control in the terminal `neil` runs in.
   * **Local Web (`127.0.0.1`):** Named, filterable tabs (`[[web.view]]` such as *Your Turn*, *Ship Log*, *Control Room*) with narrow verbs (e.g., `dismiss`).
   * **Remote / Mobile:** Passkey-authenticated HTTPS surface with field redaction (e.g., hiding raw plan/question text) and narrow verbs (`permission.allow`, `permission.deny`, `line.send`, `bosun.approve`).
   * **CLI Explain (`neil explain`):** Deterministic rule debugger.

### Stage 4 · Act
10. **Unified Key Bindings & Wizards (`[[bind]]` & `[[wizard]]`):** One declarative table mapping keys, row kinds, CEL `when` guards, hints, and multi-step launch wizards (pick repo → model → cloud env → prompt) to closed verbs.
11. **Compare-and-Set (CAS) Writes (`[write.*]`):** Before any external mutation (PR review, `gh pr merge --auto`, Slack reply, `bosun` approval), Neil re-reads live state, verifies it against the user's confirmed snapshot token (`head_sha`, `updatedAt`, newest message), and executes **one** write. An uncertain result enters `checking` and is **never** automatically retried.
12. **Guarded Runner & Exact Shapes:** Every external command and PTY injection goes through a single deny-by-default runner:
    * External writes must match exact compiled builder shapes; free text is restricted to named slots with max-length and banned-flag rules (passed via stdin where possible).
    * Terminal input (`y`/`n`/free-text line) requires a fresh guard check matching the exact `session_id`, `pid`, and expected prompt/idle state, or a single-use answer channel tied to a specific `tool_use_id`.
13. **Explain & Replay (`neil explain` / `neil config check`):** Replays recorded inputs against any `neil.toml` (or diffs two configs) to show exactly why a session, PR, or thread received its stage, problem, light, group, or binding before shipping config changes.

---

## 4. Orchestration, Token Efficiency & Governance

### Dual Session Backend
* **`CloudCliBackend` (Default / v0.1):** Spawns `claude --cloud` inside a local PTY (`portable-pty`), injects the target Claude Cloud environment ID, and streams raw bytes directly into `libghostty-vt`. Uses the user's existing Claude subscription.
* **`DirectApiBackend` (v0.4):** Implements the same `SessionBackend` trait for headless Anthropic API / cloud session endpoints.

### Layered Prompt Compiler
Every spawned session receives a compact, deterministic prompt composed from four layers:
1. **Global User Preamble (`[prompts].base_preamble`):** Injects personal workflow rules (split work into dedicated child sessions with right-sized models, always use `superpowers` and `caveman` skills, subagent approach, max token efficiency, write only what is needed, monitor context for `/compact`, auto-archive finished children, converge into one PR).
2. **Repo Responsibility Map:** A compressed one-line-per-repo summary from `[[repos]]` so the orchestrator routes work accurately without exploring unrelated repositories.
3. **Review & Optional `keelstack` Governance Policy:**
   * Enforces configured `review_flow` (e.g., single cohesive PR strategy, mandatory reviewer subagent pass, required CI checks).
   * When `keelstack = true` on a repo, enforces `keelstackhq` rules: sessions may push commits, get required checks green (`ci-ok`, `risk-check`, `review-verdict`, `main-open`), and enable `gh pr merge --auto`, but are **strictly forbidden** from merging PRs directly, force-pushing, creating/moving tags, or triggering releases. Owner approvals follow the `bosun` chat-form flow (repo, PR, head SHA).
4. **Task & Branch Contract:** Injects the user's goal, shared feature branch name, and parent session ID (if child).

### Parent → Child Delegation & Auto-Archiving
* Root sessions spawn child sessions via a lightweight local helper (`neil spawn --repo <key> --model <tier> --branch <branch> --task "<slice>"`).
* Enforces `max_concurrent_sessions` with a FIFO queue for excess child requests to protect subscription rate limits.
* When a child PTY exits cleanly (`0`) or signals completion after pushing to the shared branch, `neil-orchestrator` immediately sets `status = 'archived'`, records `archived_at`, releases its PTY/VT memory, posts a one-line summary to the parent session, and removes it from the active sidebar.

### 15-Minute Zero-Token Watchdog
A background `tokio::time::interval` (default `900s`) inspects all active sessions without spending LLM tokens:
* Reads the last N lines of each session's `libghostty-vt` screen buffer and `last_output_at` timestamp.
* Detects **stalls** (silent past `stall_threshold_secs`), **blocked decisions/permissions**, and **context-window pressure** (above `context_compact_threshold_pct`).
* Emits structured `OrchestratorEvent` notifications to the UI, OS notifications, and configured `CommBridge` channels (Slack first).

---

## 5. Hard Safety Invariants (Non-Configurable)

Configuration can **name** a guarded verb or **narrow** a guard, but it can **never widen** one. These invariants are enforced in Rust code:

1. No writes to GitHub, Slack, or external CLIs outside the compiled exact shapes in `neil-runner`.
2. PTY keystrokes and free-text lines are only sent after a fresh guard check of `session_id`, `pid`, and expected terminal state.
3. Never execute `--force`, `--delete-branch`, or direct PR merges (especially under `keelstack = true`) outside explicit, human-confirmed exceptions.
4. Always fail closed; never automatically retry a write whose outcome is unsure (`checking` state).
5. Secrets pass only via stdin or OS keychain; never logged, never stored in SQLite, and never serialized into `Board` snapshots.
6. Local web server binds strictly to `127.0.0.1`; remote/mobile surfaces require HTTPS, a passkey session, and CSRF protection.

---

## 6. Rust Workspace & Module Layout

```text
neil/
├── Cargo.toml                  # Workspace root
├── rust-toolchain.toml         # Pinned Rust toolchain (note: Zig required for libghostty-vt-sys)
├── crates/
│   ├── neil-core/              # Domain types, neil.toml loader, Layered Prompt Compiler, event bus
│   ├── neil-storage/           # SQLite (WAL) schema, migrations, sessions, events, overlay repos
│   ├── neil-vt/                # Safe wrapper over libghostty-vt (VT grid, RenderState, HTML fmt for the web surface)
│   ├── neil-backend/           # SessionBackend trait: CloudCliBackend (v0.1), DirectApiBackend (v0.4)
│   ├── neil-rules/             # CEL evaluator, [flow.*] classifiers, [[attention]], neil explain
│   ├── neil-board/             # Pure Board builder, [group.*] placement, [overlay], [surface.*] Gate
│   ├── neil-runner/            # Deny-by-default runner, CAS [write.*] verifier, PTY guard, redactor
│   ├── neil-orchestrator/      # Parent-child tree, 15-min watchdog, auto-archiver, concurrency queue
│   ├── neil-github/            # Repo routing, review flow rules, optional keelstack/bosun policy
│   ├── neil-bridge/            # CommBridge trait: SlackBridge (Webhook + Socket Mode), OS notify
│   └── neil-ui/                # View-models, key registry, [[bind]]/[[wizard]] (shared by the TUI and the web surface)
└── apps/
    └── neil-desktop/           # Binary entry point (terminal UI + CLI subcommands: spawn, explain, open, config check)
```

### Core Trait Boundaries

```rust
// crates/neil-backend/src/lib.rs
#[async_trait::async_trait]
pub trait SessionBackend: Send + Sync {
    async fn spawn(&self, spec: SessionSpawnSpec) -> Result<SessionHandle>;
    async fn send_input(&self, id: SessionId, bytes: &[u8]) -> Result<()>;
    async fn resize(&self, id: SessionId, cols: u16, rows: u16) -> Result<()>;
    async fn terminate(&self, id: SessionId) -> Result<()>;
}

// crates/neil-bridge/src/lib.rs
#[async_trait::async_trait]
pub trait CommBridge: Send + Sync {
    fn channel_kind(&self) -> &'static str; // "slack", "discord", "os_notify"
    async fn send_event(&self, event: &OrchestratorEvent) -> Result<Option<ExternalThreadId>>;
    async fn listen_replies(&self, tx: mpsc::Sender<InboundReply>) -> Result<()>;
}
```

---

## 7. Data Models (SQLite WAL)

```sql
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE sessions (
    id              TEXT PRIMARY KEY,          -- ULID
    parent_id       TEXT REFERENCES sessions(id),
    title           TEXT NOT NULL,
    repo_key        TEXT NOT NULL,             -- Matches [[repos]].key in neil.toml
    cloud_env_id    TEXT NOT NULL,             -- Claude Cloud environment ID
    backend_kind    TEXT NOT NULL DEFAULT 'cloud_cli',
    model           TEXT NOT NULL,             -- "opus" | "sonnet" | "haiku"
    branch_name     TEXT,                      -- Shared feature branch for single-PR convergence
    status          TEXT NOT NULL,             -- spinning_up | running | needs_input | compact_recommended | completed | failed | archived
    light           TEXT NOT NULL DEFAULT 'grey',
    context_pct     INTEGER,
    last_output_at  INTEGER NOT NULL,
    created_at      INTEGER NOT NULL,
    archived_at     INTEGER                    -- Set immediately when child finishes
);

CREATE TABLE session_events (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id      TEXT NOT NULL REFERENCES sessions(id),
    kind            TEXT NOT NULL,             -- spawned | watchdog_ok | watchdog_stalled | compact_suggested | decision_needed | child_archived | pr_updated
    payload_json    TEXT NOT NULL,
    created_at      INTEGER NOT NULL
);

CREATE TABLE pr_trackers (
    session_id      TEXT PRIMARY KEY REFERENCES sessions(id),
    repo_slug       TEXT NOT NULL,             -- owner/name
    pr_number       INTEGER NOT NULL,
    pr_url          TEXT NOT NULL,
    head_sha        TEXT NOT NULL,
    keelstack_mode  INTEGER NOT NULL DEFAULT 0,
    stage           TEXT NOT NULL,
    checks_state    TEXT NOT NULL,             -- pending | green | failing
    auto_merge_set  INTEGER NOT NULL DEFAULT 0,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE comm_threads (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    session_id      TEXT NOT NULL REFERENCES sessions(id),
    bridge_kind     TEXT NOT NULL,             -- "slack"
    channel_id      TEXT NOT NULL,
    thread_ts       TEXT NOT NULL,
    UNIQUE(session_id, bridge_kind)
);

CREATE TABLE user_overlay (
    item_key        TEXT PRIMARY KEY,          -- e.g., "session:<ulid>" or "pr:org/repo#42"
    pinned          INTEGER NOT NULL DEFAULT 0,
    hidden_until    INTEGER,
    snoozed_until   INTEGER,
    folded          INTEGER NOT NULL DEFAULT 0,
    seen_token      TEXT,                      -- e.g., last seen head_sha or event_id
    followed_until  INTEGER,
    updated_at      INTEGER NOT NULL
);
```

---

### Activity kinds (`neil_core::kind`, migration 0032)

An activity's kind is one row of `KINDS` (`kind`, stored string, label, mark, `add` letter,
`origin` Derived | Direct | Hidden, `polled`, `can_need`, `parent_of_sessions`, `item`). The
TUI adds one `KindView` per kind (`views/lanes/kinds/<kind>.rs`); `view_of` is the only
`match` on the kind. Polled rows keep their last state in `activity_state(activity_id, state,
needs, text, url, facts, read_at)` with eight states `open running ok failed waiting done
closed unknown` (`○ ◔ ✓ ✗ ? ● ⊘ …`); item kinds keep their work spec in
`activity_spec(activity_id, spec)`, JSON without secrets or environment. Plans add item rows
with one generic step `add_item`.

## 8. Configuration Schema (`~/.config/neil/neil.toml`)

```toml
[global]
default_backend = "cloud_cli"
max_concurrent_sessions = 5
watchdog_interval_secs = 900       # 15 minutes
auto_archive_finished_children = true

[light]
rank = ["red", "blue", "yellow", "unknown", "pending", "green", "grey"]

[thresholds]
stall_secs = 600                   # Flag silent running session after 10m
context_compact_pct = 75           # Trigger /compact suggestion
thread_stale = "4h"
idle_nudge = "3d"
budget_hot_pct = 90

[overlay]
hide_keep = "14d"
follow_keep_auto = "7d"
follow_keep_hand = "14d"
wake_on = ["red", "new_mention"]

[prompts]
base_preamble = """
If possible split the work in different dedicated sessions with reasonable models
that analyze/perform/implement their work. In each session use the superpowers and
caveman skills, always use subagent approach with reasonable models. Be max token
efficient, only write what is really needed. Keep the context in mind and let me
know if compact should be done. As soon as a child session is finished, archive it.
Eventually everything must result in one PR.
"""
child_preamble = """
You are a scoped child session. Implement only your assigned slice on the shared
branch, run targeted verification, report concise results, and exit cleanly.
"""

[[environments]]
id = "env_01JXYZ_RUST_CLOUD"
name = "rust-core-cloud"
description = "Rust toolchain, Zig, cargo-nextest, GitHub proxy"

[[repos]]
key = "api-core"
slug = "org/api-core"
default_branch = "main"
cloud_env = "env_01JXYZ_RUST_CLOUD"
default_model = "sonnet"
orchestrator_model = "opus"
responsibility = "Core Rust services, database migrations, and HTTP/RPC contracts."
keelstack = true

[repos.review_flow]
strategy = "single_cohesive_pr"
require_reviewer_subagent = true
required_checks = ["ci-ok", "risk-check", "review-verdict", "main-open"]
allow_auto_merge_flag = true       # Permits `gh pr merge --auto`, never direct merge

# --- Stage 1: Sources & State Machine ---
[[source]]
id = "prs"
kind = "cmd"
cmd = ["gh", "api", "graphql"]
every = "60s"
timeout = "20s"
needs = ["gh"]
on_error = "keep"
keep_for = "5m"

[[state]]
id = "permission"
light = "red"
when = 'ev.name == "Notification" && ev.type == "permission_prompt"'

[[state]]
id = "compact_recommended"
light = "blue"
when = 'ev.context_pct >= 75'

[[state]]
id = "idle"
light = "grey"
when = 'ev.name == "Stop"'

# --- Stage 2: Classifiers & Attention ---
[flow.pr]
stages = ["draft", "review", "approved", "merged", "done"]

[[flow.pr.problem]]
id = "ci_red"
when = "ci_failed"
light = "red"
text = "CI red"

[[attention]]
id = "review_me"
item = "pr"
when = "!mine && review_requested && my_review != 'APPROVED'"
rearm = "head_sha"

[[queue]]
id = "needs-me"
when = "light == 'red' || unread"
next_key = "g"

# --- Stage 3: Placement & Surfaces ---
[group.pr]
by = ["pinned_move", "parent_session", "branch==head"]
else = "Other PRs"

[surface.web]
auth = "key"
bind = "127.0.0.1"
verbs = ["dismiss"]

[surface.remote]
auth = "passkey"
tls = true
poll = "5s"
verbs = ["permission.allow", "permission.deny", "line.send", "bosun.approve"]
redact = ["plan.text", "question.text"]

[[web.view]]
id = "ship-log"
from = "prs"
where = "stage in ['merged', 'done']"
group_by = "day"
window = "14d"

# --- Stage 4: Bindings, Wizards & CAS Writes ---
[[wizard]]
id = "new-session"
key = "o"
verb = "session.spawn"
steps = [
  { choice = "repo", from = "repos" },
  { choice = "model", of = ["haiku", "sonnet", "opus"] },
  { text = "goal", optional = false }
]

[write.review]
op = "gh.review"
token = "head_sha"
gates = ["same_pr", "open", "head == seen", "waiting_on_me"]
unsure = { state = "checking", clears = "head_changes" }

# --- Communication Bridge ---
[bridges.slack]
enabled = true
mode = "socket_mode"               # "webhook" or "socket_mode"
channel_id = "C0123456789"
bot_token_env = "NEIL_SLACK_BOT_TOKEN"
app_token_env = "NEIL_SLACK_APP_TOKEN"
notify_on = ["decision_needed", "compact_suggested", "watchdog_stalled", "pr_ready", "failed"]
```

---

## 9. UX Layout & Rendering Pipeline

A cell-based terminal UI (`crates/neil-tui`) over the view-models of `neil-ui`. No file tree, no code editor: pure mission control. The GUI window of v0.1 to v0.4 (dioxus-native / blitz) was removed in TUI plan phase 5. What `neil` shows today, its panes, layout classes and keys: [UX.md](UX.md). The decisions: [design/tui/](design/tui/).

### Layout

The Stage: a one-row Line (what waits, fleet counts), one pane for the oldest item that needs you (Triage) or one to three panes (Focus), full-screen lists (lenses), a left column with the fleet tree and a facts column with the PR and review inspector. Columns that do not fit become overlays (under 100 columns one pane).

### Terminal Pane Rendering
A session's terminal is a `neil-vt` grid painted into a pane as cells; Neil owns the loop and no tmux or external terminal is involved. Keys go to the session as xterm bytes in terminal focus, except the `Ctrl+g` prefix and `Ctrl+Q`.

### Default Keyboard Flows
* `Cmd/Ctrl + K` or `o`: Launch Wizard (Repo → Model → Cloud Env → Goal).
* `g`: Jump to next item in the `needs-me` attention queue.
* `u`: Toggle unread / needs-me filter.
* `y` / `n` / `Enter`: Guarded answer to an active permission/decision prompt.
* `i`: Guarded free-text line send (requires matching `session_id`, `pid`, and idle state).
* `t` (or a click on the terminal): terminal focus, every key goes to the session's PTY as
  xterm bytes (local sessions only, `Orchestrator::send_keys`); `Ctrl+g` `Esc` leaves it.
* `Alt+T` / `Alt+X` / `Alt+1..5` / `Alt+H`: plain shells of the selected session as tabs
  beside the agent terminal, and their command history (docs/SHELLS.md). 4 shells per
  session, 16 in all; commands only, redacted, local db (`shell_commands`).
* `Cmd/Ctrl + Shift + C`: Send `/compact` to focused session.
* `Cmd/Ctrl + Shift + A`: Toggle archived child sessions drawer.

---

## 10. Phased Implementation Roadmap

Build incrementally—prove the core loop before generalizing the ingest engine.

> Historical roadmap: the rows that name Blitz, Cascivo or Vello describe the removed GUI. The UI is now the terminal UI.

| Phase | Scope | Concrete Deliverables |
| :--- | :--- | :--- |
| **Phase 1 (v0.1)**<br>*Foundation* | Pure-Rust shell + `claude --cloud` PTY + `libghostty-vt` | Cargo workspace setup; `CloudCliBackend` via `portable-pty` with `--cloud` & environment ID injection; `neil-vt` HTML snapshot renderer inside Blitz + Cascivo; SQLite WAL store; `neil.toml` loader (thresholds, prompts, repos, `keelstack` flags); Left Rail multi-session switcher; `Cmd/Ctrl+K` launcher. |
| **Phase 2 (v0.2)**<br>*Orchestrator & Rules* | Parent-child tree, 15-min watchdog, CEL rules & `explain` | Layered Prompt Compiler; `neil spawn` helper for child sessions with model selection & concurrency queue; automatic child archiving on completion; 15-minute Tokio watchdog (stall, decision, `/compact`); `neil-rules` (`cel-interpreter`) for `[flow.*]` stages/problems and unified `[[attention]]` / `[[queue]]`; `neil explain` & `neil config check`. |
| **Phase 3 (v0.3)**<br>*Guards, Slack & Surfaces* | CAS writes, `keelstack`, Slack bridge & multi-surface | `neil-runner` deny-by-default runner + CAS `[write.*]` verifier + PTY session/PID guard; unified `[[bind]]` & `[[wizard]]` table; `neil-github` with `keelstack = true` (`bosun` gates, `gh pr merge --auto` only); `SlackBridge` (Webhook + bidirectional Socket Mode) + OS notifications; `neil-board` single `Gate` for Local Web (`127.0.0.1`) & Remote/Mobile passkey surface. |
| **Phase 4 (v0.4)**<br>*Generic Ingest & 60fps* | Full `[[source]]` engine, Vello VT & Direct API | Generic `[[source]]`, `[item.*]` normalizer, and declarative `[group.*]` placement engine; direct Vello canvas renderer for `libghostty-vt`; `DirectApiBackend` implementing `SessionBackend`; additional `CommBridge` adapter (Discord/Matrix); cross-platform packaging (Linux AppImage/RPM, macOS `.app`, Windows `.msi`). |

---

## 11. Key Risks & Mitigations

| Risk | Mitigation |
| :--- | :--- |
| **`libghostty-vt` pre-1.0 churn & Zig build dependency** | Pin exact crate/commit versions; isolate all FFI inside `neil-vt`; document Zig version in `rust-toolchain.toml` / Nix flake. |
| **Blitz beta edge cases (focus/clipboard)** | Keep layout flat and declarative with Cascivo primitives; intercept terminal key events at the window/shell level before Blitz dispatch. |
| **`claude --cloud` CLI flag or output changes** | Confine all CLI flags and output parsers to `neil-backend` with unit-tested terminal snapshot fixtures. |
| **Parallel cloud session rate limits** | Enforce `max_concurrent_sessions` with a FIFO queue in `neil-orchestrator` and default child sessions to lighter models (`haiku`/`sonnet`). |