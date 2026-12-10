#!/usr/bin/env bash
# Build the GUI, drive it under Xvfb and save screenshots to docs/screenshots/.
# Fails (non-zero) when the app dies or paints a blank frame; reports per-shot pixel diffs.
#   CHECK=1 scripts/ui-shots.sh    # visual regression gate: nothing is overwritten; fails
#                                  # when a shot differs from the committed one by more than
#                                  # CHECK_BUDGET px (default 9000 ≈ 0.7 %) outside the masks
# Deps (Debian/Ubuntu): xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0
#   fonts: fonts-inter fonts-jetbrains-mono (else DejaVu is used and the shots differ)
#   scripts/ui-shots.sh            # all shots (every section below; run them in batches with ONLY=)
#   INSTALL_DEPS=1 scripts/ui-shots.sh   # apt-get the deps first
# The window is the Stage (docs/UX.md "## Stage"): each section reaches its state with the Stage
# keys (lenses Alt+letter, Ctrl+, settings, `,` the menu with names). Numbers are stable: shots
# of the removed classic layout (rail, inspector, footer, top-bar tabs) are gone, their numbers left free.
#   ONLY=main scripts/ui-shots.sh  # empty state (01); on the Triage head: note, why, terminate and archive confirms, browser check URL (18, 20, 21, 24, 59); the Notices lens (37)
#   ONLY=setup scripts/ui-shots.sh # only the onboarding shots (79, 81-88, 98-99, 110-112; pages opened from the Clear checklist)
#   ONLY=pick scripts/ui-shots.sh  # only the folder / repository picking shots (92-94)
#   ONLY=integrations scripts/ui-shots.sh  # the integrations hub from Settings, three cards, light (100-104)
#   ONLY=charts scripts/ui-shots.sh        # the chart strips of the Ledger, PR and Feed lenses (173-175)
#   ONLY=nav scripts/ui-shots.sh      # Settings by its chord, Ctrl+, (121)
#   ONLY=prs scripts/ui-shots.sh      # the pull-request lens, Alt+R (122-123)
#   ONLY=watch scripts/ui-shots.sh    # PR watch: watched rows (280), approve-all confirm (281), a PR with two reasons (282)
#   ONLY=docs scripts/ui-shots.sh     # the pages docs/ATTACHMENTS.md and docs/FEEDBACK.md: two staged attachments (210), the image strip (211), the large view (212; NEIL_DEMO_ATTACH, clipboard image via xclip), the feedback dialog with an AI draft (233) and after Ctrl+Enter (234); 210 is the attach toast (the Stage has no chips or strip, so 211 and 212 are not reachable)
#   ONLY=stage-layers scripts/ui-shots.sh # help, profile list, new session dialog (383-385), Sessions-lens group picker (401), terminal find (399), Settings value edit (400); ONLY=stage takes them too
#   ONLY=ent-a|ent-b|ent-c|ent-d scripts/ui-shots.sh # the enterprise tracks A-D (386-398); ONLY=ent runs all four
#   ONLY=feed scripts/ui-shots.sh     # the Feed lens, Alt+F (124-125)
#   ONLY=artifacts scripts/ui-shots.sh # the Artifacts lens (menu: artifacts), quick look (271-272)
#   ONLY=cloudguide scripts/ui-shots.sh # the "Try cloud discovery" guide: top, a failing step, the hook step (144-146)
#   ONLY=ledger scripts/ui-shots.sh   # the Ledger lens, Alt+L (126-129)
#   ONLY=diary scripts/ui-shots.sh    # the Diary lens, Alt+D, and its topics (130, 134)
#   ONLY=settings scripts/ui-shots.sh # the Settings lens and its entries (136-137)
#   ONLY=stage-sizes scripts/ui-shots.sh # stage 360-370 (phase 16.8): 1024, 760, 1600, 760x600, zoom 200 %, light, 2,000 fleet, first-run card; ONLY=stage takes them too
#   ONLY=stage-edge scripts/ui-shots.sh  # stage edge states (spec §17): 304-306, 309, 310, 371-374, 376-378 (NEIL_DEMO_QUEUE, _FLIP, _ALL_DOWN, _TOLD, _MISSED, _ALLOW); ONLY=stage takes them too
#   ONLY=stage scripts/ui-shots.sh    # the stage layout: the skeleton (300); phase 7 hosted Triage: ask, selected, stray-key lock, handled, stuck (302, 303, 307, 308, 346); phase 8 watched ask (330, 331; NEIL_DEMO_WATCHED=1), hand-off, cloud not checked, opened still waits, no link (332-335), a failed session (380), the watch pane (337); phase 10b Sessions lens: 313, 316, 317, 315, 348 (filter), 349 (title open), 314, 336, 347 (1024) (314 and 347 restart the display at 1920x1080 and 1024x768); phase 11 Queue lens: 318, 319 (Handled), 350 (filter here), 351 (PR lens); phase 12: 312 (the menu with its band); phase 13 panes: 320 (split), 324 (three panes at 1920x1080), visits 321-323, 325 (stacked at 1600); phase 14 other kinds: 326-329, 340-342 (PR, approve confirm, refused, run, config, two Neil items, run-locally confirm; ONLY=stage-other takes only these); phase 15.5 setup and safe mode on the stage: 352, 353; phase 15 lenses and triage: 343 (Workflows lens), 344 (cancel window; NEIL_DEMO_SEND_DELAY=30), 345 (Triage at 1920x1080). phase 17 edge states (ONLY=stage-edge takes only these): 304 (all clear), 305 (answered elsewhere), 306 (not sent), 309 (filtered), 310 (stale), 371 (long question), 372 (only item skipped), 374, 376-378 (unknown screen, storage and untested items, Allow rules lens, away digest), 373 (an ended session: Ended ok…, next steps; NEIL_DEMO_QUEUE=ended)
set -euo pipefail
cd "$(dirname "$0")/.."
OUT=docs/screenshots
DISP=${DISP:-:99}
W=${W:-1440}; H=${H:-900}

if [[ "${INSTALL_DEPS:-0}" == 1 ]]; then
  apt-get update -qq && apt-get install -y xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0 fonts-inter fonts-jetbrains-mono
fi
# BIN=path/to/neil skips the build (CI: build once, then run the gate with that binary).
if [[ -z "${BIN:-}" ]]; then
  cargo build -p neil-desktop --features gui
  BIN=target/debug/neil
fi
mkdir -p "$OUT"
TMP=$(mktemp -d)
APP=""; XVFB=""
# Never changes the exit status (under `set -e` a failed kill of an already-gone process did).
cleanup() { [[ -n "$APP" ]] && kill "$APP" 2>/dev/null || true; [[ -n "$XVFB" ]] && kill "$XVFB" 2>/dev/null || true; rm -rf "$TMP" || true; }
trap cleanup EXIT

