#!/usr/bin/env bash
# Before/after GUI shots on `neil demo` (demo data only; never touches real repos).
#   BIN=<neil binary> OUT=<dir> [DISP=:98] scripts/before-after.sh
# Works with old and new binaries: NEIL_DEMO_FLEET / NEIL_DEMO_BRIEF are set where wanted and
# simply ignored by a build that does not know them. Helpers are copied from ui-shots.sh.
# Selecting a session: command palette (ctrl+p), type part of the title, Return.
# Light theme: the toggle chord ctrl+t (the keymap's ToggleTheme; the palette has "Switch to light theme").
# Empty state: the real app (not `demo`) on examples/neil.toml with a fresh data dir, NEIL_NO_SETUP=1.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${BIN:?set BIN=<neil binary>}"; : "${OUT:?set OUT=<dir>}"
BIN=$(realpath "$BIN"); mkdir -p "$OUT"; OUT=$(realpath "$OUT")
DISP=${DISP:-:98}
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

# 01 a discovered cloud session (watch-only)
begin 1280 800 "NEIL_DEMO_FLEET=63 NEIL_DEMO_BRIEF=1" demo
pick "Fix the import paths"; shot 01-cloud-discovered; stop
# 02 live local session with a running terminal
begin 1280 800 "" demo
pick "Paginate list endpoints"; sleep 1.0; shot 02-local-running
# 03 asks a question (numbered prompt) -- same app instance
pick "Rotate auth"; sleep 1.0; shot 03-waiting-question
# 04 waits for a permission-style y/n prompt
pick "Dark mode for settings"; sleep 1.0; shot 04-waiting-permission; stop
# 05 the app right after launch, no key pressed
begin 1280 800 "NEIL_DEMO_FLEET=63" demo
shot 05-start
# 06 table: one k (from the start pick, the oldest waiting row, to the NEEDS YOU head)
key k; sleep 0.8; shot 06-table; stop
# 05b empty state: the real app on the example config with a fresh data dir
sed "s|^data_dir = .*|data_dir = \"$TMP/data\"|" examples/neil.toml >"$TMP/neil.toml"
start_x 1280 800
NEIL_NO_SETUP=1 launch --config "$TMP/neil.toml"; fit 1280 800; sleep 1.0
shot 05b-empty; stop
# 07 narrow window
begin 1024 800 "NEIL_DEMO_BRIEF=1" demo
pick "Fix the import paths"; shot 07-narrow; stop
# 08 light theme
begin 1280 800 "NEIL_DEMO_BRIEF=1" demo
pick "Fix the import paths"; key ctrl+t; sleep 1.0; shot 08-light; stop
echo "done: $OUT"
