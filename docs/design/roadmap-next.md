# Roadmap: next ideas for Neil

Status: research, 2026-12-04, on commit `f9a9a3a`. No Rust code was changed.
Method: five read-only research passes (blocking audit, multi-instance audit, cloud loop and
usage sources, plugin host, web research), a static read of the public `claude` CLI binary
(2.1.336), and measurements in a shared 4-core cloud container.
Marks: **[code]** read in this repository, **[bin]** seen as text in the public CLI binary,
**[doc]** in Anthropic's public documentation, **(unverified)** must be confirmed on the
user's machine with a real login before code is written.

Goal: Neil is the one hub for a developer's agents (Claude), source code (GitHub) and
communication (Slack). It is very easy to use, fast, and it never blocks another process.

Session S17 edits the cloud and UI code at the moment. Every session below that touches
`cloud_api*`, `cloud_host.rs` or `crates/neil-ui` starts after S17 is merged.

## 1. Ranked ideas

Value and cost: S / M / L. Rank = user value against cost and risk.

| # | Idea | Value | Cost | Risk | Section |
|---|---|---|---|---|---|
| 1 | Never block: PTY drain, notifications, UI-thread database calls | L | M | Low | 3 |
| 2 | Usage and limits: 5-hour and 7-day windows, reset times, forecast | L | M | Medium (data source is unverified) | 5 |
| 3 | Cloud to local loop: read the request, run it in a Neil terminal, hand the result back | L | L | Medium (return channel) | 4 |
| 4 | Performance budget: release profile, smaller binary, idle wakeups, CI gates | M | S | Low | 2 |
| 5 | One Neil instance per profile (`--instance`) | M | S | Low | 6 |
| 6 | Limit-aware queue: hold new sessions when a limit is hit, start them at the reset | M | S (after 2) | Low | 8 |
| 7 | Plugin API v2: connectors with brokered HTTP, secrets, polling and feed events | L | L | Medium (security surface) | 7 |
| 8 | One "needs me" queue over agents, GitHub and Slack | L | M | Low | 8 |
| 9 | PR to session actions: "fix CI", "address review" from the PRs view | M | S | Low | 8 |
| 10 | Search everything from the palette (sessions, PRs, feed, diary) | M | M | Low | 8 |
| 11 | Deep links and a global entry (`neil://`, `neil open`) | S | S | Low | 8 |
| 12 | Local worktree manager for local sessions | M | M | Medium (touches repositories) | 8 |
| 13 | Performance overlay in the app (frame time, RSS, wakeups) | S | S | Low | 8 |

Files touched are given in each section and again in the session split (section 9).

## 2. Performance baseline and plan

### 2.1 Measured baseline

Machine: shared cloud container, 4 cores, 15 GiB, Linux 6.18, rustc 1.97, commit `f9a9a3a`.
Numbers from a shared machine vary; measure again on the release runners before a budget is set.

| What | Value | How |
|---|---|---|
| Release binary, headless (`web, os-notify, plugins`) | 58.7 MB, 42.5 MB after `strip` | `cargo build --release --locked -p neil-desktop` |
| `.text` / `.eh_frame` + except tables / `.rodata` | 31.3 MB / 5.6 MB / 2.4 MB | `size -A` |
| Largest code by crate (symbol sizes) | wasm stack about 9 MB (cranelift 4.9, wasmtime 2.9, wasmparser 1.0, regalloc2 0.4, pulley 0.4), `toml` 1.7, `neil` 1.7, tokio 1.1, zbus 0.6 | `nm --size-sort` |
| Clean release build, headless | 6 min 25 s | 4 cores |
| Start: `neil --version` | 4.5 ms median (3.7 min), 20 runs | wall clock |
| Start: `neil config path` | 5.4 ms | |
| Start: `neil ledger --json` / `neil sessions list` (opens the DB) | 11.2 ms / 10.3 ms | empty data dir |
| `neil doctor --json` | 1.14 s | runs sub-process probes |
| Idle RSS, headless host, no sessions | 23.1 MB, 5 threads | `/proc/<pid>/status` after 4 s and after 24 s |
| Idle CPU, headless host, no sessions | 1 tick (10 ms) in 20 s | `/proc/<pid>/stat` |
| GUI binary, GUI start, GUI RSS, frame time | see 2.2 | |

Existing criterion numbers (docs/BENCHMARKS.md, same class of machine) stay the baseline for
the hot paths: frame view-model at 2000 sessions about 0.5 ms (budget 2 ms), `probe` 0.23 ms,
`list_sessions` at 2000 sessions 1.7 ms, `append_event` 0.012 ms, plugin event 0.6 µs.

### 2.2 GUI numbers

Build: `--no-default-features --features "gui,web,keychain,plugins,os-notify"`, run as
`neil --foreground demo` (scripted live sessions) under Xvfb 1600x1000 with Mesa's software
Vulkan (lavapipe). No GPU, so these are not numbers for real hardware.

| What | Value |
|---|---|
| Release binary with the GUI | 115.5 MB, 84.2 MB after `strip` |
| Clean release build with the GUI | 11 min 4 s (4 cores) |
| Process start to window mapped | about 0.2-0.3 s (polled each 100 ms) |
| RSS after 10 s and after 30 s, demo fleet | 248 MB (anonymous 91 MB, file-backed 134 MB, shared 24 MB); stable |
| Threads | 37 |
| CPU with the demo fleet running | 13 % of one core (262 ticks in 20 s), software rasteriser, sessions animating |
| Frame time | not measured: there is no frame timer in the app (idea 13) and no GPU here |

The GUI doubles the binary (the renderer, wgpu, fonts, the HTML/CSS engine). The file-backed
134 MB is mostly the mapped binary and the software Vulkan driver; a smaller binary lowers
it directly. 37 threads against 5 headless: tokio workers per core, wgpu and rayon pools.

### 2.3 Findings

* **No `[profile.release]` exists** [code: `Cargo.toml`, `release-build.yml`]. Releases use the
  Cargo defaults: `opt-level = 3`, no LTO, 16 codegen units, unwind, not stripped. This is the
  cheapest large win.
