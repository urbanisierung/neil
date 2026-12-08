# Improve study — round 1 (breadth)

Scope: whole app, outside the Stage redesign (phases 12–16, session S14).
Method: 5 read/measure agents. Code read only; claims marked *(unverified)*
are checked in round 2. Measured numbers: see round 2 §1 (bench run was
still building when this round closed).

## 1. Findings

### A. Time-to-decision (how fast a waiting session reaches the user)

| Source | Worst-case delay | Evidence |
|---|---|---|
| Local ask | 5 s tick + up to 1 s board read + toast | `config/schema.rs:203`, `orchestrator.rs:2281`, `gui/app.rs:1310` |
| Local idle | 10–15 s (2 idle ticks) | `watchdog.rs:53` |
| Cloud ask | 60 s poll + up to 40 s/answer; backoff 60–1800 s | `schema.rs:323`, `cloud_api_source.rs:23-26` |
| Cloud discovery | 60 s; quiet repos ~10 min; one repo error aborts the poll | `cloud_source.rs:36-45,1232-1288` |
| PR poll | 5 min, ×4 unfocused, ×20 hidden | `hub/prs.rs:21`, `activity.rs:52` |

- Second, different ask while already needs-me: no new notification (`orchestrator.rs:1289`).
- Notification click opens the inbox, not the session; macOS/Windows report no click (`notify.rs:910`, `notify_rt.rs:25`).

### B. State detection reliability

- Screen scraping on literal claude footer text (`neil-vt/src/screen.rs:174-232`, `decision.rs:307`). Fixtures: claude 2.1.335 only (`neil-vt/tests/real_2_1_335.rs`). No version matrix, no runtime version check → CLI update = silent missed asks.
- opencode: never "waiting"/"idle", only "stalled" after 900 s (`local.rs:75`, `orchestrator.rs:193`).
- No sync-output (mode 2026) → half-drawn frame can be read; decision has no debounce (`queries.rs:404`, `watchdog.rs:110`).
- Stall uses wall clock → false stall after suspend (`watchdog.rs:119`); spinner changes hash → hung session never stalls.
- Cloud waiting depends on an `@internal` CLI request (`cloud_api.rs:8`).

### C. Scale (2,000+ sessions)

1. `sessions.cloud_session_id` / discovery key: no index; one lookup per listed cloud session per poll, under the writer mutex (`cloud_api_source.rs:258`, `sessions.rs:~115,~135`).
2. Whole-fleet board read on every change: all sessions incl. archived, ~8 tables, 40 events per waiting session; DB writes trigger reads (50 ms debounce) → ~20 reads/s when busy (`wire.rs:757`, `gui/app.rs:715,1478`, `main.rs:849`). No end-to-end bench.
3. `auto_archive` each 5 s tick: ~2 queries per child session (`orchestrator.rs:~2215`).
4. `session_events` never pruned; up to 12 events/min per busy PTY. Diary/learnings: no retention.
5. PTY: 4 threads each; scrollback ≈ 7.7 MB/terminal full (2,000 lines × 32 B × 120 cols); pending output cap 16 MiB each (`pty.rs:33-334,71`, `vt100_engine.rs:41`).
6. Rail search: O(n) string + node clones per keystroke on the UI thread; `to_lowercase()` in sort comparators (`rail_search.rs:~80`, `view.rs:523,573`).
7. No benches in `neil-orchestrator`, `neil-backend`, `neil-core`.

### D. Blocking

- Sync SQLite inside async fns on a 2-worker runtime; 3 s busy wait can stall a worker (`main.rs:64`, `db.rs:~29`, `orchestrator.rs:1271-1969`).
- Tick does sha256 + regex per live session on a runtime worker, sharing the `vt` mutex with the UI (`orchestrator.rs:2056-2089`, `terminal.rs:490`).
- `read_dir` in tick (`cloud_follow.rs:293`); sync spawn path in an async fn (`local_claude.rs:~110-135`).
- Blocking pool capped at 8, shared by cloud logins (≤ ~1 min each) and the UI (`main.rs:66`).

### E. Error / offline

- DB write errors dropped silently (`orchestrator.rs:1278,1293,1388`); corrupt DB → app does not start (`main.rs:83-90`); no disk-full handling.
- Implicit cloud source silent when CLI missing/not signed in (`cloud_api_source.rs:166`).
- 429/403: backoff without `Retry-After` (`cloud_source.rs:239`).
- `NotSupported` source task exits for good (`source.rs:~590`).

