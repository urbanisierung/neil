# Improve study — round 3 (GUI numbers, CI, Stage overlap)

Reads `round2.md`. Three agents: GUI build + probe, CI timings (GitHub API),
overlap check against `redesign/stage-spec.md`.

## 1. Correction to round 2

`perf.yml` **does** gate: all four `BUDGET_*` vars are set in each probe step
(`perf.yml:53-58,69-72,82-85`; `perf-probe.sh:50-55`). The real gap: it runs
on main/nightly/`perf` label only, not on ordinary PRs.

## 2. Measured (GUI, Xvfb + llvmpipe, thin LTO, 3 runs)

| Metric | Budget | Empty home | 2,000-session demo |
|---|---|---|---|
| Start → first frame | 3 s / 4 s | 740 ms (690–790) | 1,340 ms (1,280–1,340) |
| Idle CPU | 1 % / 12 % | 0.00 % | 0.60 % |
| Ctx switches/s | 15 / 250 | 1.2 | 15.2 |
| RSS | 400 / 500 MB | 198 MB | 232 MB |
| Threads | — | 25 | 31 |

RSS split (empty): GPU libs 80 MB (libLLVM 56, software path), heap+anon
50 MB, binary 37 MB, GPU maps 22 MB. Demo DB: 4.5 MB + 4.1 MB WAL,
13,028 events for 2,023 sessions.

Reading: budgets are 3–5× looser than reality, so they catch nothing below
a 3× regression. 2,000 sessions cost **+600 ms** at start and +34 MB. Memory
is not a problem to solve (own heap is small). Startup has a clear target.

## 3. CI (median of last 10 green runs)

| Job | Time | Dominant step |
|---|---|---|
| ci / check | 804 s | `cargo test --workspace` 646 s; `-p neil-desktop` tests run twice (106 s) |
| ci / release-ui | 501 s | ci-opt build for one test |
| ci / features | 236 s | `continue-on-error: true` (`ci.yml:37`) — failures hidden |
| bench / criterion | 1,083 s | base + head both built and benched |
| bench / size | 553 s | base build 317 s, uncached |
| perf / desktop probe | 689 s | release build 418 s |

- `neil-rules/tests/prefilter.rs`: one proptest, 256 cases × 4 configs, `Rules::compile` per case, ~1.2 M CEL evaluations at opt-level 0. No `[profile.dev]` overrides exist; the opt-level 3 overrides are release-only (`Cargo.toml:137-169`).
- Trial here (`--config profile.dev.package.{cel-interpreter,neil-rules,regex*}.opt-level=3`, no file change): **206 s → 41.8 s** (5×; rebuild of those crates 37 s once, then cached). Less than the 10–20× guessed: proptest, `neil-core`, `serde_json` still unoptimised → try `[profile.dev.package."*"] opt-level = 1` plus the list above, and hoist `Rules::compile` out of the case body.
- No nextest; test job is serial.

## 4. Rail frame drift

1.22 ms (doc, commit fd8ee0e) → 1.76 ms now, budget 2 ms; 25+ Stage commits
touched the path since. Not bisected. Known allocations:
`to_lowercase()` in comparators (`view.rs:523,573`), `rows.clone()`
(`view.rs:698`), `format!` per row in `annotate_rows` (`view.rs:721-732`).
These files belong to S14 now → hand over as a note, fix after Stage.

## 5. New ideas vs Stage spec

| Idea | Stage has it? | Verdict | What remains for us (non-UI) |
|---|---|---|---|
| N1 answer without terminal | Yes, hosted asks (§6.1, §6.2, §18) | **Drop** | — |
| N2 suggested allow rules | No | **Shrink** | Count identical asks; rules in Neil's config; applied at spawn only |
| N3 rank by blocked children | Partly (§3 `wait × weight`) | **Shrink** | `blocked_children` fact in `neil-rules/src/state.rs`; formula is S14's |
| N4 turn-done digest | Mostly (§6.1, §9.5, §17) | **Drop** | Stage "Changed" covers it |
| N5 detection health | No (§7.1 cloud only) | **Keep as data** | Counters inside D1; shown as a class-0 item |

## 6. New engine items

- **K2 sessions survive a Neil restart.** `recover()` marks every orphan Failed (`orchestrator.rs:1936`); resume loses the running turn and a pending ask. A per-session PTY holder process would keep them. High value at 30 sessions, high risk → round 4 attack.
- **K3 duplicate outward writes (two machines).** Read-only precondition `NoCommentByMe{login, sha256}` in `neil-runner/src/write.rs` using the existing `gh pr view --json comments` shape (`shape.rs:654`) and `GhApiUser` (`shape.rs:117`). No new remote effect. Plus `[schedule] host` for scheduled cloud steps (`neil-workflow/src/def.rs:78`, `sched.rs:178`).
- **K5 limit-aware queue.** Gate exists (`queue.rs:37-63`); add start-time forecast from `limits.rs:326`.

## 7. Ranked after round 3

1. Safety gates (auto-merge, ref delete, second-ask notify)
2. D1 detection layers 1–3 (+ N5 counters)
3. CI: dev-profile opt-level, dedupe desktop tests, `features` job honest
4. Indexes + end-to-end `read_board` bench + D2 cheap steps
5. Startup: defer work past first frame; tighten budgets to measured × 1.5
6. Storage errors surfaced
7. K3 duplicate-write guard
8. D3 runtime isolation
9. Bidi helper, redaction patterns
10. K5 limit forecast, `blocked_children` fact
11. Event retention
12. K2 holder, N2 allow rules — pending round 4 attack
13. After Stage: rail allocations, notification deep link + recap, a11y roles

## 8. Dropped in round 3

| Idea | Reason |
|---|---|
| N1, N4 | Stage delivers them |
| P13 memory work | Measured: 50 MB own heap; 80 MB is the GPU stack |
| Worktree manager | Creates dirs and git metadata in user repos — breaks no-side-effect rule |
| Cost/usage view | Data exists; the rest is UI (Stage) |
| Base-build cache for bench | Saves ~5 min but base/head on different runners skews numbers; keep paired build |
| Detection health *panel* | UI; data only for now |
