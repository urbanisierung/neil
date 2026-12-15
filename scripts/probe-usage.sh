#!/usr/bin/env bash
# probe-usage.sh: check LOCALLY what the claude CLI says about plan usage and limits.
#
# Run this on your own machine, where `claude` is logged in. Do not run it in a cloud session.
# It prints only structure: field names, value types, counts, status words.
# It never prints a token, an id, a title, a prompt or a number from your account.
# This script reads no token and no credential file. The CLI uses its own login.
#
# Default run: NO model usage. It sends two control requests (get_usage, get_status) on the
#   stream-json channel of a helper `claude -p` and sends no user message.
# --with-turn: ALSO runs ONE tiny model turn ("say ok", no tools, no session saved) to catch a
#   `rate_limit_event` / `rate_limit_info` line and the status line JSON (`rate_limits`).
#   THIS COSTS A FEW TOKENS of your plan. The script asks "yes" before it starts.
#   --yes skips the question.
# --profile-dir DIR   Use this CLAUDE_CONFIG_DIR (another account).
#
# Needs: bash, jq, claude. See docs/design/roadmap-next.md sections 5 and 9 (W0).

set -u
set -o pipefail
umask 077

WITH_TURN=0
YES=0
PROFILE_DIR=""
while [ $# -gt 0 ]; do
  case "$1" in
    --with-turn) WITH_TURN=1 ;;
    --yes) YES=1 ;;
    --profile-dir) PROFILE_DIR="${2:-}"; shift ;;
    -h|--help) sed -n '2,18p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

if [ -n "${CLAUDE_CODE_REMOTE:-}" ] || [ -n "${CLAUDE_CODE_CONTAINER_ID:-}" ]; then
  echo "refused: this is a cloud session. Run the probe on your own machine." >&2
  exit 2
fi
command -v jq >/dev/null 2>&1 || { echo "jq is required" >&2; exit 2; }
command -v claude >/dev/null 2>&1 || { echo "claude is required on PATH" >&2; exit 2; }
[ -n "$PROFILE_DIR" ] && export CLAUDE_CONFIG_DIR="$PROFILE_DIR"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/neil-probe.XXXXXX")"
CLI_PID=""
cleanup() {
  [ -n "$CLI_PID" ] && kill "$CLI_PID" 2>/dev/null
  rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

say() { printf '%s\n' "$*"; }
section() { printf '\n== %s ==\n' "$*"; }

# jq: "path:type" for every scalar. Numbers in paths become []. Values are never printed.
JQ_TYPES='. as $d | [path(..|scalars) as $p
  | ($p | map(if type == "number" then "[]" else (.[0:40]) end) | join(".")) + ":" + ($d | getpath($p) | type)]
  | unique'

OK_USAGE=1; OK_STATUS=1; OK_EVENT=1; OK_STATUSLINE=1

# ---------------------------------------------------------------------------------------------
section "Control requests (no model usage)"
say "claude version: $(claude --version 2>/dev/null | head -n 1 | tr -cd '[:alnum:]. ()-' | cut -c1-40)"

fifo="$WORK/in"; out="$WORK/out.jsonl"; run="$WORK/cwd"
mkdir -p "$run"; mkfifo "$fifo"
( cd "$run" && exec claude -p --input-format stream-json --output-format stream-json --verbose \
    <"$fifo" >"$out" 2>"$WORK/err.txt" ) &
CLI_PID=$!
exec 3>"$fifo"

ask() { # ask <request_id> <request json>; waits up to 40 s
  local id="$1" req="$2" i=0
  printf '{"type":"control_request","request_id":"%s","request":%s}\n' "$id" "$req" >&3
  while [ $i -lt 80 ]; do
    if jq -e --arg id "$id" 'select(.type == "control_response" and .response.request_id == $id)' \
         "$out" >"$WORK/$id.json" 2>/dev/null && [ -s "$WORK/$id.json" ]; then
      return 0
    fi
    kill -0 "$CLI_PID" 2>/dev/null || break
    sleep 0.5; i=$((i + 1))
  done
  return 1
}

report() { # report <label> <id> <ok var name>
  local label="$1" id="$2"
  if ask "$id" "{\"subtype\":\"$label\"}"; then
    jq -c '.response as $r | {envelope: $r.subtype,
           error: (if $r.error then ($r.error | tostring | .[0:120]) else null end),
           body_type: ($r.response | type)}' "$WORK/$id.json" | sed "s/^/$label: /"
    jq -c "(.response.response // {}) | $JQ_TYPES" "$WORK/$id.json" | sed "s/^/$label field types: /"
    [ "$(jq -r '.response.subtype // "none"' "$WORK/$id.json")" = "success" ] && return 0
    return 1
  fi
  say "$label: no answer in 40 s (CLI too old, or not served on this connection)"
  return 1
}

