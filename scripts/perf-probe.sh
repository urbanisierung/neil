#!/usr/bin/env bash
# perf-probe.sh BINARY [ARGS...]  -- start-to-first-frame, idle CPU, ctx switches/s, RSS, threads.
# Needs xvfb-run. Binary must support NEIL_PERF=1 (prints "neil-perf first-frame <ms>").
# Env: IDLE_SECS=30 RUNS=3 WORK=<dir>  Budgets (optional, non-zero exit if exceeded):
#      BUDGET_START_MS BUDGET_IDLE_CPU_PCT BUDGET_RSS_MB BUDGET_CTX_PER_S
set -u
BIN=${1:?usage: perf-probe.sh BINARY [ARGS...]}; shift
ARGS=("$@"); [ ${#ARGS[@]} -eq 0 ] && ARGS=(--foreground); IDLE=${IDLE_SECS:-30}; RUNS=${RUNS:-3}
WORK=${WORK:-$(mktemp -d)}; mkdir -p "$WORK"
HZ=$(getconf CLK_TCK)
median() { sort -g | awk '{a[NR]=$1} END{print (NR? a[int((NR+1)/2)] : "nan")}'; }
# Per-thread switch counts ("tid count" lines). The delta is summed over threads alive at both
# samples: a thread that ended in between must not make the total go down.
ctx_snap() { local f t; for f in /proc/$1/task/*/status; do t=${f%/status}; t=${t##*/}
  echo "$t $(awk '/ctxt_switches/{s+=$2} END{print s+0}' "$f" 2>/dev/null)"; done | sort; }
ctx_delta() { join <(echo "$1") <(echo "$2") | awk '{d=$3-$2; if (d>0) s+=d} END{print s+0}'; }
cpu_ticks() { local t; t=$(cat /proc/$1/stat 2>/dev/null) || { echo 0; return; }
  t=${t##*) }; set -- $t; echo $((${12}+${13})); }
start=(); cpu=(); ctx=(); rss=(); thr=()
for i in $(seq "$RUNS"); do
  H="$WORK/home$i"; rm -rf "$H"; mkdir -p "$H"/{cfg,data,state,cache}
  # 1. first frame (process exits right after)
  t=$(env HOME="$H" XDG_CONFIG_HOME="$H/cfg" XDG_DATA_HOME="$H/data" XDG_STATE_HOME="$H/state" \
      XDG_CACHE_HOME="$H/cache" NEIL_PERF=1 NEIL_PERF_EXIT=1 \
      timeout 60 xvfb-run -a "$BIN" "${ARGS[@]}" 2>&1 | awk '/neil-perf first-frame/{print $3; exit}')
  start+=("${t:-nan}")
  # 2. idle sample
  env HOME="$H" XDG_CONFIG_HOME="$H/cfg" XDG_DATA_HOME="$H/data" XDG_STATE_HOME="$H/state" \
      XDG_CACHE_HOME="$H/cache" NEIL_PERF=1 xvfb-run -a "$BIN" "${ARGS[@]}" >"$WORK/err$i" 2>&1 &
  XP=$!
  PID=""; for _ in $(seq 100); do sleep 0.2
    PID=$(pgrep -P "$(pgrep -P $XP | head -1)" -f "$(basename "$BIN")" 2>/dev/null | head -1)
    [ -z "$PID" ] && PID=$(pgrep -nx "$(basename "$BIN")")
    grep -q first-frame "$WORK/err$i" 2>/dev/null && [ -n "$PID" ] && break; done
  if [ -z "$PID" ]; then echo "no process" >&2; kill $XP 2>/dev/null; continue; fi
  sleep 3   # settle
  c0=$(cpu_ticks "$PID"); x0=$(ctx_snap "$PID"); sleep "$IDLE"; c1=$(cpu_ticks "$PID"); x1=$(ctx_snap "$PID")
  cpu+=("$(awk -v a=$c0 -v b=$c1 -v hz=$HZ -v s=$IDLE 'BEGIN{printf "%.2f",(b-a)/hz/s*100}')")
  ctx+=("$(awk -v d="$(ctx_delta "$x0" "$x1")" -v s=$IDLE 'BEGIN{printf "%.1f",d/s}')")
  rss+=("$(awk '/VmRSS/{printf "%.1f",$2/1024}' /proc/$PID/status)")
  thr+=("$(ls /proc/$PID/task | wc -l)")
  kill "$PID" 2>/dev/null; sleep 0.5; kill $XP 2>/dev/null; pkill -P $XP 2>/dev/null; wait 2>/dev/null
done
M() { printf '%s\n' "$@" | median; }
S=$(M "${start[@]}"); C=$(M "${cpu[@]}"); X=$(M "${ctx[@]}"); R=$(M "${rss[@]}"); T=$(M "${thr[@]}")
# One row per metric: median, budget and median/budget; a median above its budget fails the
# run. CI budgets are the measured baseline x 1.5, so a 1.5x regression fails (PLAN 11.2).
rc=0
row() { # name value budget
  awk -v n="$1" -v v="$2" -v b="${3:-}" 'BEGIN{
    if (b == "") { printf "| %s | %s | - | - |\n", n, v; exit 0 }
    r = (v == "nan" || v == "") ? "nan" : sprintf("%.2f", v / b)
    over = (r == "nan" || v + 0 > b + 0)
    printf "| %s | %s | %s | %s%s |\n", n, v, b, r, over ? " OVER" : ""
    exit over }' || { echo "OVER BUDGET: $1 $2 > ${3:-}" >&2; rc=1; }
}
echo "| metric | median of $RUNS | budget | ratio |"; echo "|---|---|---|---|"
row "start to first frame (ms)" "$S" "${BUDGET_START_MS:-}"
row "idle CPU % (${IDLE}s)" "$C" "${BUDGET_IDLE_CPU_PCT:-}"
row "ctx switches/s" "$X" "${BUDGET_CTX_PER_S:-}"
row "RSS MB" "$R" "${BUDGET_RSS_MB:-}"
row "threads" "$T" ""
exit $rc