### F. Safety, multi-contributor *(all unverified until round 2)*

1. Auto-merge: approved+green check lives only in `review_flow::advance()`, which has no caller; live paths use head pin + `AutoMergeOff` only (`review_flow.rs:218-228`, `hub/mod.rs:260-278`).
2. `gh_api_delete_status` not in `WRITE_NAMES` → passes read-only policy; `clean_leftovers` deletes all `claude/neil-status/*` refs in watched repos, also other people's, when `status_ref=false` (default) (`shape.rs:444-450`, `cloud_source.rs:534-557`).
3. Two Neil instances: write journal is local; duplicate comments / duplicate scheduled cloud sessions possible (`write.rs:269-288`, `kinds.rs:133-188`).
4. Bidi/invisible chars in PR titles reach the approve dialog (`pr_watch.rs:85`, `ext_prs.rs:78`, `pr_task.rs:62`).
5. Redaction gaps (`xoxc`, `ya29.`, `hf_`, wrapped tokens) (`redact.rs:10-60`); `docs/SECURITY.md:32` stale vs `exec.rs:55-76`; env secret values read for masking (`wire.rs:1179`).
6. Cloud hook script force-pushes a status branch to shared origin (user-pasted) (`cloud_hook.rs:50`).

### G. Keys, accessibility, notifications, onboarding

- No classic keystroke baseline → Stage gain not provable. S6/S22 cost 7, spec says 6 (`tests/stage_scenarios.rs:844,870`).
- Keyboard-only S25 = 10 vs 5 with pointer; "every pointer act has a key" has no test.
- No `aria-live` in Blitz; roles almost absent in classic; no reduced-motion or font-size setting.
- Notifications: OS only; no per-repo/session mute; mute not persistent; no missed-while-away recap; Stage reducer has no notify link.
- Onboarding: no time-to-first-useful-screen metric; no cloud-only (no claude CLI) path.
- Startup before first frame: PATH re-exec, migrations, recover, backup, sources, plugins (`main.rs:1184-1230`).

## 2. Ranked proposals (first cut)

| # | Proposal | Dimension | Why first |
|---|---|---|---|
| P1 | Fix auto-merge gate + status-ref delete gate | safety | wrong action on shared repo |
| P2 | Index `cloud_session_id`, `discovery_key`; bench cloud apply | scale | one migration, O(n²) → O(n) |
| P3 | State-detection contract: claude version probe, fixture matrix, "unknown screen" state, decision debounce | reliability | silent missed asks is the worst failure |
| P4 | Event-driven wake: tick on PTY output quiet edge, not fixed 5 s | time-to-decision | 5 s → < 1 s local |
| P5 | Incremental board read (changed sessions only) + end-to-end bench | scale/speed | removes whole-fleet read |
| P6 | Event retention + archive compaction | scale | unbounded growth |
| P7 | Notification → session deep link; re-notify on new ask; persistent per-repo mute; away recap | time-to-decision | click lands on the item |
| P8 | DB errors surfaced; corrupt-DB safe start; disk-full state | error states | silent data loss |
| P9 | SQLite off async workers (dedicated DB thread) | non-blocking | hard rule |
| P10 | opencode waiting detection | reliability | whole agent kind blind |
| P11 | Cross-instance write guard (remote-side idempotency marker) | multi-contributor | duplicate comments |
| P12 | Bidi strip shared helper; redaction patterns | safety | cheap |
| P13 | Scrollback memory cap per fleet; PTY threads 4 → 2 | memory | 385 MB at 50 PTYs (est.) |
| P14 | Startup: defer backup/plugins/sources after first frame; measure | speed | no metric today |
| P15 | Classic keystroke baseline + keyboard-parity test | keys | proves gain |
| P16 | Accessibility: roles, live region substitute, reduced motion | a11y | after Stage |

## 3. Dropped in round 1

| Idea | Reason |
|---|---|
| Slack notification channel | Outward post on a shared system; needs a token path; OS toast + deep link covers the need |
| `(session_id, kind)` event index | Already measured and rejected in `perf-2026-12.md` |
| Lower cloud poll below 60 s | Rate-limit risk on an `@internal` endpoint; hook path is the right fix |
| Multi-window | Stage phase 18, separate decision |
| Raise `max_concurrent_sessions` default | User setting; fix per-PTY cost first |

## 4. Open for round 2

Verify F1–F3 in code. Measure: benches, test wall time, CI. Check which of
P4/P5/P9 touch `neil-ui` (Stage conflict). Check claude hooks as a state
source instead of scraping.