report get_usage probe-usage && OK_USAGE=0
report get_status probe-status && OK_STATUS=0
say "cli stderr lines: $(wc -l <"$WORK/err.txt" | tr -d ' ')"
say "cli output line types: $(jq -sc '[.[].type] | unique' "$out" 2>/dev/null || echo unreadable)"

# ---------------------------------------------------------------------------------------------
section "Status line configuration (read-only)"
settings="${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json"
if [ -r "$settings" ]; then
  jq -c '{has_statusLine: (.statusLine != null), statusLine_type: (.statusLine.type // null)}' \
    "$settings" 2>/dev/null | sed 's/^/user settings: /' || say "user settings: unreadable"
else
  say "user settings: no settings.json"
fi

# ---------------------------------------------------------------------------------------------
if [ "$WITH_TURN" -eq 1 ]; then
  section "One tiny model turn (COSTS A FEW TOKENS)"
  if [ "$YES" -ne 1 ]; then
    printf 'This runs one short model turn on your plan. Type yes to continue: '
    read -r reply </dev/tty 2>/dev/null || reply=""
    [ "$reply" = "yes" ] || { say "skipped by you."; WITH_TURN=0; }
  fi
fi
if [ "$WITH_TURN" -eq 1 ]; then
  slfile="$WORK/statusline.json"
  settings_json="$(jq -nc --arg f "$slfile" \
    '{statusLine: {type: "command", command: ("cat > " + $f)}}')"
  ( cd "$run" && claude -p "Reply with the single word ok." --output-format stream-json --verbose \
      --max-turns 1 --allowedTools "" --no-session-persistence --settings "$settings_json" \
      </dev/null >"$WORK/turn.jsonl" 2>"$WORK/turn.err" ) || say "turn: the CLI exited with an error"
  say "turn: line types $(jq -sc '[.[].type] | unique' "$WORK/turn.jsonl" 2>/dev/null || echo unreadable)"

  section "rate_limit_event sample"
  if jq -ce 'select(.type == "rate_limit_event")' "$WORK/turn.jsonl" >"$WORK/rle.json" 2>/dev/null \
     && [ -s "$WORK/rle.json" ]; then
    say "rate_limit_event lines: $(wc -l <"$WORK/rle.json" | tr -d ' ')"
    head -n 1 "$WORK/rle.json" | jq -c "$JQ_TYPES" | sed 's/^/rate_limit_event field types: /'
    jq -c '(.rate_limit_info // .) | {status: (.status // null), rateLimitType: (.rateLimitType // null),
           has_resetsAt: (.resetsAt != null), resetsAt_type: (.resetsAt | type),
           has_utilization: ((.utilization // .usedPercentage // null) != null),
           keys: keys}' "$WORK/rle.json" | sed 's/^/rate_limit_info: /'
    OK_EVENT=0
  else
    say "no rate_limit_event in this turn (it may only appear when a limit is near or hit)."
  fi

  section "Status line JSON (rate_limits fallback)"
  sleep 1
  if [ -s "$slfile" ] && jq -e . "$slfile" >/dev/null 2>&1; then
    jq -c '{top_level_fields: keys, has_rate_limits: (.rate_limits != null)}' "$slfile" | sed 's/^/status line: /'
    jq -c '(.rate_limits // {}) | '"$JQ_TYPES" "$slfile" | sed 's/^/status line rate_limits field types: /'
    [ "$(jq -r '.rate_limits != null' "$slfile")" = "true" ] && OK_STATUSLINE=0
  else
    say "status line command did not run in print mode (no JSON captured)."
  fi
else
  say ""
  say "(rate_limit_event and status line JSON need a model turn: re-run with --with-turn.)"
fi

exec 3>&-
kill "$CLI_PID" 2>/dev/null; wait "$CLI_PID" 2>/dev/null; CLI_PID=""

section "Result"
say "get_usage answered:        $([ $OK_USAGE -eq 0 ] && echo YES || echo no)"
say "get_status answered:       $([ $OK_STATUS -eq 0 ] && echo YES || echo no)"
if [ "$WITH_TURN" -eq 1 ]; then
  say "rate_limit_event seen:     $([ $OK_EVENT -eq 0 ] && echo YES || echo no)"
  say "status line rate_limits:   $([ $OK_STATUSLINE -eq 0 ] && echo YES || echo no)"
else
  say "rate_limit_event seen:     not tried (add --with-turn)"
  say "status line rate_limits:   not tried (add --with-turn)"
fi
say "Paste this whole output into the Neil session. It holds no secret."
[ $OK_USAGE -eq 0 ] || [ $OK_STATUS -eq 0 ]