* **The wasm compiler ships in the binary** [code: `crates/neil-plugin/Cargo.toml:19`,
  features `cranelift`, `parallel-compilation`]. About 9 MB of code. The host already keeps a
  precompiled `plugin.cwasm` cache (`host.rs:350-365`). Cranelift is needed only at
  `neil plugin install` / first start after a change.
* **The async runtime uses one worker per core** [code: `apps/neil-desktop/src/main.rs:41`,
  `#[tokio::main]`]. Neil's load is I/O; 2 workers are enough and lower RSS and wakeups.
* **Fixed-interval loops** [code]: UI loop 40 ms (`crates/neil-ui/src/gui/app.rs` near 635),
  orchestrator pump 200 ms (`orchestrator.rs:1777`), config watch 1 s (`main.rs` near 537, and
  a file read each second on the UI thread, `app.rs` near 358), feed 15 s, ledger 60 s. No
  backoff when the window is hidden or nothing runs.
* **Per-tick work that grows with session age**: see section 3 (`events_since(id, 0)`).
* The dioxus-native window uses the wgpu Vello renderer. The CPU renderer is not wired for
  desktop in 0.7 (web research, not measured). GPU driver memory dominates GUI RSS on many
  stacks, so the GUI memory budget must be measured on real hardware, not under Xvfb.

### 2.4 Plan

| Step | Change | Expected | Files |
|---|---|---|---|
| P1 | `[profile.release]`: `lto = "fat"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"` only after a check that nothing relies on unwinding (the plugin host threads and `spawn_blocking` joins must be checked); `opt-level = 3` for `neil-vt`, `neil-rules`, `neil-board`, `"s"` for the rest by `[profile.release.package.*]` | 58.7 MB to about 25-30 MB (estimate; strip alone gives 42.5 MB measured) | `Cargo.toml` |
| P2 | Plugin compiler out of the default binary: feature `plugin-compile` (cranelift) off by default; `neil plugin install` compiles with a helper binary `neil-plugin-compile` shipped next to `neil`, or with pulley as the no-JIT fallback. Decision D4 | about 6-8 MB less | `crates/neil-plugin/Cargo.toml`, `host.rs`, `apps/neil-desktop/Cargo.toml` |
| P3 | Tokio: explicit runtime, `worker_threads(2)`, `max_blocking_threads(8)`; wasmtime `Engine` made on first plugin use | lower RSS, fewer threads | `apps/neil-desktop/src/main.rs`, `plugin.rs` |
| P4 | Allocator test: system (now) against mimalloc, measured RSS and frame time with 20 / 200 sessions; keep the system allocator with `M_ARENA_MAX=2` if mimalloc does not win | data first | `apps/neil-desktop/Cargo.toml`, `main.rs` |
| P5 | Idle: the config watch uses file notifications; the UI loop sleeps until the next bus event or key when no session is live and the window is not focused; pollers use backoff with jitter and stop while the machine sleeps | near zero wakeups at idle | `gui/app.rs`, `main.rs`, `hub/feed.rs` |
| P6 | SQLite: a second read-only connection for the UI (section 3), `cache_size` and `mmap_size` set on purpose | no UI stall, bounded RSS | `crates/neil-storage/src/db.rs` |
| P7 | CI budget job `perf`: binary size (fail above budget), `neil --version` and `neil sessions list` start time, idle RSS and wakeups of the headless host with 0 / 20 / 200 scripted sessions (`neil demo` data without a window), results as an artifact and in the job summary; `cargo bloat --crates` in the summary | regressions fail the PR | `.github/workflows/bench.yml`, `scripts/perf-baseline.sh`, `docs/BENCHMARKS.md` |

Proposed budgets (to confirm on the release runner): binary 30 MB headless and 60 MB with the GUI,
`--version` 20 ms, DB-opening command 50 ms, headless idle RSS 30 MB, idle CPU below 0.1 % of
one core, frame view-model 2 ms at 2000 sessions (exists).

## 3. Audit: blocking (requirement 7)

Rule to hold: no call on the UI thread or in the orchestrator loop may wait on a disk, a
sub-process, a socket or a lock held by another process; and Neil must never make `claude`,
`git` or a second Neil wait.

### 3.1 Findings

