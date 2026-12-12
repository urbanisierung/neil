# 11 Strategy round 3: implementation plan (2026-12-11, lane stage/tui9-eval)

Base: [`11-strategy-r1.md`](11-strategy-r1.md) (study), [`11-strategy-r2.md`](11-strategy-r2.md)
(scores, specs S1–S6). This note splits the batch into six lanes that run in parallel. A
lane reads its section here, its spec in round 2, and
[`10-eval-r3-plan.md`](10-eval-r3-plan.md) §1 (rules H1–H13, which all still hold).

## 1. Rules added or changed for this batch

| # | Rule |
|---|---|
| H10' | Gates as H10, and `scripts/tui-probe.sh` and `scripts/size-gate.sh` are run, not skipped; the handoff quotes both outputs. Binary size work is deferred: a lane does not start size projects, but the gate is never raised. |
| H11' | Branch `stage/tui9-<x>` from `stage/tui2` after `stage/tui9-eval` is merged. Push only there. Never force-push or rebase. |
| H13' | Handoff file `docs/design/tui/11-<x>-handoff.md`. |
| H14 | New `git` shapes are read-only by construction: `GIT_OPTIONAL_LOCKS=0`, `--no-ext-diff`, `--no-textconv`, no `fetch`, no `gc`. A test runs each shape in a fixture repository and asserts that no file under the repository changed (mtime and content hash of the tree and of `.git`). |
| H15 | No model call for UI text (briefs, summaries, group titles). Tokens are spent only when the user starts or prompts a session. |
| H16 | A shared file between instances is never waited for: busy timeout 50 ms, on a job, and a visible `unknown` state on failure. |
| H17 | Lane rows have two columns: title and status. A lane that adds a state adds a glyph to the status column through `views/status.rs`, never a column. |

## 2. The lanes

| Lane | Scope | Spec | Model |
|---|---|---|---|
| `tui9-usage` | Usage strip, usage card `%`, start preflight, forecast queue gate | S1 | sonnet |
| `tui9-rows` | Title groups, two-column rule, catch-up card `w` | S2 | opus |
| `tui9-review` | Review view `R` for local work, read-only diff shapes, notes to the session | S3 | opus |
| `tui9-handoff` | Handoff card `H`: local to cloud, cloud to local without preconditions | S4 | opus |
| `tui9-instances` | Instance registry, leader for schedules, presence, `I` | S5 | opus + second review |
| `tui9-plugins` | Plugin install/show, plugin subscriptions to Feed, secret store, demo plugin | S6 | sonnet |

### 2.1 `tui9-usage` (sonnet)

Owns: `crates/neil-core/src/limits.rs`, `crates/neil-ui/src/views/ledger/limits.rs`,
`crates/neil-tui/src/views/lanes/status.rs`, new `views/lanes/usage.rs`,
`crates/neil-orchestrator/src/queue.rs`, `apps/neil-desktop/src/limits_cmd.rs`,
`docs/LEDGER.md`. Tests: new `crates/neil-tui/tests/lanes_usage.rs`, snapshot area
`lanes_usage`.

Tasks:
1. Pure functions with unit tests first: `forecast_after(window, history, extra, now)`,
   `top_burners(usage_hour, n)`, `strip_text(limits, width)` (wide, narrow, unknown, stale).
2. Strip on the right of the lanes status line; hidden only under 60 columns.
3. `%` usage card in Details (windows, forecast, burn per hour, top five sessions).
4. Preflight line: one function `usage::preflight_line()` called by the start forms.
5. `QueueGate::Wait { why: "limit forecast" }` when the forecast is reliable and
   `limits.hold_queue_on_forecast` is true; `neil usage --json` gains `forecast_after`.

Acceptance:
- Snapshots 80x24, 120x40, 200x60 for: normal, rising `▲`, `!` at 90 %, unknown, stale
  (grey word `old`), `NO_COLOR`.
- No data never shows `0 %`. A thin history shows no forecast and never holds the queue.
- A start by hand is never held. A held row reads `queued: limit forecast` and starts when
  the forecast clears (test with the virtual clock).
- No new process and no new timer: the 20 s poller is the only reader (asserted by test).

