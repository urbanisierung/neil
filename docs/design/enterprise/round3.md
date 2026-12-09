# Enterprise without Remote Control — Round 3 analysis

Status: analysis of the round 2 picks (`round2.md` "Picks"); nothing built. Picks are not reopened:
none fails a hard rule (H1–H8). Output: risks, order, dependencies, parallel split. Plan: `PLAN.md`.

## Is the cloud list the same feature as Remote Control? (evidence)
- **No, different endpoints.** `list_cloud_sessions` is a CLI control request that calls
  `GET /v1/code/sessions` (bundle offsets 350971955/350974528, label "teleport_sessions_list";
  `docs/design/cloud-api.md:69-71,119-122`). Remote Control registers a bridge host at
  `/v1/environments/bridge` (`cloud-api.md:314`) and is `claude remote-control` /
  `--remote-control` (`docs/design/roadmap-next.md:185`; `claude --help`, CLI 2.1.340 here, lists
  `--remote-control` apart from `--teleport`, `--cloud`, `--from-pr`).
- [checked] An enterprise (restricted org) login answered `ok`, no `policy`/`forbidden`
  (`cloud-api.md:13-21`). **Unverified:** that org's Remote Control setting at probe time, and
  whether a "Remote Control off" policy also gates `/v1/code/sessions`. If "Claude Code on the
  web" is off, the list answers `policy` → `Unavailable::Policy` (`crates/neil-core/src/cloud_api.rs:104`).
- `claude agents --json`: local only; help says "Print active sessions (interactive and
  background) as a JSON array and exit" (CLI 2.1.340). No cloud call seen. **Unverified** under
  managed settings that disable background agents.
- `claude --teleport`: reads the same `/v1/code/sessions` family (label above) and checks out the
  branch with git; not the bridge. **Unverified** on enterprise (never run with a real session).
- So the fallback is designed in either way (PLAN B2): refused or missing channel → a clear state
  with a claude.ai/code list link, plus `agents --json` and local transcripts
  (`crates/neil-core/src/ledger/paths.rs` `config_dir`, `mangle`).

## Risks per pick (highest first)
| Pick | Main risk | Mitigation (owner track) |
|---|---|---|
| 2 Teleport / `--from-pr` + links | dirty or missing checkout; worktree under Neil's data dir; PTY spawn path is classic only (`crates/neil-ui/src/actions.rs:1466-1488`) | confirm dialog names the worktree path; never stash/reset; Copy route stays the fallback (`crates/neil-ui/src/view.rs:2314-2327`) (C) |
| 1 `claude agents --json` | output shape not stable; CLI without the subcommand | tolerant serde, hide the source on error, one doctor line; 3 s timeout, off-thread (B) |
| 1 Route A on enterprise policy | `@internal` channel; `Unavailable::Policy` (`crates/neil-core/src/cloud_api.rs:104`) | lens-head line, 30 min back-off, no queue items, rows greyed "as of" (B) |
| Quick sheet F1 in terminal | F1 today goes to the PTY (`crates/neil-ui/src/termkeys.rs:110`); htop/mc lose F1 | by-name "send F1 to the terminal"; `terminal_focus.rs` + `stage_safety` keep passing (A) |
| 3 PR by `current_branch` | `SessionRow` has no branch column (`crates/neil-storage/src/sessions.rs`); branch is only in the `session.discovered` event data (`apps/neil-desktop/src/cloud_api_source.rs:290-300`); shared `gh` rate limit | read branch from event data (no B edit); reuse the per-session back-off (`apps/neil-desktop/src/source.rs:61-63`) (C) |
| 4 Scheduled group | no cron without OAuth; routines data lives in the Feed view only (`crates/neil-ui/src/views/feed/mod.rs:155`) | "schedule on claude.ai" words; read the same `crate::routines::Data`, do not move it (D) |
| Size | gate `93*512*1024` = 48,758,784 B (`.github/workflows/perf.yml:74-78`); local ~48.10 MB, CI ≈ +74 KB → ~585 KB headroom | per-track budget, sum ≤175 KB planned, hard cap 300 KB (all) |

