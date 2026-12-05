#!/usr/bin/env bash
# probe-cloud-return.sh: check LOCALLY which return route the cloud loop can use.
#
# Run this on your own machine, where `claude` is logged in. Do not run it in a cloud session.
#   R1  Remote Control: `claude remote-control` serves a folder to a cloud session.
#   R2  Attach: `claude --cloud <id>` in a PTY, then one guarded line (max 4 KiB).
# It prints and writes only PASS / FAIL / SKIP / UNKNOWN with a one-line reason per check.
# It never prints a token, an id, a title, a prompt, a body or a path of a credential file,
# and it never reads a credential file. The CLI uses its own login. All captured CLI output
# is stripped of control codes and token-like strings, and is only searched for status words;
# it is never printed.
# NO model usage. The R1 start uses an empty temporary directory and is killed after a few
# seconds. Nothing is sent to any session unless you pass --send-test.
#
# --session ID    A cloud session id you own. Enables the R2 attach check. Optional.
# --send-test     With --session only: attach and send ONE harmless fixed line to that session.
#                 The session may answer it, which uses a little model quota. Default: off.
# --out FILE      Results file (default ./probe-cloud-return-results.txt, mode 0600).
# --profile-dir D Use this CLAUDE_CONFIG_DIR (another account).
# --timeout N     Seconds to let each start/attach run before it is killed (default 12).
#
# Needs: bash, claude, timeout. Optional: jq, script or python3 (for the R2 PTY). See docs/VERIFY-CLOUD.md.

set -u
set -o pipefail
umask 077

SESSION=""; SEND=0; OUT="./probe-cloud-return-results.txt"; PROFILE_DIR=""; TMO=12
while [ $# -gt 0 ]; do
  case "$1" in
    --session) SESSION="${2:-}"; shift ;;
    --send-test) SEND=1 ;;
    --out) OUT="${2:-}"; shift ;;
    --profile-dir) PROFILE_DIR="${2:-}"; shift ;;
    --timeout) TMO="${2:-}"; shift ;;
    -h|--help) sed -n '2,24p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done

if [ -n "${CLAUDE_CODE_REMOTE:-}" ] || [ -n "${CLAUDE_CODE_CONTAINER_ID:-}" ] \
   || [ -n "${CLAUDE_CODE_REMOTE_SESSION_ID:-}" ]; then
  echo "refused: this is a cloud session. Run the probe on your own machine." >&2
  exit 2
fi
command -v claude >/dev/null 2>&1 || { echo "claude is required on PATH" >&2; exit 2; }
command -v timeout >/dev/null 2>&1 || { echo "timeout (coreutils) is required" >&2; exit 2; }
case "$TMO" in ''|*[!0-9]*) echo "--timeout needs a whole number" >&2; exit 2 ;; esac
[ "$TMO" -ge 3 ] && [ "$TMO" -le 120 ] || { echo "--timeout must be 3..120" >&2; exit 2; }
if [ -n "$SESSION" ]; then
  case "$SESSION" in *[!A-Za-z0-9_-]*) echo "--session: unexpected characters" >&2; exit 2 ;; esac
  [ "${#SESSION}" -le 128 ] || { echo "--session: too long" >&2; exit 2; }
fi
if [ "$SEND" -eq 1 ] && [ -z "$SESSION" ]; then
  echo "--send-test needs --session ID" >&2; exit 2
fi
[ -n "$PROFILE_DIR" ] && export CLAUDE_CONFIG_DIR="$PROFILE_DIR"

WORK="$(mktemp -d "${TMPDIR:-/tmp}/neil-probe.XXXXXX")" || exit 2
cleanup() { rm -rf "$WORK"; }
trap cleanup EXIT INT TERM

RESULTS=()
FAILS=0
# record STATUS NAME REASON: status words only; the reason is a fixed string written below.
record() {
  RESULTS+=("$1 $2: $3")
  printf '%-7s %s: %s\n' "$1" "$2" "$3"
  [ "$1" = "FAIL" ] && FAILS=$((FAILS + 1))
  return 0
}
section() { printf '\n== %s ==\n' "$*"; }

