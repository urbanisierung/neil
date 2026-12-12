# 12 Activities round 1: study (2026-12-11, lane stage/tui10-eval)

Question of the owner: which further activity kinds should Neil support natively from the
beginning? An activity is a row in a project's Activities lane ([`LANES.md`](../../LANES.md)).
This round records what exists, what developers juggle, and the candidates. Round 2 scores
them ([`12-activities-r2.md`](12-activities-r2.md)), round 3 plans one batch
([`12-activities-r3-plan.md`](12-activities-r3-plan.md)). Requirements Q1–Q10 are those of
[`11-strategy-r1.md`](11-strategy-r1.md); rules H1–H17 still hold. Demo names only.

## 1. What Neil has today

### 1.1 Model

| Fact | Where |
|---|---|
| `ActivityKind`, 7 variants, stored strings never renamed: `local`, `cloud`, `terminal`, `pr`, `slack`, `watch_pr`, `watch_cmd` | `neil-core/src/project.rs` |
| One table `activity(id, kind, key, project_id, parent_id, title, repo, account, ord, …)`, `UNIQUE(kind, key)`, no `CHECK` on kind; plus `activity_event`, `activity_log`, `activity_archive` | `neil-storage/migrations/0025`, `0028` |
| Most kinds are derived from other tables by `derive(&[Source])`: sessions, shell commands, PR trackers, threads, watched PRs. Terminal, WatchPr and WatchCmd can also be created directly. | `project.rs`, `neil-storage/src/projects.rs` |
| Branches and PRs under a session are child rows, not activities (`RefMap`, read by `Store::session_refs`). | `views/lanes/rows.rs` |
| Agents are a second axis: `Agent` = Claude Code or opencode, on kind `local`. | `neil-core/src/local.rs` |
| Subscriptions are not a kind. A PR subscription files WatchPr rows. | `apps/neil-desktop/src/pr_subs.rs` |
| Workflows and their schedules are not rows. A workflow's `claude` step shows up as a session row. | `neil-workflow` |

### 1.2 Per kind

| Kind | Add | Mark | Status | Details | `o` / Enter | Refresh |
|---|---|---|---|---|---|---|
| Local (Claude) | `a l`, `L`, `a q` | `●` | `? ‖ ✗ ▶ ◦ ✓ ◷`, `Δn`, `⚿`, `→` | live terminal, facts, refs | terminal; `R` `H` `G` `@` | bus events, 250 ms debounce |
| Local (opencode) | `a o` | `◇` | as far as the screen tells | terminal, limits in words | terminal; `R` | same |
| Cloud | `a c` | `◆` | `? ▶ ✓ ✗`, `←` | facts, refs | claude.ai page; `R` `H` | same |
| Terminal | `a t` | `$` | none | shell pane | shell | none needed |
| Pr (of a session) | derived | `#` | none on the activity; state glyph on the ref row | PR facts | browser | refs read, TTL 120 s |
| WatchPr | `a p`, subscriptions | `◎` | state, CI, review, merge, unread | "Blocked by …" first | browser | `status::refresh`: TTL 120 s, batches of 8, one job |
| WatchCmd | `a w` | `⟳` | `◔ ✓ ✗` | `$ cmd`, scrollable log | log | scheduler tick 5 s, at most 4 at once, each run capped at 60 s |
| Slack | none (`a k` only posts) | `@` | none | generic | "no link here" | none |

Common to all: `m` move, `u` unassign, `x` archive, `.` keys, `/` find, `g` next row that
needs you, `w` catch-up, title groups, two columns.

### 1.3 Findings

| # | Finding |
|---|---|
| F1 | No abstraction per kind. A new kind touches about 8 files with exhaustive matches (`project.rs` derive, `plan.rs` Step, `projects_cmd.rs` exec, `home_store.rs` allow-list, `picker.rs` Start, `rows.rs` mark, `open.rs` target, `store.rs` archive) and about 6 with `matches!` filters (`find.rs`, `view.rs`, `mod.rs`, `status.rs`, …). A test asserts "kinds are seven". |
| F2 | The refresh pattern exists once and is good: TTL, batch, one job at a time, last good value kept, selected row first (`views/lanes/status.rs`). It is written for PRs only. |
| F3 | Plugins cannot add a row. A plugin `poll` reaches the Feed, notifications and rules, not a project. `[[emits]]` already declares `kind`, `label`, `url_field`. |
| F4 | GitHub reads are compiled `gh` shapes. There is no shape for issues, workflow runs outside a PR, releases or deployments. `GhSearchPrs` (authored, review requested) exists and no lane uses it. |
| F5 | Token usage is not on a row. It is in the strip, the `%` card and Details (context percent, Claude only). |
| F6 | `Slack` is a kind without a writer, status or link: reading threads was removed ([`SLACK_THREADS.md`](../../SLACK_THREADS.md)). |
| F7 | Docs drift: `LANES.md` lists `a k` as "pick from discovered sessions"; the code posts to a Slack thread. `O` (failing check) is documented; no key arm was found. Both need a check in the batch. |
| F8 | A WatchCmd run is capped at 60 s, so it cannot hold a dev server or a long test run. A Terminal can, but shows no state and is not restarted. |
| F9 | The snapshot has no timer; it reloads after an action or a bus event. A new kind that changes on its own needs the F2 pattern, not a snapshot timer. |

## 2. What developers juggle

