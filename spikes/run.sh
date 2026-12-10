#!/usr/bin/env bash
# run.sh NAME...  -- build (release) and run spikes under Xvfb; prints each spike's report.
#   NAME: termgrid workload spikes in this directory (blitz-term wgpu-grid vello-rows egui-grid)
# Env: CARGO_TARGET_DIR (default /tmp/target-spikes), DISP (default :91), RUNS (default 1),
#      NO_BUILD=1 to skip the build, WGPU_BACKEND (vulkan|gl) passed through.
#      SCREEN (Xvfb screen, default 2048x1024x24; round 2 chrome runs need 2800x1100x24).
#      Round-2 knobs pass through: CHROME, HYBRID, WORKLOAD, DAMAGE, GATE, CACHE (see README).
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/tmp/target-spikes}
DISP=${DISP:-:91}; RUNS=${RUNS:-1}
Xvfb "$DISP" -screen 0 "${SCREEN:-2048x1024x24}" -nolisten tcp >/dev/null 2>&1 &
XVFB=$!; trap 'kill $XVFB 2>/dev/null' EXIT; sleep 1
export DISPLAY=$DISP
for name in "$@"; do
  [ "${NO_BUILD:-0}" = 1 ] || (cd "$name" && cargo build --release -q)
  bin="$CARGO_TARGET_DIR/release/$name"
  echo "== $name: binary $(stat -c %s "$bin") bytes (stripped release)"
  for _ in $(seq "$RUNS"); do
    SPIKE_T0_NS=$(date +%s%N) "$bin" 2>&1 | grep -E '^\[' || true
  done
done