| # | file:line | What blocks whom | Sev. | Fix |
|---|---|---|---|---|
| B1 | `crates/neil-backend/src/pty.rs:164`, `:214-217` | PTY output channel is bounded (256 chunks of 4 KiB). `blocking_send` parks the reader thread when it is full; the reader stops reading; `claude` blocks on its next write. Neil's backpressure reaches the CLI. | High | The reader never blocks: feed the terminal engine in the reader thread, or use a ring buffer that coalesces. |
| B2 | `crates/neil-orchestrator/src/orchestrator.rs:1773-1783`, `tick` at `:1570-1693` | `pump_all` and `tick` share one loop iteration. A slow `tick` stops the drain of every session, which fills B1. | High | Pump in its own task; `tick` in another. |
| B3 | `crates/neil-bridge/src/notify.rs:579-597`, `:732`, `:764` | `notify_rust … show()` is a D-Bus round trip with no timeout. It is awaited from `emit` (`orchestrator.rs:966`) inside `tick`. A hung notification daemon stalls B2, then B1. Only the `notify-send` fallback has a timeout (`:654`). | High | `tokio::time::timeout(5 s)`; send notifications from a detached task fed by a bounded channel that drops. |
| B4 | `crates/neil-ui/src/gui/app.rs` near `:319-327`, `:612-625` | Synchronous database calls on the UI thread on each bus event and at 1 Hz and 4 Hz (`views`, `build`, `resume_entries`, `detail`, `why`). `apps/neil-desktop/src/wire.rs:709` `views()` runs N+1 queries. | High | Build in `spawn_blocking`, publish through a signal, as `load_view` (`app.rs:123`) already does. |
| B5 | `apps/neil-desktop/src/wire.rs:849` | `detail` loads the whole event log of the selected session (`events_since(id, 0)`), then keeps 40. Four times a second, on the UI thread, under the DB mutex. Cost grows with session age. | High | `ORDER BY id DESC LIMIT 40` in storage; cache by the highest event id. |
| B6 | `crates/neil-storage/src/db.rs:29`, `:154-169` | One `Arc<Mutex<Connection>>` for the whole app, `busy_timeout` 5000 ms. When another process holds the write lock (a `neil` CLI call, a backup), a write waits up to 5 s with the mutex held; every reader, the UI included, queues behind it. | Med | A read-only connection for UI reads (WAL allows it); short busy timeout on the UI path; write retries outside the mutex. |
| B7 | `crates/neil-orchestrator/src/orchestrator.rs:1735-1745`, `:989` | `auto_archive` reads the full event log of each child session on each tick; `pending_question` reads a full log. | Med | A query for the last event of a kind. |
| B8 | `crates/neil-orchestrator/src/orchestrator.rs:1578-1618` | The global `live` mutex is held while all sessions are pumped and probed. UI calls (`term`, `input_modes`, `live_vt` `:1503`, `vt_search`) wait behind it. | Med | Take the handles under the lock; pump and probe outside it. |
| B9 | `crates/neil-ui/src/clip.rs:55-92`; callers `gui/app.rs:977`, `textfield.rs:199`, `integrations.rs:668`, `capabilities.rs:226` | Clipboard copy on the UI thread: a blocking `write_all` to the helper and up to 40 x 50 ms of `try_wait`. A freeze of up to 2 s. | Med | All callers through `spawn_blocking` (some already are, `app.rs:872`). |
| B10 | `crates/neil-backend/src/pty.rs:295`, `tree.rs:10-14` | `terminate()` runs `ps -A` with no timeout on the caller's thread. | Med | Read `/proc` on Linux; elsewhere `spawn_blocking` with a timeout. |
| B11 | `crates/neil-orchestrator/src/orchestrator.rs:1475-1484` (from `app.rs` near 551) | History search copies 2000 lines of scrollback under the terminal mutex on the UI thread while a query is set. | Low | Debounce; run off-thread; only when the output generation changed. |
| B12 | `crates/neil-ui/src/clip.rs:135-150` | Paste reads the helper to the end with no timeout (off the UI thread, so a leaked thread and a stuck paste). | Low | Read with `recv_timeout`, then kill; the pattern is in `neil-core/src/onboard/probe.rs:95-150`. |
| B13 | `apps/neil-desktop/src/sessions.rs:51`, `:102-112` | `neil sessions resume` holds the exclusive app lock while it waits for a line on stdin. The GUI cannot start in that time ("already running"). | Low | Ask first, lock after. |
| B14 | `apps/neil-desktop/src/main.rs:819`, `web.rs:705` | A failed web bind is lost in a dropped task. The web page is dead without a message. | Low | Report the error; fall back to an ephemeral port (section 6). |
| B15 | `crates/neil-storage/src/backup.rs:196-206` | Online backup restarts when another connection writes. On a busy app it can repeat for a long time and hold a WAL snapshot (uncertain, not tested). | Low | Bound the retries or use `VACUUM INTO`. |
| B16 | `crates/neil-runner/src/shape.rs:609`, `exec.rs:90-98` | `git status` takes `.git/index.lock` and can make the user's own `git commit` fail. The shape is used by tests only today. | Low | Force `GIT_OPTIONAL_LOCKS=0` in `ProcessExec::from_env` before the shape goes live. |
| B17 | `crates/neil-orchestrator/src/cloud_follow.rs` near `:316` | A synchronous `read_dir` of `~/.claude/projects/<dir>` per tick while a teleport is pending. | Low | Acceptable; move to `spawn_blocking` if large. |
| B18 | `gui/app.rs` near `:635`, `:358`; `orchestrator.rs:1777`; `main.rs` near `:537` | Fixed-interval polling, about 30 wakeups a second with no sessions in the GUI; a file read per second on the UI thread. | Low | Section 2.4, P5. |
| B19 | `crates/neil-orchestrator/src/orchestrator.rs` `Pump` | Found by CI after B1/B2/B8: the backend coalesces output into 256 KB chunks; the pump fed a whole chunk per hold of the terminal mutex, and each UI read (`input_modes`, `vt_html` via `live_vt`) fed up to 256 KB itself first. Beside a flood a UI read took up to 1 s on a debug-built 2-core runner. | High | Fixed: at most 8 KB fed per lock hold, the pump yields between slices; a UI read feeds one slice only when no more is waiting, and while the pump holds the terminal `vt_html` / `input_modes` answer with the last value read (`Shown`), so they never wait for the parser; the live HTML is rendered once per screen generation. `never_block.rs` bounds each UI call at 250 ms and names the slowest. |

B1 + B2 + B3 form one chain: a hung notification daemon can stop every `claude` session Neil
hosts. This is the first item to fix.

### 3.2 Checked and safe

* App lock: `try_lock`, a second instance fails at once with a message
  (`crates/neil-storage/src/backup.rs:343-349`, `apps/neil-desktop/src/main.rs:503-516`). The
  descriptor is close-on-exec, so `claude` does not inherit it.
* DB use-lock: `try_lock_shared` on open (`db.rs:134-136`); `restore` uses `try_lock` and
  returns `InUse` (`backup.rs:260`). WAL, `synchronous = NORMAL` (`db.rs:154-163`).
* PTY input: a writer thread per session, a 4 MB queue, `send` never blocks
  (`pty.rs:15-66`, `:232-246`).
* Sub-processes have timeouts or `kill_on_drop`, a null stdin and capped output:
  `neil-runner/src/exec.rs:116-148`, `neil-tools/src/run.rs:233-306`,
  `neil-workflow/src/proc.rs:67-100`, `neil-subscribe/src/connector.rs:320-346`,
  `neil-narro/src/cli.rs:75-125`. `GIT_TERMINAL_PROMPT=0`, `GH_PROMPT_DISABLED=1` are forced.