start_x() { # width height
  [[ -n "$XVFB" ]] && { kill "$XVFB" 2>/dev/null; wait "$XVFB" 2>/dev/null || true; }
  Xvfb "$DISP" -screen 0 "${1}x${2}x24" -nolisten tcp >/dev/null 2>&1 &
  XVFB=$!
  sleep 1
}
launch() { # args...
  # Stay attached: the script watches the process and kills it between shots.
  # WSIZE=WxH: the first window size (`fit` alone cannot always resize without a WM).
  NEIL_WINDOW_SIZE=${WSIZE:-} NEIL_FOREGROUND=1 DISPLAY=$DISP "$BIN" "$@" >"$TMP/app.log" 2>&1 &
  APP=$!
  for _ in $(seq 50); do
    WIN=$(DISPLAY=$DISP xdotool search --onlyvisible --name . 2>/dev/null | head -1 || true)
    [[ -n "$WIN" ]] && break
    sleep 0.2
  done
  [[ -n "${WIN:-}" ]] || { echo "no window; log:"; cat "$TMP/app.log"; exit 1; }
  # No window manager under Xvfb: place, size and focus the window by hand.
  DISPLAY=$DISP xdotool windowmove "$WIN" 0 0 2>/dev/null || true
  DISPLAY=$DISP xdotool windowfocus "$WIN"
  sleep 1.5
}
stop() { kill "$APP" 2>/dev/null || true; wait "$APP" 2>/dev/null || true; APP=""; }
# A crashed app leaves a black frame that still "succeeds": every step checks that the process
# and its window are alive, and the run fails with the app log if not.
alive() {
  if ! kill -0 "$APP" 2>/dev/null || ! DISPLAY=$DISP xdotool getwindowname "$WIN" >/dev/null 2>&1; then
    echo "FAIL: the app died before '$1'; log:" >&2; cat "$TMP/app.log" >&2; exit 1
  fi
}
key() { alive "key $*"; DISPLAY=$DISP xdotool key --delay 80 "$@"; sleep 0.6; }
typ() { alive "type $*"; DISPLAY=$DISP xdotool type --delay 40 "$1"; sleep 1.2; }   # debug builds repaint a modal in ~1 s
click() { alive "click $*"; DISPLAY=$DISP xdotool mousemove "$1" "$2" click 1; sleep 0.6; }
CHANGED=0; FAILED=()
CHECK=${CHECK:-0}; CHECK_BUDGET=${CHECK_BUDGET:-9000}
COMMITTED=$OUT
if [[ "$CHECK" == 1 ]]; then OUT="$TMP/new"; mkdir -p "$OUT"; fi
# Regions that change with the clock, not with the code: masked before comparing.
# Every shot: the session header's age (top right of the center pane) and the timeline's
# "ago" column. Per shot (MASKS): extra rectangles "x0,y0,x1,y1 ..." in window px, negative
# values count from the right / bottom edge. Per shot (BUDGETS): its own px budget.
declare -A MASKS=() BUDGETS=()
# Feed: the "HH:MM" of every event and its "Nh ago" move with the wall clock (events are seeded
# relative to now): a looser budget for these two shots.
# 79: renders 20 k px differently in a full run than alone (the repair page's focus ring after a
# file rewrite).
BUDGETS[79-setup-repair-next]=30000
BUDGETS[271-artifacts-open]=30000; BUDGETS[272-artifacts-quicklook]=30000
BUDGETS[124-feed]=30000; BUDGETS[125-feed-read]=30000
MASKS[398-ent-clone-confirm]="0,-90,-60,-30"   # the demo's random work folder in the confirm text
MASKS[37-notices]="200,90,1180,400"       # the rows' and the detail's "Ns ago"
mask() { # in out shot
  local w h; read -r w h < <(identify -format '%w %h\n' "$1")
  local args=(-draw "rectangle $((w-420)),44 $((w-322)),78" -draw "rectangle $((w-60)),90 $w $((h-30))")
  local r x0 y0 x1 y1
  for r in ${MASKS[$3]:-}; do
    IFS=, read -r x0 y0 x1 y1 <<<"$r"
    (( x0 < 0 )) && x0=$((w + x0)); (( x1 <= 0 )) && x1=$((w + x1))
    (( y0 < 0 )) && y0=$((h + y0)); (( y1 <= 0 )) && y1=$((h + y1))
    args+=(-draw "rectangle $x0,$y0 $x1,$y1")
  done
  convert "$1" -fill black "${args[@]}" "$2"
}
shot() {
  alive "shot $1"
  local old="$TMP/old-$1.png"
  [[ -f "$COMMITTED/$1.png" ]] && cp "$COMMITTED/$1.png" "$old"
  DISPLAY=$DISP import -window root "$OUT/$1.png"
  # A panic in the app paints an error text on white (the process lives on): fail with the log.
  ! grep -q "panicked at" "$TMP/app.log" || { echo "FAIL: the app panicked before '$1'; log:" >&2; cat "$TMP/app.log" >&2; exit 1; }
  # An all-black frame means nothing was painted.
  local peak; peak=$(convert "$OUT/$1.png" -colorspace Gray -format '%[fx:maxima*1000]' info: | cut -d. -f1)
  (( peak > 300 )) || { echo "FAIL: $1 is blank (brightest pixel $peak/1000)" >&2; cat "$TMP/app.log" >&2; exit 1; }
  # Per-shot pixel diff against the committed PNG (report only; ages and carets move).
  local diff="new"
  if [[ -f "$old" ]]; then
    mask "$old" "$TMP/a.png" "$1"; mask "$OUT/$1.png" "$TMP/b.png" "$1"
    diff=$(compare -metric AE -fuzz 4% "$TMP/a.png" "$TMP/b.png" null: 2>&1 | awk '{print int($1)}' || true)
    [[ "$diff" == "0" ]] || CHANGED=$((CHANGED + 1))
    if [[ "$CHECK" == 1 ]] && (( ${diff:-0} > ${BUDGETS[$1]:-$CHECK_BUDGET} )); then
      FAILED+=("$1:$diff"); [[ -n "${KEEP:-}" ]] && { mkdir -p "$KEEP"; cp "$OUT/$1.png" "$KEEP/"; }
    fi
  else
    CHANGED=$((CHANGED + 1))
  fi
  echo "saved $OUT/$1.png  (changed px: $diff)"
}
fit() { DISPLAY=$DISP xdotool windowsize "$WIN" "$1" "$2"; sleep 1; }
park() { DISPLAY=$DISP xdotool mousemove 700 640; sleep 0.4; }   # move the pointer off hover targets
# A step of the setup checklist on the Clear card (1440x900: 33 px apart, step 1 at x 400, y 175): opens its page.
setup_step() { click 400 $((142 + 33 * $1)); sleep 1.5; park; }

ONLY=${ONLY:-}
start_x "$W" "$H"
if [[ -z "$ONLY" || "$ONLY" == main ]]; then
# 1. Empty state: real app, example config, fresh data dir. NEIL_NO_SETUP: no setup badge
#    (it would depend on this machine's detection).
sed "s|^data_dir = .*|data_dir = \"$TMP/data\"|" examples/neil.toml >"$TMP/neil.toml"
NEIL_NO_SETUP=1 launch --config "$TMP/neil.toml"; fit "$W" "$H"; sleep 1.5
park
shot 01-empty
stop

