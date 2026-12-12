#!/usr/bin/env bash
# PTY probe for the Neil TUI: first frame, key latency, idle CPU/ctx/RSS, clean quit.
# Usage: scripts/tui-probe.sh <neil-binary> [tui_probe.py flags, e.g. --cols 80 --rows 24 --json]
# Env NEIL_DEMO_FLEET / NEIL_TUI_INJECT_VIEW_SLEEP_MS pass through to the binary.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
[ $# -ge 1 ] || { echo "usage: $0 <neil-binary> [flags]" >&2; exit 2; }
exec python3 "$here/tui_probe.py" "$@"
