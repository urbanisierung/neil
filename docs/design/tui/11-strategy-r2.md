# 11 Strategy round 2: evaluation (2026-12-11, lane stage/tui9-eval)

Base: [`11-strategy-r1.md`](11-strategy-r1.md) (requirements Q1–Q10, ideas I1–I24). This
round scores the ideas, cuts the weak ones and turns the survivors into feature specs.
Round 3 plans the batch ([`11-strategy-r3-plan.md`](11-strategy-r3-plan.md)).

## 1. Scores

Each column 0–5, higher is better. Speed: time saved per day for a user with 5+ sessions.
Fit: how many of Q1–Q9 it serves. Cost: 5 = small. Risk: 5 = known ground. Repo: 5 = no
side effect possible in a shared repository. Sum of 25.

| # | Idea | Speed | Fit | Cost | Risk | Repo | Sum | Verdict |
|---|---|---|---|---|---|---|---|---|
| I1 | Usage strip | 4 | 5 | 5 | 5 | 5 | 24 | batch (with I2) |
| I4 | Scannable rows | 4 | 5 | 4 | 4 | 5 | 22 | batch |
| I10 | Catch-up card | 3 | 4 | 5 | 5 | 5 | 22 | batch (with I4) |
| I2 | Start preflight | 4 | 5 | 4 | 4 | 5 | 22 | batch (with I1) |
| I6 | Cloud to local, no preconditions | 3 | 5 | 5 | 4 | 5 | 22 | batch (with I5) |
| I3 | Review lane | 5 | 4 | 3 | 4 | 5 | 21 | batch |
| I7 | Instance awareness | 3 | 5 | 3 | 4 | 5 | 20 | batch |
| I5 | Local to cloud | 4 | 5 | 3 | 3 | 5 | 20 | batch |
| I15 | Cost per outcome | 2 | 4 | 4 | 5 | 5 | 20 | later (after I1) |
| I17 | Port leases | 3 | 3 | 5 | 4 | 5 | 20 | later (small, no owner lane) |
| I9 | Collision radar | 3 | 4 | 3 | 4 | 5 | 19 | next batch (needs I3's shapes) |
| I8 | Plugins end to end | 3 | 5 | 2 | 3 | 5 | 18 | batch, narrowed (section 2) |
| I11 | Issues as a source | 4 | 3 | 3 | 4 | 5 | 19 | next batch |
| I18 | Performance debts | 2 | 4 | 3 | 4 | 5 | 18 | later; the probe-in-CI part becomes rule H10 |
| I12 | Race | 4 | 3 | 3 | 3 | 4 | 17 | next batch (after I3) |
| I16 | Session health | 3 | 3 | 3 | 3 | 5 | 17 | later |
| I14 | Transcript find | 3 | 3 | 3 | 2 | 5 | 16 | later, privacy review first |
| I13 | Cloud answer path | 5 | 5 | 1 | 1 | 5 | 17 | later; blocked on claude behaviour nobody verified |
| I23 | Spec first | 3 | 3 | 3 | 3 | 5 | 17 | later |
| I22 | Team view | 2 | 3 | 3 | 3 | 5 | 16 | future |
| I19 | ACP agents | 4 | 2 | 1 | 2 | 5 | 14 | future |
| I24 | Session timeline | 2 | 2 | 1 | 3 | 5 | 13 | future |
| I21 | Phone reach | 3 | 2 | 1 | 1 | 5 | 12 | future; first as a plugin once I8 lands |
| I20 | Merge train | 3 | 2 | 1 | 1 | 2 | 9 | cut: writes to shared branches, breaks Q7 |

## 2. Critique that changed an idea

| # | Finding | Change |
|---|---|---|
| I3 | A "looks good" mark that pushes or opens a PR is a write. | The review lane only reads and only talks to the session. Push and PR stay with the session or the existing guarded PR actions. |
| I3 | `git diff` may refresh the index (a write in `.git`). | New shapes run with `GIT_OPTIONAL_LOCKS=0` and `--no-ext-diff --no-textconv`; never `fetch`. The base is the merge base with the already-known remote ref. |
| I5 | Neil must not push (Q7). | Neil checks read-only. If the branch is not pushed, the card offers "ask the session to commit and push" (a prompt to the local session, the user sees it) or copy the brief. |
| I5 | A brief written by a model costs tokens and time. | The brief is assembled without a model: title, branch, last user prompt, `git status` summary, a free text field. Editable before the start. |
| I7 | A shared lock can block a UI (Q3). | No lock is waited for. A lease row with a heartbeat in a small shared SQLite file, written on a job; a reader that cannot read shows "unknown" and goes on. |
| I7 | "One profile, several instances" is refused today (an instance is pinned to one profile, others may share it). | Keep pinning. The registry is per config root, so instances of the same profile see each other. |
| I8 | The whole "Not yet" list is two lanes. | This batch: install/show, subscription `kind = "plugin"` to Feed rows, plugin secrets from the keychain store, one demo plugin as the test fixture. Inbox panel and `request-write` approval card: next batch. |
| I2 | A forecast with thin data would block starts wrongly. | The gate waits only when the forecast is labelled reliable (existing rule in `limits.rs`) and only for queued and workflow starts. A start by hand shows the line and never waits. |
| I4 | Grouping by fuzzy similarity is unpredictable. | Deterministic rule: same leading words (section 3, S2). A group never hides a row that needs you. |
| I1 | A strip costs a row on 80x24. | It is part of the existing lanes status line (right side); below 100 columns it shrinks to `5h 62% →13:05`. |

## 3. Feature specs of the batch

Keys were checked against the arms in `views/lanes/mod.rs` `key()`; all below are free.

### S1 Usage strip and start preflight (I1, I2)

- View: right end of the lanes status line. Wide: `5h 62% ▲ limit 13:05 · 7d 31%`.
  Narrow: `5h 62% →13:05`. No data: `usage: unknown`. Words and glyphs carry the state
  (`▲` rising toward the limit before reset, `!` at 90 % or more); colour repeats it.
- Key `%`: usage card in Details: each window with percent, reset time, forecast line, burn
  per hour, the five sessions that used most in the last hour (local only; cloud `unknown`).
- Preflight: the start dialogs of `a l`, `a c`, `a q` show one line under the form:
  `after start: 5h limit about 12:40 (now 13:05)` or nothing when the forecast is not
  reliable.
- Gate: `QueueGate::Wait` also when the reliable forecast says the limit is hit before
  reset and `limits.hold_queue_on_forecast = true` (default true). Row status `queued:
  limit forecast`. Config can only switch it off.
- Data: existing `limits`, `limits_snapshot`, `usage_hour`. New pure functions
  `forecast_after(extra_sessions)` and `top_burners(hour)` in `neil-core/src/limits.rs`.
  The 20 s poller stays the only reader; no new process.

### S2 Scannable rows and catch-up (I4, I10)

- Rule: sibling activities of one kind whose titles share the first 2 or more words (case
  and punctuation ignored, at least 3 siblings) fold into a group row
  `fix flaky test … (4)  ?1 ▶2 ✓1`. Open with `l`, close with `h` (existing fold keys). In
  an open group the shared words are shown once; each child shows only its own rest.
- A group with a row that needs you starts with `!` and shows that child directly under it
  even when closed.
- Two columns at most in every lane row: title, status. Everything else (repo, branch,
  age, account) moves to Details. A test counts columns for every row kind.
- Catch-up, key `w`: card in Details listing what changed since the lanes last had focus
  for 10 minutes or more: `✓ done 3 · ✗ failed 1 · ? waiting 2 · ● merged 1`, each line
  jumps with `Enter`. Opens by itself once after such a pause; `Esc` closes.
  `ui.catch_up = false` switches the automatic opening off.
- Data: `neil-ui/src/title_group.rs` (pure, new); events since `last_focus_at` (kept in
  prefs). The same grouping function serves the sessions lens.

### S3 Review lane for local work (I3)

- Key `R` on a local session (or its worktree activity): Details becomes the review view.
  Left: changed files with `+n −m`. Right: the diff of the selected file.
- Keys in review: `j` `k` file, `J` `K` hunk, `Space` mark a hunk, `c` note on the hunk
  (text field), `Ctrl+S` send all notes as one prompt to the session ("Review notes:
  file:line, note"), `y` copy the diff of a file, `Esc` back. No key writes to the
  repository.
- States on the activity row: `Δn` files changed and not reviewed, shown in the status
  column after the session glyph. Cleared when the user has seen every file since the last
  change.
- Data: new read-only shapes `GitDiffStat`, `GitDiffFile`, `GitMergeBase` in
  `neil-runner/src/shape.rs` (flags per section 2). Diff is read on a job, capped at 2 MiB
  per file and 400 files; over the cap the row says so and offers `o` to open the folder.
  Notes live in memory until sent; nothing is stored in the repository.
- Cloud sessions: `R` opens the PR diff pane when a PR exists, else a toast names why.

### S4 Handoff both ways (I5, I6)

- Key `H` on a session opens the handoff card.
- Local session: "Continue in cloud". Checks (read-only, on a job): repository allowed in
  the profile, tree clean, branch pushed and not behind. Each check is a line with `✓` or
  `✗` and the fix. Fix actions: "ask the session to commit and push" (sends that prompt),
  "copy brief". When all pass: brief form (assembled, editable), `Ctrl+S` starts the cloud
  session on that branch. The local row gets `→ cloud` and the cloud row `← local`; `o` on
  either jumps to the other.
- Cloud session: "Work on it here". Teleport when its preconditions hold; otherwise the
  worktree route is preselected with the reason in words ("this folder has changes, a
  separate worktree is used"). One `Ctrl+S`.
- Data: `links` between activities (existing session refs); `handoff.rs` gets
  `to_cloud_checks()` and `brief()`; no model call.

### S5 Instance awareness (I7)

- Registry: `<config root>/instances.db` (SQLite WAL, 0600): one row per running
  instance: name, profile, pid, heartbeat, leader flags, open session ids. Heartbeat every
  5 s from a job; a row older than 20 s is dead.
- Leader: per profile, the oldest live instance runs workflow schedules and subscriptions.
  The others show `schedules: run by <name>` in the status line and skip them. Takeover
  within 20 s of a dead leader.
- Presence: a session open in another instance shows `⧉ <name>` in the status column.
  `Enter` on it shows the terminal read-only with one line "live in <name>"; `i` asks
  before taking the keyboard (kept sessions) or says why it cannot.
- Key `I`: instances card (name, profile, leader of what, sessions open). `neil instances
  [--json]` prints the same.
- Never waits: every read has a 50 ms busy timeout and degrades to `instances: unknown`.

### S6 Plugins a user can install (I8, narrowed)

- `neil plugin install <dir|file>`: runs the compile helper, shows sha256 and the asked
  capabilities, asks once, stores the `.cwasm`. `neil plugin show <id>`: capabilities,
  budgets, last errors, secrets by name only.
- Subscription `kind = "plugin"`: the scheduler calls the connector's `poll`; emitted
  events become Feed rows and may raise notices through the existing rules.
- Secrets: `SecretStore` over the OS keychain, scope `neil-plugin/<id>/<item>`, set with
  `neil plugin secret set <id> <item>` (stdin). The host injects a secret only into an
  `http` call to a host the manifest names; the plugin never gets the value back.
- Settings lens: a "Plugins" group (id, state, capabilities, enable/disable). Demo
  plugin `acme-tracker` in `examples/plugins/` as fixture and template.

## 4. Order of the next batches (not planned in detail)

1. I9 collision radar, I11 issues, I12 race (all build on S3 and S4), plugin inbox and
   `request-write` card, I17 leases, I15 cost per outcome.
2. I13 cloud answer path once the claude side is verified on a real account; I14, I16,
   I23, I18.
3. I19, I21 (as a plugin), I22, I24.
