# 12 Activities round 3: implementation plan (2026-12-11, lane stage/tui10-eval)

Base: [`12-activities-r1.md`](12-activities-r1.md) (study),
[`12-activities-r2.md`](12-activities-r2.md) (scores, abstraction §3, specs S1–S6). This
note splits the batch into six lanes: one shared lane first, then five in parallel. A lane
reads its section here, its spec in round 2, and the rules H1–H17
([`10-eval-r3-plan.md`](10-eval-r3-plan.md) §1, [`11-strategy-r3-plan.md`](11-strategy-r3-plan.md) §1).

## 1. Rules added or changed for this batch

| # | Rule |
|---|---|
| H11'' | Branch `stage/tui10-<x>` from `stage/tui2` after `stage/tui10-eval` is merged; the five parallel lanes branch after `tui10-kind` is merged. Push only there. Never force-push or rebase. |
| H13'' | Handoff file `docs/design/tui/12-<x>-handoff.md`. |
| H18 | A kind lives in one file `views/lanes/kinds/<kind>.rs` plus one row in `KINDS`. A lane adds no `match` on `ActivityKind` outside `view_of`. A test greps for it. |
| H19 | A polled kind reads only through `kinds/poll.rs`. No timer, no thread, no `gh` call of its own. |
| H20 | A row never spends tokens. A session starts only from `s` with the brief shown and editable; text from outside (issue body, log, plugin text) is capped, redacted and never sent without that step. |
| H21 | A process Neil starts for a row ends with the instance (process group), has a scrubbed environment and stores none of it. |
| H22 | Every new kind has rows in `neil demo` (`acme/widgets` only) and snapshots at 80x24, 120x40, 200x60 with `NO_COLOR`, each asserting two columns. |

## 2. The lanes

| Lane | Scope | Spec | Model | Starts |
|---|---|---|---|---|
| `tui10-kind` | Kind table, `KindView`, generic poll, `Step::AddItem`, migration 0032; existing kinds moved behind it | §3 | opus + second review | first |
| `tui10-issue` | Issue kind `a i`; subscription conditions "review requested" and "assigned to me" | S1, S3 | opus | after kind |
| `tui10-run` | Run kind `a r` (CI, nightly, deploy workflows) | S2 | sonnet | after kind |
| `tui10-service` | Service kind `a d` (dev server, watcher, one-shot test run) | S4 | opus | after kind |
| `tui10-note` | Note kind `a n`; `slack` hidden; `LANES.md` drift (F6, F7) | S5 | sonnet | after kind |
| `tui10-ext` | External kind `a e`; plugin capability `activities`; demo plugin | S6 | opus | after kind |

### 2.1 `tui10-kind` (opus, second review)

Owns: new `crates/neil-core/src/kind.rs`, `crates/neil-core/src/project.rs` (kind part),
`crates/neil-core/src/plan.rs` (`Step::AddItem`), new
`crates/neil-storage/migrations/0032_activity_state.sql` (+ down), new
`crates/neil-storage/src/activity_state.rs`, `apps/neil-desktop/src/projects_cmd.rs` and
`home_store.rs` (the generic arm), new `crates/neil-tui/src/views/lanes/kinds/{mod,poll,
session,terminal,pr,watch_pr,watch_cmd}.rs`, and the match sites of F1 in `rows.rs`,
`open.rs`, `status.rs`, `view.rs`, `find.rs`, `picker.rs`, `home/store.rs`. Tests: new
`neil-core/tests/kinds.rs`, `neil-storage/tests/activity_state.rs`, `tests/lanes_kinds.rs`.

Tasks:
1. `KindSpec`, `KINDS`, `State`, `ItemState` with tests: marks unique, letters unique,
   stored strings equal to today's, every variant has a row.
2. Migration 0032 and `activity_state` / `activity_spec` read and write (job only; panics
   on the loop thread in debug, as storage does).
3. `Step::AddItem` with `validate`, `describe`, executor arm, allow-list by `origin`.
4. `KindView` and `view_of`; move the seven kinds, one file each, no behaviour change.
   `slack` gets the default view.
