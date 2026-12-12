#!/usr/bin/env bash
# probe-cloud-api.sh: check LOCALLY whether Neil can list and follow claude.ai cloud sessions.
#
# Run this on your own machine, where `claude` is logged in. Do not run it in a cloud session.
# It prints only structure: status codes, field names, counts and status words.
# It never prints a token, a title, a prompt, a repository name or an event body.
# It sends only read requests (GET, and one read-only control request to the local CLI).
#
# Modes:
#   (default)   Route A. Ask the local `claude` CLI over its stream-json control channel
#               (`list_cloud_sessions`). The CLI uses its own login. This script reads no token.
#   --http      Route B. Also call the HTTP API direct (GET only) with the token from the CLI
#               credential store. The token goes to curl on stdin, never on a command line.
#   --stream N  With --http: also read the event stream of the newest session for N seconds
#               (default 0 = off).
#   --profile-dir DIR   Use this CLAUDE_CONFIG_DIR (a second account or organization).
#
# Needs: bash, jq, and `claude` (Route A) or curl (Route B).
# See docs/design/cloud-api.md.

set -u
set -o pipefail
umask 077

HTTP=0
STREAM_SECS=0
PROFILE_DIR=""
API="https://api.anthropic.com"

while [ $# -gt 0 ]; do
  case "$1" in
    --http) HTTP=1 ;;
    --stream) STREAM_SECS="${2:-5}"; shift ;;
    --profile-dir) PROFILE_DIR="${2:-}"; shift ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

case "$STREAM_SECS" in ''|*[!0-9]*) echo "--stream needs a number of seconds" >&2; exit 2 ;; esac

if [ -n "${CLAUDE_CODE_REMOTE:-}" ] || [ -n "${CLAUDE_CODE_CONTAINER_ID:-}" ]; then
  echo "refused: this is a cloud session. Run the probe on your own machine." >&2
  exit 2
fi
command -v jq >/dev/null 2>&1 || { echo "jq is required" >&2; exit 2; }

if [ -n "$PROFILE_DIR" ]; then
  export CLAUDE_CONFIG_DIR="$PROFILE_DIR"
fi
CONFIG_DIR="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/neil-probe.XXXXXX")"
CLI_PID=""
cleanup() {
  [ -n "$CLI_PID" ] && kill "$CLI_PID" 2>/dev/null
  rm -rf "$WORK"
}
trap cleanup EXIT INT TERM

say() { printf '%s\n' "$*"; }
section() { printf '\n== %s ==\n' "$*"; }

# jq programs. They output structure only.
JQ_SHAPE='[paths(scalars) | map(if type == "number" then "[]" else . end) | join(".")] | unique'
JQ_HIST='def hist(f): [.[] | f // "(absent)" | tostring] | group_by(.) | map({(.[0]): length}) | add // {};'

