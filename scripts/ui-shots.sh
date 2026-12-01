#!/usr/bin/env bash
# Build the GUI, drive it under Xvfb and save screenshots to docs/screenshots/.
# Deps (Debian/Ubuntu): xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0
#   fonts: fonts-inter fonts-jetbrains-mono (else DejaVu is used and the shots differ)
#   scripts/ui-shots.sh            # all shots
#   INSTALL_DEPS=1 scripts/ui-shots.sh   # apt-get the deps first
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=docs/screenshots
DISP=${DISP:-:99}
W=${W:-1440}; H=${H:-900}

if [[ "${INSTALL_DEPS:-0}" == 1 ]]; then
  apt-get update -qq && apt-get install -y xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0 fonts-inter fonts-jetbrains-mono
fi
cargo build -p neil-desktop --features gui
BIN=target/debug/neil
mkdir -p "$OUT"
TMP=$(mktemp -d)
APP=""; XVFB=""
cleanup() { [[ -n "$APP" ]] && kill "$APP" 2>/dev/null; [[ -n "$XVFB" ]] && kill "$XVFB" 2>/dev/null; rm -rf "$TMP"; }
trap cleanup EXIT

start_x() { # width height
  [[ -n "$XVFB" ]] && { kill "$XVFB" 2>/dev/null; wait "$XVFB" 2>/dev/null || true; }
  Xvfb "$DISP" -screen 0 "${1}x${2}x24" -nolisten tcp >/dev/null 2>&1 &
  XVFB=$!
  sleep 1
}
launch() { # args...
  DISPLAY=$DISP "$BIN" "$@" >"$TMP/app.log" 2>&1 &
  APP=$!
  for _ in $(seq 50); do
    WIN=$(DISPLAY=$DISP xdotool search --onlyvisible --name . 2>/dev/null | head -1 || true)
    [[ -n "$WIN" ]] && break
    sleep 0.2
  done
  [[ -n "${WIN:-}" ]] || { echo "no window; log:"; cat "$TMP/app.log"; exit 1; }
  # No window manager under Xvfb: place, size and focus the window by hand.
  DISPLAY=$DISP xdotool windowmove "$WIN" 0 0 2>/dev/null || true
  DISPLAY=$DISP xdotool windowfocus "$WIN"
  sleep 1.5
}
stop() { kill "$APP" 2>/dev/null || true; wait "$APP" 2>/dev/null || true; APP=""; }
key() { DISPLAY=$DISP xdotool key --delay 80 "$@"; sleep 0.6; }
click() { DISPLAY=$DISP xdotool mousemove "$1" "$2" click 1; sleep 0.6; }
shot() { DISPLAY=$DISP import -window root "$OUT/$1.png"; echo "saved $OUT/$1.png"; }
fit() { DISPLAY=$DISP xdotool windowsize "$WIN" "$1" "$2"; sleep 1; }
park() { DISPLAY=$DISP xdotool mousemove 700 640; sleep 0.4; }   # move the pointer off hover targets

# 1. Empty state: real app, example config, fresh data dir.
start_x "$W" "$H"
sed "s|^data_dir = .*|data_dir = \"$TMP/data\"|" examples/neil.toml >"$TMP/neil.toml"
launch --config "$TMP/neil.toml"; fit "$W" "$H"
shot 01-empty
stop

# 2. Demo fleet (`neil demo`: in-memory sessions on the fake backend, real orchestrator,
#    so answers and lines travel the real guarded path and a scripted agent reacts).
launch demo; fit "$W" "$H"
shot 02-fleet                    # auto-selected needs-you session: decision card + terminal
click 120 210; park              # stalled session whose terminal is not hosted here
shot 03-not-attached
key i                            # refused in words: nothing was sent
shot 04-refused-toast
click 120 252; park              # "Paginate list endpoints": live, working, PR with a problem
shot 05-working-pr-problem
key question
shot 06-help
key Escape
key ctrl+k                       # wizard: first choice is highlighted, Enter takes it
shot 07-wizard
key Return; DISPLAY=$DISP xdotool type --delay 40 "Add rate limiting to /login"; sleep 0.5
shot 07b-wizard-task
key Escape
key slash; DISPLAY=$DISP xdotool type --delay 60 "web"; sleep 0.6
shot 07c-filter                  # `/` narrows the fleet as you type; the chip clears it
key Escape
key u
shot 08-unread-filter
click 1310 20; park              # chips are clickable: unread filter off again
click 107 20; park               # "need you" pill = jump to the next session that needs you
click 120 168; park              # a working child session
key i; DISPLAY=$DISP xdotool type --delay 40 "keep the old refresh token valid for 60s"; sleep 0.5
shot 09-line-input
key Return; sleep 0.8
shot 10-line-sent
key g                            # first session in the needs-you queue
DISPLAY=$DISP xdotool mousemove 350 216; sleep 0.4   # hover the primary button
shot 11-decision-hover
key y; sleep 1
shot 12-answered                 # toast "Sent yes ✓", card gone, session working, timeline updated
click 120 406; park              # finished session: last events instead of a terminal
shot 13-ended
fit 1000 700
key g; key j; key k              # selection changes at a narrow width (inspector not rendered)
shot 14-narrow
fit 700 520
shot 15-compact
stop