* `~/.claude`: Neil reads only. It writes no settings, credentials or `~/.claude.json`.
* HTTP clients have timeouts (`neil-update/src/lib.rs:344-349`, `neil-anu/src/client.rs:145-147`).
* Plugins run on their own threads with epoch deadlines and `try_send`.
* No `std::sync::Mutex` guard held across an `.await` was found.

## 4. Cloud sessions that work with the local machine (requirement 3)

Example: a cloud session says "run `npm login` on your machine and tell me the result".

### 4.1 Channels that exist

| Step | Channel | State |
|---|---|---|
| Detect | `cloud_api` source: one `claude -p --input-format stream-json` helper per login, each 60 s; `summary.status_category` (`blocked`, `waiting`), `summary.needs_action`, `worker_status = requires_action` map to `cloud_waiting` [code: `crates/neil-core/src/cloud_api.rs:380-399`, `apps/neil-desktop/src/cloud_api_source.rs:285-302`] | Works. Latency up to 60 s. No push on this route. |
| Detect, the text | `summary.status_detail`, `external_metadata.recap`, `pending_action` are in the row but are dropped [code: `cloud_api.rs:221`; named in `cloud-api.md:96`] | Small change. |
| Read | `get_cloud_session_transcript` request builder exists and is tested, but nothing calls it [code: `cloud_api.rs:45-65`; `Host::ask` is generic, `cloud_host.rs:132`] | Small change. Entry shape verified by the probe (see 4.3); the shape of a *waiting* entry is still open. |
| Read, live | `claude --cloud <id>` in a PTY [code: `cloud_follow.rs:33`] | Works where the account allows attach. Probe: `--cloud` is listed by the CLI; a real attach was not tried (unverified for the account). |
| Run locally | No user terminal exists. `PtyHost` runs only `claude` and `opencode` [code: `crates/neil-backend/src/pty.rs:79`]. `neil-runner` shapes, `neil-tools` and the workflow `exec` step have no TTY and no stdin, so `npm login` does not fit. | New. |
| Return | The CLI control channel has no "send a message to a cloud session" request [bin: only `list_`, `get_`, `get_…_transcript`, `update_cloud_session`]. | Missing. |
| Return, R1 | **Remote Control** [bin: `subtype:"remote_control"`, `claude remote-control`]: the user's machine serves a folder; the cloud session asks to attach and then runs its commands on that machine itself. The result returns without a copy step. Anthropic's supported cloud to local channel. | Verified: `claude remote-control` exists (flags `--capacity --continue --name --permission-mode --remote-control-session-name-prefix --session-id --settings --spawn`). Whether the account may serve a folder is not tried. Best fit. |
| Return, R2 | `claude --cloud <id>` attach PTY plus the guarded `send_line` [code: `orchestrator.rs:1163`, `guard.rs:76`] | Account-gated. One line, 4 KiB. |
| Return, R3 | Copy the redacted result and open the session on claude.ai | Always works. Manual. |
| Rejected | Direct `POST /v1/code/sessions/{id}/events` with the CLI's token (Neil would read a subscription token; `cloud-api.md` Route B). A result file pushed to a branch (a side effect in a shared repository). | Not offered. |

### 4.2 Design

1. **Detect.** Keep `status_detail`, `recap` and `pending_action` (cleaned with `clean_text`,
   redacted) in `CloudSession` and in the `session.cloud_status` event. For a row in
   `cloud_waiting`, fetch the last transcript page once, when the row is opened or shown in
   the inbox. Do not poll transcripts.
