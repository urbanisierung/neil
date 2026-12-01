#!/usr/bin/env bash
# Build the GUI, drive it under Xvfb and save screenshots to docs/screenshots/.
# Deps (Debian/Ubuntu): xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0
#   scripts/ui-shots.sh            # all shots
#   INSTALL_DEPS=1 scripts/ui-shots.sh   # apt-get the deps first
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=docs/screenshots
DISP=${DISP:-:99}
W=${W:-1440}; H=${H:-900}

if [[ "${INSTALL_DEPS:-0}" == 1 ]]; then
  apt-get update -qq && apt-get install -y xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0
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

# 1. Empty state: real app, example config, fresh data dir.
start_x "$W" "$H"
sed "s|^data_dir = .*|data_dir = \"$TMP/data\"|" examples/neil.toml >"$TMP/neil.toml"
launch --config "$TMP/neil.toml"; fit "$W" "$H"
shot 01-empty
stop

# 2. Demo fleet (`neil demo` seeds a throwaway DB and sample terminal frames).
launch demo; fit "$W" "$H"
shot 02-fleet                    # auto-selected: first session that needs you
key j; key j
shot 03-working                  # keyboard navigation
click 120 222; DISPLAY=$DISP xdotool mousemove 700 600; sleep 0.4   # pointer selection of a fleet row
shot 04-click-select
key g
shot 05-next-needs-me
key question
shot 06-help
key Escape
key ctrl+k; DISPLAY=$DISP xdotool type --delay 60 "api"; sleep 0.6
shot 07-wizard
key Escape
key i
shot 08-not-live-toast
key u
shot 09-unread-filter
key u
fit 1000 700
shot 10-narrow
stop
