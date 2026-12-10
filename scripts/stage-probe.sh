#!/usr/bin/env bash
# stage-probe.sh BINARY  -- PLAN 13.6: the stage over a running terminal.
#   * PTY resizes (NEIL_PERF=probe prints the process-wide count once a second) around the
#     things the app does by itself: an ask arriving, a visit opening (Ctrl+Shift+L), a send
#     (y, Enter), Esc. Each must add exactly 0 (stage-spec §8, I14). A person's own act (opening
#     the session, Alt+Enter, Alt+V) may resize; those steps are printed, not gated.
#   * Frame time (the render of the window, `perf::frame_end`) while "Paginate list endpoints"
#     prints a line every 100 ms: one, two and three panes at 1920x1080. Also printed, not
#     gated: the window paint (shell redraw start -> present returned) and terminal output ->
#     present returned (native plan P0.1, P0.2; -1 = none in that window).
# Needs Xvfb, xdotool, a GUI binary (`neil demo`). Own display (DISP=:97).
# Env: DISP=:97 RUNS=1 FRAME_SECS=10 ARRIVAL=40  Budgets (non-zero exit if exceeded):
#      BUDGET_FRAME_P95_US_1 / _2 / _3 (one, two, three panes), BUDGET_FRAME_P50_US
set -u
BIN=${1:?usage: stage-probe.sh BINARY}
DISP=${DISP:-:97}; FRAME_SECS=${FRAME_SECS:-10}; ARRIVAL=${ARRIVAL:-40}
WORK=${WORK:-$(mktemp -d)}; mkdir -p "$WORK"
export DISPLAY=$DISP
Xvfb "$DISP" -screen 0 1920x1080x24 -nolisten tcp >/dev/null 2>&1 &
XVFB=$!; APP=""
trap '[ -n "$APP" ] && kill "$APP" 2>/dev/null; kill $XVFB 2>/dev/null; true' EXIT
sleep 1
rc=0; ROWS=""
median() { sort -g | awk '{a[NR]=$1} END{print (NR? a[int((NR+1)/2)] : -1)}'; }
key() { xdotool key --delay 80 "$@"; sleep 0.6; }
typ() { xdotool type --delay 40 "$1"; sleep 1.0; }
launch() { # log
  LOG=$1; H="$WORK/home"; rm -rf "$H"; mkdir -p "$H"/{cfg,data,state,cache}
  env HOME="$H" XDG_CONFIG_HOME="$H/cfg" XDG_DATA_HOME="$H/data" XDG_STATE_HOME="$H/state" \
    XDG_CACHE_HOME="$H/cache" NEIL_PERF=probe NEIL_LAYOUT=stage NEIL_DEMO_TICKER=1 \
    NEIL_DEMO_ARRIVAL="$ARRIVAL" NEIL_WINDOW_SIZE=1920x1080 NEIL_FOREGROUND=1 \
    "$BIN" demo >"$LOG" 2>&1 &
  APP=$!; T0=$(date +%s)
  WIN=""; for _ in $(seq 100); do
    WIN=$(xdotool search --onlyvisible --name . 2>/dev/null | head -1); [ -n "$WIN" ] && break; sleep 0.2; done
  [ -n "$WIN" ] || { echo "no window" >&2; cat "$LOG" >&2; exit 1; }
  xdotool windowmove "$WIN" 0 0; xdotool windowsize "$WIN" 1920 1080; xdotool windowfocus "$WIN"
  sleep 4; xdotool mousemove 960 700
}
stop() { kill "$APP" 2>/dev/null; wait "$APP" 2>/dev/null; APP=""; }
open_session() { key alt+s; sleep 1; key slash; typ paginate; key Down; sleep 0.6; key Return; sleep 2; }
resizes() { sleep 2.5; grep -o 'resizes=[0-9]*' "$LOG" | tail -1 | cut -d= -f2; }
shot() { import -window root "$WORK/$1.png" 2>/dev/null || true; }
# step NAME GATED CMD...: run CMD, then report the resizes it added
step() { local n=$1 g=$2; shift 2; local b a; b=$(resizes); "$@"; a=$(resizes)
  local d=$((a-b)); ROWS+="| $n | $d |"$'\n'
  if [ "$g" = 1 ] && [ "$d" != 0 ]; then echo "OVER BUDGET: $n added $d PTY resizes, want 0" >&2; rc=1; fi; }
