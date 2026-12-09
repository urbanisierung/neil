# Neil improvement plan (outside the Stage redesign)

Source: `round1.md` … `round5.md` (round 5 = review of this plan) in this folder. Evidence and file:line
pointers are there; this file is the work list.

## 0. Ground rules

1. **Hard rules** (each phase has a test for the ones it can break):
   Neil reads no token; no secret in clear text; nothing blocks a process or
   the UI thread; no side effect on a repo, `.git`, `~/.claude` or a shared
   remote without an explicit gate.
2. **Stage boundary.** Session S14 owns, until Stage phase 16 is merged:
   all of `crates/neil-ui/` (incl. `assets/neil.css`, `tests/`, `benches/`),
   `scripts/ui-shots.sh`, `scripts/before-after.sh`,
   `.github/workflows/perf.yml`, `docs/UX.md`, `docs/BENCHMARKS.md`.
   - **safe now** = touches none of these.
   - **after Stage** = touches at least one. Start when Stage phase 16 is
     merged; tasks 11.1 and 11.2 wait for Stage 17.4 (rail removed in 17.3,
     budgets re-baselined in 17.4).
   - **Shared with S14, tell them first** (they touch these in 12–16):
     `crates/neil-core/src/config/schema.rs` + generated
     `docs/neil.schema.json` (Stage 15.3, 16.6) — regenerate, never
     hand-merge; `crates/neil-storage/migrations/` (Stage 14.5; last is
     0022) — reserve numbers; `crates/neil-workflow/` (Stage 15.1);
     `crates/neil-vt/` (Stage 12.5, 13.2) — this plan does not edit it.
