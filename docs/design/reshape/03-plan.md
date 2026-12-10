# Reshape, round 3: implementation plan

Builds on [01-study.md](01-study.md) and [02-evaluation.md](02-evaluation.md) (decisions E1 to E13,
risks R1 to R9). UI reference: [proposal.html](proposal.html). Nothing here is implemented yet.

## Rules for every task

- H1 Neil never reads a token. New integrations go through the user's `claude`, `gh`, `tmux`, `git` or a
  CLI the owner registers.
- H2 No secret in clear text: logs, events, database, UI, notifications. New output passes the shared
  redactor.
- H3 No side effect on a repo, `.git`, `~/.claude` or a remote without an explicit owner action.
- H4 Nothing blocks the UI thread. Every external call is async with a timeout.
- H5 The binary size gate (`.github/workflows/perf.yml:78`) is never raised. Each phase reports size.
- H6 Demo data only in tests, fixtures, screenshots and docs.
- New external commands are added as closed shapes in `crates/neil-runner/src/shape.rs`. No string exec.
- Each task lands as one PR with its tests. Old code is switched off by cargo feature before deletion.

Model per task: **haiku** for mechanical edits and docs, **sonnet** for normal implementation,
**opus** for design-heavy or safety-critical work. Review of every opus task by a second opus pass.

## New and changed crates

| Crate | State | Holds |
|---|---|---|
| `crates/neil-project` | new | Project and activity types, commands, queries, auto-link rule, planner step types |
| `crates/neil-mux` | new | tmux driver, terminal launcher adapters, log and preview |
| `crates/neil-app` | new | Toolkit-free view-model: state, actions (9 keys), reducers, settings form model |
| `crates/neil-gui` | new | Thin Blitz render layer for `neil-app` |
| `neil-storage`, `neil-subscribe`, `neil-backend`, `neil-orchestrator`, `neil-core`, `neil-runner`, `neil-github`, `neil-bridge` | changed | See tasks |
| `neil-ui`, `neil-vt`, `neil-plugin`, `neil-workflow`, `neil-rules`, `neil-anu`, `neil-narro`, `neil-board` | feature-off in Phase 2, deleted in Phase 5 | |

## Phase 0: spikes and proofs (no product code merged)

Goal: remove the unknowns that could overturn E1, E2 and E6. Code lives under `spikes/reshape/`.

| ID | Task | Files | Check | Model |
|---|---|---|---|---|
| 0.1 | tmux driver spike: private server, new session, `capture-pane`, `load-buffer` + `paste-buffer -p`, `pipe-pane` log, kill | `spikes/reshape/mux/` | Script runs on Linux and macOS; preview text matches; paste of a 3-line prompt arrives intact | sonnet |
| 0.2 | Terminal launch spike: Ghostty (Linux D-Bus, macOS), WezTerm, kitty, custom command; focus an existing window | `spikes/reshape/launch/` | Open-to-focus time printed for each | sonnet |
| 0.3 | Blitz Home spike: 200 activity rows, hover, scroll, palette; latency probe | `spikes/reshape/home-blitz/` | Frame and input-to-paint numbers on the owner's machine | opus |
| 0.4 | Cloud send proof: `claude -p --cloud <id>` with stdin, on two accounts | `spikes/reshape/cloud-send.md` | Message appears in the session; exit codes recorded | sonnet |
| 0.5 | Reproduce pain (h) local Claude start error and pain (e) GitHub 404; write down the cause | `spikes/reshape/repro.md` | One confirmed cause each, or "cannot reproduce" with the steps tried | sonnet |
| 0.6 | Size estimate: build with plugins, workflow, anu, narro, vt features off | `spikes/reshape/size.md` | Byte counts per cut | haiku |

**Gate G0** (owner decides with the numbers):

- Preview refresh ≤ 1 s after output. Open-to-focus ≤ 300 ms. Paste is intact.
- Blitz spike: no visible flicker on pointer move, frame p95 ≤ 8 ms, input-to-paint p95 ≤ 50 ms on the
  owner's machine. **Fail → E2 fallback: `neil-gui` is built on the system webview instead.** Phases 1,
  3 and 4 are unchanged either way.
- Cloud send works on both accounts. Fail → Send becomes "Open in browser" only, and R2 is raised.
- Owner signs D1 to D6 on the proposal page.

## Phase 1: core model and CLI (no UI change)

Goal: projects, activities, accounts and scoped discovery work from the command line.