# ---------------------------------------------------------------------------------------------
# Route A: the CLI control channel. No token is read by this script.
# ---------------------------------------------------------------------------------------------
route_a() {
  section "Route A: claude CLI control request (list_cloud_sessions)"
  if ! command -v claude >/dev/null 2>&1; then
    say "claude: not on PATH. Route A skipped."
    return 1
  fi
  say "claude version: $(claude --version 2>/dev/null | head -n 1 | tr -cd '[:alnum:]. ()-' | cut -c1-40)"

  # Login state from the official command. Only non-identifying fields are printed.
  if claude auth status --json >"$WORK/auth.json" 2>/dev/null; then
    jq -c '{loggedIn, authMethod, apiProvider, hasOrg: (.orgId != null),
            subscriptionType: (.subscriptionType // null)}' "$WORK/auth.json" 2>/dev/null \
      | sed 's/^/auth status: /'
  else
    say "auth status: command failed (old CLI, or not logged in)"
  fi

  local fifo="$WORK/in" out="$WORK/out.jsonl" run="$WORK/cwd"
  mkdir -p "$run"
  mkfifo "$fifo"
  # No user message is sent, so no model turn starts and no usage is spent.
  ( cd "$run" && exec claude -p --input-format stream-json --output-format stream-json --verbose \
      <"$fifo" >"$out" 2>"$WORK/err.txt" ) &
  CLI_PID=$!
  exec 3>"$fifo"

  ask() { # ask <request_id> <request json>; waits up to 40 s for the answer line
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

  local ok=1
  if ask probe-list '{"subtype":"list_cloud_sessions","user_initiated":true}'; then
    jq -c "$JQ_HIST"'
      .response as $r | ($r.response // {}) as $b |
      { envelope: $r.subtype,
        error: ($r.error // null | if . then (tostring | .[0:120]) else null end),
        status: ($b.status // null), reason: ($b.reason // null),
        sessions: (($b.sessions // []) | length),
        truncated: (if ($b | has("truncated")) then $b.truncated else null end), has_next_cursor: ($b.next_cursor != null),
        lifecycle_status: (($b.sessions // []) | hist(.lifecycle_status)),
        worker_status: (($b.sessions // []) | hist(.worker_status)),
        connection_status: (($b.sessions // []) | hist(.connection_status)),
        origin: (($b.sessions // []) | hist(.origin)),
        with_parent: ([($b.sessions // [])[] | select(.parent_session_id != null)] | length),
        with_trigger: ([($b.sessions // [])[] | select(.trigger_id != null)] | length),
        with_summary: ([($b.sessions // [])[] | select(.summary != null)] | length) }' \
      "$WORK/probe-list.json" | sed 's/^/list: /'
    jq -c '[(.response.response.sessions // [])[] | keys[]] | unique' "$WORK/probe-list.json" \
      | sed 's/^/list session fields: /'
    [ "$(jq -r '.response.response.status // "none"' "$WORK/probe-list.json")" = "ok" ] && ok=0

    local sid
    sid="$(jq -r '(.response.response.sessions // [])[0].id // empty' "$WORK/probe-list.json")"
    if [ -n "$sid" ]; then
      if ask probe-get "$(jq -nc --arg s "$sid" '{subtype:"get_cloud_session",session_id:$s}')"; then
        jq -c '.response.response as $b | {status: ($b.status // null), reason: ($b.reason // null),
                 has_title: ($b.title != null), has_branch: ($b.branch != null),
                 environment_kind: ($b.environment_kind // null), fields: ($b | keys)}' \
          "$WORK/probe-get.json" | sed 's/^/get: /'
      else
        say "get: no answer"
      fi
      if ask probe-tx "$(jq -nc --arg s "$sid" \
            '{subtype:"get_cloud_session_transcript",session_id:$s,limit:50}')"; then
        jq -c "$JQ_HIST"'.response.response as $b |
               { status: ($b.status // null), reason: ($b.reason // null),
                 entries: (($b.entries // []) | length), has_next_cursor: ($b.next_cursor != null),
                 entry_types: (($b.entries // []) | hist(.type)) }' \
          "$WORK/probe-tx.json" | sed 's/^/transcript: /'
      else
        say "transcript: no answer"
      fi
    else
      say "get/transcript: skipped (no session in the list)"
    fi
  else
    say "list: no answer in 40 s. The CLI may be too old, or the request is not served on this connection."
    say "cli stderr lines: $(wc -l <"$WORK/err.txt" | tr -d ' ')"
    say "cli output line types: $(jq -sc '[.[].type] | unique' "$out" 2>/dev/null || echo unreadable)"
  fi

  exec 3>&-
  kill "$CLI_PID" 2>/dev/null
  wait "$CLI_PID" 2>/dev/null
  CLI_PID=""
  return $ok
}

# ---------------------------------------------------------------------------------------------
# Route B: direct HTTP, GET only. The token is read here and is never printed.
# ---------------------------------------------------------------------------------------------
TOKEN=""
ORG=""

load_token() {
  local raw="" src=""
  if [ -r "$CONFIG_DIR/.credentials.json" ]; then
    raw="$(cat "$CONFIG_DIR/.credentials.json")"; src="credentials file"
  elif [ "$(uname -s)" = "Darwin" ] && command -v security >/dev/null 2>&1; then
    local svc="Claude Code-credentials"
    if [ -n "${CLAUDE_CONFIG_DIR:-}" ]; then
      svc="$svc-$(printf '%s' "$CLAUDE_CONFIG_DIR" | shasum -a 256 | cut -c1-8)"
    fi
    raw="$(security find-generic-password -a "${USER:-$(id -un)}" -s "$svc" -w 2>/dev/null)"
    src="macOS Keychain"
  fi
  if [ -z "$raw" ]; then
    say "credentials: not found (run \`claude\` and /login). Route B skipped."
    return 1
  fi
  TOKEN="$(printf '%s' "$raw" | jq -r '.claudeAiOauth.accessToken // empty' 2>/dev/null)"
  local exp scopes now
  exp="$(printf '%s' "$raw" | jq -r '.claudeAiOauth.expiresAt // 0' 2>/dev/null)"
  scopes="$(printf '%s' "$raw" | jq -c '.claudeAiOauth.scopes // []' 2>/dev/null)"
  raw=""
  now=$(( $(date +%s) * 1000 ))
  say "credentials: source=$src present=$([ -n "$TOKEN" ] && echo yes || echo no) scopes=$scopes"
  say "credentials: sessions scope=$(printf '%s' "$scopes" | jq 'index("user:sessions:claude_code") != null')"
  if [ -z "$TOKEN" ]; then return 1; fi
  if [ "${exp%.*}" -gt 0 ] 2>/dev/null && [ "${exp%.*}" -lt "$now" ]; then
    say "credentials: the access token is expired. Run \`claude\` once (it renews the token), then run the probe again."
    say "             The probe does not renew it: a renewal rotates the refresh token of the CLI."
    return 1
  fi
  # Organization id: env, else the CLI's own account record. Shown as a 4-character prefix only.
  ORG="${CLAUDE_CODE_ORGANIZATION_UUID:-}"
  if [ -z "$ORG" ]; then
    local cfg="$HOME/.claude.json"
    [ -n "${CLAUDE_CONFIG_DIR:-}" ] && cfg="$CLAUDE_CONFIG_DIR/.claude.json"
    [ -r "$cfg" ] && ORG="$(jq -r '.oauthAccount.organizationUuid // empty' "$cfg" 2>/dev/null)"
  fi
  case "$ORG" in *[!A-Za-z0-9_-]*) ORG="" ;; esac
  say "organization: $([ -n "$ORG" ] && printf '%s…' "$(printf '%s' "$ORG" | cut -c1-4)" || echo "not recorded")"
  return 0
}

# get <label> <path> <body file> [extra header]...  -> prints the status code; body goes to the file
get() {
  local label="$1" path="$2" body="$3" code h
  shift 3
  code="$(
    {
      printf 'header = "Authorization: Bearer %s"\n' "$TOKEN"
      printf 'header = "anthropic-version: 2023-06-01"\n'
      printf 'header = "Content-Type: application/json"\n'
      for h in "$@"; do printf 'header = "%s"\n' "$h"; done
    } | curl -sS -K - -X GET --max-time 20 -A "neil-probe/1" -o "$body" -w '%{http_code}' "$API$path" 2>/dev/null
  )"
  say "$label -> HTTP ${code:-000}$([ "${code:-000}" -ge 400 ] 2>/dev/null && printf ' error.type=%s' \
      "$(jq -r '.error.type // .type // "unknown"' "$body" 2>/dev/null | tr -cd '[:alnum:]_.-' | cut -c1-60)")"
  [ "${code:-000}" = "200" ]
}

route_b() {
  section "Route B: direct HTTP (GET only)"
  command -v curl >/dev/null 2>&1 || { say "curl: not on PATH. Route B skipped."; return 1; }
  load_token || return 1

  local list="$WORK/list.json" org_header=()
  [ -n "$ORG" ] && org_header=("x-organization-uuid: $ORG")

  if ! get "GET /v1/code/sessions?limit=20" "/v1/code/sessions?limit=20" "$list"; then
    if [ -n "$ORG" ]; then
      get "GET /v1/code/sessions?limit=20 (+org header)" "/v1/code/sessions?limit=20" "$list" "${org_header[@]}" \
        || get "GET /v1/sessions (older API, beta header)" "/v1/sessions" "$list" \
             "anthropic-beta: ccr-byoc-2025-07-29" "${org_header[@]}" || return 1
    else
      get "GET /v1/sessions (older API, beta header)" "/v1/sessions" "$list" \
        "anthropic-beta: ccr-byoc-2025-07-29" || return 1
    fi
  fi

  jq -c "$JQ_HIST"'
    (.data // []) as $d |
    { top_level_fields: keys, sessions: ($d | length),
      has_next_cursor: ((.next_cursor // .last_id // null) != null),
      has_resume_token: (.resume_token != null),
      status: ($d | hist(.status)), worker_status: ($d | hist(.worker_status)),
      connection_status: ($d | hist(.connection_status)),
      environment_kind: ($d | hist(.environment_kind)),
      with_parent: ([$d[] | select(.parent_session_id != null)] | length),
      with_git_source: ([$d[] | select((.config.sources // []) | any(.type == "git_repository"))] | length),
      with_branch_outcome: ([$d[] | select((.config.outcomes // []) | any(.git_info.branches != null))] | length) }' \
    "$list" | sed 's/^/list: /'
  jq -c "[(.data // [])[] | $JQ_SHAPE[]] | unique" "$list" | sed 's/^/list session field paths: /'

  local sid
  sid="$(jq -r '(.data // [])[0].id // empty' "$list")"
  case "$sid" in ''|*[!A-Za-z0-9_-]*) say "get/events: skipped (no usable session id)"; return 0 ;; esac

  if get "GET /v1/code/sessions/{id}" "/v1/code/sessions/$sid" "$WORK/one.json"; then
    jq -c "(.response_shape // .session // .) | $JQ_SHAPE" "$WORK/one.json" | sed 's/^/get field paths: /'
  fi
  if get "GET /v1/code/sessions/{id}/events?sort_order=asc" \
         "/v1/code/sessions/$sid/events?sort_order=asc" "$WORK/ev.json"; then
    jq -c "$JQ_HIST"'
      { top_level_fields: keys, events: ((.data // []) | length),
        has_next_cursor: (.next_cursor != null),
        has_sequence_num: (((.data // [])[0].sequence_num // null) != null),
        payload_types: ((.data // []) | hist(.payload.type)) }' "$WORK/ev.json" | sed 's/^/events: /'
  fi

  if [ "$STREAM_SECS" -gt 0 ]; then
    local sse="$WORK/sse.txt" code
    code="$(
      {
        printf 'header = "Authorization: Bearer %s"\n' "$TOKEN"
        printf 'header = "anthropic-version: 2023-06-01"\n'
        printf 'header = "Accept: text/event-stream"\n'
      } | curl -sS -N -K - -X GET --max-time "$STREAM_SECS" -A "neil-probe/1" -o "$sse" -w '%{http_code}' \
            "$API/v1/code/sessions/$sid/events/stream" 2>/dev/null
    )"
    say "GET /v1/code/sessions/{id}/events/stream (${STREAM_SECS}s) -> HTTP ${code:-000}"
    say "stream: frames=$(grep -c '^data:' "$sse" 2>/dev/null || echo 0) event names=$(grep '^event:' "$sse" 2>/dev/null \
        | tr -cd '[:alnum:]_:\n -' | sort | uniq -c | tr '\n' ';')"
  fi
  return 0
}

say "neil cloud API probe. Output is structure only; no token, title or content is printed."
say "config dir: $([ -n "${CLAUDE_CONFIG_DIR:-}" ] && echo "custom (CLAUDE_CONFIG_DIR)" || echo "default")"

A=1; B=1
route_a && A=0
if [ "$HTTP" -eq 1 ]; then
  route_b && B=0
fi
TOKEN=""

section "Result"
say "route A (CLI control request): $([ $A -eq 0 ] && echo WORKS || echo "no")"
if [ "$HTTP" -eq 1 ]; then
  say "route B (direct HTTP):          $([ $B -eq 0 ] && echo WORKS || echo "no")"
else
  say "route B (direct HTTP):          not tried (add --http)"
fi
say "Paste this whole output into the Neil issue or session. It holds no secret."
[ $A -eq 0 ] || [ $B -eq 0 ]
