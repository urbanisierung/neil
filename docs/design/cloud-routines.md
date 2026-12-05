# Cloud routines: scheduled tasks of the claude login in Neil

Status: implemented 2026-12-05. Read only. Related: `cloud-api.md` (Route A),
`updates-panel.md` (drawer), `ui-redesign/round-3.md`.

## Data source (what works, what does not)

* **Works:** `list_cloud_sessions {only_runs: true}` on the CLI control channel Neil already
  uses (`neil-backend::cloud_host`). It lists the sessions that the account's scheduled tasks
  started, each with `trigger_id`, title, lifecycle, worker status, `summary.status_category`,
  `created_at`, `completed_at`. Checked in the shipped CLI (2.1.337) schema text: "True to list
  the sessions that scheduled tasks of the account started". The answer echoes `only_runs: true`
  when applied; an older CLI answers the plain list without the echo, and Neil then shows
  "not available" instead of mis-grouping ordinary sessions.
* **Does not work without a token:** the routine itself (name, cron / run-once, enabled, next
  run). Only the HTTP API (`GET /v1/code/triggers`, OAuth bearer) and the model-side
  `RemoteTrigger` / remote MCP `list_triggers` tools return it. The control channel has no
  trigger request, and no `claude` subcommand prints one. Neil never reads the token and must not
  start a model turn for a list, so these fields are shown as "on claude.ai" with a link
  (`https://claude.ai/code/routines/<trigger_id>`).
* **Hence a routine in Neil = the runs of one `trigger_id`.** Name = the newest run's title
  (redacted, plain text). A routine that has not run yet is not visible.

## Refresh

Same helper process as the `cloud_api` poll (default every 60 s): after the session list and
`get_usage`, one more request, one page, at most 15 s. No extra process, no model turn. Runs on
`spawn_blocking` like the list; the UI thread only reads the loaded `UiState`. A failed or
missing runs answer never fails the session list.

## Local cache (yes: cheap, and the drawer must work offline)

Migration `0018_cloud_routines.sql`: `cloud_routine_runs` (one row per run session, keyed by
profile + session id) and `cloud_routine_fetch` (per profile: last answer time and
`ok` / `unsupported`). Retention: rows older than 30 days go, at most 20 runs per routine and 500
per profile. Staleness: the drawer shows "updated 4m ago"; older than 15 min it reads
"stale". Rows are routed to a profile with the same `profiles.<p>.cloud_scope` rule as session
rows (`CloudApiSource::route_of`); a run that no profile scope takes is dropped. Local state
only: nothing is written to a repository or to the service (multi-contributor safe).

## UI

The Updates drawer (`Shift+U`) gets a fourth source, **routines**:

* Filter cycle `all → workflows → subscriptions → routines → unread`.
* In `all` / `unread`: each finished run is an entry (`routine · <name>`, verdict
  `ok` / `failed` / `running` / `waiting`). Failed runs count as unread (watermark
  `updates.rt_read_upto` in `ui_kv`, same model as workflows) and so raise the top-bar pill.
* In `routines`: one row per routine: name, last run verdict and age, run count, trigger id,
  "schedule and next run: on claude.ai". `Enter` opens the last run's session (the existing
  cloud session view, when Neil has the row), `o` opens the routine on claude.ai.
* Header line: `routines · updated 4m ago` / `stale` / `not available: <why>`.

## Not built (by design)

Enable, disable, run now, edit: no token-free path. If the CLI adds a control request, add it
behind a confirmation dialog.