5. `kinds/poll.rs`: generic queue; the PR status read becomes its first user; leader check
   through the instance registry; `activity_state` read into the snapshot.
6. Picker rows and letters come from `KINDS` (`Start` keeps only the non-kind entries
   `s k q`). One arm in `lanes/mod.rs` `key()` forwards to `KindView::key`.
7. Nesting for `parent_of_sessions` and the `Tokens … (n sessions)` Details line.
8. A stub kind behind `#[cfg(test)]` proves "one row, one file".

Acceptance:
- Every existing snapshot and golden is byte-identical. `cargo test --workspace` green.
- The H18 grep test passes: no `match` on `ActivityKind` outside `kinds/mod.rs` and
  `kind.rs`.
- Poll: with 200 polled rows and a reader that takes 2 s, key to frame p99 stays inside
  the probe budget; a failed read keeps the last value; a non-leader issues no read.
- Old databases migrate; the down migration restores them; unknown stored kinds still load
  as today.
- Second review reads: migration, poll fairness (selected row first, no starvation), the
  allow-list.

### 2.2 `tui10-issue` (opus)

Owns: new `kinds/issue.rs`, `crates/neil-runner/src/shape.rs` (shapes `GhIssueList`,
`GhIssueView`), new `crates/neil-github/src/issue.rs`, `views/lanes/subs.rs` and
`apps/neil-desktop/src/pr_subs.rs` (two conditions), `docs/SUBSCRIPTIONS.md`. Tests:
`neil-runner/tests/readonly_gh.rs` (new), `tests/lanes_issue.rs`, `tests/lanes_subs.rs`
(extend), area `lanes_issue`.

Tasks:
1. Shapes with argv tests first; both in the read list, none in the write list.
2. Parse to `ItemState` (unit tests on fixtures: open, done, not planned, linked PR).
3. `a i` flow: repository step skipped for one repository; list with filter; typed
   `acme/widgets#12`.
4. `s`: brief form (local or cloud, usage preflight line), session filed under the issue.
5. Conditions "review requested from me" (WatchPr, needs you until reviewed) and
   "assigned to me" (Issue rows), baseline on first poll.

Acceptance:
- An issue row never starts with `!`; a new comment shows `•` until the row is seen.
- Issue → session → branch → PR renders as one tree; the group row tallies the sessions.
- The brief is at most 4,000 characters of body, passes the redactor, and nothing is sent
  before `Ctrl+S`. `typing.rs` has rows for the filter and the brief.
- Without `gh` or login: the row shows `…` and Details say what to run; nothing blocks.
- A review-requested PR appears once, notifies once, and clears after the review.

### 2.3 `tui10-run` (sonnet)

Owns: new `kinds/run.rs`, `shape.rs` (shapes `GhWorkflowList`, `GhRunList`), new
`crates/neil-github/src/run.rs`, new `docs/RUNS.md`. Tests: `readonly_gh.rs` (its rows),
`tests/lanes_run.rs`, area `lanes_run`.

Tasks:
1. Shapes and parsing to `ItemState` (queued, running, success, failure, cancelled, no run
   yet).
2. `a r` flow: repository, workflow or "all", branch with the default preselected.
3. Details: failure line first, last five runs; `Enter` loads the failed log on a job
   (64 KiB cap, redacted, scroll keys of the command watch).
4. `s`: brief from the failed job, step and log tail. `o` run page.
5. One OS notification per new failure through the existing notify path.

Acceptance:
- A failed latest run needs you until it is seen or a newer run is green; `g` reaches it.
- 30 s cadence only while running, 120 s otherwise (virtual clock test).
- No write shape: no re-run, no cancel, no dispatch (shape list test).
- Demo rows: `CI · main` green, `deploy · main` running, `nightly · main` failed.

### 2.4 `tui10-service` (opus)

Owns: new `kinds/service.rs`, new `crates/neil-orchestrator/src/service.rs`, new
`apps/neil-desktop/src/services.rs`, new `crates/neil-core/src/port_hint.rs`, new
`docs/SERVICES.md`, `docs/SHELLS.md` (one paragraph). Tests:
`neil-orchestrator/tests/service.rs`, `tests/lanes_service.rs`, area `lanes_service`.

