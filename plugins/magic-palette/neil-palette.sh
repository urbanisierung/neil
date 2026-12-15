#!/bin/sh
# Neil plugin for the magic command palette (protocol v1). Finds `neil`, runs `neil palette
# serve`. Too old / missing neil: answers hello and turns every request into an error row.
NEED=0.2.0

for c in "${NEIL_BIN:-}" "$(command -v neil 2>/dev/null)" "$HOME/.cargo/bin/neil" \
  "$HOME/.local/bin/neil" /opt/homebrew/bin/neil /usr/local/bin/neil; do
  [ -n "$c" ] && [ -f "$c" ] && [ -x "$c" ] || continue
  NEIL_BIN="$c"
  export NEIL_BIN
  "$c" palette serve
  rc=$?
  # 2 = clap: unknown subcommand (neil too old); stdin was not read.
  [ "$rc" = 2 ] || exit "$rc"
  break
done

msg_id() { t=${1#*\"id\":}; printf '%s' "${t%%[,\}]*}"; }
while IFS= read -r line; do
  case "$line" in
  *'"type":"hello"'*) echo '{"type":"ready","v":1}' ;;
  *'"type":"shutdown"'*) exit 0 ;;
  *'"type":"event"'* | *'"type":"effect_result"'* | *'"type":"cancel"'* | *'"type":"editor"'*) ;;
  *'"id":'*)
    printf '{"type":"error","id":%s,"message":"neil not found or too old (need >= %s): install it or set NEIL_BIN"}\n' \
      "$(msg_id "$line")" "$NEED"
    ;;
  esac
done