Hidden coupling found while checking:
- `tests/capabilities.rs::help_overlay_has_both_tabs_and_the_capabilities_tab_lists_every_row` asserts two tabs (A updates).
- `crates/neil-ui/tests/stage_parity.rs` lists `CloudTeleport` in `GAPS` (`:444`); a Stage
  teleport route must move it to `ROUTES`, or `no_gap_is_also_a_route` fails (C).
- `BY_NAME` is a fixed-size array `[&StageAction; 25]` (`crates/neil-ui/src/stage/keys.rs:721`):
  any two tracks adding by-name commands conflict on the length. One owner only.
- Golden `crates/neil-ui/tests/golden/stage_keys.txt` changes with every binding: one owner (`UPDATE_GOLDEN=1`).
- `Shift+U` notice (`crates/neil-ui/src/stage/old_keys.rs:75`) points at a missing command (D).

## Dependencies
- All tracks need new `StageAction`s / bindings / by-name rows → **Phase 0 (seams)** lands them once.
- C's "linked to" and PR line and B's policy line both draw on lens rows (`stage/lens.rs`, 4,644
  lines). Phase 0 adds one hook call per track in `lens.rs`; each track fills its own new file.
- The Do tab (A) lists keys of B/C/D actions: it resolves by action id, so it only needs the ids
  from Phase 0, not the handlers. `every_howto_resolves` passes as soon as Phase 0 merges.
- Doctor version pin (`apps/neil-desktop/src/cloud_doctor.rs`) covers B's and C's CLI features:
  B owns the file and checks all four (`list_cloud_sessions`, `agents --json`, `--teleport`, `--from-pr`).
- No track depends on another track's runtime code after Phase 0.

## Ordering
1. Phase 0 (lead, one commit on the PR branch): actions, bindings, golden, mod decls, model
   fields, lens hook stubs, demo fixture files, shot-script stubs, baseline size + bench numbers.
2. Tracks A, B, C, D branch from Phase 0 and run in parallel.
3. Merge order into the PR branch: A (smallest, view-only) → D → B → C (largest, storage migration).
   Each merge re-runs the checklist; the next track rebases.
4. Phase Z (lead): docs (`docs/UX.md`, `docs/design/redesign/stage-spec.md` §12.2), shots
   re-run, release size measure, bench compare.

## Parallel split by file ownership
| Track | Owns (only this track edits) |
|---|---|
| A Quick sheet | `stage/howto.rs` (new), `help.rs`, `stage/layers.rs`, `gui/stage_layers.rs`, `termkeys.rs`, Help block of `stage/mod.rs` (`:1798-1911`), `tests/capabilities.rs` |
| B Sessions | `apps/neil-desktop/src/agents_source.rs` (new), `cloud_api_source.rs`, `cloud_source.rs`, `cloud_doctor.rs`, `stage/lens.rs`, `stage/sessions_head.rs` (new), `crates/neil-backend/src/cloud_host.rs` |
| C Local + PRs | `crates/neil-storage/src/links.rs` (new), `migrations/0024_links.sql` (new), `migrate.rs`, storage `lib.rs`, `cloud_follow.rs`, `stage/links.rs` (new), `stage/watch_pane.rs`, `source.rs`, `neil-runner/src/shape.rs`, `tests/stage_parity.rs` |
| D Scheduled | `stage/wf_lens.rs`, `views/workflows/mod.rs`, `crates/neil-ui/src/routines.rs`, `apps/neil-desktop/src/routines.rs`, `stage/old_keys.rs`, `tests/stage_old_keys.rs` |
| Lead | `stage/keys.rs`, `tests/golden/stage_keys.txt`, `stage/mod.rs` (mod list), `model.rs`, `apps/neil-desktop/src/main.rs`, `demo.rs`, `scripts/ui-shots.sh` stubs, docs |

Shared hot files after Phase 0: `stage/keys.rs` (lead only; a track that needs a new chord asks the
lead, no direct edit), `model.rs` (fields exist; tracks fill them only from their own files),
`scripts/ui-shots.sh` (each track edits only inside its `# ent-<track>` block), `demo.rs` (one
call per track already present; fixtures in `demo_<track>.rs`).

Bench exposure: B (+50 agent rows) and D (+20 routines) in `cargo bench -p neil-ui --bench budgets`;
C's link lookup is a map built off-thread (O(1) per row); A builds its view only while help is open.
