#!/usr/bin/env bash
# run.sh NAME...  -- build (release) and run the listscroll spikes under Xvfb.
#   NAME: blitz-list egui-list wgpu-list
# Env: CARGO_TARGET_DIR (default /tmp/target-spikes), DISP (default :95), RUNS (default 1),
#      NO_BUILD=1 skip the build, SHOTS=DIR save a screenshot of the last frame per spike.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/tmp/target-spikes}
DISP=${DISP:-:95}; RUNS=${RUNS:-1}
Xvfb "$DISP" -screen 0 1600x1000x24 -nolisten tcp >/dev/null 2>&1 &
XVFB=$!; trap 'kill $XVFB 2>/dev/null' EXIT; sleep 1
export DISPLAY=$DISP
for name in "$@"; do
  [ "${NO_BUILD:-0}" = 1 ] || (cd "$name" && cargo build --release -q)
  bin="$CARGO_TARGET_DIR/release/$name"
  echo "== $name: binary $(stat -c %s "$bin") bytes (stripped release)"
  for i in $(seq "$RUNS"); do
    if [ -n "${SHOTS:-}" ] && [ "$i" = 1 ]; then
      log=$(mktemp)
      HOLD_MS=4000 SPIKE_T0_NS=$(date +%s%N) "$bin" >"$log" 2>&1 &
      pid=$!
      until grep -q peak_rss "$log" 2>/dev/null || ! kill -0 $pid 2>/dev/null; do sleep 0.2; done
      sleep 1; import -window root "$SHOTS/shot-$name.png" 2>/dev/null || true
      wait $pid || true; grep -E '^\[' "$log" || cat "$log"; rm -f "$log"
    else
      SPIKE_T0_NS=$(date +%s%N) "$bin" 2>&1 | grep -E '^\[' || true
    fi
  done
done
