# Lane tui8-find: handoff (2026-12-11)

Lane `tui8-find` of [`10-eval-r3-plan.md`](10-eval-r3-plan.md) §2.4, decisions E3 and V1 of
[`10-eval-r2.md`](10-eval-r2.md). Branch `stage/tui8-find`. User doc: [`docs/FIND.md`](../../FIND.md).

## What shipped

| Item | Where |
|---|---|
| Index: one lowercase string per project (archived too) and per activity in a project or loose; fields joined by `\u{1}` with their names | `views/lanes/find.rs` `Index::build`, called by `Snapshot::indexed` in `views/home/store.rs` (the `Db` store's `snapshot()`, i.e. on the job) → `Snapshot.find: Arc<Index>` |
| Branches and PRs of sessions | from the lanes' read refs (`app.lanes.refs`), entries made per scan (few rows) |
| Scan | `find::scan`: every word (memchr `memmem`), score = the substring arm of `palette::score` on bytes, then needs you, then newest; top 50 by partial select, "n more" |
| Bar, result list, scope (Tab), archived (Alt+A), jump with unfold, Esc clear → close + restore | `find.rs` (`State`, `Saved`, `update`, `key`, `jump`, `results`, `bar`, `title`, `mouse`) |
| `/` in Projects/Activities, `g` in every lane but a command log in Details | `lanes/mod.rs` `key()` (two arms), `Msg::Find`, `State.find`, `typing()`, `paste()`, `mouse()`, `open_cmd("lanes_find")` |
| V1 roll-up | `rows::rollup` sets `PRow.alert` (own + sub-projects, any depth; Loose its own); `PData` paints `●N`; title `Projects ●N (count)` (`view.rs`) |
| `g` | `find::needs_order` (project tree order without folds, then each project's own rows in lane order) → next after the selection, wraps |
| Ctrl+K | `act::LANES_FIND` "lanes: find across projects", `menu.rs` mapping, `BY_NAME` |
| Hints | `keys::lanes::{PROJECTS,ACTIVITIES}` gain `/` and `g` at the end (cut first when narrow, so no shared snapshot moved); new `keys::lanes::FIND` footer |
| Capability | `lanes.find` (Keyboard), `docs/CAPABILITIES.md` regenerated |
| Bench | `tui/find_scan_5000` in `benches/frame.rs`, budget 0.2 ms added to `.github/workflows/bench.yml` |

## Decisions recorded

- Session first prompt: **left out**. It is not a column of the snapshot read
  (`ActivityRow` has no prompt; the session row lives in another table), so it would need a
  new query; E3 allows it only as one column of the existing read.
- Saved prompts and PR subscriptions: left out (they are not lanes rows, a hit could not
  jump). Archived activities: not in the snapshot, left out. Archived projects: indexed,
  shown with "archived" under Alt+A; Enter on one says it is not in the lanes.
- A jump selects the row's own project (a sub-project directly), unfolding its ancestors in
  Projects and the parent activities (for a branch/PR row the session itself).
- Opening the bar moves the focus to Activities (the result list); Esc puts focus,
  selection and all three fold sets back exactly (test compares the rendered screens).
- `g` replaces "top of the lane" in the Projects/Activities trees (keymap table, round 2);
  `Home` still goes to the top. `tests/lanes.rs` used `g` for top: now `home`.
- Labels: from 160 columns `project path › name · field`; narrower `name · field ·
  project` (the place is cut first). The field is named unless it is the name/title.

## Verified

- `tests/lanes_find.rs`: every indexed demo row (3 projects, 8 activities, 3 branches, 2
  PRs) is reached by `/` + at most 4 characters + Enter (table test); words in any order;
  `#41` and `41`; repository → project and its activities; jump unfolds a folded
  sub-project and a folded parent activity, across projects; Esc restore; `/` typed in the
  field is text; no store reload during find; scope; `g` order and wrap; roll-up counts.
- Snapshots `lanes_find/hits_{80x24,120x40,200x60}`, `empty_80x24`, `rollup_120x40`; `lanes_status/{activities_*,details_pr_120x40}` regenerated (the `●N` roll-up on the project row and title only).
- `typing.rs` row "lanes find (/)" (ASCII, `äé€`, paste).
- Bench: 5,000 rows, query `fix wid`: 80 µs median (before memchr: 363 µs).
- Gates: fmt, clippy `-D warnings` (workspace, all targets), `neil-desktop
  --no-default-features` check, tests of neil-tui, neil-ui, neil-desktop, neil-storage,
  neil-core.

## Not done / for later

- `scripts/tui-probe.sh` and the size gate were not run in this lane (release build); the
  code adds one module (~850 lines) and `memchr` as a direct dependency (already linked
  through `regex`).
- Needs-you state is taken once when the bar opens (cheap scans per key); a session that
  starts waiting while the bar is open ranks normally until it is opened again.
- Kit gap (generic, for the parent): a tree/list widget has no "secondary text" slot, so a
  result row packs name, field and place into one label string that truncates as a whole.
