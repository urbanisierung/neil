#!/usr/bin/env bash
# Sidebar relevance shots (docs/design/sidebar-relevance.md) on `neil demo` (demo data only).
#   BIN=<neil binary> OUT=<dir> NAME=<before|after|status> [DISP=:97] scripts/sidebar-shots.sh
# NAME=status: the "after" rail switched to status groups with the palette action.
# Helpers are copied from before-after.sh.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${BIN:?set BIN=<neil binary>}"; : "${OUT:?set OUT=<dir>}"; : "${NAME:?set NAME=before|after|status}"
BIN=$(realpath "$BIN"); mkdir -p "$OUT"; OUT=$(realpath "$OUT")
DISP=${DISP:-:97}
TMP=$(mktemp -d); APP=""; XVFB=""; WIN=""
cleanup() { [[ -n "$APP" ]] && kill "$APP" 2>/dev/null || true; [[ -n "$XVFB" ]] && kill "$XVFB" 2>/dev/null || true; rm -rf "$TMP" || true; }
trap cleanup EXIT

start_x() { # width height
  [[ -n "$XVFB" ]] && { kill "$XVFB" 2>/dev/null; wait "$XVFB" 2>/dev/null || true; }
  Xvfb "$DISP" -screen 0 "${1}x${2}x24" -nolisten tcp >/dev/null 2>&1 &
  XVFB=$!; sleep 1
}
launch() {
  # WSIZE: the first window size (newer builds; older ones ignore NEIL_WINDOW_SIZE)
  NEIL_WINDOW_SIZE=${WSIZE:-} NEIL_FOREGROUND=1 DISPLAY=$DISP "$BIN" "$@" >"$TMP/app.log" 2>&1 &
  APP=$!; WIN=""
  for _ in $(seq 50); do
    WIN=$(DISPLAY=$DISP xdotool search --onlyvisible --name . 2>/dev/null | head -1 || true)
    [[ -n "$WIN" ]] && break
    sleep 0.2
  done
  [[ -n "$WIN" ]] || { echo "no window; log:"; cat "$TMP/app.log"; exit 1; }
  DISPLAY=$DISP xdotool windowmove "$WIN" 0 0 2>/dev/null || true
  DISPLAY=$DISP xdotool windowfocus "$WIN"
  sleep 1.5
}
stop() { kill "$APP" 2>/dev/null || true; wait "$APP" 2>/dev/null || true; APP=""; }
alive() {
  if ! kill -0 "$APP" 2>/dev/null || ! DISPLAY=$DISP xdotool getwindowname "$WIN" >/dev/null 2>&1; then
    echo "FAIL: the app died before '$1'; log:" >&2; cat "$TMP/app.log" >&2; exit 1
  fi
}
key() { alive "key $*"; DISPLAY=$DISP xdotool key --delay 80 "$@"; sleep 0.6; }
typ() { alive "type $*"; DISPLAY=$DISP xdotool type --delay 40 "$1"; sleep 1.2; }
fit() { DISPLAY=$DISP xdotool windowsize "$WIN" "$1" "$2"; sleep 1; }
park() { DISPLAY=$DISP xdotool mousemove 700 640; sleep 0.4; }
pick() { key ctrl+p; typ "$1"; key Return; park; sleep 1.0; }
shot() {
  alive "shot $1"
  DISPLAY=$DISP import -window root "$OUT/$1.png"
  local peak; peak=$(convert "$OUT/$1.png" -colorspace Gray -format '%[fx:maxima*1000]' info: | cut -d. -f1)
  (( peak > 300 )) || { echo "FAIL: $1 is blank" >&2; cat "$TMP/app.log" >&2; exit 1; }
  echo "saved $OUT/$1.png"
}
begin() { # w h "ENV=.. ENV=.." args...
  local w=$1 h=$2 envs=$3; shift 3
  start_x "$w" "$h"
  if [[ -n "$envs" ]]; then export $envs; fi
  WSIZE="${w}x${h}" launch "$@"; fit "$w" "$h"; sleep 1.0; park
  if [[ -n "$envs" ]]; then unset $(sed 's/=[^ ]*//g' <<<"$envs"); fi
}

# The start view of the 63-session demo fleet, and a 150-session fleet.
status_mode() { [[ "$NAME" == status ]] && pick "Sidebar: group by"; return 0; }
begin 1280 800 "NEIL_DEMO_FLEET=63" demo
status_mode
shot "sidebar-$NAME-63"; stop
begin 1280 900 "NEIL_DEMO_FLEET=150" demo
status_mode
shot "sidebar-$NAME-150"
# the end of the rail (wheel over it): the groups
DISPLAY=$DISP xdotool mousemove 150 600 click --repeat 30 --delay 60 5; sleep 1.0
shot "sidebar-$NAME-150-end"; stop