| ID | Task | Files | Tests | Model |
|---|---|---|---|---|
| 1.1 | Migration `0025_projects.sql`: `project`, `activity`, `activity_event`, indexes | `crates/neil-storage/migrations/`, `crates/neil-storage/src/project.rs` | Migration up on a copy of a 0024 database; old tables byte-identical; round-trip CRUD | sonnet |
| 1.2 | `neil-project` crate: types, kinds, state enum, commands (create, rename, archive, add, move, remove), "last activity" ordering | `crates/neil-project/src/{lib,model,cmd,query}.rs` | Unit tests per command; ordering property test | opus |
| 1.3 | Accounts: UI-facing `Account` over profiles; add-account command that writes config and returns the sign-in argv; status through `claude auth status` | `crates/neil-core/src/config/profile.rs`, `crates/neil-project/src/account.rs` | Env of spawned child holds only the allowlist plus config dir; no file under the config dir is opened by Neil (test with a watching fake fs) | opus |
| 1.4 | Scoped discovery (E5): default filter is `[[repos]]`; no-repo rows hidden unless Neil-started | `crates/neil-core/src/scope_filter.rs`, `apps/neil-desktop/src/wire.rs` | Table test: configured, unconfigured, no-repo, Neil-started | sonnet |
| 1.5 | Discovery to activities: cloud rows become `activity(kind=cloud, project_id NULL)`; suggestion by repo then branch prefix; auto-link branch and PR into the session's project | `crates/neil-project/src/discover.rs`, `apps/neil-desktop/src/cloud_api_source.rs` | Fixture list with 5 sessions gives the expected Unsorted rows and links; second poll adds nothing | sonnet |
| 1.6 | CLI: `neil project ls/new/rename/archive`, `neil activity ls/add/move/rm`, `neil account ls/add/status`, all with `--json` | `apps/neil-desktop/src/cli.rs`, `apps/neil-desktop/src/project_cli.rs` | Snapshot tests of `--json` output on demo data | sonnet |
| 1.7 | Docs: `docs/PROJECTS.md`, update `docs/PROFILES.md` wording | docs | Links check | haiku |

**Gate G1:** all workspace tests pass. Old UI still starts and behaves the same. An old database opens
with no data change. Size ≤ gate. Security review of 1.3.

## Phase 2: terminals through tmux, and the new UI

Goal: the app the owner sees is the proposal. Old UI is off by feature.

| ID | Task | Files | Tests | Model |
|---|---|---|---|---|
| 2.1 | `neil-mux` driver: shapes for `tmux -L neil` (new-session, has-session, capture-pane, load-buffer, paste-buffer, pipe-pane, kill-session, list-sessions); session names from activity ids only | `crates/neil-mux/src/{lib,tmux,log}.rs`, `crates/neil-runner/src/shape.rs` | Integration tests against a real tmux in CI (Linux, macOS); name and argv injection tests; timeout test | opus |
| 2.2 | Launcher adapters: Ghostty, WezTerm, kitty, custom `{attach}`; focus if already open | `crates/neil-mux/src/launch.rs` | Argv snapshot per adapter; custom command parsed without a shell | sonnet |
| 2.3 | History: `pipe-pane` log per activity under the data dir (0600, size cap, rotation); reopen after reboot prints the log tail, then starts the shell or `claude --resume` | `crates/neil-mux/src/log.rs`, `crates/neil-orchestrator/src/reopen.rs` | Kill the tmux server in a test, reopen, tail is shown; cap enforced; redactor applied to previews, not to the raw log (documented) | opus |
| 2.4 | Start paths through tmux for `terminal`, `local`, `opencode`; Claude hooks kept; fixes pain (g) and (h) with the cause from 0.5 | `crates/neil-backend/src/{local_claude,local_opencode,shell}.rs`, `crates/neil-orchestrator/src/orchestrator.rs` | Fake-binary tests: each kind starts, state changes on hook events | opus |
| 2.5 | Checkout on open (E7): fetch, switch when clean, worktree when dirty, setting with three values | `crates/neil-core/src/checkout.rs`, `crates/neil-orchestrator/src/checkouts.rs` | Temp-repo tests: clean, dirty, missing branch, detached head; no stash, reset or checkout of files ever issued (shape-level assertion) | opus |
| 2.6 | `neil-app` view-model: Home, detail, add, palette, toast; 9 actions; no toolkit types | `crates/neil-app/src/{state,action,reduce,home,detail,palette}.rs` | Reducer tests for the six flows on the proposal page | opus |
| 2.7 | Settings model from schema (E11): control per key, search, save-on-edit with undo, layer lock message | `crates/neil-app/src/settings.rs`, `crates/neil-schema/src/lib.rs` | **Coverage test: every schema key has a control**; edit round-trips to TOML; unknown key still rejected | opus |
| 2.8 | `neil-gui` render layer (Blitz, or webview per G0): Home, detail, add, palette, settings; theme tokens from `neil.css`; light and dark; narrow width | `crates/neil-gui/src/`, `crates/neil-gui/assets/neil.css` | Screenshot tests on demo data for each screen and theme; AccessKit tree test; "no hover style without an action" test | sonnet |
| 2.9 | Preview and paste box in detail; saved-prompt chips (static list until 4.3) | `crates/neil-app/src/detail.rs`, `crates/neil-mux/src/preview.rs` | Preview polling is off-thread and stops when the detail closes; paste never sends Enter without Send | sonnet |
| 2.10 | Switch: new UI default; old `neil-ui`, `neil-vt`, holder and terminal patches behind feature `legacy-ui`, off in release | `apps/neil-desktop/Cargo.toml`, `apps/neil-desktop/src/main.rs`, `vendor/` | Release build has no `neil-ui` symbols; size recorded | sonnet |
| 2.11 | Doctor: tmux present and version, terminal app found, claude and gh found | `apps/neil-desktop/src/doctor.rs` | Fake PATH tests | haiku |
| 2.12 | Docs: `docs/TERMINALS.md` replaces `docs/SHELLS.md`; `docs/UX.md`, `docs/CONFIG.md` updated; screenshots regenerated | docs | Links check | haiku |

