# Updates panel: where workflow and subscription results go

Status: implemented 2026-12-05. Scope: desktop GUI. All names in shots are demo data.

## Today (before)

| Source | Produces | Shown | Lost |
|---|---|---|---|
| Workflow run (`Cmd::RunWorkflow`) | `wf_runs` / `wf_steps` rows: status, error, step outputs (a `claude` step's `session_id`) | toast "Workflow X started"; plain log lines in the workflow log overlay | **the result**: finish, failure, outputs. Nothing reads `wf_runs` in the GUI. |
| Subscription poll | `session_events` under the hidden host session | Feed view (tab 3), unread watermark `feed.read_upto` | nothing, but only seen if you leave the session you watch |
| OS notification | `notify` step, `sub.notify` | desktop + notification trace (`Shift+N`) | — |

## Decision

**One global Updates drawer plus a per-session block in the inspector. Feed stays.**

* **Drawer** (right edge, over the inspector column, 440 px): the newest workflow results and
  subscription events in one list, newest first. Opened by `Shift+U` (global) or the top-bar
  pill `updates N`. Hidden by default, so it costs no space.
* **Inspector block "Workflow results"**: a run whose step started the selected session
  (`session_id` in the step outputs) shows its result there, up to 3 cards.
* **Why not extend Feed**: Feed is a full view; opening it leaves the session you watch.
  Workflows are not subscriptions and have no pause/budget. Feed keeps the 500-event history
  and subscription management; the drawer is the "what is new" inbox over both.
* **Why not only the right panel**: the inspector is per session and paged; most results
  (scheduled runs, subscriptions) belong to no session.

Cloud routine runs are a third source (docs/design/cloud-routines.md): filter `routines`,
watermark `updates.rt_read_upto`, only failed runs are unread.

## Unread model

* Subscriptions: the existing watermark `feed.read_upto` (event id). Reading in the drawer or
  in Feed marks both.
* Workflows: `updates.wf_read_upto` (unix secs of the newest *finished* run read). Running
  runs are listed, never unread.
* Both live in `ui_kv` of the local database (`Cmd::HubKv`). No file, repo or remote is
  written: two people on one repo never see each other's read state.
* `r` in the drawer marks all read. Opening it marks nothing.

## Awareness

| Event | Signal |
|---|---|
| any new finished run / event | top-bar pill `updates N` (bold while N > 0) |
| a run **failed** or a subscription **failed**, new since the last load | toast (warn) |
| OS notification | unchanged: `notify` step, `sub.notify`, `[notify]` gates. Neil adds none. |

Toasts fire only for entries that arrive while the window runs, never for the first load.

## Keys (drawer open)

`j`/`k` move · `Enter` go to the session (workflow) or the Feed (subscription) · `f` filter
all / workflows / subscriptions / unread · `r` mark all read · `Esc` or `Shift+U` close.

## Bounds and safety

* Loader reads the 50 newest runs (one `steps` read each); drawer merges at most 100 entries;
  detail is cut to 6 lines / 400 chars. Memory is bounded by these caps.
* Text is redacted at load (`ctx.redactor`) and again at render (`Redactor::default`),
  control characters dropped, rendered as text nodes: never HTML, never a command.
* Loads run on the hub's blocking thread; the UI thread only reads `UiState`.
