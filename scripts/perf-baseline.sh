#!/usr/bin/env bash
# Performance baseline: binary sizes, start time, idle RSS, and the criterion benches.
#
#   scripts/perf-baseline.sh                # headless build + sizes + start + RSS
#   scripts/perf-baseline.sh --gui          # also build and size the GUI binary
#   scripts/perf-baseline.sh --bench        # also run the quick criterion profile
#   scripts/perf-baseline.sh --no-build     # measure target/release/neil as it is
#   BIN=path/to/neil scripts/perf-baseline.sh --no-build
#
# Output: a Markdown table on stdout, and `key=value` lines in $OUT (default
# perf-baseline.txt) that CI compares against budgets (see docs/BENCHMARKS.md).
set -euo pipefail
cd "$(dirname "$0")/.."

build=1 gui=0 bench=0 gbin=
for a in "$@"; do
  case "$a" in
    --gui) gui=1 ;;
    --bench) bench=1 ;;
    --no-build) build=0 ;;
    -h|--help) sed -n 2,12p "$0"; exit 0 ;;
    *) echo "unknown option: $a" >&2; exit 2 ;;
  esac
done

OUT=${OUT:-perf-baseline.txt}
TARGET_DIR=${CARGO_TARGET_DIR:-target}
BIN=${BIN:-$TARGET_DIR/release/neil}
RUNS=${RUNS:-20}
: > "$OUT"
say() { printf '%s=%s\n' "$1" "$2" >> "$OUT"; printf '| %s | %s |\n' "$1" "$2"; }

echo "| metric | value |"; echo "|---|---|"

if [ "$build" = 1 ]; then
  cargo build --release --locked -p neil-desktop >/dev/null
fi
[ -x "$BIN" ] || { echo "no binary at $BIN" >&2; exit 1; }
say size_headless_bytes "$(stat -c %s "$BIN" 2>/dev/null || stat -f %z "$BIN")"

if [ "$gui" = 1 ]; then
  CARGO_TARGET_DIR=$TARGET_DIR/gui-build cargo build --release --locked -p neil-desktop \
    --no-default-features --features "gui,web,keychain,plugins,os-notify" >/dev/null
  gbin=$TARGET_DIR/gui-build/release/neil
  say size_gui_bytes "$(stat -c %s "$gbin" 2>/dev/null || stat -f %z "$gbin")"
fi

# Median wall time (ms) of N runs of a command; empty data dir so nothing depends on the host.
median_ms() {
  local t=() i s e
  for ((i = 0; i < RUNS; i++)); do
    s=$(date +%s%N); "$@" >/dev/null 2>&1 || true; e=$(date +%s%N)
    t+=($(((e - s) / 1000)))
  done
  printf '%s\n' "${t[@]}" | sort -n | awk '{a[NR]=$1} END {printf "%.1f", a[int((NR+1)/2)]/1000}'
}

home=$(mktemp -d); trap 'rm -rf "$home"' EXIT
export HOME=$home XDG_CONFIG_HOME=$home/.config XDG_DATA_HOME=$home/.local/share
say start_version_ms "$(median_ms "$BIN" --version)"
say start_sessions_list_ms "$(median_ms "$BIN" sessions list)"

# Idle RSS (kB) and thread count of a long-running process, 4 s after start.
idle() { # name cmd...
  local name=$1; shift
  "$@" >/dev/null 2>&1 & local pid=$!
  sleep "${IDLE_SECS:-4}"
  if [ -r "/proc/$pid/status" ]; then
    say "idle_rss_${name}_kb" "$(awk '/VmRSS/ {print $2}' "/proc/$pid/status")"
    say "idle_threads_${name}" "$(awk '/Threads/ {print $2}' "/proc/$pid/status")"
  elif ps -o rss= -p "$pid" >/dev/null 2>&1; then
    say "idle_rss_${name}_kb" "$(ps -o rss= -p "$pid" | tr -d ' ')"
  else
    say "idle_rss_${name}_kb" "n/a (exited)"
  fi
  kill "$pid" 2>/dev/null || true; wait "$pid" 2>/dev/null || true
}
# 0 sessions: the host with an empty data dir. The demo fleet (fixed size, in memory) needs
# the GUI binary: a headless `neil demo` exits at once, so it is measured only with --gui.
idle host_0_sessions "$BIN" --foreground
[ "$gui" = 1 ] && idle gui_demo_fleet "$gbin" demo

if [ "$bench" = 1 ]; then
  echo; echo "Criterion quick profile (median):"
  cargo bench --workspace --bench vt --bench board --bench rules --bench storage --bench ui \
    -- --warm-up-time 1 --measurement-time 2 --sample-size 20 --save-baseline perf >/dev/null
  if command -v critcmp >/dev/null; then critcmp perf; else echo "install critcmp to list results"; fi
fi