# 2. Demo fleet (`neil demo`: in-memory sessions on the fake backend, real orchestrator).
#    The Stage opens on Triage: the oldest ask ("Dark mode for settings", a hosted yes / no).
#    The keys of that session pane: `e` note, `w` why, `b` browser check, `a` archive,
#    `Shift+X` terminate (both confirm first; Esc cancels).
launch demo; fit "$W" "$H"; sleep 2.0
park; sleep 1.0                  # past the focus hold (0.8 s)
key e; typ "waiting for the infra fix"
shot 18-note-input               # the note field over the pane; Enter saves, Esc drops it
key Escape; sleep 0.6
key w; sleep 1.0
shot 20-why                      # why it is here: rank, queue position, the rule
key Escape; sleep 0.6
key shift+x; sleep 0.8
shot 21-confirm-terminate        # the confirm under the pane: Ctrl+Enter accept, any other key cancels
key Escape; sleep 0.6
key a; sleep 0.8
shot 24-confirm-archive
key Escape; sleep 0.6
key b; typ "https://pr-212.preview.acme.dev/settings"   # `b`: the URL field; nothing runs before Ctrl+Enter
shot 59-narro-prompt
key Escape; sleep 0.6
key comma; sleep 1.0; typ "notices"; key Down; key Return; sleep 1.5   # the Notices lens, by name in the menu
shot 37-notices                  # what Neil notified you about: why, channel, when
stop
fi
if [[ -z "$ONLY" || "$ONLY" == setup ]]; then
# --- onboarding (`NEIL_DEMO_SETUP`: fixture detection, writes only into the demo dir) -------
# The Stage opens no setup page by itself: the Clear stage lists the setup checklist and a click
# on a step opens its page (setup_step). Safe mode: `f` opens the repair page.
NEIL_DEMO_SETUP=partial launch demo; fit "$W" "$H"; sleep 1.5
shot 98-setup-partial            # a valid file, nothing required open: the setup checklist on the Clear stage
setup_step 1
shot 82-setup-profiles           # Profiles: where sessions run, the agent, the profiles
key Return; sleep 1.2            # on to Agents
shot 86-setup-agents
key Return; sleep 1.2            # Work folders: the folders of the profile, detected ones to add
shot 110-setup-workdirs
key Return; sleep 1.5            # Repositories: detected ones, GitHub ones
shot 83-setup-repos
key Return; sleep 1.5            # saved (into the demo dir); Integrations: gh / Narro state, the hub is one key away
shot 111-setup-integrations
key Return; sleep 0.8            # Notifications
shot 84-setup-notify
key Return; sleep 0.8            # Keys: bindings that shadow a built-in key
shot 112-setup-keys
key Return; sleep 6.0            # the summary (after the "Saved" toast is gone: it covered the Done button)
shot 85-setup-summary
stop
NEIL_DEMO_SETUP=missing launch demo; fit "$W" "$H"; sleep 1.5
setup_step 2                     # Agents: Claude missing
shot 81-setup-claude-missing
stop
NEIL_DEMO_SETUP=empty launch demo; fit "$W" "$H"; sleep 1.5
park
shot 87-setup-empty              # plan seen before: no sessions yet, the Clear stage
stop
NEIL_DEMO_SETUP=safe launch demo; fit "$W" "$H"; sleep 1.5
shot 88-safe-mode                # two broken layers: every problem, quick fix where certain
stop
NEIL_DEMO_SETUP=broken launch demo; fit "$W" "$H"; sleep 1.5
key f; sleep 1.5                 # an invalid file: `f` opens setup on the repair page
shot 99-setup-repair
key Return; sleep 1.5            # fix the first problem; the next one is listed
shot 79-setup-repair-next
stop
fi
if [[ -z "$ONLY" || "$ONLY" == pick ]]; then
# --- picking folders and repositories (onboarding §12; fixed demo answers) ---------------
NEIL_DEMO_SETUP=partial launch demo; fit "$W" "$H"; sleep 1.5
setup_step 3                     # Work folders
key b; sleep 1.0                 # browse: the demo's picker answers ~/clients/acme
shot 92-setup-workdirs-browse
key a; typ "~/s"                 # type a path: folder completions under the box
key Down; sleep 0.4
shot 93-setup-workdirs-complete
key Escape; key Return; sleep 1.5   # saved; repositories: local rows, then GitHub ones
shot 94-setup-repos-github
stop
fi
if [[ -z "$ONLY" || "$ONLY" == integrations ]]; then
# --- integrations hub (`NEIL_DEMO_INTEGRATIONS`: fixed reports, fake tests and writes) ------
# Settings (Ctrl+,) -> Integrations (the 8th row) -> Enter opens the hub. `=<id>` opens the hub on that card.
open_hub() { key ctrl+comma; sleep 1.5; for _ in 1 2 3 4 5 6 7; do key j; done; key Return; sleep 1.5; }
NEIL_DEMO_INTEGRATIONS=mixed launch demo; fit "$W" "$H"; sleep 2.0
park
open_hub
shot 100-integrations-hub        # worst first, header counts
stop
NEIL_DEMO_INTEGRATIONS=github launch demo; fit "$W" "$H"; sleep 2.0
park
key t; sleep 1.5                 # connected: what was found and where, then the live test
shot 101-integration-connected
stop
NEIL_DEMO_INTEGRATIONS=anu launch demo; fit "$W" "$H"; sleep 2.0
park                             # focus on the missing token
typ "two words"                  # masked; a value with spaces is refused while typing, with the reason
shot 102-integration-token
stop
NEIL_DEMO_INTEGRATIONS=narro launch demo; fit "$W" "$H"; sleep 2.0
park
key t; sleep 1.5                 # error: the problem, why, the fix command; the failed test
shot 103-integration-error
stop
NEIL_DEMO_INTEGRATIONS=mixed launch demo; fit "$W" "$H"; sleep 2.0
park
key ctrl+t; sleep 1.0            # light theme first: the hub keeps the keys while it is open
open_hub
shot 104-integrations-light
stop
fi
if [[ -z "$ONLY" || "$ONLY" == nav ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key ctrl+comma; sleep 1.5        # Settings is a lens: Ctrl+, from anywhere, Esc goes back
shot 121-settings-by-chord
stop
fi
if [[ -z "$ONLY" || "$ONLY" == prs ]]; then
# The pull-request lens (Alt+R) shows the PRs view: groups, charts, the detail of the selected row.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+r; sleep 1.5
shot 122-prs                     # needs me / waiting / mine, not from Neil / review requested / watched
key j; sleep 1.0
shot 123-prs-detail
stop
fi
if [[ -z "$ONLY" || "$ONLY" == watch ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+r; sleep 1.5
shot 280-prs-watched             # watched label: others' and mine, ready or why not (demo data)
key ctrl+shift+a; sleep 1.0
shot 281-prs-approve-all-confirm # approve all: the PR it approves, Ctrl+Enter does it, Esc keeps
key Escape; sleep 0.6
key j j j j; sleep 1.0
shot 282-prs-watched-reasons     # B39: a watched PR with two reasons (Details rows share a label)
stop
fi
if [[ -z "$ONLY" || "$ONLY" == docs ]]; then
# --- docs/ATTACHMENTS.md and docs/FEEDBACK.md (demo data only) ---------------------------------
# Attach: "Add token expiry tests" is local (NEIL_DEMO_ATTACH names an image in its output; a
# relative name resolves in the demo dir, which is made by the app, so the image is written
# into it once the app is up; TMPDIR makes the dir findable). The native file picker cannot be
# driven, so the clipboard image (xclip, X11) is the way in. Needs xclip.
if command -v xclip >/dev/null; then
mkdir -p "$TMP/t"
TMPDIR="$TMP/t" NEIL_DEMO_ATTACH=coverage.png launch demo; fit "$W" "$H"
DD=$(ls -d "$TMP"/t/neil-demo-* | head -1)
convert -size 640x360 gradient:'#1e3a5f-#7fb3d5' -fill white -font DejaVu-Sans -pointsize 28 \
  -gravity center -annotate 0 'coverage by module' "$DD/coverage.png"
DISPLAY=$DISP xclip -selection clipboard -t image/png -i "$DD/coverage.png"
sleep 1.5; park
key alt+s; sleep 1.0
key slash; typ "token expiry"
key Down; sleep 0.6
key Return; sleep 2.0
key comma; sleep 1.0; typ "attach the clip"; key Down; key Return; sleep 1.2
shot 210-attach-toast            # the clipboard image staged for the next message (the Stage shows a toast, no chips)
stop
else
echo "docs: xclip missing, attach shot skipped"
fi
# Feedback: nothing is sent (the demo's `open` hook accepts only github.com and opens no browser;
# `draft` is a fixed text, no model).
launch demo; fit "$W" "$H"; sleep 2.0
park
key comma; sleep 1.0; typ "send feedback"; key Down; key Return; sleep 1.5
typ "the palette loses focus"
key ctrl+g; sleep 2.5
shot 233-feedback-ai-draft       # the feedback overlay: kind, note, the AI draft in the preview
key ctrl+Return; sleep 1.0       # "open on GitHub": the demo hook only says yes, no browser, nothing sent
shot 234-feedback-opened         # (the agent-draft row of `neil feedback draft` is not in the Stage queue)
stop
fi
# B38: the Stage layers help (`?`), profile (`Shift+P`) and new session (`Ctrl+K`), demo data.
if [[ -z "$ONLY" || "$ONLY" == stage || "$ONLY" == stage-layers ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key question; sleep 1.0
shot 383-stage-help              # the Stage keymap: here, GO, PANES, NEIL and the notes
key Escape; sleep 0.6
key shift+p; sleep 0.8; key Down; sleep 0.6
shot 384-stage-profile           # profile list, first row chosen
key Escape; sleep 0.6
key ctrl+k; sleep 1.0; typ "acme"
shot 385-stage-new-session       # new session dialog: guide, repositories narrowed by the draft
key Escape; sleep 0.6
stop
# R5: the group picker, the terminal find and a Settings value edit.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.2             # Sessions lens
key j; key j; sleep 0.6          # a session of the lens
key shift+g; sleep 1.2
shot 401-stage-group-picker      # "Move 1 session to": the groups, new group…
key Escape; sleep 0.6
key Return; sleep 1.5            # open the session on the stage (hosted terminal)
key slash; typ "test"
shot 399-stage-terminal-find     # find in the pane: the word typed, match n/m, Enter older
key Escape; sleep 0.5
stop
launch demo; fit "$W" "$H"; sleep 2.0
park
key ctrl+comma; sleep 1.5        # Settings: Environments, its group, Enter on a text value
key j; key j; key Return; sleep 0.8
key j; key j; key Return; sleep 0.8
key Return; sleep 1.0            # the value field (cloud_env_id); Enter saves, Esc cancels
shot 400-stage-settings-edit
key Escape; sleep 0.5
stop
fi
# ent-a begin (docs/design/enterprise/PLAN.md, track A; only that track edits here)
if [[ -z "$ONLY" || "$ONLY" == ent || "$ONLY" == ent-a ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key F1; sleep 1.0
shot 386-ent-help-do             # F1 on the Clear stage: How do I, tasks with their live keys
key Escape; sleep 0.6
key alt+s; sleep 1.0
key slash; typ "paginate"
key Down; sleep 0.6
key Return; sleep 1.5
key alt+Return; sleep 1.2        # the session's terminal has the keyboard
key F1; sleep 1.0
shot 387-ent-help-do-terminal    # F1 from a terminal pane: Neil's, the program under it gets no key
key Escape; sleep 0.6
stop
fi
# ent-a end
# ent-b begin (docs/design/enterprise/PLAN.md, track B; only that track edits here)
if [[ -z "$ONLY" || "$ONLY" == ent || "$ONLY" == ent-b ]]; then
for cloud in ok policy old; do
NEIL_DEMO_CLOUD=$cloud launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.2
case $cloud in
ok) shot 388-ent-sessions-local ;;  # one list column + peek; the outside session that waits is in Needs you
policy) shot 389-ent-sessions-refused ;; # refused list: the strip says it once (as of), o open claude.ai
old) shot 390-ent-sessions-old-cli ;;   # CLI without the list: update claude
esac
stop
done
fi
# ent-b end
# ent-c begin (docs/design/enterprise/PLAN.md, track C; only that track edits here)
if [[ -z "$ONLY" || "$ONLY" == ent || "$ONLY" == ent-c ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.5
shot 391-ent-local-linked        # Sessions lens: Bump dependencies (manual link: "linked to Billing export retries")
key Escape; sleep 0.6
key comma; sleep 0.6; typ "Billing export"; key Down Return; sleep 1.0
key comma; sleep 0.6; typ "work on it here"; key Down Return; sleep 1.0
shot 392-ent-teleport-confirm    # the confirm names the worktree path; nothing is stashed or reset
key Escape; sleep 0.6
key alt+s; sleep 0.8
key slash; typ "rotate"; key Down; sleep 1.0
shot 396-ent-alongside           # Sessions lens: the cloud row says "two local sessions", the locals nested under it (demo data)
key Escape; sleep 0.6
stop
# 398: a cloud session found on claude.ai whose repository has no checkout here (NEIL_DEMO_CLONE=1):
# the alongside key opens the clone confirm; it names `git clone <url> <work folder>/<name>` and
# nothing runs until Ctrl+Enter. The target is the demo's temp work folder (masked in CHECK mode).
NEIL_DEMO_CLONE=1 launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.5
key slash; typ "gateway"; key Down Down; sleep 1.0   # the filter also hits a needs-you row: the second row is the cloud session
key comma; sleep 0.6; typ "alongside"; key Down Return; sleep 1.0
shot 398-ent-clone-confirm       # the clone confirm: URL and target named, plus the Settings → Repositories way
key Escape; sleep 0.6
stop
# 397: setup, "Add a profile": the Claude login folder box (default ~/.claude-<name>)
NEIL_DEMO_SETUP=partial launch demo; fit "$W" "$H"; sleep 1.5
click 360 191; sleep 1.5; park   # step 1 of the checklist card (Profiles)
key a; sleep 0.5; typ "home"; key Return; sleep 1.0   # the folder box opens with ~/.claude-home
key Return; sleep 1.0
shot 397-setup-profile-login     # the profile's folder, the line to sign in, and what Enter saves
stop
fi
# ent-c end
# ent-d begin (docs/design/enterprise/PLAN.md, track D; only that track edits here)
if [[ -z "$ONLY" || "$ONLY" == ent || "$ONLY" == ent-d ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+o; sleep 1.2
shot 393-ent-scheduled           # Alt+O: opens on the first routine of Scheduled, schedules in words
key ctrl+t; sleep 0.6            # light theme
for _ in 1 2 3 4; do key j; done; sleep 0.6   # a routine whose last run failed
shot 394-ent-scheduled-failed
key Home; sleep 0.6              # the Scheduled head: its summary
shot 395-ent-scheduled-summary
stop
fi
# ent-d end
if [[ -z "$ONLY" || "$ONLY" == feed ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+f; sleep 1.5
key j; sleep 0.8
shot 124-feed                    # one row per subscription event, unread marked
key comma; sleep 1.0; typ "mark all read"; key Down; key Return; sleep 1.0   # by name in the menu, in this lens
park
shot 125-feed-read
stop
fi
if [[ -z "$ONLY" || "$ONLY" == artifacts ]]; then
launch demo; fit "$W" "$H"; sleep 2.5
park
key comma; sleep 1.0; typ "artifacts"; key Down; key Return; sleep 1.5   # the Artifacts lens, by name in the menu
shot 271-artifacts-open          # newest first, published / linked, local / cloud, session, age; the detail
key Return; sleep 1.2            # the newest row is a published local markdown file: Enter shows the text
shot 272-artifacts-quicklook
stop
fi
if [[ -z "$ONLY" || "$ONLY" == cloudguide ]]; then
# --- "Try cloud discovery" guide (`NEIL_DEMO_CLOUDGUIDE`: canned results, nothing read or written) ---
NEIL_DEMO_CLOUDGUIDE=top launch demo; fit "$W" "$H"; sleep 1.2
park
shot 144-cloud-guide             # step 1 open; steps 1-3 pass
stop
NEIL_DEMO_CLOUDGUIDE=failing launch demo; fit "$W" "$H"; sleep 1.2
park
shot 145-cloud-guide-failing     # step 3 fails: no claude/* push, with what to do
stop
NEIL_DEMO_CLOUDGUIDE=hook launch demo; fit "$W" "$H"; sleep 1.2
park
shot 146-cloud-guide-hook        # the optional hook step: copy script, status_ref, no status branch yet
stop
fi
if [[ -z "$ONLY" || "$ONLY" == ledger ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+l; sleep 1.5
key j; sleep 0.8
shot 126-ledger-days             # cloud sessions have no cost data: "unknown", never a guess
key v; sleep 1.0
shot 127-ledger-sessions
key v; sleep 1.0
shot 128-ledger-models
key v; key v; key v; sleep 1.0
shot 129-ledger-learnings        # the learnings mode of the Ledger
stop
fi
if [[ -z "$ONLY" || "$ONLY" == charts ]]; then
# --- charts: the inline strips of the Ledger, PR and Feed lenses (docs/CHARTS.md) -------------
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+l; sleep 1.5
shot 173-ledger-charts           # tokens per hour and cost per day above the ledger detail
key alt+r; sleep 1.5
shot 174-prs-charts              # opened / merged per day, CI pass rate, time to merge
key alt+f; sleep 1.5
DISPLAY=$DISP xdotool mousemove 900 160; sleep 0.8   # hover: the readout shows the bucket's values
shot 175-feed-charts             # events per hour and the plugin's log levels (tsuga-metrics)
park
stop
fi
if [[ -z "$ONLY" || "$ONLY" == stage || "$ONLY" == stage-other ]]; then
if [[ -z "$ONLY" || "$ONLY" == stage ]]; then
# --- stage layout, phase 1: the Line and the Triage head (demo data) -----------------
launch demo; fit "$W" "$H"; sleep 2.0
park
shot 300-stage-skeleton
stop
# --- stage phase 7: hosted Triage on the queue head (spec §6.2, §6.5, §9.7, §17) ----------------
# The keys are the ones each state needs, in one run: the ask on the head,
# a stray text key (lock card), Esc to unlock, `y` (selected, not sent),
# then Enter and Esc (handled). Demo data only; no demo switch is needed for these states.
launch demo; fit "$W" "$H"; sleep 2.0
park
shot 302-stage-triage-ask        # the queue head: a hosted ask, recap and terminal lines, nothing selected
sleep 1.0                        # past the focus hold (§11, 0.8 s): it drops Enter and text keys
key r; sleep 0.8                 # a stray text key locks the pane (T5): "You typed r. Nothing was sent."
shot 307-stage-stray-key-lock
key Escape; sleep 0.6            # Esc turns the keys on again
key y; sleep 0.8                 # the demo head is a yes/no ask: `y` selects, nothing is sent
shot 303-stage-options-selected
key Return; sleep 2.0            # send the selection; the stage advances on delivery (§11)
key Escape; sleep 1.0            # back to the answered item: handled state (§6.5)
shot 308-stage-handled
stop
# 346: the stuck item is further down the queue. Down steps to it; the count is from the demo
# seeds (verified after the phase 8 + 10b merge: with the 1 h stall of the 10b demo, two Downs
# reach "Paginate list endpoints", stuck by its failed checks; three are an ask again).
STAGE_STUCK_DOWNS=${STAGE_STUCK_DOWNS:-2}
launch demo; fit "$W" "$H"; sleep 2.0
park
for _ in $(seq "$STAGE_STUCK_DOWNS"); do key Down; done; sleep 1.0
shot 346-stage-triage-stuck      # warn head with STUCK, reason card, failing output, no answer keys
stop
# --- stage phase 8: a watched ask (spec §7, §7.2; demo data only) -----------------------------------
# NEIL_DEMO_WATCHED=1 puts "Rotate auth tokens" (a claude.ai session: last message, recap, PR #482,
# checks, commits; attach offered) at the queue head; Down steps through "Port retry queue" and
# "Dark mode" (no question stored, attach off). The keys are Neil's; nothing is sent anywhere.
NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
shot 330-stage-cloud-ask         # away card, Facts with source ages, Activity rows, Changed, Checks, Commits
STAGE_DARK_DOWNS=${STAGE_DARK_DOWNS:-1}
for _ in $(seq "$STAGE_DARK_DOWNS"); do key Down; sleep 0.6; done; sleep 1.0
shot 331-stage-cloud-ask-no-text # Dark mode: the question is unknown, attach is off for the login
stop
# --- stage phase 8, task 8.4: hand-off, cloud not checked, opened still waits, no link (§7.4, §7.6, §17) ---
# The demo's browser opener only checks the link and reports (demo.rs `open`): no browser and no
# network are needed for the hand-off. Enter must come after the 0.8 s hold (the sleep).
NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
key Return; sleep 1.5            # open the head's page: it is set aside and the next item comes
shot 332-stage-after-hand-off    # notice `opened … set aside 10 min   Ctrl+Z put back`, Set aside in the right column
stop
# NEIL_DEMO_CLOUD_DOWN=1: the cloud's last good read is 6 min old and no newer one comes (row 6).
NEIL_DEMO_CLOUD_DOWN=1 NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
shot 333-stage-cloud-not-checked # head note `cloud state 6m old`, Line chip `stale: cloud 6m`, `oldest ≥`
stop
# NEIL_DEMO_HANDOFFS=1: the demo's first state has two hand-offs of the past (the stage's own maps,
# seeded with the first board read): "Rotate auth tokens" opened 10 min ago and still waiting (back in
# the queue with `opened 10m ago · still waits`, on the stage) and "Dark mode" opened 100 s ago (the row
# of Set aside).
NEIL_DEMO_HANDOFFS=1 NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 3.5
park
shot 334-stage-opened-still-waits
stop
# "Sync the changelog": a session found on GitHub only (no claude.ai link), stuck through a failed check.
NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
STAGE_NOLINK_DOWNS=${STAGE_NOLINK_DOWNS:-3}   # it is the 4th item of the queue (Rotate auth tokens, Dark mode, Port retry queue)
for _ in $(seq "$STAGE_NOLINK_DOWNS"); do key Down; sleep 0.6; done; sleep 1.0
shot 335-stage-no-link           # card "Neil found this session on GitHub only…", Shift+O, no Enter / Alt+Enter
stop
# 380 (task 8.5; 349 is the lens title row of phase 10b): "Port retry queue" failed on claude.ai (the 3rd item of the queue): the card with the
# status detail as the reason, `Alt+Enter` and `f`; evidence in Activity, Changed, Checks and Commits.
NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
STAGE_FAILED_DOWNS=${STAGE_FAILED_DOWNS:-2}
for _ in $(seq "$STAGE_FAILED_DOWNS"); do key Down; sleep 0.6; done; sleep 1.0
shot 380-stage-watched-stuck     # warn head STUCK, card FAILED ON CLAUDE.AI with the reason, Alt+Enter, f
stop
# 337 (task 8.6): the watch pane. "Add request tracing" is a watched session that works (not in the queue):
# Alt+S opens the Sessions lens, `/` and the filter word pick the row (`request`: the one match; `tracing` also
# finds rows of the phase 10b lens by their text), Down goes to the list, Enter opens it as a
# Focus stage: strip, state block, Activity, Changed, and the side with Checks, Facts, State today.
NEIL_DEMO_WATCHED=1 launch demo; fit "$W" "$H"; sleep 2.5
park
key alt+s; sleep 1.0
key slash; typ "request"
key Down; sleep 0.6              # to the list: the one row (Enter in the field would open the row at once)
key Return; sleep 1.5            # open it: the watch pane
shot 337-stage-watch-pane        # mode Focus; strip `cloud … ago · github … ago · checks every 60s` and `r check now`
if [[ -n "${SCRATCH_760:-}" ]]; then   # a scratch render of the compact width: not committed
  fit 760 "$H"; sleep 1.2
  DISPLAY=$DISP import -window root "$SCRATCH_760"
fi
stop
# Not scripted (no demo switch for them yet; add NEIL_DEMO_* support, then add the shot):
#   304-stage-all-clear: needs an empty queue with every source checked (§17 row 1).
#   305-stage-answered-elsewhere: needs the session answered in its own terminal while on stage (§17 row 11).
#   306-stage-not-sent: needs the question to change while the person answers (§17 row 13).
#   309-stage-filtered: needs the find field of phase 9 (a filter that hides the whole queue).
#   310-stage-stale: needs every source down (§17 row 4).
# --- stage phase 10: the Sessions lens (spec §9.1, §9.3, §9.4; demo data only) ---------------
# Each shot has one row selected and its action row drawn. Alt+S opens the Sessions lens on its
# first row that is no head or fold (§9.1); j moves. Mockups: lens-r1/12 (1440), 26 (1920),
# 63 (1024). 313, 316, 317, 315 and 348, 349 run at 1440x900 (demo fleet of the seeds).
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 0.8; key j; sleep 2.0   # the peek follows after 120 ms; its detail read lands after it
shot 313-stage-lens-sessions     # Needs you open, one title row open, hosted peek (§9.1, §9.3)
key space; key shift+Down; key shift+Down; sleep 0.6
shot 316-stage-lens-marks        # three marked rows; the action row says extend and `.` for 3
key a; sleep 0.6
shot 317-stage-lens-archive-confirm  # "Archive 3 sessions in Neil? …" Ctrl+Enter archive · Esc
key Escape; sleep 0.4; key Escape; sleep 0.4
fit 760 "$H"; sleep 1.0
shot 315-stage-lens-sessions-760 # compact: one column, the row's last line above the question
stop
# 348: a filter word (`bump`); Down leaves the field for the list (Enter would open the row on
# the stage). The count reads `7 of 19`, the filter chip is on.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 0.8
key slash; typ "bump"; key Down; sleep 1.0
shot 348-stage-lens-filter
# 349: from the same filter: Down x4 more reaches the title row `Bump dependencies × 2`; Enter
# opens it (its first member is then the row), Space marks it, Shift+Down extends to the next.
key Down Down Down Down; sleep 0.6
key Return; sleep 1.0
key space; sleep 0.4; key shift+Down; sleep 0.8
shot 349-stage-lens-title-open
stop
# --- stage phase 11: the Queue lens (Alt+G), its Handled part, the here filter, the PR lens (Alt+R) ---
# 318: the Queue lens before anything is acted on: rank order, position, kind, title, why here.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+g; sleep 1.0
shot 318-stage-lens-queue
key Escape; sleep 0.6
# 319: answer the head (a yes/no ask: y, Enter), back on the stage, then the Queue lens again: Handled rows.
key y; sleep 0.8
key Return; sleep 2.0
key Escape; sleep 1.0
key alt+g; sleep 1.0
shot 319-stage-lens-queue-handled
stop
# 350: the filter word `here` on the Queue lens; the Line shows the `filter: here` chip.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+g; sleep 0.8
key slash; typ "here"; key Down; sleep 1.0
shot 350-stage-filter-here
stop
# 351: the PR lens (Alt+R), its first ready row selected.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+r; sleep 1.0
shot 351-stage-lens-prs
stop
# --- stage phase 12: the menu with its band (spec §9.6, §8.2; task 12.3) -------------------------
# 312: a session opened from the Sessions lens is a Focus stage; the strip names the oldest ask that
# waits. `,` opens the menu: the find field, the band (boxed kind, title, repo, age, `+n more`, and
# the strip's two chords `Ctrl+Shift+L look` · `Ctrl+Shift+N not now`), then the map.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.0
key slash; typ "jitter"
key Down; sleep 0.6
key Return; sleep 1.5
key comma; sleep 1.2
shot 312-stage-menu-band
stop
# --- stage phase 13: panes (spec §4.1, §8; task 13.1) -------------------------------------------
# 320: Triage on the first ask; Alt+V splits: the stage is a Focus stage, the new pane on the right
# shows the Queue lens and has the focus (2 px accent border); the left pane keeps its session.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+v; sleep 1.5
shot 320-stage-focus-split
stop
# 324: 1920 wide has room for three panes: the ask, then two more items opened from the Queue lens
# of each new pane (Down to the next row, Enter opens it in that pane).
start_x 1920 1080
WSIZE=1920x1080 launch demo; fit 1920 1080; sleep 2.0
park
key alt+v; sleep 1.0; key Down; key Return; sleep 1.2
key alt+v; sleep 1.0; key Down; key Down; key Return; sleep 1.5
shot 324-stage-three-panes-1920
stop
start_x "$W" "$H"
# 321-323 (tasks 13.3, 12.5): a hosted session that works ("Paginate list endpoints") opened from the
# Sessions lens is a Focus stage; Alt+Enter gives its terminal the keyboard. The strip names the
# oldest ask elsewhere with the two terminal chords (321). Ctrl+Shift+L opens it as a visit: the short
# pane over the top rows, the terminal under it keeps running at its size (322). `y` then Enter sends;
# nothing advances: the short pane says sent (323).
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 1.0
key slash; typ "paginate"
key Down; sleep 0.6
key Return; sleep 1.5
key alt+Return; sleep 1.2
shot 321-stage-terminal-arrival
key ctrl+shift+n; sleep 1.5      # not now: the stuck item is put off, the strip names the oldest ask
key ctrl+shift+l; sleep 1.5
shot 322-stage-short-pane
key y; key Return; sleep 1.5
shot 323-stage-short-pane-sent
stop
# 325: the same visit at 1600 wide with three panes: each pane is under 560 px, so the short pane is
# stacked (three terminal lines, then the card at full width).
start_x 1600 900
WSIZE=1600x900 launch demo; fit 1600 900; sleep 2.0
park
key alt+s; sleep 1.0
key slash; typ "paginate"
key Down; sleep 0.6
key Return; sleep 1.5
key alt+v; sleep 0.8; key Down; key Return; sleep 1.0   # a second item in the new pane
key alt+v; sleep 0.8                                    # the third pane: the Queue lens
key shift+Tab; key shift+Tab; sleep 0.8                 # back to the first pane
key alt+Return; sleep 1.2
key ctrl+shift+l; sleep 1.5
shot 325-stage-short-pane-narrow-1600
stop
start_x "$W" "$H"
# 2,000 synthetic sessions (NEIL_DEMO_FLEET, demo.rs), 1920 wide: the capture is 1920x1080, so
# the display is restarted at that size (Xvfb cannot grow a window past its screen). Two columns.
start_x 1920 1080
WSIZE=1920x1080 NEIL_DEMO_FLEET=2000 launch demo; fit 1920 1080; sleep 4.0
park
key alt+s; sleep 1.0; key j; sleep 4.0      # the peek loads off the UI thread: wait for it
shot 314-stage-lens-sessions-2000-1920
# ASSUMPTION: most of the synthetic fleet is cloud (watched, no terminal); the `cloud` filter
# word shows the watched rows only: where `cl`, age from the source, no last line (I19).
key slash; typ "cloud"; key Down; sleep 1.0   # Down leaves the field (Enter opens the row on the stage)
shot 336-stage-lens-mostly-cloud
stop
# 347: the 1024x768 page (mockup 63): the same fleet, one column of title rows and rows.
start_x 1024 768
WSIZE=1024x768 NEIL_DEMO_FLEET=2000 launch demo; fit 1024 768; sleep 4.0
park
key alt+s; sleep 1.0; key j; sleep 2.5
shot 347-stage-lens-sessions-1024
stop
start_x "$W" "$H"
# phase 15.5: setup and safe mode hosted on the stage (same demo switches as 87 and 88).
NEIL_DEMO_SETUP=missing launch demo; fit "$W" "$H"; sleep 1.5
park
shot 352-stage-setup             # "No sessions yet." and the setup checklist in the stage frame
stop
NEIL_DEMO_SETUP=safe launch demo; fit "$W" "$H"; sleep 1.5
shot 353-stage-safe-mode         # the NEIL pane: banner, every problem, the keys; `o` open the fix
stop
# 343 (task 15.1): the Workflows lens (Alt+O): Enter opens the first workflow's runs, Enter its first
# run's steps, so the output of the first step shows in the centre.
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+o; sleep 1.0
key Return; sleep 0.8; key Return; sleep 1.0
shot 343-stage-lens-workflows
stop
# 344 (task 15.3): the cancel window. NEIL_DEMO_SEND_DELAY=30 writes `stage_send_delay_s = 30` to the demo's
# prefs; `y` selects on the head ask, Enter starts the window, so the card shows "Sending … at hh:mm:ss".
NEIL_DEMO_SEND_DELAY=30 launch demo; fit "$W" "$H"; sleep 2.0
park
sleep 1.0
key y; sleep 0.8
key Return; sleep 1.5
shot 344-stage-cancel-window
stop
# 345 (task 15.4): the wide stage at 1920x1080: the Triage pane with the up-next column and the fleet table.
start_x 1920 1080
WSIZE=1920x1080 launch demo; fit 1920 1080; sleep 2.5
park
shot 345-stage-triage-wide-1920
stop
start_x "$W" "$H"
fi
# --- stage phase 14: the other queue kinds (spec §6.1, §6.3, §17 rows 8, 9, 16, 17; demo data only) ---
# ONLY=stage-other takes only these. The queue of the plain demo is: ask, stuck, stuck, run
# (release-notes), ask, then the PRs 301, 302, 303 and 88; `Down` n times shows the n-th of them (each
# Down sets the one it leaves at the end). NEIL_DEMO_NEIL=1 puts two Neil items and a config change in front.
launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3 4 5; do key Down; done
shot 326-stage-triage-pr           # PR 301 to approve: ready card, description, first files, checks; `You opened 0 of 23 files.`
key d; for _ in 1 2 3 4; do key Next; done; key d   # the diff view, four files paged to, back to the evidence
key shift+a; sleep 1.0
shot 327-stage-approve-confirm     # the confirm over the pane: pinned to the head, `You opened 4 of 23 files.`, Ctrl+Enter accept
stop
launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3 4 5 6 7; do key Down; done
key shift+a; sleep 1.0
shot 328-stage-approve-refused     # PR 303 (changes requested): `Not approved` card with the gate's reason; nothing was sent
stop
launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3; do key Down; done
shot 329-stage-triage-run          # the failed run: steps and output; run facts, sessions started; Shift+R rerun, l log, o
stop
NEIL_DEMO_NEIL=1 launch demo; fit "$W" "$H"; sleep 3.0
park
shot 341-stage-two-neil-items      # head `1 of 2 Neil items`, what is wrong, the other Neil item, `10 others wait`, the last-known fleet, the fix
for _ in 1 2 3 4 5; do key Down; done
shot 340-stage-triage-config       # the change by Claude: the diff, the keep or discard card; k keep, Shift+X discard..., d diff
stop
# 342: a cloud session asks to run a command locally (the handoff demo): Shift+S opens the confirm, the command is pasted, never run.
SHELL=/bin/bash NEIL_DEMO_CLOUDAPI=1 launch demo; fit "$W" "$H"; sleep 3.0
park
key alt+g; sleep 1.0; key slash; typ "webhook"; key Down; sleep 0.8
key Return; sleep 2.0
key shift+s; sleep 1.0
shot 342-stage-run-locally-confirm # `Open a shell for … with the command pasted? Neil does not run it. The keyboard stays here.`
stop
start_x "$W" "$H"
fi
# --- stage edge states (spec §17 rows 1, 2, 4, 10, 11, 13, 14, 23, 24; demo data only; ONLY=stage-edge takes only these) ---
# Small fleets from NEIL_DEMO_QUEUE=clear|one|filtered|long (no pull requests or runs in the queue).
# NEIL_DEMO_FLIP_FILE=<flag file> NEIL_DEMO_FLIP=elsewhere|question: the head ask changes when the script
# creates the file, so nothing is timed. NEIL_DEMO_ALL_DOWN=1: both sources fail (row 4).
if [[ -z "$ONLY" || "$ONLY" == stage || "$ONLY" == stage-edge ]]; then
FLIP="$TMP/flip"
NEIL_DEMO_QUEUE=clear launch demo; fit "$W" "$H"; sleep 2.5
park
shot 304-stage-all-clear          # row 1: `Clear`, "Nothing needs you.", what is moving now, start chips
stop
NEIL_DEMO_FLIP_FILE="$FLIP" NEIL_DEMO_FLIP=elsewhere launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0                        # past the focus hold
key y; sleep 0.8                 # a selection is drawn on the head ask
: >"$FLIP"; sleep 2.0            # the session's own terminal answers it
key Return; sleep 1.0            # Enter on the selection: nothing is sent
shot 305-stage-answered-elsewhere # row 11: "Answered elsewhere. Nothing was sent from here."
stop
rm -f "$FLIP"
NEIL_DEMO_FLIP_FILE="$FLIP" NEIL_DEMO_FLIP=question NEIL_DEMO_SEND_DELAY=30 launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
key y; sleep 0.8
key Return; sleep 1.0            # the answer waits in the cancel window
: >"$FLIP"; sleep 2.5            # the question on the screen changes meanwhile
key Return; sleep 1.0            # Enter, "send now": the window finds another question and sends nothing
shot 306-stage-not-sent          # row 13: "Not sent — the question on the screen changed…", selection cleared, no advance
stop
rm -f "$FLIP"
NEIL_DEMO_QUEUE=filtered launch demo; fit "$W" "$H"; sleep 3.0   # starts with the Work profile filter on
park
shot 309-stage-filtered           # row 2: `Filtered`, "Nothing in Work needs you.", the warn card for what Personal holds
stop
NEIL_DEMO_ALL_DOWN=1 NEIL_DEMO_QUEUE=clear launch demo; fit "$W" "$H"; sleep 3.0
park
shot 310-stage-stale              # row 4: `Stale`, "Cannot check anything", the sources' reasons, answer keys off, `r`
stop
NEIL_DEMO_QUEUE=long launch demo; fit "$W" "$H"; sleep 2.5
park
shot 371-stage-long-question      # §6.2: a long question cut at 3 lines, seven numbered options
stop
NEIL_DEMO_QUEUE=one launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
key Down; sleep 0.5              # the only ask is marked skipped; the queue is ranked again at the next board read,
key shift+p; sleep 0.8; key Down; key Down; key Down; key Return; sleep 1.5   # which a profile filter (Work) forces
shot 372-stage-only-skipped       # row 10: "skipped once · nothing else waits, so it is here again", no `Down next` chip
stop
# 374-378 (backlog B30): the surfaces of improve r1b. NEIL_DEMO_QUEUE=unknown: a session whose screen Neil cannot
# read. NEIL_DEMO_TOLD=1: storage.degraded and detect.untested_version arrive on the bus 2 s apart after start.
# NEIL_DEMO_ALLOW=1: yes answers behind a suggested allow rule. NEIL_DEMO_MISSED=3: three notifications shown
# while the window was away. 375: "mute notifications" by name in the menu; the Line has `notifications: muted`.
NEIL_DEMO_QUEUE=unknown launch demo; fit "$W" "$H"; sleep 2.5
park
shot 374-stage-unknown-screen     # an ask Neil could not read: its own words, no question text, no answer keys
stop
launch demo; fit "$W" "$H"; sleep 2.5
park
key ctrl+shift+space; sleep 1.0; typ "mute notif"; key Down; key Return; sleep 1.0
park
shot 375-stage-notifications-muted # the Line chip `notifications: muted` (until restart)
stop
launch demo; fit "$W" "$H"; sleep 2.5
key alt+s; sleep 1.2; key bracketright; key c; sleep 1.0; park
shot 379-stage-lens-group-folded   # §12.4 `c`: the group head folded (▸, counts), selected; `c unfold` in the action row
stop
NEIL_DEMO_TOLD=1 NEIL_DEMO_QUEUE=clear launch demo; fit "$W" "$H"; sleep 8.0
park
shot 376-stage-storage-untested   # two Neil items: data may not be saved (disk full) and an untested Claude version
stop
NEIL_DEMO_ALLOW=1 launch demo; fit "$W" "$H"; sleep 2.5
park
key ctrl+shift+space; sleep 1.0; typ "allow rules"; key Down; key Return; sleep 2.0
shot 377-stage-allow-rules        # the Allow rules lens: the suggestion with its evidence (3 asks in 3 sessions over 2 days)
stop
NEIL_DEMO_MISSED=3 NEIL_DEMO_QUEUE=clear launch demo; fit "$W" "$H"; sleep 2.5
sleep 4.0   # the demo reports the window away (2 s) and back
park
shot 378-stage-away-digest        # all clear with "3 notifications while you were away"
stop
# 373: NEIL_DEMO_QUEUE=ended: the process of a hosted session ended (the fake backend's own exit path). Its
# row in the Sessions lens says "Ended ok after …" with the next steps (row 23). `Enter` on it shows the
# pane with "This terminal ended …" (row 24); the backend drops the screen at exit, so that grid is empty.
NEIL_DEMO_QUEUE=ended launch demo; fit "$W" "$H"; sleep 2.5
park
key alt+s; sleep 1.5; park
key slash; typ "release notes"; key Down; sleep 1.0
shot 373-stage-terminal-ended     # row 23: "Ended ok after under a minute.", next steps f / a, nothing waits
stop
fi
# --- stage phase 16.8: sizes, zoom, light, the big fleet, the first-run card (ONLY=stage-sizes, or stage) ---
# The hosted ask on the queue head at each width class (§4.1), at 200 % zoom (§16: 10 presses of
# ctrl+=), in the light theme (ctrl+t), with 2,000 synthetic sessions, and the first-run card
# (NEIL_DEMO_INTRO=1: a prefs file from an earlier start, §2.3). Demo data only.
if [[ -z "$ONLY" || "$ONLY" == stage || "$ONLY" == stage-sizes ]]; then
stage_at() { # name width height: the queue head at that size
  local name=$1 w=$2 h=$3
  start_x "$w" "$h"
  WSIZE="${w}x${h}" launch demo; fit "$w" "$h"; sleep 2.5
  park
  shot "$name"
}
stage_at 360-stage-triage-1024 1024 768; stop
stage_at 361-stage-triage-760 760 900; stop
stage_at 362-stage-triage-1600 1600 900
key alt+s; sleep 1.2; park
shot 363-stage-lens-sessions-1600   # two columns from 1320 wide (§9.3)
stop
stage_at 364-stage-triage-760-short 760 600   # §4.4: later blocks yield, the hint names them, `]` pages
stop
start_x "$W" "$H"
launch demo; fit "$W" "$H"; sleep 2.0
park
for _ in $(seq 10); do key ctrl+equal; done; sleep 1.0; park
shot 365-stage-triage-zoom-200       # 1440 at 200 %: the compact class of 720 logical px
stop
launch demo; fit "$W" "$H"; sleep 2.0
key ctrl+t; sleep 1.0; park
shot 366-stage-triage-light
key alt+s; sleep 1.2; park
shot 367-stage-lens-sessions-light
key Escape; sleep 0.6; key ctrl+shift+space; sleep 1.0
shot 368-stage-menu-light
stop
start_x 1920 1080
WSIZE=1920x1080 NEIL_DEMO_FLEET=2000 launch demo; fit 1920 1080; sleep 4.0
park
shot 369-stage-triage-2000-1920      # the Line and the queue head with 2,000 sessions
stop
start_x "$W" "$H"
NEIL_DEMO_INTRO=1 launch demo; fit "$W" "$H"; sleep 2.0
park
shot 370-stage-first-run-card        # §9.7: old keys and new ones, once; Esc closes it
stop
fi
if [[ -z "$ONLY" || "$ONLY" == diary ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+d; sleep 1.8
shot 130-diary                   # weeks, days and sessions with their topic and summary
key v; sleep 1.0
shot 134-diary-topics            # the same sessions by area / topic
stop
fi
if [[ -z "$ONLY" || "$ONLY" == settings ]]; then
launch demo; fit "$W" "$H"; sleep 2.0
park
key ctrl+comma; sleep 1.8
shot 136-settings                # the sections of the config; the demo edits a file in its own dir
key j; key j; key Return; sleep 0.8
shot 137-settings-entries
stop
fi
# The loopback web surface on the same demo fleet, in a browser (Playwright, scale 2, desktop
# 375 phone width, light and dark): docs/screenshots/web-*.png. Skipped in CHECK mode or without playwright.
if [[ "$CHECK" != 1 && -z "$ONLY" ]] && node -e "require('playwright')" >/dev/null 2>&1; then
  NEIL_DEMO_WEB=${WEB_PORT:-7399} launch demo
  URL=""
  for _ in $(seq 50); do
    URL=$(grep -o 'http://127.0.0.1:[0-9]*/auth/[0-9a-f]*' "$TMP/app.log" | head -1 || true)
    [[ -n "$URL" ]] && break
    sleep 0.2
  done
  [[ -n "$URL" ]] || { echo "FAIL: no web surface URL; log:" >&2; cat "$TMP/app.log" >&2; exit 1; }
  node scripts/web-shots.cjs "$URL" "$OUT"
  stop
else
  echo "web shots skipped (CHECK mode or no playwright)"
fi
echo "done: $CHANGED shot(s) differ from the committed ones"
if [[ "$CHECK" == 1 ]]; then
  if (( ${#FAILED[@]} )); then
    echo "FAIL: visual regression (budget $CHECK_BUDGET px): ${FAILED[*]}" >&2
    exit 1
  fi
  echo "visual regression gate: ok"
fi