wait_arrival() { local left=$((T0 + ARRIVAL + 4 - $(date +%s))); [ "$left" -gt 0 ] && sleep "$left"; }

# --- 1. PTY resizes ---------------------------------------------------------------------------
launch "$WORK/resize.log"
open_session
step "open the session (Sessions lens, Return)" 0 sleep 0
step "terminal focus (Alt+Enter)" 0 key alt+Return
[ "$(( $(date +%s) - T0 ))" -lt "$ARRIVAL" ] || { echo "ARRIVAL=$ARRIVAL is too early for this machine" >&2; rc=1; }
step "arrival of a new ask" 1 wait_arrival
shot arrival
step "Ctrl+Shift+N (put off)" 1 key ctrl+shift+n
step "visit open (Ctrl+Shift+L)" 1 key ctrl+shift+l
shot visit
step "send (y, Enter)" 1 bash -c "xdotool key --delay 80 y; sleep 0.6; xdotool key --delay 80 Return; sleep 1"
step "Esc" 1 key Escape
stop

# --- 2. frame time with 1, 2, 3 panes -----------------------------------------------------------
launch "$WORK/frames.log"
open_session
frames() { # name: median of per-second p50, worst per-second p95, frames/s, over FRAME_SECS
  local n0 n1; sleep 2.5; n0=$(grep -c 'probe' "$LOG"); sleep "$FRAME_SECS"; n1=$(grep -c 'probe' "$LOG")
  local rows; rows=$(grep probe "$LOG" | sed -n "$((n0+1)),${n1}p" | awk '
    { for (i=1;i<=NF;i++) { split($i,k,"="); v[k[1]]=k[2] }
      if (v["frames"]>0) print v["p50_us"], v["p95_us"], v["max_us"], v["frames"],
        v["paint_p50_us"]+0, v["paint_p95_us"]+0, v["lat_present_p50_us"]+0, v["lat_present_p95_us"]+0 }')
  local med; med=$(echo "$rows" | awk 'NF{print $1}' | median)
  # Window paint (shell redraw start -> present) and output -> present: printed, not gated.
  local pmed lmed; pmed=$(echo "$rows" | awk 'NF&&$5>0{print $5}' | median)
  lmed=$(echo "$rows" | awk 'NF&&$7>0{print $7}' | median)
  echo "$1 $med $(echo "$rows" | awk 'NF{if($2>w)w=$2; if($3>m)m=$3; f+=$4; c++} END{printf "%d %.1f %d", w, (c?f/c:0), m}') \
$pmed $(echo "$rows" | awk 'NF{if($6>w)w=$6} END{print w+0}') $lmed $(echo "$rows" | awk 'NF{if($8>w)w=$8} END{print w+0}')"; }
FR=""
add() { FR+="$1"$'\n'; }
add "$(frames 1)"
key alt+v; sleep 1.5; shot two
add "$(frames 2)"
key Down; key Return; sleep 1.2; key alt+v; sleep 1.5; shot three
add "$(frames 3)"
stop

echo "| step | PTY resizes added |"; echo "|---|---|"; printf '%s' "$ROWS"
echo; echo "| panes | frame p50 (us) | worst per-second p95 (us) | frames/s | max (us) | paint p50 (us) | paint worst p95 (us) | output->present p50 (us) | worst p95 (us) |"
echo "|---|---|---|---|---|---|---|---|---|"
while read -r n p50 p95 fps mx pp50 pp95 lp50 lp95; do
  [ -n "$n" ] || continue
  echo "| $n | $p50 | $p95 | $fps | $mx | $pp50 | $pp95 | $lp50 | $lp95 |"
  b=BUDGET_FRAME_P95_US_$n
  awk -v v="$p95" -v b="${!b:-}" 'BEGIN{exit !(b!="" && v+0>b+0)}' && { echo "OVER BUDGET: $n panes p95 $p95 us > ${!b} us" >&2; rc=1; }
  awk -v v="$p50" -v b="${BUDGET_FRAME_P50_US:-}" 'BEGIN{exit !(b!="" && v+0>b+0)}' && { echo "OVER BUDGET: $n panes p50 $p50 us > $BUDGET_FRAME_P50_US us" >&2; rc=1; }
  [ "$p50" = -1 ] && { echo "no frames timed with $n panes" >&2; rc=1; }
done <<<"$FR"
echo "screenshots and logs: $WORK" >&2
exit $rc
