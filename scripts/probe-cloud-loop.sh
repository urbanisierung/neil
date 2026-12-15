#!/usr/bin/env bash
# probe-cloud-loop.sh: check LOCALLY what the cloud to local loop can use.
#
# Run this on your own machine, where `claude` is logged in. Do not run it in a cloud session.
# It prints only structure: field names, value types, counts, status words, flag names.
# It never prints a token, an id (6 characters at most), a title, a prompt or an entry body.
# This script reads no token and no credential file. The CLI uses its own login.
#
# Read-only and NO model usage. It never sends a message to a session, never attaches, and
# never starts Remote Control. It does:
#   1. list_cloud_sessions, get_cloud_session_transcript (read control requests) on a helper
#      `claude -p`; the shape of the entries of one session, preferring one that waits for you.
#   2. `claude remote-control --help` and `claude --help`: which commands and flags exist.
#   3. `claude auth status --json`: login type (no ids).
# --profile-dir DIR   Use this CLAUDE_CONFIG_DIR (another account).
#
# Needs: bash, jq, claude. See docs/design/roadmap-next.md section 4 and docs/design/cloud-api.md.

set -u
set -o pipefail
umask 077

PROFILE_DIR=""
while [ $# -gt 0 ]; do
  case "$1" in
    --profile-dir) PROFILE_DIR="${2:-}"; shift ;;
    -h|--help) sed -n '2,16p' "$0"; exit 0 ;;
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

JQ_TYPES='. as $d | [path(..|scalars) as $p
  | ($p | map(if type == "number" then "[]" else (.[0:40]) end) | join(".")) + ":" + ($d | getpath($p) | type)]
  | unique'
JQ_HIST='def hist(f): [.[] | f // "(absent)" | tostring | .[0:40]] | group_by(.) | map({(.[0]): length}) | add // {};'

OK_TX=1; OK_RC=1; OK_ATTACH=1

# ---------------------------------------------------------------------------------------------
section "Login (no ids)"
say "claude version: $(claude --version 2>/dev/null | head -n 1 | tr -cd '[:alnum:]. ()-' | cut -c1-40)"
if claude auth status --json >"$WORK/auth.json" 2>/dev/null; then
  jq -c '{loggedIn, authMethod, apiProvider, subscriptionType: (.subscriptionType // null)}' \
    "$WORK/auth.json" 2>/dev/null | sed 's/^/auth status: /'
else
  say "auth status: command failed (old CLI, or not logged in)"
fi

# ---------------------------------------------------------------------------------------------
section "Transcript entry shape (read control requests)"
fifo="$WORK/in"; out="$WORK/out.jsonl"; run="$WORK/cwd"
mkdir -p "$run"; mkfifo "$fifo"
( cd "$run" && exec claude -p --input-format stream-json --output-format stream-json --verbose \
    <"$fifo" >"$out" 2>"$WORK/err.txt" ) &
CLI_PID=$!
exec 3>"$fifo"

