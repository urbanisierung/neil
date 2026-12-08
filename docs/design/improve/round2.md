# Improve study — round 2 (verify, measure, critique)

Reads `round1.md`. Three agents: refute-the-claims (code), critic (Fable),
measurement (4 cores, 15 GB, cargo 1.97, cold target).

## 1. Measured

| Metric | Budget | Now | Note |
|---|---|---|---|
| Frame view-model @2000 | 2 ms | 0.82 ms | ok |
| Round-3 rail frame @2000 | 2 ms | **1.76 ms** | 88 % of budget; doc records 1.22 ms |
| Status / relevance rail @2000 | 2 ms | 1.54 / 1.51 ms | tight |
| Age tick @2000 | 100 µs | 79 µs | tight |
| Board change test @2000 | 500 µs | 87 µs | ok — but the full `read_board` has no bench |
| Palette search / key | 15 ms | 1.1 ms | ok |
| Stage Triage frame @2000 | 2 ms | 66 µs | ok |
| storage `list_sessions` @2000 | 25 ms | 2.7 ms | ok |
| vt probe 50×200 | 3 ms | 51 µs | cheap → probing more often is affordable |
| rules attention @2000 | none | 8.7 ms | no budget |
| `cargo test --workspace` | — | **659 s** (compile 269 s, run 390 s) | 2,891 tests |
| `neil-rules/tests/prefilter.rs` | — | **206 s** | 31 % of wall, debug profile |
| `neil` bin unit tests | — | 76 s | |

Recorded only (GUI build not run yet → round 3): first frame 530–800 ms
warm / 1,080 ms cold; idle RSS ~200 MB (7 MB own heap); 2000-demo CPU 3.9 %.
`perf-probe.sh` budgets default to unset — `perf.yml` passes without a gate
unless env is set.

Conclusion: render path is inside budget; rail has little headroom. The
time is lost in **detection latency (5–100 s)**, not in frames (< 2 ms).
CI: one test file is a third of the suite.

## 2. Round-1 claims checked

| Claim | Result | Fix location |
|---|---|---|
| F1 auto-merge skips approved+green | **Confirmed.** `review_flow::advance` (`review_flow.rs:122,224`) has test callers only. Live: `hub/mod.rs:251-285`, `workflows.rs:348-363`; `write.rs:24-34,122` has no such precondition | new `Precondition` in `neil-runner/src/write.rs` |
| F2 status-ref delete | **Partly.** Shape is limited to `claude/neil-status/<id>` and read-only listing is by design (`tests/shape.rs:895`). But `clean_leftovers` (`cloud_source.rs:534-557`) has no ownership check; default `status_ref=false` (`:189`) | require own row in `clean_leftovers` |
| C1 missing indexes | **Confirmed.** Only `sessions_profile` (`0002_profiles.sql:2`). Full scan in `sessions.rs:131-153`; callers `cloud_api_source.rs:251,260`, `cloud_source.rs:720,891`, `hub/feed.rs:325` | new migration |
| A second ask is silent | **Confirmed.** `orchestrator.rs:1289` returns before the attention loop `:1298-1310` | same fn |
| F3 no remote dedupe | **Confirmed.** `write.rs:258`; `CommentCount` guards races only | see P11 below |
| Local hooks | **None.** `local_claude.rs:51` passes `--permission-mode` only. `--settings` merge exists for cloud (`cloud_cli.rs:14-44`) | — |

Installed here: claude 2.1.339 (`--settings` flag present). Fixtures are
2.1.335 → this machine already runs an untested version.

## 3. Design decisions

### D1. Detection: four layers (replaces P3, P4, P10)

1. **Quiet-edge probe.** Pump records last output per session (`orchestrator.rs:368-378`, wake at `pty.rs:277`); 150–250 ms quiet → `probe_one(id)` (split from `tick`, `orchestrator.rs:2011-2117`). 5 s tick stays as safety net. `IDLE_TICKS` → duration; stall → monotonic clock (`watchdog.rs:53,119`). A quiet frame is a complete frame, so no extra debounce.
2. **Hooks per process.** Inline JSON through `--settings` (reuse `cloud_cli.rs` merge). Hook command = `neil hook-event`: one non-blocking datagram to a socket in the data dir, always exit 0, budget < 20 ms. Forwards event name, kind, tool name, session id — never tool input or transcript. Nothing written to `~/.claude` or the repo. A hook says *that* an ask exists; it triggers `probe_one`. Hook says "permission" and scrape finds nothing in 2 s → state **unknown screen** (needs-me, "open terminal").
3. **Version probe.** `claude --version` per (path, mtime), blocking pool. Untested version → banner.
4. **Title/bell** as wake hints. opencode: low-confidence "maybe waiting" only.

Risk to check before build: hook event names and exit semantics on 2.1.339; managed policy can turn hooks off (layers 1, 3 remain).

### D2. Board read: cheap steps first (shrinks P5)

Cache archived views by archive generation (`wire.rs:762`); batch per-waiting event reads (`app.rs:752`) in one wire fn; leading-edge 100 ms min gap on the watcher (`main.rs:849`); `auto_archive` on `session.exited` + every 60 s (`orchestrator.rs:2219-2242`). True dirty-set only if a new 2,000-row end-to-end bench shows > 16 ms.

### D3. SQLite on workers: isolate (shrinks P9)

Orchestrator on its own current-thread runtime (`main.rs:980,1221`); cloud apply in `spawn_blocking`. Gate: heartbeat scheduling delay p99 < 5 ms while another process holds the write lock. No rewrite of ~160 call sites.

## 4. Re-ranked

| Rank | Item | Change vs round 1 |
|---|---|---|
| 1 | P1 safety gates (auto-merge, ref delete) | confirmed |
| 2 | D1 layer 1 quiet-edge | was P4 |
| 3 | D1 layer 2 hooks + layer 3 version probe | was P3 |
| 4 | P8 storage errors surfaced | up |
| 5 | P2 indexes + bench | — |
| 6 | D2 cheap board-read steps + end-to-end bench | shrunk |
| 7 | P7a re-notify on new ask, persistent mute (orchestrator/bridge) | split |
| 8 | CI: `prefilter.rs` 206 s; perf-probe gate unset | new |
| 9 | D3 runtime isolation | shrunk |
| 10 | P12 bidi helper + redaction | — |
| 11 | P6 event retention | gate: DB size + read time at 30 days |
| 12 | P14 startup — measure first | |
| later | P7b deep link + recap, P16 a11y | after Stage |

New ideas from the critic, to test against the Stage spec in round 3:
N1 answer from notification/inbox; N2 suggested per-repo allow rules;
N3 queue order by wait × blocked children; N4 turn-done digest;
N5 detection health panel.

## 5. Dropped in round 2

| Idea | Reason |
|---|---|
| P3 separate decision debounce | Quiet edge is the debounce |
| P5 incremental board (now) | Cheap steps first; no bench proves need |
| P9 dedicated DB thread | ~160 call sites; isolation gives the gain |
| P10 opencode "waiting" | No reliable signal; only "maybe waiting" hint inside D1 |
| P11 remote idempotency marker | A marker in a shared PR is itself a side effect. Round 3: find a no-write alternative |
| P13 scrollback cap | 385 MB is an estimate; measure first |
| P15 classic keystroke baseline | Classic is removed in Stage phase 17 |
