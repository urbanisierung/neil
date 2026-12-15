# Improve study — round 5 (review of the draft plan)

Reads `round4.md` and the draft `PLAN.md`
One adversarial reviewer (Fable): Stage boundary, paths, hard rules,
order, targets, overlap. 22 defects; all applied to `PLAN.md`.

## 1. Defects found and fixes

| # | Defect | Fix in PLAN.md |
|---|---|---|
| 1 | 9.2 field in `SessionFacts` breaks ~11 struct literals in `neil-ui` (no `Default`) | Orchestrator-only now; field in 11.3 |
| 2 | 5.3 batched read needs `neil-ui/src/gui/app.rs:752` | Split; batching in 11.3 |
| 3 | 2.3 named the wrong file; the hash is `Probe::fingerprint` (`neil-vt/src/probe.rs`), which answer guards bind to; Stage 12.5/13.2 edit `neil-vt` | Separate stall hash in `watchdog.rs`; test `guard_fingerprint_unchanged`; no `neil-vt` edit |
| 4 | Config schema files shared with Stage 15.3, 16.6 | Listed as shared; regenerate, never hand-merge |
| 5 | Migration numbers can collide with Stage 14.5 (last 0022) | Reserve numbers |
| 6 | `neil-workflow` shared with Stage 15.1 | Listed |
| 7 | "After Stage = 16" too early for rail/budget work (17.3, 17.4) | 11.1, 11.2 wait for 17.4 |
| 8 | `hook-event` would run the login-shell PATH import first | Dispatch as first statement of `main` |
| 9 | PATH cache had no secrets test | `path_cache_holds_path_only`, stale fallback |
| 10 | Retention deletes rows without a guard test | `retention_never_deletes_live_or_asks` |
| 11 | Holder lost Gate and version-skew requirements; 10.4 had no gate | Added with tests |
| 12 | 3.2 lost two round-4 tests; settings file never removed | Added; delete on exit |
| 13 | "Start set has no shared files" was false; 8 ∥ 6 contradicts the `main.rs` order | Start set narrowed; 8 depends on 6 |
| 14 | "Ask → shown ≤ 1 s" not reachable outside `neil-ui` (1 s hold, `gui/app.rs:1310`) | Metric split: `notify.sent` now, "shown" in 11 |
| 15 | Test target 330 s unsupported (measured saving 164 s) | ≤ 500 s; 330 s stretch |
| 16 | Empty-home target set before measuring | Set after 6.1 |
| 17 | If Notification hook fails the pre-check, 3.4 has no trigger | Said so; baseline row weakened |
| 18 | Plan cited a `round5.md` that did not exist | This file |
| 19 | Items lost without a decision | New 2.6 (tick `read_dir`, sync spawn), 9.3 (rules budget), "accepted as is" list |
| 20 | 2.4 / 11.4 overlap Stage 16.9 → double toast risk | One path; no question text in toast |
| 21 | Roles, key parity duplicate Stage 16.4, 16.1 | Dropped; reduced-motion only |
| 22 | S6/S22 is S14's own finding (Stage 16.7) | Dropped; handed over as a note |

Paths checked: all others exist or are marked new.

## 2. Dropped in round 5

| Idea | Reason |
|---|---|
| Roles and keyboard-parity test | Stage 16.4, 16.1 |
| S6/S22 fix | Stage 16.7 |
| `"*"` opt-level 1 as a committed target | Fights the compile-time gate; trial only |
| Editing `neil-vt` for the stall hash | Guard fingerprint must not change; S14 edits the crate |

## 3. Result

`PLAN.md` is final: 12 phases, 10 safe now, 2 after Stage. First three
parallel sessions: phase 1 (Fable), phase 2.1–2.4 (Fable),
phase 4 + 5.1–5.4 (Haiku/Sonnet).