ask() {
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

if ask probe-list '{"subtype":"list_cloud_sessions","user_initiated":true}'; then
  # Prefer a session that waits for the user; else the newest.
  sid="$(jq -r '(.response.response.sessions // []) as $s
      | ([$s[] | select(.worker_status == "requires_action" or .summary.needs_action == true
                        or .summary.status_category == "waiting" or .summary.status_category == "blocked")][0]
         // $s[0]).id // empty' "$WORK/probe-list.json")"
  waiting="$(jq -r '(.response.response.sessions // []) | [.[] | select(.worker_status == "requires_action"
      or .summary.needs_action == true or .summary.status_category == "waiting"
      or .summary.status_category == "blocked")] | length' "$WORK/probe-list.json")"
  say "sessions: $(jq -r '(.response.response.sessions // []) | length' "$WORK/probe-list.json"), waiting for the user: $waiting"
  case "$sid" in ''|*[!A-Za-z0-9_-]*) say "transcript: skipped (no usable session)" ;; *)
    say "chosen session: …${sid: -6} ($([ "$waiting" -gt 0 ] && echo "one that waits" || echo "newest, none waits"))"
    if ask probe-tx "$(jq -nc --arg s "$sid" '{subtype:"get_cloud_session_transcript",session_id:$s,limit:50}')"; then
      jq -c "$JQ_HIST"'.response.response as $b |
        { status: ($b.status // null), reason: ($b.reason // null), body_fields: ($b | keys),
          entries: (($b.entries // []) | length), has_next_cursor: ($b.next_cursor != null),
          entry_types: (($b.entries // []) | hist(.type)) }' "$WORK/probe-tx.json" | sed 's/^/transcript: /'
      jq -c "$JQ_HIST"'[(.response.response.entries // [])[] | .type as $t | (. | keys) | map("\($t):" + .)]
        | add // [] | unique' "$WORK/probe-tx.json" | sed 's/^/entry fields by type: /'
      # Content block types per entry type (text, tool_use, tool_result, …), not their bodies.
      jq -c "$JQ_HIST"'[(.response.response.entries // [])[] | .type as $t
        | ((.message.content // .content // []) | if type == "array" then .[] | "\($t):\(.type // "(absent)")"
           else "\($t):" + type end)] | hist(.)' "$WORK/probe-tx.json" | sed 's/^/content blocks by entry type: /'
      say "last entry:"
      jq -c "(.response.response.entries // []) | last // {} | $JQ_TYPES" "$WORK/probe-tx.json" | sed 's/^/  /'
      jq -c '(.response.response.entries // []) | last // {} | {type, stop_reason: (.message.stop_reason // null),
        last_block_types: [((.message.content // .content // []) | if type == "array" then .[].type else empty end)]}' \
        "$WORK/probe-tx.json" | sed 's/^/last entry words: /'
      [ "$(jq -r '.response.response.status // "none"' "$WORK/probe-tx.json")" = "ok" ] && OK_TX=0
    else
      say "transcript: no answer in 40 s"
    fi ;;
  esac
else
  say "list: no answer in 40 s (CLI too old, or not served on this connection)"
fi
exec 3>&-
kill "$CLI_PID" 2>/dev/null; wait "$CLI_PID" 2>/dev/null; CLI_PID=""

# ---------------------------------------------------------------------------------------------
section "claude remote-control (help text only; nothing is started)"
flags() { grep -oE '(^|[[:space:]])--[a-z][a-z0-9-]*' | tr -d ' \t' | sort -u | tr '\n' ' '; }
if timeout 15 claude remote-control --help </dev/null >"$WORK/rc.txt" 2>&1; then
  if grep -qiE 'unknown (command|option)|not (a )?(valid|recognized)|error:' "$WORK/rc.txt"; then
    say "remote-control: command NOT recognised by this CLI"
  else
    OK_RC=0
    say "remote-control: command exists, help lines: $(wc -l <"$WORK/rc.txt" | tr -d ' ')"
    say "remote-control flags: $(flags <"$WORK/rc.txt")"
  fi
else
  say "remote-control: help failed or timed out (exit $?); command probably absent"
fi
claude --help </dev/null >"$WORK/top.txt" 2>&1
say "top-level mentions remote-control: $(grep -ciE 'remote-control' "$WORK/top.txt")"

section "Attach availability (help text only; nothing is attached)"
say "top-level flags mention --cloud: $(grep -c -- '--cloud' "$WORK/top.txt")"
say "top-level flags mention --teleport: $(grep -c -- '--teleport' "$WORK/top.txt")"
say "top-level flags mention --remote: $(grep -c -- '--remote' "$WORK/top.txt")"
say "top-level flags mention --resume: $(grep -c -- '--resume' "$WORK/top.txt")"
if grep -q -- '--cloud' "$WORK/top.txt"; then OK_ATTACH=0; fi
say "(The flag existing does not prove your account may attach. That needs a real attach run, which this script never does.)"

section "Result"
say "transcript entries readable:   $([ $OK_TX -eq 0 ] && echo YES || echo no)"
say "claude remote-control exists:  $([ $OK_RC -eq 0 ] && echo YES || echo no)"
say "attach flag (--cloud) listed:  $([ $OK_ATTACH -eq 0 ] && echo YES || echo no)"
say "Paste this whole output into the Neil session. It holds no secret."
[ $OK_TX -eq 0 ] || [ $OK_RC -eq 0 ] || [ $OK_ATTACH -eq 0 ]
