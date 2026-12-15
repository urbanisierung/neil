> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Allocator and renderer study (roadmap P4, session M)

**Result: no change.** Neil keeps the system allocator. No allocator won, so none is merged.

## Container numbers (NOT real hardware)

4 vCPU microVM, Linux 6.18, x86_64, headless release build (19 MB), `scripts/alloc-study.sh --no-build`.
Median of 20 start runs and 3 RSS runs; idle = 6 s after start, empty data dir, 0 sessions.

| allocator | --version ms | sessions list ms | host idle RSS kB | sessions-list peak RSS kB |
|---|---|---|---|---|
| system (glibc) | 6.3 | 11.7 | 18396 | 16288 |
| system + `M_ARENA_MAX=2` | 7.5 | 13.0 | 18256 | 16272 |
| mimalloc 0.1.52 | 9.1 | 14.8 | 33424 | 29988 |
| jemalloc (tikv 0.6.1) | 7.7 | 13.3 | 19184 | 17236 |

mimalloc costs about +82 % idle RSS and +45 % start time. jemalloc is slightly worse than system on
every number. `M_ARENA_MAX=2` is neutral at 0 sessions (arenas only matter under many threads).
Peak = idle here because the empty host does no work.

## Desktop numbers (real hardware, 2026-12-05)

Fedora 44, Linux 7.3.6, x86_64, 22 CPUs, 64 GB. `GUI=1 scripts/alloc-study.sh` (GUI release build,
fat LTO), same medians as above. 0 sessions.

| allocator | size MB | --version ms | sessions list ms | host idle RSS kB | host peak RSS kB | sessions-list peak RSS kB |
|---|---|---|---|---|---|---|
| system (glibc) | 40 | 5.5 | 8.8 | 116140 | 119372 | 32768 |
| system + `M_ARENA_MAX=2` | 40 | 5.5 | 8.9 | 116028 | 118956 | 32644 |
| mimalloc 0.1.52 | 40 | 6.6 | 10.6 | 155964 | 160064 | 45004 |
| jemalloc (tikv 0.6.1) | 41 | 5.9 | 7.9 | 126160 | 126160 | 32732 |

Same picture as the container: mimalloc +34 % idle RSS and +20 % start time. jemalloc is 1 ms
faster on `sessions list` but +9 % idle RSS, +0.4 ms start and +1 MB binary. `M_ARENA_MAX=2` is
neutral. No candidate passes the bar below, so the system allocator stays.

## Not measured (and why)

* **20 / 200 sessions and frame time:** no `neil demo` in the headless build and no GPU here.
  Run on real hardware with the GUI (`GUI=1 scripts/alloc-study.sh`).
* **Criterion benches per allocator:** bench binaries are separate crates and do not use the app
  allocator. `--bench` runs them with `LD_PRELOAD` (`MIMALLOC_SO`, `JEMALLOC_SO`); no `.so` here.
* **Renderer:** the desktop window uses wgpu/Vello; the CPU renderer is not wired for desktop in
  dioxus-native 0.7 (roadmap 2.3), so there is nothing to compare in this container. Report only.

## GUI idle memory

Where the GUI's ~100 MB over headless goes, and the fix: docs/design/gui-memory.md.

## Recommendation

Keep system. Revisit only if the local run shows a clear win at 200 sessions (> 10 % RSS or frame
time with no start-time loss). The feature gates (`alloc-mimalloc`, `alloc-jemalloc`) live in
`scripts/alloc-study.patch`; the script applies it temporarily and reverts it on exit.

## Reproduce

`scripts/alloc-study.sh` (builds 3 binaries, about 6 min each cold), then `--no-build` to re-measure.