Tasks:
1. `port_hint::find(line) -> Option<u16>`: pure, unit and property tests (`localhost`,
   `127.0.0.1`, `0.0.0.0`, `[::1]`; ignores ports in stack traces without a host).
2. `service::Host`: start on the Terminal's PTY host, argv without a shell, scrubbed
   environment, process group, stop on drop; restart policy; state events on the bus.
3. `a d` form: command with suggestions, folder, mode `keep` / `once`.
4. Badge, Details with live output (5,000 lines, redacted before stored), `s`, `r`, `o`.
5. Presence: `⧉` in other instances through the instance registry; "start with Neil".

Acceptance:
- Quitting Neil, or killing it with a signal that can be caught, leaves no child process
  (integration test with a script that spawns a grandchild).
- A service that prints 10 MB/s keeps key to frame p99 inside the probe budget.
- Neil creates no file in the service folder (mtime and hash test as H14).
- `once` with exit 1 needs you; `keep` that exits restarts at most 3 times when set.
- `typing.rs` has a row for the command field. The spec in the database has no
  environment and passes the redaction test.

### 2.5 `tui10-note` (sonnet)

Owns: new `kinds/note.rs`, new `crates/neil-ui/src/checklist.rs`, `docs/LANES.md` (kind
table, `a k`, `O`). Tests: `tests/lanes_note.rs`, area `lanes_note`.

Tasks:
1. `checklist::parse(text) -> (done, total, lines)` and `toggle(text, line)`: pure, tested.
2. `a n` multi-line field, `Ctrl+S` saves to `activity_spec`; `e` edits; 4 KiB cap in words.
3. Details: text, line cursor, `Space` ticks, `o` opens the URL of the line.
4. Find index gains the note text (one line in `find.rs`, listed in §3).
5. `slack`: `origin: Hidden` row is verified, picker and derive show none; `LANES.md` is
   corrected for `a k`; `O` is either wired to `GhPrChecksLinks` or removed from the docs,
   with the reason in the handoff.

Acceptance:
- A note never needs you; tally `2/5`, `✓` at `5/5`, nothing for plain text.
- The URL opens only on `o`, through the existing opener and its scheme check.
- `typing.rs` has a row for the note field (every printable key types, H6).

### 2.6 `tui10-ext` (opus)

Owns: new `kinds/ext.rs`, `crates/neil-plugin/src/` (capability `activities`, manifest
`[[activity]]`, WIT `list-items`), `crates/neil-subscribe/src/plugin.rs` (item events to
`activity_state`), `examples/plugins/acme-tracker/`, `docs/PLUGINS.md`. Tests:
`neil-plugin/tests/activities.rs`, `tests/lanes_ext.rs`, area `lanes_ext`.

Tasks:
1. Manifest and WIT additions, API stays v2; a plugin without the capability is refused
   `list-items` and item events (test).
2. Item events → `ItemState`; unknown state → `Unknown`; text capped at 200 characters,
   URL must be https and on a manifest host or it is dropped.
3. `a e` flow: kind step skipped for one kind; search field; results as a `Msg`; the
   no-plugin line.
