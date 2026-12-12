#!/usr/bin/env bash
# Fail when a file is larger than a byte budget. Usage: scripts/size-gate.sh <file> <max-bytes>
set -euo pipefail
[ $# -eq 2 ] || { echo "usage: $0 <file> <max-bytes>" >&2; exit 2; }
s=$(stat -c %s "$1")
echo "$1: $s bytes (budget $2)"
if [ "$s" -gt "$2" ]; then echo "FAIL: $s > $2 (over by $((s - $2)) bytes)" >&2; exit 1; fi