3. Every phase ships green: `cargo fmt --all --check`, `cargo clippy
   --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
   budgets benches. No new dependency without a size check.
4. Tests first: the guard test lands red-to-green in the same phase, before
   the code it guards.
5. Model: **F** Fable (safety, ordering, reducers), **S** Sonnet
   (well-specified code + tests), **H** Haiku (mechanical).
6. Demo data only in any shot or fixture.

## 1. Baseline (measured 2026-12-08, 4 cores, see rounds 2–3)

| Metric | Today | Target | Phase |
|---|---|---|---|
| Local ask → `notify.sent` (worst) | ~5 s | p95 ≤ 500 ms | 2, 3 |
| Local ask → shown on screen | ~6 s (1 s board-read hold, `gui/app.rs:1310`) | ≤ 1 s | 11 |
| Local turn done → idle | 10–15 s | ≤ 1 s | 2, 3 |
| Silent missed asks on an untested claude version | possible | version banner always; `unknown_screen` state if the Notification hook works (pre-check) | 3 |
| First frame, 2,000 sessions | 1,340 ms | ≤ 650 ms | 6 |
| First frame, empty home | 740 ms | set after 6.1 spans (aim ≤ 500 ms) | 6 |
| `cargo test --workspace` | 659 s | ≤ 500 s (measured saving 164 s); stretch 330 s | 4 |
| ci / check job | 804 s | ≤ 600 s; stretch 450 s with nextest | 4 |
| Cloud poll DB work @2000 | O(listed × rows) scan | index lookup | 5 |
| Auto-merge without approval + green | possible | impossible (test) | 1 |
| Duplicate comment from two machines | possible | 0 (test) | 7 |
| Rail frame @2000 | 1.76 ms (budget 2) | ≤ 1.3 ms | 11 |

## 2. Phases at a glance

| # | Phase | Stage | Size | Model | Depends | Parallel with |
|---|---|---|---|---|---|---|
| 1 | Safety gates | safe now | S | F | — | 2, 4, 5 |
| 2 | Quiet-edge probe, clocks, second-ask notify | safe now | M | F | — | 1, 4, 5 |
| 3 | Hooks (wake-only), version probe, detection counters | safe now | M | F | 2 | 4, 5, 7 |
| 4 | CI and test speed | safe now | S | H/S | — | all |
| 5 | Scale: indexes, board-read cheap steps, benches, retention | safe now | M | S | 5.5–5.7 after 1 and 2 | 4 |
| 6 | Startup deferral | safe now (one shared file) | M | F | 5 | 7 |
| 7 | Multi-machine and text safety | safe now | S | S | 1 | 3, 6, 8 |
| 8 | Storage errors and runtime isolation | safe now | M | S/F | 2, 6 | 7 |
| 9 | Queue facts: limit forecast, blocked children | safe now | S | S/H | — | all |
| 10 | PTY holder (flag off) | safe now | L | F | 2, 3, 8 | — |
| 11 | UI follow-ups | **after Stage** | M | S/F | Stage 16; 3, 5 | — |
| 12 | Suggested allow rules | **after Stage** | M | F | 3, 11 | — |

Start set (three parallel sessions, no shared files): **1**, **2.1–2.4**,
**4 + 5.1–5.4**. Then 2.5, 5.5–5.7 (they share `cloud_source.rs`,
`orchestrator.rs` and the schema files with the start set).

## 3. Phases

### Phase 1 — safety gates · safe now · F

| # | Task | Files | Test / gate |
|---|---|---|---|
| 1.1 | `Precondition::ApprovedAndGreen` checked for every auto-merge unless `auto_merge_without_review`; remove or wire the dead `review_flow::advance` gate | `crates/neil-runner/src/write.rs`, `crates/neil-github/src/review_flow.rs`, `apps/neil-desktop/src/hub/mod.rs`, `apps/neil-desktop/src/workflows.rs` | `neil-runner/tests/write_cas.rs`: `auto_merge_refused_when_not_approved`, `…_when_checks_red`; both live paths covered |
| 1.2 | `clean_leftovers` deletes a status ref only when its id is a session row of this profile | `apps/neil-desktop/src/cloud_source.rs` | `foreign_status_ref_is_never_deleted` |
| 1.3 | Update the audit docs: SA-10 reopened and closed, SA-26 wording, stale env list, release-key text | `docs/SECURITY-AUDIT-2026-12.md`, `docs/SECURITY.md` | docs test if present |

Gain: two confirmed wrong-action paths on shared repos closed.

### Phase 2 — quiet-edge probe · safe now · F

| # | Task | Files | Test / gate |
|---|---|---|---|
| 2.1 | Bench first: `tick` with 1 / 10 / 50 live sessions; latency harness "last PTY byte → `notify.sent`" on the fake backend | `crates/neil-orchestrator/benches/tick.rs` (new), `crates/neil-backend/src/fake.rs` | baseline recorded in `docs/PERFORMANCE.md` |
| 2.2 | Pump keeps last-output instant per session; 200 ms quiet → `probe_one(id)`; split from `tick`; 5 s tick stays as safety net; max 2 probes/s per session | `crates/neil-orchestrator/src/orchestrator.rs`, `crates/neil-backend/src/pty.rs` | p95 ≤ 500 ms in the harness; `never_block.rs` extended |
| 2.3 | `IDLE_TICKS` → duration; stall on a monotonic clock; a **separate** stall hash in the watchdog that ignores spinner/timer rows (`Probe::fingerprint` in `neil-vt/src/probe.rs` is what answer guards bind to — not changed) | `crates/neil-orchestrator/src/watchdog.rs` | `no_false_stall_after_clock_jump`, `hung_spinner_session_stalls`, `guard_fingerprint_unchanged` |
| 2.4 | A new, different ask while already needs-me runs the attention hits again | `crates/neil-orchestrator/src/orchestrator.rs` (≈1289) | `second_ask_notifies_once`; toast carries no question text (Stage I10); one notify path only — agree with S14 (Stage 16.9) to avoid a double toast |
| 2.5 | Persistent mute per repo / per session (config + runtime), existing dedupe kept | `crates/neil-bridge/src/notify.rs`, `crates/neil-core/src/notify_rt.rs`, `crates/neil-core/src/config/schema.rs`, `docs/neil.schema.json`, `docs/NOTIFICATIONS.md`, `docs/CONFIG.md` | notify unit tests |

Gain: local ask 6 s → ≤ 1 s; idle 10–15 s → ≤ 1 s; no silent second ask.
Also in this phase (2.6, S): `read_dir` out of the tick (`cloud_follow.rs:293` → blocking pool); sync part of `LocalClaudeBackend::spawn` in `spawn_blocking` (`local_claude.rs:~110-135`). Test: `never_block.rs` cases.

### Phase 3 — hooks, version probe, counters · safe now · F

Pre-check (half a day, before any code): in a PTY, confirm `Notification`
(`permission_prompt`) and `Stop` fire with `--settings <file>` and
`"async": true` on the supported claude versions; confirm merge with user
hooks. If Notification does not fire: ship Stop + UserPromptSubmit only; then 3.4 has no trigger and is dropped,
and the version banner (3.5) is the only guard against a missed ask.

| # | Task | Files | Test / gate |
|---|---|---|---|
| 3.1 | `neil hook-event`: reads session id + nonce (env) and event name only; one non-blocking datagram; always exit 0 | `apps/neil-desktop/src/cli.rs`, `apps/neil-desktop/src/main.rs` — dispatch as the **first statement of `main`**, before `import_login_shell_path()` and `init_tracing` | `hook_event_exits_under_20ms_with_no_listener`; payload fields never read; no shell spawned |
| 3.2 | Per-session settings file (0600, data dir) with async hooks Stop, Notification, UserPromptSubmit; user `--settings` present → skip layer, spawn unchanged; file deleted on session exit | `crates/neil-backend/src/local_claude.rs`, `crates/neil-backend/src/cloud_cli.rs` (shared merge helper) | `neil-backend/tests/hook_args.rs`: user hooks kept; file-path settings → no hook, spawn ok; no nonce in argv; nothing written outside the data dir |
| 3.3 | Socket listener (0600 in 0700 dir); datagram with a valid nonce → `probe_one`; rate limited; never sets state | `crates/neil-orchestrator/src/orchestrator.rs`, new `crates/neil-orchestrator/src/hooks.rs` | `neil-orchestrator/tests/hook_forge.rs` |
| 3.4 | Hook says permission, scrape finds nothing in 2 s → state `unknown_screen` (needs-me) | `crates/neil-orchestrator/src/watchdog.rs`, `crates/neil-rules/src/state.rs`, `examples/neil.toml` | fixture test with a mangled footer |
| 3.5 | `claude --version` per (path, mtime) on the blocking pool; tested-versions list beside the fixtures; untested → `detect.untested_version` event (shown as a Neil item) | `crates/neil-core/src/local.rs`, `crates/neil-vt/tests/` (fixtures for 2.1.339) | version matrix test over all fixture sets |
| 3.6 | Counters: hook-vs-scrape disagreements, sessions with no signal for N min; exposed through `neil doctor` and one event kind | `crates/neil-orchestrator/src/hooks.rs`, `apps/neil-desktop/src/doctor.rs` | unit tests |
| 3.7 | opencode: title/bell + quiet + visible cursor → `maybe_waiting` (low confidence, no notification by default) | `crates/neil-core/src/local.rs`, `crates/neil-orchestrator/src/watchdog.rs` | opencode fixture |

Gain: detection survives claude updates; idle in < 1 s from Stop; zero silent missed asks on fixture versions.

### Phase 4 — CI and test speed · safe now · H (4.1–4.3), S (4.4)

| # | Task | Files | Test / gate |
|---|---|---|---|
| 4.1 | `[profile.dev.package.*]` opt-level for `cel-interpreter`, `neil-rules`, `regex*` (measured: prefilter 206 s → 42 s); try `"*"` at opt-level 1; hoist `Rules::compile` out of the proptest case | `Cargo.toml`, `crates/neil-rules/tests/prefilter.rs` | `cargo test --workspace` ≤ 330 s on 4 cores; cold compile not worse than +10 % |
| 4.2 | Run `neil-desktop` tests once (not in workspace run and again alone) | `.github/workflows/ci.yml` | job time |
| 4.3 | `features` job without `continue-on-error` (or an explicit allow-list of known failures) | `.github/workflows/ci.yml` | red on a broken feature set |
| 4.4 | `cargo nextest` for the workspace run; doc-tests kept as a separate step | `.github/workflows/ci.yml` | ci / check ≤ 450 s |

Gain: PR feedback 13.4 min → ≤ 7.5 min.
Not here: `perf.yml` budget tightening (S14 file) → phase 11.

### Phase 5 — scale · safe now · S

| # | Task | Files | Test / gate |
|---|---|---|---|
| 5.1 | Migration: indexes on `sessions(cloud_session_id)`, `sessions(prompt_sha)` | `crates/neil-storage/migrations/00NN_*.sql`, `crates/neil-storage/src/migrate.rs` | storage budget: lookup ≤ 50 µs @2000; `EXPLAIN` test uses the index |
| 5.2 | Bench the full board read (`views()` + what `read_board` adds) at 2,000 and 10,000 rows | `apps/neil-desktop/benches/board_read.rs` (new) or `crates/neil-storage/benches/` | number recorded; budget set at measured × 1.5 |
| 5.3 | Archived views cached by archive generation (the batched event read needs `neil-ui/src/gui/app.rs:752` → phase 11.3) | `apps/neil-desktop/src/wire.rs` | 5.2 bench: ≥ 2× faster with 90 % archived rows |
| 5.4 | Watcher debounce leading-edge, 100 ms minimum gap | `apps/neil-desktop/src/main.rs` (≈849) | reads/s ≤ 10 under an event storm test |
| 5.5 | `auto_archive` on `session.exited` + every 60 s; one query, not two per child | `crates/neil-orchestrator/src/orchestrator.rs` (≈2215), `crates/neil-orchestrator/src/archive.rs` | query-count test |
| 5.6 | Retention for `session_events` of archived sessions (keep last N + all asks), diary and learnings caps; config key; never touches live sessions | `crates/neil-storage/src/`, `crates/neil-core/src/config/schema.rs`, `docs/neil.schema.json`, `docs/CONFIG.md` | `retention_never_deletes_live_or_asks`; deletes batched off the tick; DB size after a simulated 30 days ≤ budget |
| 5.7 | Cloud apply and cleanup off the async worker (`spawn_blocking`), one `list_sessions` per poll | `apps/neil-desktop/src/cloud_api_source.rs`, `apps/neil-desktop/src/cloud_source.rs` | bench of `apply` @2000 |

Gain: cloud poll DB work O(n²) → O(n); bounded DB; a gate on the one hot path that has none.
Conflict note: 5.4 and phase 6 both edit `main.rs` → same session or in sequence. 5.5 and phase 2 both edit `orchestrator.rs` (different functions) → merge care.

### Phase 6 — startup · safe now (shared file `apps/neil-desktop/src/main.rs`) · F

| # | Task | Files | Test / gate |
|---|---|---|---|
| 6.1 | Start-phase timing spans printed by the existing perf probe hook | `apps/neil-desktop/src/main.rs` | per-step ms in probe output |
| 6.2 | After first frame: announce, update check, sources, subscriptions, plugins, workflow discovery, web serve | `apps/neil-desktop/src/main.rs`, `source.rs`, `subscribe.rs`, `plugin.rs`, `workflows.rs` | first frame ≤ 650 ms @2000 (local probe run) |
| 6.3 | `recover()` off the frame path, one SQL pass over live statuses; spawning gated on a `recovered` flag | `crates/neil-orchestrator/src/orchestrator.rs` (≈1936), `crates/neil-storage/src/sessions.rs` | `no_spawn_before_recover` |
| 6.4 | Cache the login-shell PATH (keyed by shell rc mtimes) to skip the shell on warm start | `crates/neil-core/src/local.rs` (≈412) | `path_cache_holds_path_only` (file 0600, PATH value only); stale or unreadable cache → run the shell; empty-home target from 6.1 |

Gain: 740 → ≤ 500 ms; 1,340 → ≤ 650 ms. The CI gate value is lowered in phase 11 (S14 owns `perf.yml`).

### Phase 7 — multi-machine and text safety · safe now · S

| # | Task | Files | Test / gate |
|---|---|---|---|
| 7.1 | Read-only precondition `NoCommentByMe { login, sha256 }` before every comment write; hit → journal `Verified`, no write | `crates/neil-runner/src/write.rs`, `apps/neil-desktop/src/workflows.rs`, `apps/neil-desktop/src/hub/mod.rs` | `write_cas.rs`: `duplicate_comment_never_posted`; long-PR fixture |
| 7.2 | `[schedule] host`: required by validation when a scheduled workflow has a cloud step; per-host deterministic delay (0–90 s) on scheduled triggers | `crates/neil-workflow/src/def.rs`, `crates/neil-workflow/src/sched.rs`, `docs/WORKFLOWS.md` | sched tests |
| 7.3 | One shared `strip_invisible()` (bidi, tags, U+00AD, U+061C, U+180E) used for every GitHub and cloud text | `crates/neil-core/src/` (new helper), `crates/neil-github/src/{pr_watch,ext_prs,pr_task}.rs`, `crates/neil-core/src/cloud_api.rs`, `crates/neil-orchestrator/src/handoff.rs` | fuzz test: no format char survives |
| 7.4 | Redaction patterns: `xoxc`/`xoxd`, `ya29.`, `hf_`, `SG.`, `pk_live`, `private_key=`, cookie/session values; join wrapped rows before matching | `crates/neil-runner/src/redact.rs` | table test per pattern; wrapped-token test |
| 7.5 | `write_atomic` with `create_new` + no-follow | `crates/neil-core/src/onboard/write.rs` | symlink test |

Gain: no duplicate outward write from a second machine; spoofed titles cannot reach a confirm dialog.

### Phase 8 — storage errors and runtime isolation · safe now · S (8.1–8.3), F (8.4)

| # | Task | Files | Test / gate |
|---|---|---|---|
| 8.1 | DB write errors counted and raised as a `storage.degraded` event (once, with reason) instead of `let _ =` | `crates/neil-orchestrator/src/orchestrator.rs`, `crates/neil-storage/src/db.rs` | fault-injection tests: locked, read-only, full disk |
| 8.2 | Corrupt DB at start: move aside, open fresh in safe mode, say so (never delete) | `apps/neil-desktop/src/main.rs` (≈83), `crates/neil-storage/src/db.rs` | `corrupt_db_starts_in_safe_mode` |
| 8.3 | Source resilience: one repo failing does not abort the poll; honour `Retry-After`; `NotSupported` re-checked after config reload; implicit cloud source reports "not signed in" once | `apps/neil-desktop/src/cloud_source.rs`, `source.rs`, `cloud_api_source.rs`, `crates/neil-github/src/gh.rs` | per-case tests on the fake `gh` |
| 8.4 | Orchestrator on its own current-thread runtime; heartbeat bench | `apps/neil-desktop/src/main.rs` (≈64, 980, 1221) | heartbeat delay p99 < 5 ms while another process holds the write lock |

Gain: no silent data loss; a stuck DB cannot stall UI-side async work.

### Phase 9 — queue facts · safe now · S (9.1), H (9.2)

| # | Task | Files | Test / gate |
|---|---|---|---|
| 9.1 | Queue holds a start when `forecast_window` says the limit is spent; `until` persisted | `crates/neil-core/src/limits.rs`, `crates/neil-orchestrator/src/queue.rs` | `no_start_inside_exhausted_window` |
| 9.2 | `blocked_children(id)` computed in the orchestrator tree only. The `SessionFacts` field waits for phase 11 (no `Default`; ~11 struct literals in `neil-ui` would break) | `crates/neil-orchestrator/src/tree.rs` | unit tests |
| 9.3 | Budget for rules attention @2000 (8.7 ms today, no budget) | `crates/neil-rules/benches/rules.rs` | budget 13 ms |

Hand to S14: proposal to use `blocked_children` in the queue rank (spec §3). Their decision.

### Phase 10 — PTY holder · safe now · flag default off · F

Go/no-go first: a written threat check of the attach guard (round 4 §2). If the
guard cannot be shown by test, stop and keep resume-only.

| # | Task | Files | Test / gate |
|---|---|---|---|
| 10.1 | Holder process (unix): setsid, socket 0600, `SO_PEERCRED`, nonce, version byte, RAM ring ≤ 1 MB, exits on child exit / socket gone / TTL; input accepted only through the orchestrator `Gate`; version mismatch → read-only attach + "resume instead" | new `crates/neil-backend/src/holder.rs`, `apps/neil-desktop/src/cli.rs` | `holder_orphan.rs`, `holder_peer.rs`, `holder_skew.rs` |
| 10.2 | `pty.rs` attaches through the holder when `global.keep_sessions = true` | `crates/neil-backend/src/pty.rs`, `crates/neil-core/src/config/schema.rs` | `never_block.rs`: dead holder socket never stalls the tick |
| 10.3 | `recover()` re-attaches before marking lost | `crates/neil-orchestrator/src/orchestrator.rs`, `resume.rs` | `restart_keeps_running_session`; zero holders 60 s after child exit |
| 10.4 | `neil sessions holders [--stop]`; docs incl. the changed "sessions die with the app" statement | `apps/neil-desktop/src/sessions.rs`, `docs/LOCAL.md`, `docs/SECURITY.md` | `holders_stop_leaves_none` |

Gain: a Neil update or crash costs 0 resumes instead of one per live session.

### Phase 11 — UI follow-ups · after Stage · S (F for 11.4)

| # | Task | Files | Test / gate |
|---|---|---|---|
| 11.1 | Rail/view allocations: `sort_by_cached_key`, no `rows.clone()`, no per-row `format!` | `crates/neil-ui/src/view.rs`, `rail.rs`, `rail_search.rs` | only code that survives Stage 17.3; frame ≤ 1.3 ms @2000; budget lowered to 1.6 ms (after 17.4) |
| 11.2 | Budgets to measured × 1.5 (first frame, RSS, CPU); run the probe on PRs that touch `apps/` or `crates/neil-ui/` | `.github/workflows/perf.yml`, `scripts/perf-probe.sh`, `docs/BENCHMARKS.md` | gate fails on a 1.5× regression |
| 11.3 | Show the new data: `unknown_screen`, `detect.untested_version`, `storage.degraded`, `maybe_waiting`, mute state; `blocked_children` in `SessionFacts`; batched waiting-event read (`gui/app.rs:752`); board-read hold 1 s → ≤ 250 ms (`gui/app.rs:1310`) | `crates/neil-ui/src/stage/*`, `gui/*` | per-row tests in the Stage style |
| 11.4 | Notification click → that item (deep link exists); "while away" recap counts missed toasts. Built on Stage 16.9's path, not beside it | `crates/neil-bridge/src/notify.rs`, `crates/neil-core/src/{notify_rt,deeplink}.rs`, `crates/neil-ui/src/stage/mod.rs` | click lands on the session in a reducer test |
| 11.5 | Reduced-motion flag (roles and key parity are Stage 16.4 / 16.1) | `crates/neil-ui/assets/neil.css`, config | contrast/CSS test |

### Phase 12 — suggested allow rules · after Stage · F

Smallest form only (round 4 §2): exact match; counts only asks the person
answered yes, ≥ 3 sessions, ≥ 2 days; deny-list wins; read-only tool classes;
stored in Neil config; applied to new local sessions; shown at spawn; one-key
revoke.

| # | Task | Files | Test / gate |
|---|---|---|---|
| 12.1 | Rule type, deny-list, validation ("config can only narrow") | `crates/neil-core/src/config/`, `docs/neil.schema.json` | `allow_rules_narrow.rs` |
| 12.2 | Counter over answered asks | `crates/neil-orchestrator/src/` | `allow_suggest.rs` |
| 12.3 | Apply at spawn through the phase 3 settings file | `crates/neil-backend/src/local_claude.rs` | nothing in repo or `~/.claude` |
| 12.4 | Suggestion and revoke surface | `crates/neil-ui/src/stage/*` | reducer tests |

Gain: fewer repeated asks per session-hour (measure before/after from the phase 12.2 counter).

12.1–12.3 done (backend). API for 12.4 (S14), no UI code exists yet:
- Read: `Orchestrator::allow_suggestions().await -> Vec<neil_orchestrator::AllowSuggestion>`
  (`rule: AllowRule {cwd, command}`, `claude_rule` e.g. `Bash(git status)`, `sessions`,
  `days`, `asks`); blocking pool, empty when `allow_rules.suggest = false`. Call it off the
  frame path (e.g. on spawn / on open of the surface), never per frame.
- Accept / revoke (one key each): `Orchestrator::set_allow_rule(user_config_path, rule,
  accept: bool).await -> Result<(), String>` edits only the user config (toml_edit, comments
  kept, temp file + rename); refused for a rule the deny-list / read-only check refuses. The
  config reload applies it to sessions started afterwards. Active rules: `cfg.allow_rules.rule`;
  for the spawn notice use `neil_core::config::allow::rules_for(&cfg.allow_rules, cwd)`.
- Evidence: `user.answered` events carry `allow_ask {cwd, command}` for a counted yes.
- No migration was needed (the counter reads the event log; bounded by `[retention]`).

## 4. File ownership per phase (parallel safety)

| File / area | Phases | Rule |
|---|---|---|
| `crates/neil-orchestrator/src/orchestrator.rs` | 2, 3, 5.5, 6.3, 8.1, 10.3 | one session at a time; order 2 → 3 → 5.5 → 6.3 → 8.1 → 10.3 |
| `apps/neil-desktop/src/main.rs` | 3.1, 5.4, 6, 8.2, 8.4 | order 5.4 → 6 → 8; 3.1 is a dispatch line |
| `apps/neil-desktop/src/cloud_source.rs` | 1.2, 5.7, 8.3 | order 1 → 5 → 8 |
| `apps/neil-desktop/src/{hub/mod.rs,workflows.rs}` | 1.1, 7.1 | 1 before 7 |
| `crates/neil-runner/src/write.rs` | 1.1, 7.1 | 1 before 7 |
| `crates/neil-core/src/config/schema.rs`, `docs/neil.schema.json`, `docs/CONFIG.md` | 2.5, 5.6, 10.2, 12.1 **and S14 (15.3, 16.6)** | additive keys; regenerate the schema, never hand-merge |
| `crates/neil-storage/migrations/` | 5.1, 5.6 **and S14 (14.5)** | reserve numbers with S14 |
| `crates/neil-workflow/src/` | 7.2 **and S14 (15.1, read APIs)** | merge care |
| `crates/neil-backend/src/local_claude.rs` | 3.2, 12.3 | — |
| `Cargo.toml`, `.github/workflows/ci.yml` | 4 | 4 only |
| `crates/neil-ui/**`, `perf.yml`, `scripts/ui-shots.sh`, `docs/UX.md`, `docs/BENCHMARKS.md` | 11, 12.4 | **S14 until Stage 16** |

## 5. Notes handed to S14 (no work here)

- Rail frame drift 1.22 → 1.76 ms since fd8ee0e (round 3 §4).
- S6/S22 cost 7 keys, spec §19.1 says 6 (their finding, Stage 16.7).
- `blocked_children` as a rank input (spec §3).
- One notification path for a new ask (2.4 here, 16.9 there).

## 6. Not doing (with reason)

Accepted as is: env secret values read into memory for masking only
(`wire.rs:1179`; needed to redact, never logged) — reword "never reads a
token" in `docs/SECURITY.md` (task 1.3) · cloud hook force-pushes its own
status branch (user-pasted, documented) · blocking pool cap 8 (5.7 and 2.6
remove the long holders; raise only if the 8.4 heartbeat bench shows need)
· cloud-only onboarding path (setup is Stage 15.5 / 16.6; raise there).


Slack channel for notifications (outward post, token path) · remote
idempotency marker in PR comments (a side effect itself) · worktree manager
(writes into user repos) · dedicated DB thread (~160 call sites; isolation
is enough) · incremental board until the 5.2 bench shows > 16 ms · memory
work (own heap 50 MB; 80 MB is the GPU stack) · classic-layout keystroke
baseline (classic is removed) · answering from the OS toast and turn digest
(Stage has them) · lower cloud poll interval (rate limit) · wildcard allow
rules.