**Gate G2:**

- The six flows on the proposal page work on the owner's machine, mouse only and keyboard only.
- Hover and scroll budgets from G0 hold on the full UI. Fail → webview fallback for `neil-gui` (2.8
  redone; 2.6 and 2.7 unchanged).
- Release binary is smaller than today's. The plan proposes a new, lower gate value to the owner.
- Bench: no call on the UI thread longer than 4 ms in the flows (existing bench harness).
- Owner sign-off to delete legacy code in Phase 5.

## Phase 3: integrations as activities

| ID | Task | Files | Tests | Model |
|---|---|---|---|---|
| 3.1 | Cloud send (E6): shape `claude_cloud_send` (message on stdin, account env), queued state, reply through transcript poll; remove attach action | `crates/neil-backend/src/cloud_cli.rs`, `crates/neil-runner/src/shape.rs`, `crates/neil-orchestrator/src/cloud_follow.rs` | Fake-claude test: argv, stdin, env; message with quotes and newlines; refusal text surfaces as an error row | opus |
| 3.2 | "Continue locally": teleport plus 2.5 checkout, new `local` activity in the same project | `crates/neil-orchestrator/src/cloud_follow.rs` | Temp-repo test | sonnet |
| 3.3 | PR activities: add by URL or `owner/repo#n`; verify repo and branch once with URL-escaped branch (pain e); checks and review summary from existing snapshots | `crates/neil-github/src/{detail,snapshot}.rs`, `crates/neil-project/src/pr.rs` | Branch names with `/`, `#`, spaces; 404 gives "no access with this account" versus "not found" | sonnet |
| 3.4 | Slack thread activities: add by URL; read and reply through the Claude connector; interval setting, minimum 300 s; cost cap shown | `crates/neil-subscribe/src/connector.rs`, `crates/neil-bridge/src/slack.rs`, `crates/neil-project/src/slack.rs` | Fake-claude tests; only read tools allowed on read, one send tool on reply | sonnet |
| 3.5 | Command watcher (E8): subscription kind `command`, conditions, rising-edge notify, hot reload from the database | `crates/neil-subscribe/src/command.rs`, `crates/neil-subscribe/src/lib.rs`, `crates/neil-storage/migrations/0026_watchers.sql` | No shell is spawned (argv test); timeout kills the child; output cap; redaction; edge test (match, match, clear, match gives 2 notifications) | opus |
| 3.6 | Watcher UI and CLI: form with Test run; `neil watch add/ls/pause/test` | `crates/neil-app/src/watch.rs`, `apps/neil-desktop/src/project_cli.rs` | Reducer tests; CLI snapshots | sonnet |
| 3.7 | Notifications: needs-you, check failed, watcher match; title and state only | `crates/neil-bridge/src/`, `crates/neil-core/src/notify_rt.rs` | Payload contains no activity text (test) | sonnet |
| 3.8 | Paste-a-link recogniser for Add activity | `crates/neil-project/src/link.rs` | Table test of URL forms | haiku |

