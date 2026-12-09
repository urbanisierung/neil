#!/usr/bin/env bash
# Side-by-side BEFORE | AFTER images with label bars, plus an index README.
#   BEFORE=<dir> AFTER=<dir> DEST=docs/design/ui-redesign/before-after scripts/before-after-compose.sh
# LBEFORE / LAFTER: the label bars (default: the round-3 base and HEAD); INTRO: the README line.
set -euo pipefail
cd "$(dirname "$0")/.."
: "${BEFORE:?}"; : "${AFTER:?}"; DEST=${DEST:-docs/design/ui-redesign/before-after}
mkdir -p "$DEST"
declare -A DESC=(
  [01-cloud-discovered]="A discovered cloud session (watch-only, cannot attach), 63-session fleet, brief data"
  [02-local-running]="A live local session with a running terminal (Paginate list endpoints)"
  [03-waiting-question]="A session waiting on a numbered question (Rotate auth tokens)"
  [04-waiting-permission]="A session waiting on a y/n permission prompt (Dark mode for settings)"
  [05-start]="The app right after launch, no key pressed, 63-session fleet"
  [05b-empty]="Empty state: no sessions"
  [06-table]="63-session fleet after one k: the NEEDS YOU head selected shows the waiting table (newer build); the base only moves the selection"
  [07-narrow]="Narrow 1024 px window, discovered cloud session"
  [08-light]="Light theme, discovered cloud session"
  [09-updates]="Updates drawer (Shift+U): before, a workflow result was only a start toast (base 3ead231); after, results and subscription events in one drawer (composed by hand, see docs/design/updates-panel.md)"
  [10-routines]="Cloud routines: before, scheduled-task runs were not in Neil (drawer at 4971f70); after, Updates drawer filter routines, one row per routine with last run, run count and freshness (demo data, composed by hand, see docs/design/cloud-routines.md)"
  [11-artifacts]="Artifacts (Shift+W): before, the session's claude.ai artifacts were nowhere in Neil (base 2e8b413); after, an Artifacts block after Pull request in the inspector (the drawer is docs/screenshots/271-272)"
)
TMPD=$(mktemp -d); trap 'rm -rf "$TMPD"' EXIT
label() { convert -size "${3}x34" xc:'#202428' -fill white -font DejaVu-Sans-Bold -pointsize 18 -gravity west -annotate +14+0 "$1" "$2"; }
for b in "$BEFORE"/*.png; do
  n=$(basename "$b" .png); a="$AFTER/$n.png"; [[ -f "$a" ]] || continue
  label "${LBEFORE:-BEFORE · 0ffa8c6}" "$TMPD/l1.png" "$(identify -format %w "$b")"
  label "${LAFTER:-AFTER · HEAD}" "$TMPD/l2.png" "$(identify -format %w "$a")"
  convert \( "$TMPD/l1.png" "$b" -append \) \( "$TMPD/l2.png" "$a" -append \) -background '#202428' -gravity north +append "$TMPD/c.png"
  pngquant --quality 60-85 --strip --force --output "$DEST/$n.png" "$TMPD/c.png" || cp "$TMPD/c.png" "$DEST/$n.png"
  if (( $(stat -c %s "$DEST/$n.png") > 400000 )); then
    convert "$TMPD/c.png" -resize 50% "$TMPD/h.png"
    pngquant --quality 60-85 --strip --force --output "$DEST/$n.png" "$TMPD/h.png" || cp "$TMPD/h.png" "$DEST/$n.png"
  fi
  echo "$n: $(stat -c %s "$DEST/$n.png") bytes"
done
{
  echo "# ${TITLE:-UI redesign: before and after}"; echo
  echo "${INTRO:-Left: base commit 0ffa8c6. Right: HEAD. Same demo data, from \`scripts/before-after.sh\` and \`scripts/before-after-compose.sh\`.}"; echo
  echo "| File | Scenario | Link |"; echo "|---|---|---|"
  for f in "$DEST"/*.png; do
    n=$(basename "$f" .png)
    echo "| \`$n.png\` | ${DESC[$n]:-$n} | [$n.png]($n.png) |"
  done
} >"$DEST/README.md"