# Strip control codes, then anything token-like, URLs, absolute paths, long id-like words.
redact() {
  LC_ALL=C sed -E \
    -e 's/\x1b\[[0-9;?]*[ -\/]*[@-~]//g' \
    -e 's/\x1b\][^\x07]*(\x07|\x1b\\)//g' \
    -e 's/\r//g' \
    -e 's#[A-Za-z][A-Za-z0-9+.-]*://[^[:space:]]+#<url>#g' \
    -e 's/(sk|pk|ghp|gho|xox[a-z])-?[A-Za-z0-9_-]{8,}/<token>/g' \
    -e 's/eyJ[A-Za-z0-9_.-]{10,}/<token>/g' \
    -e 's/(cse|session|sess|env|org|acct)_[A-Za-z0-9]{4,}/<id>/g' \
    -e 's#(/[A-Za-z0-9._~-]+){2,}#<path>#g' \
    -e 's/[A-Za-z0-9_-]{21,}/<long>/g' \
    -e 's/[0-9a-fA-F]{8}-[0-9a-fA-F-]{27}/<uuid>/g'
}

# classify FILE: print one status word summarising refusal-type wording in the redacted output.
classify() {
  local f="$1"
  if grep -qiE 'not (yet )?(available|enabled|eligible|supported)|disabled|not allowed|unavailable|requires? (a )?(claude|pro|max|team|enterprise|subscription|plan)|upgrade' "$f"; then echo plan
  elif grep -qiE 'forbidden|403|policy|admin|organi[sz]ation' "$f"; then echo policy
  elif grep -qiE 'log ?in|logged in|not authenticated|unauthori[sz]ed|401|auth' "$f"; then echo login
  elif grep -qiE 'not found|no such|unknown (session|command|option)|invalid' "$f"; then echo notfound
  elif grep -qiE 'error|failed' "$f"; then echo error
  else echo none; fi
}

# ---------------------------------------------------------------------------------------------
section "Login (no ids)"
printf 'claude version: %s\n' "$(claude --version 2>/dev/null | head -n 1 | tr -cd '[:alnum:]. ()-' | cut -c1-40)"
if claude auth status --json >"$WORK/auth.json" 2>/dev/null; then
  if command -v jq >/dev/null 2>&1; then
    jq -c '{loggedIn, authMethod, subscriptionType: (.subscriptionType // null)}' "$WORK/auth.json" 2>/dev/null \
      | redact | sed 's/^/auth status: /'
  else
    printf 'auth status: ok (jq absent, fields not shown)\n'
  fi
else
  printf 'auth status: command failed (old CLI, or not logged in)\n'
fi

# ---------------------------------------------------------------------------------------------
section "R1 Remote Control"
FLAGS_WANTED="--name --permission-mode --spawn --capacity --session-id"
if timeout -k 2 15 claude remote-control --help </dev/null 2>&1 | redact >"$WORK/rc-help.txt" \
   && [ -s "$WORK/rc-help.txt" ] \
   && ! grep -qiE 'unknown (command|option)|not (a )?(valid|recognized)' "$WORK/rc-help.txt"; then
  missing=""
  for f in $FLAGS_WANTED; do grep -q -- "$f" "$WORK/rc-help.txt" || missing="$missing $f"; done
  record PASS "r1-command" "claude remote-control exists"
  if [ -z "$missing" ]; then record PASS "r1-flags" "all expected flags listed ($FLAGS_WANTED)"
  else record FAIL "r1-flags" "flags not listed:$missing"; fi
  R1_EXISTS=1
else
  record FAIL "r1-command" "claude remote-control help failed or not recognised"
  record SKIP "r1-flags" "no command"
  R1_EXISTS=0
fi

if [ "$R1_EXISTS" -eq 1 ]; then
  EMPTY="$(mktemp -d "$WORK/rc-empty.XXXXXX")"
  ( cd "$EMPTY" && timeout -k 3 "$TMO" claude remote-control </dev/null >"$WORK/rc-run.raw" 2>&1 )
  rc=$?
  redact <"$WORK/rc-run.raw" >"$WORK/rc-run.txt"
  word="$(classify "$WORK/rc-run.txt")"
  lines="$(wc -l <"$WORK/rc-run.txt" | tr -d ' ')"
  if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    if [ "$word" = "none" ]; then
      record PASS "r1-serve" "accepted: kept running until killed after ${TMO}s, no refusal wording"
    else
      record UNKNOWN "r1-serve" "kept running until killed, but output mentioned: $word"
    fi
  elif [ "$word" != "none" ]; then
    record FAIL "r1-serve" "exited $rc, refusal wording type: $word"
  elif [ "$rc" -eq 0 ]; then
    record UNKNOWN "r1-serve" "exited 0 early with $lines lines; no refusal wording (needs a human look)"
  else
    record FAIL "r1-serve" "exited $rc early, $lines lines, no known wording"
  fi
  # Nothing may be left running from the probe.
  pgrep -f "claude remote-control" >/dev/null 2>&1 \
    && record UNKNOWN "r1-cleanup" "a claude remote-control process exists (maybe yours, not necessarily ours)"
else
  record SKIP "r1-serve" "command absent"
