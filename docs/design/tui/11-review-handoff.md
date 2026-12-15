# tui9-review handoff (2026-12-11)

Lane `tui9-review` of [`11-strategy-r3-plan.md`](11-strategy-r3-plan.md) §2.3, spec S3 of
[`11-strategy-r2.md`](11-strategy-r2.md). Branch `stage/tui9-review`. User doc:
[`docs/REVIEW.md`](../../REVIEW.md).

## What shipped

| Task | Where |
|---|---|
| 1. Shapes `GitMergeBase`, `GitDiffStat`, `GitDiffFile`, newtype `RelPath`; H14 test first | `neil-runner/src/shape.rs`, `neil-runner/tests/readonly_git.rs`, `tests/shape.rs` |
| 2. `review::load` / `load_file` (base, files, `+n −m`, 400 files, 2 MiB per file, binary and untracked named only), `note_prompt`, `unseen` | `neil-orchestrator/src/review.rs` |
| 3. View: file list + diff in Details; the diff is painted by the PR pane's painter | `neil-ui/src/stage/review_pane.rs` (state, moves, view model), `neil-tui/src/views/lanes/review.rs` |
| 4. Notes: `c` on a hunk, notes in the footer, `Ctrl+S` sends one line through the orchestrator's `send_line` (guard issued at the press), cleared on success | same |
| 5. `Δn` on the row (two status cells, `Δ` + count), "seen" in memory | `review::mark_rows`, `views/status.rs::review` |
| `R` on a cloud session: the PR pane in diff mode, or a toast why not | `review_pane::open_pr_diff` |

Keys: `j/k` file, `J/K` hunk, `Space` mark, `c` note, `Ctrl+S` send, `y` copy the diff,
`r` read again, `o` copy the folder path, `Esc`/`h` back.

## Verified facts

- **H14 found a real write.** `git diff <commit>` (working tree against a commit) rewrites
  `.git/index` when its stat info is stale, even with `--no-optional-locks` and
  `GIT_OPTIONAL_LOCKS=0` (git 2.43, seen with strace: `index.lock` created and renamed over
  the index). `-c diff.autoRefreshIndex=false` stops it; both diff shapes carry it. The test
  bumps a tracked file's mtime to provoke this and checks the tree and `.git` (content hash
  and mtime of every file, mtime of every dir) before and after all five shapes.
- `merge-base` is not caught by the deny scan's `merge` word (exact match only).
- The note prompt passes `sanitize_line` (one line, ≤ 4,000 bytes) and the redactor.
- Bench `tui/review_key_400_2mib` (400 files, 2 MiB diff, `J`/`K` key → buffer at 200x60):
  median 0.65 ms on this machine; budget 1.5 ms added to `.github/workflows/bench.yml`.
- Size: see "Gates" below.

## Shared touch points changed

- `views/lanes/mod.rs`: `pub mod review`; `Msg::Review`; `State.review`, `State.reviews`
  (appended); `review::want(app)` next to `grants::want` in `want_refs`; one `R` arm; the
  review's key routing after the picker; `typing()` and `paste()` one line each.
- `views/lanes/view.rs`: Details dispatch (one `if let`), footer hints (one arm),
  `review::mark_rows` next to `grants::mark_rows`. The plan put the `Δn` call in `rows.rs`;
  it sits in `view.rs` next to the grants glyph, as the existing pattern does.
- `views/status.rs`: `review(n)` appended.
- `views/stage/pr.rs`: additive only. `main_lines` now calls `lines_of(&PrMain)`; new
  `pub(crate) fn main_node(&PrMain)`. The PR pane's drawing is unchanged.
- `neil-ui/src/stage/keys.rs`: `R` in `ACTIVITIES` and `DETAILS`; new `REVIEW`,
  `REVIEW_NOTE`. Goldens: `neil-ui/tests/golden/howto.txt`; snapshots: the capabilities
  dialog, `lanes/details_200x60`, `layers/help_do_120x40` (help is now 3 pages).
- `neil-core/src/capabilities.rs` + `docs/CAPABILITIES.md`: `sessions.review`.
- `tests/typing.rs`: row "review note (R, c)".
- `benches/frame.rs` + `bench.yml`: one bench and its budget.
- Docs: `docs/REVIEW.md` (new), `docs/LANES.md` (one key row), `docs/SECURITY.md` (one
  table row), `CHANGELOG.md` (one line).

## Cut or deferred

- `o` copies the folder path (OSC 52) instead of opening a file manager: the opener only
  takes browser links. A guarded "open folder" opener is a small follow-up.
- Seen is keyed on `+n −m` per file: an edit that keeps both counts is not noticed.
- Untracked files are listed but have no diff; paths git quotes (special characters) are
  left out.
- `J`/`K` stay within a file (they do not cross to the next file).
- No new rows in `neil-tui/tests/golden/keys.txt` (it did not change: it is not built from
  the lanes tables).

## Kit gaps (generic, for the upstream issue)

- No list-plus-detail container that keeps the selected row in view: the file list is
  windowed by hand (skip/take around the selection).
- No pre-styled diff block widget (added/removed/hunk/meta lines with roles); the app paints
  its own and shares it between two views.
- A status/badge cell is one column wide; a two-character state needs two cells.

## Gates

- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo test --workspace`: green. Snapshots `lanes_review/` reviewed (80x24 stacks the list
  over the diff; Details ≥ 70 columns puts them side by side).
- `scripts/size-gate.sh target/release/neil 20971520` (perf.yml features): **FAIL, already on
  the base**. Base `d1a7fab` 21,795,056 B (over by 823,536 B); this lane 21,893,616 B, delta
  **+98,560 B**. Size work is deferred by the owner (H10'); the gate was not raised.
- `scripts/tui-probe.sh` 200x60 demo, quiet machine: base key p99 1.01 ms, pty p99 1.45 ms;
  this lane key p99 1.05 ms, pty p99 1.32 ms; first frame, bytes/frame, idle CPU/ctx and RSS
  within budget. (A first run while a release build ran in parallel showed key p99 4.0 ms:
  CPU contention, not the lane.)
