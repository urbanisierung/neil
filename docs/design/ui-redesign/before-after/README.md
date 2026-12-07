# UI redesign: before and after

Left: base commit 0ffa8c6. Right: HEAD. Same demo data, from `scripts/before-after.sh` and `scripts/before-after-compose.sh`.

| File | Scenario | Link |
|---|---|---|
| `01-cloud-discovered.png` | A discovered cloud session (watch-only, cannot attach), 63-session fleet, brief data | [01-cloud-discovered.png](01-cloud-discovered.png) |
| `02-local-running.png` | A live local session with a running terminal (Paginate list endpoints) | [02-local-running.png](02-local-running.png) |
| `03-waiting-question.png` | A session waiting on a numbered question (Rotate auth tokens) | [03-waiting-question.png](03-waiting-question.png) |
| `04-waiting-permission.png` | A session waiting on a y/n permission prompt (Dark mode for settings) | [04-waiting-permission.png](04-waiting-permission.png) |
| `05-start.png` | The app right after launch, no key pressed, 63-session fleet | [05-start.png](05-start.png) |
| `05b-empty.png` | Empty state: no sessions | [05b-empty.png](05b-empty.png) |
| `06-table.png` | 63-session fleet after one k: the NEEDS YOU head selected shows the waiting table (newer build); the base only moves the selection | [06-table.png](06-table.png) |
| `07-narrow.png` | Narrow 1024 px window, discovered cloud session | [07-narrow.png](07-narrow.png) |
| `08-light.png` | Light theme, discovered cloud session | [08-light.png](08-light.png) |
| `09-updates.png` | Updates drawer (Shift+U): before, a workflow result was only a start toast (base 3ead231); after, results and subscription events in one drawer (composed by hand, see docs/design/updates-panel.md) | [09-updates.png](09-updates.png) |
| `10-routines.png` | Cloud routines: before, scheduled-task runs were not in Neil (drawer at 4971f70); after, Updates drawer filter routines, one row per routine with last run, run count and freshness (demo data, composed by hand, see docs/design/cloud-routines.md) | [10-routines.png](10-routines.png) |
| `11-artifacts.png` | Artifacts (Shift+W): before, the session's claude.ai artifacts were nowhere in Neil (base 2e8b413); after, an Artifacts block after Pull request in the inspector (the drawer is docs/screenshots/271-272) | [11-artifacts.png](11-artifacts.png) |