4. Details, `o`, `s` (brief as the issue lane's form, called, not copied), plugin actions
   under `.`.
5. `acme-tracker` gains tickets from a fixture: open, waiting, done.

Acceptance:
- A plugin that sleeps 5 s in `list-items` never delays a frame; the list shows `…`,
  then the result or "plugin did not answer".
- A suspended or changed plugin: rows stay, show `…`, Details name the reason.
- No secret in `activity_state`, events, logs or snapshots (redaction test).
- With no plugin installed, `a e` costs nothing at start-up (no plugin thread).

## 3. Shared touch points

| File | Who adds what |
|---|---|
| `neil-core/src/kind.rs` `KINDS`, `ActivityKind` | kind owns. Each other lane appends one variant and one row (`issue`, `run`, `service`, `note`, `ext`), at the end. |
| `views/lanes/kinds/mod.rs` `view_of` | One arm and one `mod` line per lane. |
| `neil-runner/src/shape.rs` | issue and run append their shapes at the end of the read list. |
| `views/lanes/find.rs` | note: one line. Nobody else. |
| `views/status.rs` glyph table | service: `↻`. kind: the eight `State` glyphs. Appended. |
| Brief form | issue owns `kinds/brief.rs`; run and ext call it. If issue is not merged yet, they branch from it or stub the call behind one function. |
| `neil-ui` `keys::lanes` hint rows, goldens | One row per new `a` letter and per-kind key; regenerated after each merge. |
| `apps/neil-desktop/src/demo.rs` | One appended block per lane (H22). |
| `neil-core/src/capabilities.rs`, `docs/CAPABILITIES.md`, `CHANGELOG.md` | One entry per lane. |
| `tests/typing.rs` | issue, service, note, ext: rows at the end. |
| `docs/LANES.md` | note owns. Each lane hands its kind row and status row to note's table in its handoff if note merged first; else adds one row. |

## 4. Merge order into `stage/tui2`

1. `tui10-kind`, after its second review. The other five start from it.
2. `tui10-note` (smallest; proves the seam, fixes the docs).
3. `tui10-issue` (owns the brief form).
4. `tui10-run`, `tui10-ext` (either order).
5. `tui10-service` (largest process risk; last so its probe runs on the full batch).

Before its merge each lane merges `stage/tui2` in, regenerates goldens and its own
snapshots, and runs the gates (H10').

## 5. Docs

| Doc | Lane |
|---|---|
| `docs/LANES.md` kinds, keys, status table | note (others one row each) |
| `docs/SUBSCRIPTIONS.md`, `docs/RUNS.md` (new), `docs/SERVICES.md` (new), `docs/PLUGINS.md` | owner lane |
| `docs/SECURITY.md` | service (H21), ext (item data), issue (H20): one paragraph each |
| `docs/SPEC.md` activity model | kind |
| `README.md`, `site/` | a follow-up `tui10-site` lane from the handoffs |

## 6. Later (not in this batch)

| Item | Why later |
|---|---|
| C10 other agents (Codex, Gemini, aider …) | First of the next batch. Design: an agent table `[[agent]]` (name, argv, resume argv, usage source) next to `Agent`, so they are `local` rows with every session feature. Needs a verification round on real installs; every flag is [I] today. |
| C11 workflow and schedule rows | Cheap after the kind table (`◷ next 14:00`, last result). Next batch. |
| Real plugins for Linear, Jira, incident tools, Slack threads | Need real accounts to verify; built on S6. |
| C8 deployments API and releases | Deploy workflows are covered by Run. |
| C13 notifications as a Feed source | Not a row. |
| C15 cloud scheduled tasks | Unverified claude behaviour. |
| Port leases (I17) for services, `request-write` for plugin actions, re-run of a workflow | Each is a write or an environment change; own design. |
| Binary size | Deferred by the owner; the gate stays. |

## 7. Open points for the owner (defaults chosen)

| # | Default | Alternative |
|---|---|---|
| P1 | Native from the beginning: issue, run, service, note, external (plugin rows); review requests as a subscription condition. | Fewer: drop service or external to a later batch. |
| P2 | Issues and notes never need you. | An assigned issue without a session needs you. |
| P3 | A service stops with Neil and never starts by itself. | Keep services alive in `neil wf serve`; auto-start per project. |
| P4 | Run rows are read-only. | A guarded re-run action. |
| P5 | Plugin rows use 8 fixed states; Neil draws. | Plugin-defined glyphs. |
| P6 | Other agents wait for the next batch (agent table, not kinds). | Ship Codex and Gemini now, unverified. |
| P7 | `slack` kind hidden; Slack threads come back only as a plugin. | Remove the kind with a migration. |
| P8 | Letters `i r d n e`; marks `⊙ ≫ ⇄ ✎ ⊞`. | Other letters or marks. |
