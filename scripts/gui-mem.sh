#!/usr/bin/env bash
# Idle memory of the desktop GUI with 0 sessions, split by origin (docs/design/gui-memory.md).
#
#   GUI=1 scripts/gui-mem.sh            # build the GUI release binary, then measure
#   scripts/gui-mem.sh --no-build       # measure target/release/neil as it is
#   BIN=path/to/neil scripts/gui-mem.sh # measure another binary
#
# Env: IDLE_SECS (default 8), REPS (default 3). Without $DISPLAY / $WAYLAND_DISPLAY it runs the
# window under Xvfb (software rendering: numbers differ from a real GPU; use a desktop session).
set -euo pipefail
cd "$(dirname "$0")/.."
IDLE_SECS=${IDLE_SECS:-8}
REPS=${REPS:-3}
BIN=${BIN:-target/release/neil}
if [ "${1:-}" != "--no-build" ] && [ "${GUI:-0}" = 1 ]; then
  cargo build --release -p neil-desktop --features gui,web,keychain,plugins,os-notify
fi
[ -x "$BIN" ] || { echo "no binary at $BIN (GUI=1 to build)"; exit 1; }

home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export HOME=$home XDG_CONFIG_HOME=$home/.config XDG_DATA_HOME=$home/.local/share
wrap=()
if [ -z "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then wrap=(xvfb-run -a -s "-screen 0 1600x1000x24"); fi

echo "host: $(uname -srm), $(nproc) cpus; binary $(du -m "$BIN" | cut -f1) MB; idle ${IDLE_SECS}s"
for ((i = 0; i < REPS; i++)); do
  "${wrap[@]}" "$BIN" --foreground >"$home/out.log" 2>&1 &
  outer=$!
  sleep "$IDLE_SECS"
  pid=$(pgrep -n -f "^$BIN --foreground" || true)
  if [ -n "$pid" ]; then python3 scripts/gui-mem.py "$pid"; else echo "not running:"; tail -5 "$home/out.log"; fi
  pkill -f "^$BIN --foreground" 2>/dev/null || true
  wait "$outer" 2>/dev/null || true
done