fi

# ---------------------------------------------------------------------------------------------
section "R2 Attach and guarded line"
claude --help </dev/null 2>&1 | redact >"$WORK/top.txt"
if grep -q -- '--cloud' "$WORK/top.txt"; then
  record PASS "r2-flag" "claude --help lists --cloud"; R2_FLAG=1
else
  record FAIL "r2-flag" "claude --help does not list --cloud"; R2_FLAG=0
fi
record PASS "r2-line-limit" "design limit: one line, 4096 bytes, no CR/LF; Neil enforces it (not tested here)"

# A PTY for claude: util-linux `script`, else python3's pty module (macOS, minimal distros).
have_pty() { command -v script >/dev/null 2>&1 || command -v python3 >/dev/null 2>&1; }
pty_run() { # argv...: run it under a PTY, stdin copied in
  if command -v script >/dev/null 2>&1; then
    script -qec "$(printf '%q ' "$@")" /dev/null
  else
    python3 -I -c 'import os,pty,sys; s=pty.spawn(sys.argv[1:]); sys.exit(os.waitstatus_to_exitcode(s))' "$@"
  fi
}

# Run an interactive attach under a PTY. Input is fed from a subshell.
run_attach() { # $1 = out file, $2 = optional line to send
  local outf="$1" line="${2:-}"
  have_pty || return 90
  (
    sleep $((TMO / 2))
    [ -n "$line" ] && { printf '%s\r' "$line"; sleep 3; }
    sleep 1
  ) | timeout -k 3 "$TMO" bash -c "$(declare -f pty_run); pty_run claude --cloud \"\$1\"" _ "$SESSION" >"$outf" 2>&1
  return "${PIPESTATUS[1]}"
}

if [ "$R2_FLAG" -eq 0 ]; then
  record SKIP "r2-attach" "no --cloud flag"
elif [ -z "$SESSION" ]; then
  record SKIP "r2-attach" "no --session given (optional)"
elif ! have_pty; then
  record UNKNOWN "r2-attach" "no 'script' or python3 to give claude a PTY"
else
  run_attach "$WORK/at.raw"; rc=$?
  redact <"$WORK/at.raw" >"$WORK/at.txt"
  word="$(classify "$WORK/at.txt")"
  if [ "$rc" -eq 124 ] || [ "$rc" -eq 137 ]; then
    if [ "$word" = "none" ]; then record PASS "r2-attach" "accepted: ran until killed after ${TMO}s, no refusal wording"
    else record UNKNOWN "r2-attach" "ran until killed, but output mentioned: $word"; fi
  elif [ "$word" != "none" ]; then
    record FAIL "r2-attach" "exited $rc, refusal wording type: $word"
  else
    record UNKNOWN "r2-attach" "exited $rc early, no known wording (needs a human look)"
  fi
fi

if [ "$SEND" -eq 1 ]; then
  if [ "$R2_FLAG" -eq 0 ] || ! have_pty; then
    record SKIP "r2-send" "attach not possible here"
  else
    FIXED="neil probe: connectivity test, please ignore this line and do nothing."
    printf 'NOTE: --send-test given. Sending one fixed line to the session you named: "%s"\n' "$FIXED"
    run_attach "$WORK/sd.raw" "$FIXED"; rc=$?
    redact <"$WORK/sd.raw" >"$WORK/sd.txt"
    word="$(classify "$WORK/sd.txt")"
    if [ "$word" != "none" ]; then record FAIL "r2-send" "line fed; output mentioned: $word"
    else record UNKNOWN "r2-send" "line fed (exit $rc); delivery is not machine-checkable, look at the session"; fi
  fi
else
  record SKIP "r2-send" "off (use --session ID --send-test to enable)"
fi

# ---------------------------------------------------------------------------------------------
section "Results file"
{
  printf 'probe-cloud-return results, %s\n' "$(date -u +%Y-%m-%dT%H:%MZ)"
  printf 'claude: %s\n' "$(claude --version 2>/dev/null | head -n 1 | tr -cd '[:alnum:]. ()-' | cut -c1-40)"
  printf 'send-test: %s, session given: %s\n' "$([ $SEND -eq 1 ] && echo on || echo off)" "$([ -n "$SESSION" ] && echo yes || echo no)"
  printf '%s\n' "${RESULTS[@]}"
} >"$OUT" 2>/dev/null && chmod 600 "$OUT" 2>/dev/null
if [ -s "$OUT" ]; then echo "written: $OUT (mode 0600). It holds no secret; paste it back."
else echo "could not write $OUT; copy the lines above instead." >&2; fi
[ "$FAILS" -eq 0 ]
