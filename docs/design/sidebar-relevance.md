# Sidebar relevance: what is relevant now wins

Scope: the session rail (left sidebar). Builds on the round-3 rail ([sidebar.md](sidebar.md),
[ui-redesign/round-3.md](ui-redesign/round-3.md)). Config: `[rail]` in [CONFIG.md](../CONFIG.md).

## Problem

Owner feedback: the rail is crowded, and the sessions that matter right now do not stand out.
On a large fleet the round-3 rail listed rows by group (repo / user group). When the rail ran
out of room it closed whole groups from the bottom, so a running session could end up hidden
in "acme/api · 30 folded" next to sessions that had been idle for days. In a group that stayed
open, sessions that had stopped hours ago (but were not marked "seen") were listed next to
running ones.

## Model

Every session is in exactly one place, chosen in this order:

| Place | Rule | Unchanged? |
|---|---|---|
| NEEDS YOU | waits for an answer or a permission | yes |
| STUCK | failed, CI failed, no output for a long time | yes |
| "N ready for review" line | PR ready, cloud PR | yes |
| **ACTIVE** | running (changed in the last 15 min, or green), **or** changed within `rail.recent_mins` (default 120), **or** pinned | new |
| its group, **collapsed** | everything else: idle, quiet, stale, done, archived | new |

* Muted or snoozed sessions are not ACTIVE (`rail.muted_active = true` allows it). They still
  reach NEEDS YOU / STUCK. Archived sessions are never ACTIVE.
* Order in ACTIVE: pinned, then running, then newest change. With the stable order (`order =
  "name"`) rows sort by name and do not move.
* Groups (user groups, `[group.*]` groups, Archived) start **collapsed**. The head is one
  24 px line with compact counts, e.g. `acme/api  2 active · 9 idle · 14 done · 1 new`.
  "active" counts the members listed in ACTIVE, so you can see where a session belongs.
* An opened group lists its other sessions newest first. Sessions that were seen and have not
  changed since then still fold into the "N quiet" line (round-3 fold, its table and `l`).
* Under an ACTIVE session only running subagents are listed; finished ones are left out.
* A collapsed group still shows a selected or marked member, so `j` / `k` and the palette
  never land on a hidden row.
* The open groups are remembered across restarts in `ui-prefs.toml` as FNV-1a hashes of the
  group keys (`open_groups = [..]`, at most 32): numbers only, never repo or group names.
* A group whose sessions are all elsewhere disappears; a user group stays as a drop target.
* The last line says `165 sessions · 29 active · 104 in groups` (150-session demo).

`rail.relevance = false` restores the round-3 rail (groups open, budget closes them).

## Keys (unchanged)

`j` / `k` stop on section heads, sessions, the ready line, group heads and folds. `l` / `h`
on a group head opens / closes it (remembered); the caret does the same. `g` walks NEEDS YOU,
then STUCK. `/` filters as before. ACTIVE is a label, not a stop.

## Cost and threading

* Facts (`rail::facts`) are computed in the board read (blocking thread), as before; two new
  booleans (`hushed`, `ended`).
* The recency window is checked against `rail_now`, the time of the last board read. So a
  session leaves ACTIVE with the next board read: no timer, no idle wake-up.
* `rail::shape` stays one pass. A session in a collapsed group is only counted: no title copy
  and no age string, so the per-frame cost goes down on large fleets.

Benchmarks (criterion, `cargo bench -p neil-ui --bench ui`, parent commit as baseline):
`fleet_rows_for`, `filter_board`, `board_build` and `fleet_window_at` changed by -20 % to
+5 %. The base build, run again against its own baseline, moved up to ±25 % on this machine,
so these differences are noise. The budgets bench (`--bench budgets`) adds the relevance
frame: @2000 1.02 ms (round-3 rail 1.17 ms), @200 0.08 ms, budget 2 ms.

## Before / after (demo data: `NEIL_DEMO_FLEET`)

`BIN=… OUT=docs/screenshots/sidebar-relevance NAME=before|after scripts/sidebar-shots.sh`

| | Before | After |
|---|---|---|
| 63 sessions, 1280x800 | ![](../screenshots/sidebar-relevance/sidebar-before-63.png) | ![](../screenshots/sidebar-relevance/sidebar-after-63.png) |
| 150 sessions, 1280x900 | ![](../screenshots/sidebar-relevance/sidebar-before-150.png) | ![](../screenshots/sidebar-relevance/sidebar-after-150.png) |
| 150 sessions, rail scrolled to the end | ![](../screenshots/sidebar-relevance/sidebar-before-150-end.png) | ![](../screenshots/sidebar-relevance/sidebar-after-150-end.png) |

## Group by status (`rail.group_by`)

The area under ACTIVE has two modes. `repo` (default) is the rail above. `status` replaces the
repo / user groups with flat, collapsed groups, newest first inside:

| Group | Sessions |
|---|---|
| Idle | not ended, changed less than 7 days ago |
| Done | ended (process not running) |
| Stale | not ended, no change for 7 days or more |
| Archived | archived (shown with the Archived drawer) |
| Muted | muted or snoozed |

A row inside lists its repo as a short tag (10 characters) after the title. ACTIVE, NEEDS YOU,
STUCK and the ready line are the same in both modes; `j` / `k`, `g`, `/`, `l` / `h` work as
before (a status head is a stop; its table lists the members).

* Switch: the `by repo` / `by status` control in the sidebar header, the palette entry
  "Sidebar: group by repo/status", or the key action `cycle_group_by` (no default chord:
  every free key is taken; bind it under `[keys]`).
* `rail.group_by` sets the start mode. The last switch is remembered in `ui-prefs.toml`
  (`rail_group_by = "status"`) and wins over the config.
* Open / closed state is kept per mode: status heads hash as `status:idle` and so on, so they
  never collide with a repo key.
* Drag to a group works in repo mode only; in status mode there is no drop target.
* Cost: a collapsed status group is only counted, as in repo mode. The status mode bench cases
  are `frame view-model, status rail` in the budgets bench and `fleet_rows_for_relevance_status` in the ui bench.

Status mode, 63 and 150 sessions (demo data, `NAME=status scripts/sidebar-shots.sh`):

| 63 sessions | 150 sessions, rail scrolled to the end |
|---|---|
| ![](../screenshots/sidebar-relevance/sidebar-status-63.png) | ![](../screenshots/sidebar-relevance/sidebar-status-150-end.png) |

## Open points

* The status mode hides the user's own groups; the repo mode is the default for that reason.
* ACTIVE has no cap; on a fleet with many running sessions the rail pages as before.