**Gate G3:** secret audit rerun (`docs/design/secret-exposure-audit.md` checklist) on new paths: no
token read, no secret in events or logs. Watcher security review. UI-thread bench holds. Size ≤ gate.

## Phase 4: AI-first

| ID | Task | Files | Tests | Model |
|---|---|---|---|---|
| 4.1 | Plan step types and executor: closed set from E9, each step maps to an existing command | `crates/neil-project/src/plan.rs` | Every step type has an executor test; unknown step rejected | opus |
| 4.2 | Planner: `neil plan "<prompt>" --json`; `claude -p` with no tools, JSON schema, account choice, budget cap; input is names only | `apps/neil-desktop/src/plan.rs`, `crates/neil-runner/src/shape.rs` | Fake-claude tests: valid plan, invalid JSON, extra fields, over-long plan; prompt contains no path contents and no secret | opus |
| 4.3 | Saved prompts (E10): files, variables, auto-attach rules, settings section, chips | `crates/neil-project/src/prompts.rs`, `crates/neil-app/src/settings.rs` | Variable expansion; attach on start per kind; control characters rejected | sonnet |
| 4.4 | New-project screen: prompt, plan checklist, Create; "Create empty project" | `crates/neil-app/src/new_project.rs`, `crates/neil-gui/src/` | Reducer test: nothing executes before Create; unticked steps skipped; partial failure leaves a usable project and a clear error row | sonnet |
| 4.5 | `neil mcp`: the step set as tools for running sessions; each call needs a click in Neil; off by default | `apps/neil-desktop/src/mcp.rs` | Call without confirmation changes nothing | opus |
| 4.6 | Docs: `docs/AI.md`; update the `docs/skills/neil-config` skill for the new commands | docs | Links check | haiku |

**Gate G4:** no step runs before confirmation (test plus manual check). A plan containing a command
watcher shows the full argv. Planner cost per plan is capped and shown.

## Phase 5: removal and polish

| ID | Task | Files | Tests | Model |
|---|---|---|---|---|
| 5.1 | Delete legacy: `crates/neil-ui`, `neil-vt`, `neil-plugin`, `neil-workflow`, `neil-rules`, `neil-anu`, `neil-narro`, `neil-board`, `holder.rs`, `web.rs`, unused `vendor/` patches, `spikes/` | workspace | Build, tests, `cargo deny`, `cargo audit` | sonnet |
| 5.2 | Lower the size gate to measured size plus 3% (owner approves the number) | `.github/workflows/perf.yml` | CI | haiku |
| 5.3 | Config cleanup: remove dead keys with a clear load error that names the replacement | `crates/neil-core/src/config/` | Old config file gives one actionable message per dead key | sonnet |
| 5.4 | Docs sweep, README, site, changelog | `docs/`, `site/`, `README.md` | Links check | haiku |
| 5.5 | Close out `docs/design/native/03-plan.md` with a pointer here | docs | none | haiku |

**Gate G5:** owner accepts the release candidate.

## Order and parallel work

```
0.1 0.2 0.3 0.4 0.5 0.6      (parallel)  → G0
1.1 → 1.2 → 1.5 → 1.6 ;  1.3, 1.4 parallel after 1.1                → G1
2.1 → 2.2, 2.3 → 2.4 ;  2.5 parallel ;  2.6, 2.7 parallel → 2.8 → 2.9 → 2.10   → G2
3.1 to 3.8 mostly parallel (3.6 after 3.5)                           → G3
4.1 → 4.2, 4.4 ;  4.3 parallel ;  4.5 last                           → G4
5.x                                                                  → G5
```

Phase 1 can start before G0 closes: it does not depend on the terminal or GUI decision.

## What the owner decides, and when

| When | Decision |
|---|---|
| Now | D1 to D6 on the proposal page |
| G0 | Blitz or webview, from measured numbers. Slack interval trade-off (R3). Windows scope (R5). |
| G2 | Delete legacy code. New size gate value. |
| G4 | Turn on `neil mcp` or leave it off |

## Open points carried from round 2

- R2: both Claude CLI channels used here are not stable public contracts. Doctor probes them at start.
- R3: 60 s Slack checks need an owner-supplied CLI. The default is 300 s through the connector.
- R4: if window switching is rejected after real use, the embedded option is xterm.js in a webview
  attached to the same tmux session. `neil-mux` does not change.
- Pain (f) needs a screenshot from the owner to confirm what "Neil menu" refers to.