### 2.2 `tui9-rows` (opus)

Owns: `crates/neil-tui/src/views/lanes/rows.rs`, new `crates/neil-ui/src/title_group.rs`,
new `views/lanes/catchup.rs`, `crates/neil-ui/src/views/list.rs` (sessions lens grouping),
`docs/LANES.md` "Status at a glance". Tests: `tests/lanes_status.rs` (extend), new
`tests/lanes_rows.rs`, snapshot areas `lanes_rows`, `lanes_catchup`.

Tasks:
1. `title_group::group(titles) -> Vec<Group>`: shared leading words (2 or more), 3 or more
   siblings of one kind, stable order, Unicode-safe word split. Property tests: every row
   is in exactly one place; the result is the same for any input order.
2. Group row with count and state tally; child rows show their rest; `h` `l` fold; fold
   state kept in prefs per project.
3. A child that needs you is shown under a closed group; the group row starts with `!`.
4. Column audit: every row kind renders title + status only; moved facts appear in
   Details (`views/lanes/view.rs`, added lines only).
5. Catch-up card `w`, automatic after 10 minutes without focus; `ui.catch_up` setting.

Acceptance:
- Demo data with 12 similar titles (`fix flaky test in …`) renders as one group at all
  three sizes; a test fails if any lane row has more than two columns.
- Find (`/`) and `g` still reach a child inside a closed group and open the group.
- Grouping 5,000 rows stays under 300 µs (bench in `benches/frame.rs`); frame budgets hold.
- Catch-up lists only changes after `last_focus_at`; `Enter` jumps; nothing opens when
  nothing changed.

### 2.3 `tui9-review` (opus)

Owns: `crates/neil-runner/src/shape.rs` (three new shapes), new
`crates/neil-orchestrator/src/review.rs`, new `crates/neil-ui/src/stage/review_pane.rs`,
new `crates/neil-tui/src/views/lanes/review.rs`, new `docs/REVIEW.md`. Tests: new
`neil-runner/tests/readonly_git.rs` (H14), `tests/lanes_review.rs`, area `lanes_review`.

Tasks:
1. Shapes `GitMergeBase`, `GitDiffStat`, `GitDiffFile` with the H14 test first.
2. `review::load(dir) -> ReviewSet` on a job: base, files, `+n −m`, caps (2 MiB per file,
   400 files), binary files named only.
3. View: file list and diff, keys of S3; the diff reuses the PR diff renderer
   (`views/stage/pr.rs` is called, not changed).
4. Notes: `c` on a hunk, list of notes in the footer, `Ctrl+S` sends one prompt to the
   session through the existing send path; notes cleared after a successful send.
5. Row state `Δn` (provided to `rows.rs` as one function) and "seen" tracking in memory.

Acceptance:
- H14 test green on Linux and macOS runners; no shape appears in the write list.
- Reviewing 400 files with a 2 MiB file keeps key to frame p99 under 1.5 ms (probe).
- A note prompt contains `path:line` and the note text, nothing from outside the diff;
  text passes the redactor.
- `R` on a cloud session opens the PR diff or a toast; on opencode it works (it is `git`).
- `typing.rs` has a row for the note field.

### 2.4 `tui9-handoff` (opus)

Owns: `crates/neil-orchestrator/src/handoff.rs`, `crates/neil-orchestrator/src/branch_here.rs`,
new `crates/neil-tui/src/views/lanes/handoff.rs`, `crates/neil-storage/src/links.rs`,
`docs/CLOUD_FOLLOW.md`, `docs/LOCAL.md`. Tests: `neil-orchestrator/tests/handoff.rs`
(new), `tests/lanes_handoff.rs`, area `lanes_handoff`.

Tasks:
1. `to_cloud_checks(dir, profile) -> Vec<Check>` with existing shapes only (`GitStatus`,
   `GitRevParse`, remote ref compare without fetch); each check has a fix text.
2. `brief(session) -> String` without a model (H15): title, branch, last user prompt,
   status summary; editable form.