2. **Classify.** A `cloud_waiting` row becomes a *local request* when the last assistant
   entry holds a fenced command block and words such as "on your machine" / "locally", or
   when it holds a ` ```neil-run ` block. Sessions that Neil starts get one sentence in their
   task prompt that asks for this block. No file is written to any repository, so other
   contributors see no change. The classification is a hint only: the user decides.
3. **Show.** The inbox card and the inspector show "Asks you to run locally", the question
   and the command text. Keys: `Enter` open the local terminal with the command pre-filled
   and not started; `o` open on claude.ai; `s` skip.
4. **Run.** New backend `ShellBackend` on the existing `PtyHost`: the user's `$SHELL` (login
   shell handling exists, `neil-core/src/local.rs:311`), working directory = the local
   checkout of the session's repository, checked by `SafeDir` / `local_roots`. Local surface
   only: the web surface cannot open or type into it. Cloud text is never executed by Neil:
   it is pasted into the prompt line and the user presses Enter. The terminal is a full
   terminal (the renderer in `gui/terminal.rs` is reused), so interactive commands work.
5. **Capture.** `Ctrl+Enter` in the terminal marks "this is the result": the output since the
   command started, from the terminal engine as plain text, without control sequences,
   through `Redactor`, cut to a size limit (first and last lines kept). A preview shows the
   exact text that leaves the machine. Echo-off input (passwords) never reaches the screen,
   so it is not in the capture.
6. **Return.** In order of what the login allows:
   * R1 Remote Control: Neil offers "Serve this folder to the session". It runs
     `claude remote-control` for the checkout in a Neil PTY and shows its permission
     prompts in the normal decision card. With R1 the cloud session can run the command
     itself, and steps 4-5 become "watch and approve". Steps 4-5 stay for commands a person
     must type (logins).
   * R2 attach: Neil sends the result with a new gate verb `SendCloud` (local surface, fresh
     guard, mandatory preview). The line sanitiser gets a multi-line mode for this verb.
   * R3: copy and open claude.ai. The card says which route is in use and why.
7. **Record.** Events `local_request.shown / run / returned` with lengths only, never the text.

### 4.3 Probe results (wave 0, enterprise login, CLI 2.1.336)

* Verified: the transcript read works (50 entries, `next_cursor` present). Entry types: `assistant`, `attachment`, `system`, `user`. Fields include `user:permissionDecision`, `user:toolUseResult`, `system:subtype`, and `assistant` `message.stop_reason` (`end_turn`).
* Verified: `claude remote-control` exists with the flags above. `--cloud`, `--teleport`, `--remote`, `--resume` are listed.
* Open: 200 sessions, 0 waiting at probe time, so the entry shape of a session that waits is unseen. Re-run `scripts/probe-cloud-loop.sh` while one session waits.
* Open: a real attach and a real Remote Control serve were not tried (the probe never does).

First step before code (done, see 4.3): `scripts/probe-cloud-loop.sh` on the user's machine (decision D1):
the transcript entry shape; if `claude remote-control` is offered for the login; if attach
is enabled.

Value L. Cost L (three sessions). Risk: the return route depends on the account.
Files: `crates/neil-core/src/cloud_api.rs`, `crates/neil-backend/src/cloud_host.rs`, new
`crates/neil-backend/src/shell.rs`, `apps/neil-desktop/src/cloud_api_source.rs`,
`crates/neil-board/src/gate.rs`, `crates/neil-runner/src/guard.rs`, new
`crates/neil-orchestrator/src/handoff.rs`, `crates/neil-ui` (`view.rs`, `gui/inspector.rs`,
`gui/terminal.rs`, `registry.rs`), `docs/CLOUD_FOLLOW.md`.

## 5. Token usage and limits (requirement 5)

### 5.1 Data sources

Today Neil has no plan-limit data [code: no hit for `rate_limit`, `five_hour`, `/usage`]. The
ledger keeps tokens per day (`usage_day`, migration 0008), which cannot give a 5-hour window.

| Rank | Source | What it gives | State |
|---|---|---|---|
| U1 | Control request `get_usage` on the helper Neil already runs for `list_cloud_sessions` [bin: `subtype:"get_usage"`, SDK method `usage_EXPERIMENTAL_MAY_CHANGE_DO_NOT_RELY_ON_THIS_API_YET`; also `get_status`] | The server's numbers for the login, on demand, with no session running. The CLI holds the token; Neil reads none. | Verified: works without a user message; envelope `success`, body is an object. **On an enterprise account `rate_limits.five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`, `seven_day_breakdown` and `pace` are all null.** Populated there: `rate_limits.spend.{percent, severity, enabled, used, limit, cap, disclaimer, can_purchase_credits, can_toggle}` and `rate_limits.extra_usage.{is_enabled, monthly_limit, used_credits, utilization, spend_limit_reached, currency, decimal_places, credits_can_pay, credits_ever_enabled, user_disabled}`, plus `rate_limits_available`, `member_dashboard_available`, `subscription_type`, `session.{total_cost_usd, …}`, `behaviors.session_usage`, `behaviors.day|week`. About 25 codename keys are null and unstable: ignore them. Marked experimental: parse leniently and degrade. Subscription (non-enterprise) shape is unverified. |
| U2 | Status line input [doc: `rate_limits.five_hour.used_percentage`, `.resets_at`, `rate_limits.seven_day.*`] | **Probe: does not work in print mode.** The user's command status line did not run under `claude -p`, so no `rate_limits` JSON was captured. Usable only inside an interactive session (unverified). Server numbers, refreshed while a session runs. Documented. | Neil passes a status line command to the sessions it starts through its own `--settings` object (it already merges one, `crates/neil-backend/src/cloud_cli.rs:14-32`). The user's settings files are not edited. The command writes the JSON to `<data_dir>/limits/<profile>.json` and then runs the user's own status line, if any. |
| U3 | `rate_limit_event` in stream-json [observed, not in the SDK reference]: `status` (`allowed`, `allowed_warning`, `rejected`), `resetsAt`, `rateLimitType` (`five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`, `overage`) [bin: the type names] | Verified: arrives in a normal turn. Observed `rate_limit_info.{status:"allowed", rateLimitType:"overage", resetsAt, isUsingOverage, overageInUse, overageStatus, overageResetsAt}`. **No utilization field**: it is a live signal (state change), not a gauge. | The helper reader drops all lines but `control_response` (`cloud_host.rs:116-118`): keep these too. Subscription and summary runs use `--output-format json` (`neil-subscribe/src/connector.rs:36`) and report a limit as a generic failure. |
| U4 | Local transcripts: per-message `timestamp` and `usage` [code: `ledger/parse.rs:41-60`] | An estimate of tokens in a rolling 5-hour and 7-day window, for local sessions on this machine only. No percentage: the plan's caps are not public. | New hourly table. Always labelled "estimate". |
| No | `GET api.anthropic.com/api/oauth/usage` with the user's OAuth token; `anthropic-ratelimit-unified-*` headers | Same numbers as U1. | Rejected: Neil would read the subscription token. Same rule as `cloud-api.md` Route B. |
| No | Scrape the `/usage` screen in a PTY | | Only as a last fallback; brittle. |

### 5.1a Probe results (wave 0)

* **Enterprise accounts have no 5-hour or 7-day windows.** Limits come from `spend.percent` and `spend.severity` plus `extra_usage`. The model in 5.2 needs a `spend` window kind (percent, severity, amounts in minor units with `exponent`) next to `five_hour` / `seven_day`; the pill shows spend percent for such logins.
* `get_status` answers `sections[].{title, rows[].{label, value}}`, all strings, display only: not parsed.
* The live signal is `rate_limit_event`; it has no utilization.
* The status line fallback is unusable in print mode.
* Still open: the `get_usage` shape for a subscription (Pro/Max) login, where the window fields should be populated. Run `scripts/probe-usage.sh` with such a profile (`--profile-dir`).

### 5.2 Model

`limits(profile, window, used_pct, status, resets_at, source, seen_at)`, one row per profile
and window (`five_hour`, `seven_day`, per-model weekly windows when present). Migration 0011.
`usage_hour(profile, hour, model, tokens…)` for U4. Each value carries its source and age.
The UI shows "as of 3 min ago" and turns grey when older than 15 minutes.

### 5.3 UI

* **Top bar pill**, per active profile: `5h 62% · 1h 40m` and `7d 31% · Thu 09:00`. Quiet
  below 75 %, amber from 75 %, red from 90 % or `rejected`. Click or `Ctrl+4` opens Ledger.
* **Ledger header**: one bar per window and profile, the reset time in local time and as a
  countdown, and a forecast from the last hour's burn rate: "at this rate the 5-hour limit
  is reached at 13:05, 50 min before the reset". No forecast when there is too little data.
* **Sessions**: a session stopped by a limit gets the state `limit_hit` with "resumes after
  14:20" instead of a generic failure.
* **Notifications** (kinds, off by default except the last): `limit_warn` (75 %),
  `limit_hit`, `limit_reset`.
* **CLI**: `neil usage [--json]`. The web surface shows the same pill, read only.
* Without data the pill reads `usage: unknown` with one line that says how to get it.
  Never zero.

Value L. Cost M. Risk: U1 is experimental; U2 is the documented fallback.
Files: new `crates/neil-core/src/limits.rs`, `crates/neil-core/src/ledger/parse.rs`, new
`crates/neil-storage/migrations/0011_limits.sql` and `src/limits.rs`,
`crates/neil-backend/src/cloud_host.rs` (keep `rate_limit_event`, `get_usage` request), new
`apps/neil-desktop/src/limits_cmd.rs`, `crates/neil-ui` (`view.rs`, `views/ledger/*`,
`gui/views/ledger.rs`), `crates/neil-bridge/src/notify.rs`,
`crates/neil-core/src/config/defaults.toml`, `docs/LEDGER.md`.

## 6. Audit: several instances, one per profile (requirement 6)

Verdict: **partly**. One window is built to show every profile
(`crates/neil-core/src/config/schema.rs:540`). A second plain `neil` exits with "Neil is
already running". Two instances work today only with one config file each that sets a
different `global.data_dir` and `surface.web.port`.

| file:line | Resource | With two instances | Fix |
|---|---|---|---|
| `apps/neil-desktop/src/wire.rs:61`, `crates/neil-core/src/config/schema.rs:14` | Data dir and `neil.db` | Global (`~/.local/share/neil`). No `--data-dir`, no environment variable. `--profile` does not change it. | `--instance NAME` / `NEIL_INSTANCE` |
| `crates/neil-core/src/config/narrow.rs:223` | `global.data_dir` | "Fixed by the first layer that sets it": `--config` cannot override the user file. | The instance directory takes precedence. |
| `apps/neil-desktop/src/main.rs:503-516`, `:618`, `:800` | `neil.lock` | Exclusive per data dir. The second GUI exits with a clear message. | Correct. Name the instance in the message. |
| `apps/neil-desktop/src/web.rs:626-627`, `:705` | Web port | Fixed 7341 or `surface.web.port`. No ephemeral mode. The bind error is lost (B14). | `port = 0`, the chosen port in `<data_dir>/web.port`, the error reported. |
| `apps/neil-desktop/src/web.rs:190` | Web cookie | Named per port. No clash. | None. |
| `apps/neil-desktop/src/detach.rs:41-43`, `:82-122` | `neil.log`, background start | Per data dir. The child gets the same arguments. No pid file, no instance list. | Pass `--instance`; optional `neil instances`. |
| `crates/neil-storage/src/db.rs:135`, `:154-163` | SQLite | WAL and a 5 s busy timeout: the CLI and the GUI share one DB today. | None. |
| `crates/neil-orchestrator/src/orchestrator.rs:1539-1562` | `recover()` | Marks unknown running rows as failed. Safe only because of the exclusive lock. | Keep the lock exclusive. Never share a DB between two GUIs. |
| `apps/neil-desktop/src/workflows.rs:703-731`, `crates/neil-workflow/src/sched.rs:156-190` | Cron scheduler | Same DB: de-duplicated by a `sched:{slot}` key, a small race stays. Separate DBs: each instance fires every workflow in the shared `~/.config/neil/workflows`. | A workflow runs in one instance only: `schedule.instance` or a `try_lock` on a scheduler lock file in the config dir. |
| `apps/neil-desktop/src/subscribe.rs:353-378` | Subscription pollers | State in the DB. Two instances with the same config poll twice and record twice. | Subscriptions belong to a profile; an instance runs only its own. |
| `apps/neil-desktop/src/connect.rs:113`, `tools.rs:52` | Keychain | Account `<profile>/<name>`. Safe to share. | None. |
| profile env (`profile.rs:328-334`) | `~/.claude` | Per profile through `CLAUDE_CONFIG_DIR`, clean environment. | None. |
| `apps/neil-desktop/src/wire.rs:526-532`, `:571`, `:685` | Prefs, plugins, `.cwasm` cache | Under the data dir. | Follow the instance. |
| `crates/neil-bridge` notifications | OS notifications | Not tagged with the profile. | Instance name in the title. |

Design: `neil --instance NAME` (environment `NEIL_INSTANCE`). The data dir is
`<base>/instances/NAME`; the lock, DB, log, prefs, backups and plugins follow. The instance
pins one profile (default: the profile named NAME), the profile switch is off, and the fleet
shows that profile. The web port defaults to ephemeral for a named instance. Every CLI
command accepts `--instance`. Config files and the keychain stay shared and are read-only at
run time. Without the flag nothing changes.

Value M. Cost S. Risk low.
Files: `apps/neil-desktop/src/{cli.rs, wire.rs, main.rs, detach.rs, web.rs, connect.rs}`,
`crates/neil-core/src/config/{schema.rs, narrow.rs, docs.rs}`, `docs/PROFILES.md`,
`docs/CONFIG.md`.

## 7. Plugins: connect more systems (requirement 8)

### 7.1 Today [code: `crates/neil-plugin`]

A plugin is a WebAssembly component (WIT API v1). Imports: `fleet`, `notify`,
`add-inbox-item`, `request-write`, `log`. Exports: `on-event`, `on-command`, `run-step`.
Sandbox: empty WASI context (no network, no files, no environment), 64 MiB, fuel and time
limits (20 ms per event, 2 s per command), output redacted, cut and rate limited. Grants are
tied to the component's sha256; a changed binary loses its grant. Installed disabled.

It cannot connect an external system: no outbound HTTP, no secrets, no timer or poll, no
events of its own, no rows in the Feed (`apps/neil-desktop/src/hub/feed.rs:13-30` has a fixed
kind list), and `request-write` is logged and dropped (`apps/neil-desktop/src/plugin.rs:372-381`).

### 7.2 Extension model (API v2; v1 plugins keep working)

The cheapest host for a connector is the subscription poller, which already has the
interval, cursor, first-poll baseline, redaction, error events, Feed, pause and
`neil sub check` (`apps/neil-desktop/src/subscribe.rs:41`). A connector is a plugin that
exports `poll`, run by a subscription of `kind = "plugin"`.

New imports:

```
http-request(req) -> result<http-resp, host-error>   // host does the request; https only
kv-get(key) / kv-set(key, value)                     // per plugin, 64 KiB
emit-event(kind, data-json)                          // kind declared, prefixed "<plugin>."
```

New exports: `poll(cursor) -> result<poll-out, string>`, `on-action(ctx)`.

Manifest:

```toml
api = 2
capabilities = ["http", "poll", "emit-events", "kv"]
[http]   hosts = ["api.linear.app"]            # exact names
[[secret]] name = "linear"; header = "Authorization"; keychain = "linear-api-key"
[poll]   every_secs = 120                      # host minimum 60
[[emits]] kind = "linear.issue_assigned"; label = "Issue assigned"; url_field = "url"
[[action]] id = "start-session"; title = "Start a session on this issue"
```

Safety model:

* Deny by default. Hosts and secret names are part of the grant shown at
  `neil plugin enable`; a new host or secret resets the grant.
* The secret value never enters the sandbox. The plugin names the secret; the host adds the
  header. There is no `get-secret`. Responses pass the `Redactor` with the value registered.
* Network: `https` only, exact host list, no IP literals, private and loopback ranges
  refused after DNS resolution, redirects checked against the same list, 1 MiB response
  limit, request and time limits per poll and per minute.
* Reads only. A change in the external system (comment, acknowledge) is a declared write
  shape through `request-write` and an approval card. Until that card exists, connectors
  are read-only.
* Plugin text is untrusted, as `gh.*` text is: redacted, cut, never executed.
* A plugin has no path to a repository, a session's input or another contributor's data.
  Plugins and grants live in the user's data dir; a repository cannot install or enable one.

Example connectors:

| Plugin | Events | Action | Capabilities |
|---|---|---|---|
| Linear | `linear.issue_assigned`, `linear.issue_state_changed` | Start a session on the issue | `http`, `poll`, `emit-events`, `kv` |
| Jira | `jira.issue_updated`, `jira.sprint_started` | Start a session; comment (approved write) | the same, later `request-write` |
| CI (Buildkite, CircleCI; GitHub Actions is covered by the `gh` subscription) | `ci.run_failed`, `ci.run_passed` | "Fix it" workflow trigger | `http`, `poll`, `emit-events` |
| PagerDuty | `pd.incident_triggered`, `pd.incident_resolved` | Notify; acknowledge (approved write) | plus `notify`, later `request-write` |
| Calendar | `cal.event_starting_soon` | Quiet hours during meetings | `http`, `poll`, `emit-events`, `rules`; needs host-side OAuth refresh, so last |

Value L. Cost L. Risk: a larger security surface; the grant and network rules need a review.
Files: `crates/neil-plugin/**`, then `apps/neil-desktop/src/{plugin.rs, subscribe.rs}`,
`crates/neil-core/src/config/subscription.rs`, then `apps/neil-desktop/src/hub/feed.rs`,
`crates/neil-ui/src/{views/feed, gui/views/feed.rs, integrations.rs}`, `examples/plugins/*`,
`docs/PLUGINS.md`.

## 8. More ideas

* **Limit-aware queue (6).** With section 5: when a window is `rejected`, new sessions stay
  in the existing FIFO queue with "starts at 14:20" and start at the reset. Optional: offer
  another profile that has room. Files: `orchestrator.rs` queue, `view.rs`. Cost S.
* **One "needs me" queue (8).** The inbox today lists session prompts. Add review requests
  and failed checks from the PRs view and unread Feed items (Slack threads, mentions) as
  inbox items, longest waiting first, each with its answer keys. One key (`g`) for all work
  that waits for the user. Files: `crates/neil-board`, `neil-ui` inbox, `hub/feed.rs`. Cost M.
* **PR to session actions (9).** In the PRs view: `f` "fix the failing check", `a` "address
  the review" start a session with the PR, the failing job and the comments as the task.
  Workflows already do this by event; this is the one-key manual path. Cost S.
* **Search everything (10).** The palette searches sessions, PRs, Feed, Diary and learnings
  in one list, with the view as a tag. Cost M.
* **Deep links (11).** `neil://session/<id>`, `neil open <id|pr-url>`; notifications and the
  web surface use them. With section 6 the link names the instance. Cost S.
* **Worktree manager (12).** A local session gets its own git worktree, removed with the
  session after a check that it is clean. Risk: it touches repositories; user-level
  directories only, never a branch push. Cost M.
* **Performance overlay (13).** A debug overlay with frame time, RSS, wakeups per second and
  the slowest tick. It makes the budgets of section 2 visible. Cost S.

## 9. Implementation sessions

Rule: sessions in one wave touch no common file and can run in parallel. A later wave
starts when the earlier one is merged. All waves start after S17. New modules are added to
a crate's `lib.rs` / `mod.rs` by one `mod` line; that line is the only shared edit allowed.

### Wave 0 (the user, 15 minutes)

| | Scope | Files |
|---|---|---|
| W0 | Write and run two probes with a real login: `get_usage` / `get_status` answer shape and a `rate_limit_event` sample; transcript entry shape, `claude remote-control` and attach availability. Output is shapes only, values removed. | new `scripts/probe-usage.sh`, `scripts/probe-cloud-loop.sh` (a Sonnet session writes them; the user runs them) |

### Wave 1

| Session | Model | Scope | Files (exclusive) |
|---|---|---|---|
| A. Never block: runtime | Opus | B1, B2, B3, B7, B8, B10, B16; a stress test: a hung notifier and a 50 MB/s PTY writer must not stall other sessions | `crates/neil-backend/src/{pty.rs, tree.rs}`, `crates/neil-orchestrator/src/orchestrator.rs`, `crates/neil-bridge/src/notify.rs`, `crates/neil-runner/src/exec.rs` |
| B. Storage | Sonnet | B6 (read connection), `last_events(id, n)`, last-event-of-kind query, B15, migration 0011 (`limits`, `usage_hour`) with accessors | `crates/neil-storage/**` |
| C. Build and CI budgets | Sonnet | P1, P7, the baseline script | `Cargo.toml`, `.github/workflows/{bench.yml, release-build.yml}`, `scripts/perf-baseline.sh`, `docs/BENCHMARKS.md` |
| D. Instances | Sonnet | Section 6, B13, B14, P3 (runtime builder) | `apps/neil-desktop/src/{cli.rs, main.rs, detach.rs, web.rs, connect.rs, sessions.rs}`, `crates/neil-core/src/config/{schema.rs, narrow.rs, docs.rs}`, `docs/PROFILES.md`, `docs/CONFIG.md` |
| E. Plugin API v2 | Opus | Section 7.2 in the plugin crate: WIT v2, manifest, capabilities, HTTP broker with the network rules, kv, tests, fixture; P2 | `crates/neil-plugin/**`, `docs/PLUGINS.md` |
| F. Limits core | Opus | Section 5.1-5.2 without UI: parsers for the `get_usage` answer, `rate_limit_event` and status line JSON; hourly estimate; the status line command | new `crates/neil-core/src/limits.rs`, `crates/neil-core/src/ledger/**`, `scripts/neil-statusline.sh` |

### Wave 2

| Session | Model | Scope | Files (exclusive) |
|---|---|---|---|
| G. Never block: UI thread | Opus | B4, B5, B9, B11, B12, P5 | `crates/neil-ui/src/gui/app.rs`, `crates/neil-ui/src/clip.rs`, `crates/neil-ui/src/textfield.rs`, `apps/neil-desktop/src/wire.rs` |
| H. Cloud loop: data and return | Opus | Section 4.2 steps 1, 2, 5, 6, 7; `get_usage` and `rate_limit_event` on the helper (needs F) | `crates/neil-core/src/cloud_api.rs`, `crates/neil-backend/src/{cloud_host.rs, shell.rs (new)}`, `apps/neil-desktop/src/cloud_api_source.rs`, `crates/neil-board/src/gate.rs`, `crates/neil-runner/src/guard.rs`, new `crates/neil-orchestrator/src/handoff.rs` |
| I. Limits surface | Sonnet | `neil usage`, the limits poller, notifications, limit-aware queue hook, Ledger view model and view | new `apps/neil-desktop/src/limits_cmd.rs`, `apps/neil-desktop/src/hub/ledger.rs`, `crates/neil-ui/src/views/ledger/**`, `crates/neil-ui/src/gui/views/ledger.rs`, `crates/neil-core/src/config/defaults.toml`, `docs/LEDGER.md` |
| J. Plugin wiring | Sonnet | `kind = "plugin"` subscriptions, poll scheduler, keychain secrets, `neil plugin show` | `apps/neil-desktop/src/{plugin.rs, subscribe.rs}`, `crates/neil-core/src/config/subscription.rs` |

### Wave 3

| Session | Model | Scope | Files (exclusive) |
|---|---|---|---|
| K. Cloud loop: UI | Opus | Section 4.2 steps 3, 4: the card, the local terminal tab, the preview; the top bar usage pill | `crates/neil-ui/src/{view.rs, registry.rs, gui/inspector.rs, gui/terminal.rs, gui/app.rs}`, `docs/CLOUD_FOLLOW.md`, `docs/UX.md` |
| L. Plugin Feed and examples | Sonnet | Declared kinds in the Feed, the plugin card in Integrations, the Linear and Buildkite examples | `apps/neil-desktop/src/hub/feed.rs`, `crates/neil-ui/src/{views/feed/**, gui/views/feed.rs, integrations.rs}`, `examples/plugins/**`, `docs/SUBSCRIPTIONS.md` |
| M. Allocator and renderer study | Sonnet | P4 with numbers on real hardware; no merge without a measured win | `apps/neil-desktop/Cargo.toml`, a report in `docs/BENCHMARKS.md` |

Wave 4, each one small Sonnet session after K: one "needs me" queue (8), PR to session
actions (9), search everything (10), deep links (11), performance overlay (13). Worktree
manager (12) needs its own design first.

## 10. Decisions for the user

All seven are **decided** (the user approved "all recommendations").

* **D1. Decided: yes.** Run the two probes of wave 0 on your machine (`scripts/probe-usage.sh`,
  `scripts/probe-cloud-loop.sh`). Sections 4 and 5 depend on the answers.
* **D2. Decided: yes.** `get_usage` is the first source, with the documented status line
  (`rate_limits`) as the fallback. Parse leniently and degrade, because the API is experimental.
* **D3. Decided: yes, if the probe confirms it.** Remote Control is the main return route
  (Neil runs `claude remote-control` for a checkout); attach and copy stay as fallbacks. If the
  probe shows no `claude remote-control` for the login, R2 then R3 apply.
* **D4. Decided: separate.** The plugin compiler is shipped separately, not in the main binary.
* **D5. Decided: conditional.** `panic = "abort"` only if an audit finds no `catch_unwind` and
  no unwind-based cleanup. It is not the default.
* **D6. Decided: yes.** A named instance pins one profile and hides the profile switch.
* **D7. Decided: yes.** Blocking fixes ("never block") come before features.

Model plan: Opus only for wave 1 session A and the cloud loop (H, K) as the tables in section 9
show; Sonnet for all other sessions.

## 11. Limits of this research

* Nothing was called with a real login. Every (unverified) mark needs wave 0.
* The skills named in the task (superpowers brainstorming, caveman) are not installed in
  this environment; the work followed their intent (ideas first, short text).
* GUI numbers come from a virtual display without a GPU; treat them as a lower bound for
  memory and as no evidence for frame time on real hardware.
* Line numbers are from commit `f9a9a3a`; S17 moves some of them.