| Source | Observation |
|---|---|
| PR dashboards (gh-dash) | Sections for PRs and issues, each a saved search; "review requested", "assigned", "mentioned" are filters, not kinds. |
| Agent multiplexers (claude-squad, agent-deck, Conductor, kanban TUIs) | One unit = worktree + branch + agent session + terminal. Several agents (Claude, Codex, Cursor, opencode) side by side. A ticket often starts the unit. |
| tmux session managers (sesh) | Named sessions with a start command per project: the dev server, the test watcher, the log tail. |
| Editors and agent panels | Agent sessions, background or cloud agents, tasks (build, test, serve) with a state, a problems list. |
| Developer experience surveys (2025) | Top time losses: finding information and switching between tools. A much-cited interruption study puts the cost of regaining focus at over 20 minutes; treat the number as an order of magnitude. |
| `gh` | First-class: `gh issue`, `gh pr`, `gh run`, `gh workflow`, `gh release`. Only through `gh api`: deployments, notifications. |
| Other agent CLIs | Codex: `codex exec`, `resume`, `--json`. Gemini: `-p`, `--resume`, JSON with token counts per model. Aider, Amp, Copilot CLI, Cursor CLI: flags not verified here. All facts in this row are [I] (unverified on a real install). |

Reading: the daily set is (1) the agent sessions, (2) the thing that started the work (an
issue or ticket), (3) the thing the work waits on (CI, a review, a deploy), (4) the
processes that stay up (dev server, test watcher), (5) loose text (a todo, a link). Neil
covers 1 fully, 3 only for a PR, 4 only as a bare shell, 2 and 5 not at all. No scanned
tool shows a dev server next to the agent that uses it; that is the gap with the least
competition.

## 3. Candidates

Value: H, M, L for a user with 5+ sessions. Cost: S (under a day), M (one lane), L (more).
Home: **native** (in the binary, uses `gh`/`git`/local data), **preset** (an existing kind
with a new entry point), **plugin** (a plugin supplies the rows through one native "external"
kind), **agent** (a new `Agent`, not a new kind).

| # | Candidate | What the row is | Value | Cost | Home |
|---|---|---|---|---|---|
| C1 | **Issue** | A GitHub issue you follow; start a session from it; links issue → session → PR | H | M | native |
| C2 | **Run** | A workflow run of a branch or a named workflow (CI on `main`, nightly, deploy) | H | M | native |
| C3 | **Review request** | PRs that wait for your review | H | S | preset (subscription → WatchPr) |
| C4 | **Service** | A long-running command with a state: dev server, test watcher, log tail; restart; port shown | H | M | native |
| C5 | **Note** | A few lines of text or a checklist in the project; a URL in it opens with `o` | M | S | native |
| C6 | **Link** | A bookmark (doc, dashboard, design) | M | S | part of C5 |
| C7 | **Test run** | A test command with pass/fail | M | S | preset (WatchCmd once, or C4 in watch mode) |
| C8 | **Deploy / release** | Environment state, release tag | M | M | C2 covers deploy workflows; `gh api deployments` later |
| C9 | **External item** | A ticket (Linear, Jira), an incident, an alert, a build of another CI, anything a plugin polls | H | M | plugin, one native kind |
| C10 | **Other agents** | Codex, Gemini, aider … as local sessions | M–H | M per agent | agent |
| C11 | **Workflow / schedule** | A Neil workflow with next run and last result | M | M | native |
| C12 | **Slack thread** | A followed thread | M | L | plugin (C9); native reading was removed on purpose |
| C13 | **Notifications inbox** | GitHub notifications | M | M | not a row: Feed |
| C14 | **Incident** | An open incident with severity | M | — | plugin (C9) |
| C15 | **Cloud scheduled task** | A scheduled cloud session | M | L | later; behaviour unverified |
| C16 | **Worktree** | A worktree without a session | L | S | already a branch row under its session |

## 4. Native or plugin: the rule

| Rule | Consequence |
|---|---|
| N1 | Native when the data comes from a tool Neil already drives with the user's own login (`gh`, `git`, `claude`, a local process) and nearly every user has it. | C1–C5, C7, C11 |
| N2 | Plugin when the system needs its own credential or is not universal. The plugin secret store already keeps the token away from Neil and the plugin. | C9, C12, C14 |
| N3 | A preset, not a kind, when an existing kind already renders it. | C3, C6, C7 |
| N4 | An agent is not a kind. More agents come through an agent table, so every session feature (rows, groups, review, find) works for them at once. | C10 |
| N5 | One native kind for all plugin rows, with a small fixed state vocabulary, so a plugin cannot change how the lane looks or block it. | C9 |

## 5. Constraints every new kind must meet

| Q | Constraint |
|---|---|
| Q1, Q9 | Title + status column only. One lead mark per kind. Similar titles group. One `a` + letter. |
| Q2 | A row behaves the same whether the work is local or in the cloud: an issue can start either; a run belongs to a branch wherever the session lives. |
| Q3 | Every read on a job with the F2 pattern. A failed read keeps the last good value and shows `…` or `unknown`. No new timer per row. |
| Q4 | A row that starts a session shows the usage preflight line. No kind spends tokens on its own (H15). |
| Q5 | Polling is done by the leader instance only; a service runs in the instance that started it and shows `⧉` in the others. |
| Q6 | The kind table is the seam plugins use. |
| Q7 | Read-only `gh`/`git` shapes (H14). A service runs the user's own command in a folder the user picked; Neil writes nothing there. |
| Q8 | No token in any spec, log or event. A service's environment is not stored; its output passes the redactor before it is kept. |

## 6. Open questions for round 2

1. Can one abstraction make a kind a table row plus one file, and remove F1 without a
   rewrite of `lanes/mod.rs`?
2. Is a service a new kind or a Terminal with a start command (F8)?
3. Which state vocabulary is enough for plugin rows (C9) and still honest?
4. Does C2 need a poller of its own, or does the PR status batch carry it?
5. Which agents can be verified in this environment (none are installed)?
6. What happens to the `slack` kind (F6)?