3. Card `H` for a local session: checks, fix actions ("ask the session to commit and
   push", "copy brief"), start of the cloud session with the fake backend in tests.
4. Card `H` for a cloud session: teleport if possible, else worktree route preselected
   with the reason in words.
5. Link both rows (`→ cloud`, `← local` as status glyph words; `o` jumps).

Acceptance:
- Neil runs no `git push`, `commit`, `stash` or `fetch` in any path (shape list test).
- Each failing check has a snapshot with its fix line; all-green leads to the brief form.
- Unverified claude behaviour is listed in the handoff with how it was tested
  (`docs/VERIFY-CLOUD.md` gets the manual steps).
- `typing.rs` has a row for the brief field.

### 2.5 `tui9-instances` (opus, second review)

Owns: new `crates/neil-core/src/instance.rs`, new `crates/neil-storage/src/instances.rs`,
`crates/neil-workflow/src/sched.rs` and `crates/neil-subscribe/src/sched.rs` (leader check,
one call each), new `apps/neil-desktop/src/instances_cmd.rs`, new
`views/lanes/instances.rs`, `docs/PROFILES.md`. Tests: `neil-storage/tests/instances.rs`,
`tests/lanes_instances.rs`, area `lanes_instances`.

Tasks:
1. Registry file `<config root>/instances.db` (0600, WAL, own connection, 50 ms busy
   timeout); heartbeat job every 5 s; dead after 20 s; pid reuse guarded by a start nonce.
2. Leader per profile (oldest live row); schedulers ask `is_leader(profile)` before a run;
   takeover test with two registries and a virtual clock.
3. Presence: open session ids per instance; row glyph `⧉ name`; read-only view with
   "live in <name>"; `i` asks before taking the keyboard.
4. `I` card and `neil instances [--json]`.
5. Second review reads: file permissions, no secret in the registry, behaviour when the
   file is missing, corrupt or on a slow disk.

Acceptance:
- Two instances of one profile: each schedule and subscription fires once (integration
  test with two processes of `neil demo`).
- Killing the leader: the other takes over within 20 s, no run is lost or doubled.
- A locked or missing registry never delays a frame (probe with the file locked);
  the status line shows `instances: unknown`.
- Existing single-instance start is unchanged when no other instance runs.

### 2.6 `tui9-plugins` (sonnet)

Owns: `crates/neil-plugin/src/` (all), new `crates/neil-subscribe/src/plugin.rs`,
`apps/neil-desktop/src/plugin.rs`, `examples/plugins/acme-tracker/` (new),
`docs/PLUGINS.md`, `docs/SUBSCRIPTIONS.md` plugin section. Tests:
`neil-plugin/tests/install.rs`, `neil-subscribe/tests/plugin.rs`, `tests/lens_feed.rs`
(extend), area `lens` (feed rows only).

Tasks:
1. `neil plugin install` (compile helper, sha256 shown, capabilities asked once) and
   `neil plugin show`.
2. `SecretStore` over the keychain; `neil plugin secret set` (stdin); injection only into
   an `http` call to a manifest host; the value never returns to the plugin or a log.
3. Subscription `kind = "plugin"`: scheduler calls `poll`, events become Feed rows.
4. Settings "Plugins" group through `docs::FIELDS` rows (no edit of `settings.rs`).
5. Demo plugin `acme-tracker` (reads a fixture, emits two events) as test fixture.

Acceptance:
- Install, enable, subscribe and see Feed rows with the demo plugin, in a test without
  network.
- A changed component is disabled until re-enabled (existing rule, new test through
  install). A plugin over budget is suspended and the Feed says so.
- A secret appears in no event, log, snapshot or `plugin show` output (redaction test).
- The "Not yet" list in `docs/PLUGINS.md` is rewritten to what is still open.

## 3. Shared touch points

| File | Who adds what |
|---|---|
| `views/lanes/mod.rs` `key()` | usage: `%`. rows: `w`. review: `R`. handoff: `H`. instances: `I`. One arm each next to the existing arms; state fields appended to `Lanes`. Nobody restructures it. |
| `crates/neil-ui/src/stage/keys.rs` hint tables, `tests/golden/keys.txt` | One hint row per new key by its lane; goldens regenerated after each merge. |
| `views/lanes/rows.rs` | rows owns. review (`Δn`), handoff (`→ cloud`, `← local`), instances (`⧉`) each add one call to a function in their own file. |
| `views/status.rs` | One glyph table entry per lane: `▲`, `Δ`, `→`/`←`, `⧉`. Appended at the end. |
| `views/lanes/view.rs` (Details) | One dispatch line per lane to its own card function. rows adds the moved facts. |
| `views/lanes/status.rs` | usage owns. instances adds one call for `schedules: run by …`. |
| `views/lanes/local.rs`, `picker.rs` (start forms) | usage: one call to `usage::preflight_line()`. |
| `neil-core/src/config/{schema,docs}.rs`, generated schema and `CONFIG.md` block | usage (`limits.hold_queue_on_forecast`), rows (`ui.catch_up`), plugins (settings rows). Regenerated after each merge, never merged by hand. |
| `neil-core/src/capabilities.rs`, `docs/CAPABILITIES.md` | One entry per lane. |
| `neil-storage/src/migrate.rs` | handoff (link kinds) only. instances uses its own file, no migration. |
| `tests/typing.rs` | review, handoff: one row each at the end. |
| `apps/neil-desktop/src/{cli.rs,main.rs}` | instances and plugins: one subcommand arm each. |
| `apps/neil-desktop/src/demo.rs` | rows: similar titles. usage: limits rows. Appended blocks. |
| `CHANGELOG.md` | One line per lane under "Unreleased". |

## 4. Merge order into `stage/tui2`

1. `tui9-rows` (changes most lane snapshots; first so the others regenerate once).
2. `tui9-usage` (status line).
3. `tui9-review`.
4. `tui9-handoff`.
5. `tui9-plugins`.
6. `tui9-instances` (after its second review).

Lanes 3 to 5 may land in any order. Before its merge each lane merges `stage/tui2` in,
regenerates generated files and its own snapshots, and runs the gates again.

## 5. Docs to update

| Doc | Lane |
|---|---|
| `docs/LANES.md` (keys `%` `w` `R` `H` `I`, groups) | each lane its own row; rows owns the file |
| `docs/LEDGER.md`, `docs/REVIEW.md` (new), `docs/CLOUD_FOLLOW.md`, `docs/LOCAL.md`, `docs/PROFILES.md`, `docs/PLUGINS.md`, `docs/SUBSCRIPTIONS.md` | owner lane |
| `README.md` feature list, `site/` pages | a follow-up `tui9-site` lane after the merges, from the handoffs |
| `docs/SECURITY.md` | review (H14), instances (registry file), plugins (secret store): one paragraph each |

## 6. Later (not in this batch)

| Item | Why later |
|---|---|
| I9 collision radar, I12 race | Build on the review shapes and handoff links. |
| I11 issues as a source (`a i`) | Needs new `gh` shapes and a row kind; own lane. |
| Plugin inbox panel, `request-write` approval card | Second half of the plugin "Not yet" list. |
| I17 port leases, I15 cost per outcome | Small; next batch fillers. |
| I13 cloud answer path (O5) | Needs verified claude behaviour on a real account first. |
| I14 transcript find, I16 session health, I23 spec first, I18 performance debts | Need a privacy or design round. |
| I19 ACP agents, I21 phone reach, I22 team view, I24 timeline | Future. |
| I20 merge train | Cut: writes to shared branches. |
| Binary size | Deferred by the owner. |

## 7. Open points for the owner (defaults chosen)

| # | Default | Alternative |
|---|---|---|
| P1 | Forecast holds only queued and workflow starts, on by default. | Off by default; or also warn-confirm manual starts. |
| P2 | Title groups need 3 siblings and 2 shared leading words. | 2 siblings; or user-named groups only. |
| P3 | Review never pushes or opens a PR. | A guarded "open PR" action in a later lane. |
| P4 | Local to cloud: Neil never pushes; the session is asked to. | A guarded push shape with confirm (weakens Q7). |
| P5 | Instance leader is the oldest live instance. | A setting that names the leader. |
| P6 | Plugins: install from a local path only. | A signed index of plugins later. |
