#!/usr/bin/env bash
# Build the GUI, drive it under Xvfb and save screenshots to docs/screenshots/.
# Fails (non-zero) when the app dies or paints a blank frame; reports per-shot pixel diffs.
#   CHECK=1 scripts/ui-shots.sh    # visual regression gate: nothing is overwritten; fails
#                                  # when a shot differs from the committed one by more than
#                                  # CHECK_BUDGET px (default 9000 ≈ 0.7 %) outside the masks
# Deps (Debian/Ubuntu): xvfb xdotool imagemagick mesa-vulkan-drivers libegl1 libegl-mesa0 libxkbcommon-x11-0
#   fonts: fonts-inter fonts-jetbrains-mono (else DejaVu is used and the shots differ)
#   scripts/ui-shots.sh            # all shots
#   INSTALL_DEPS=1 scripts/ui-shots.sh   # apt-get the deps first
#   ONLY=setup scripts/ui-shots.sh # only the onboarding shots (79-89, 98-99)
#   ONLY=info scripts/ui-shots.sh  # only the session info panel shots (90-91)
#   ONLY=pick scripts/ui-shots.sh  # only the folder / repository picking shots (92-97)
#   ONLY=integrations scripts/ui-shots.sh  # only the integrations hub shots (100-105)
#   ONLY=feedback scripts/ui-shots.sh      # only the feedback dialog shots (230-235)
#   ONLY=redesign scripts/ui-shots.sh      # round 3 (240-259): rail on a synthetic fleet (NEIL_DEMO_FLEET), tables; brief, commits/files, question card, CI checks, ended local (NEIL_DEMO_BRIEF)
#   ONLY=charts scripts/ui-shots.sh        # only the chart shots (173-177)
#   ONLY=sidebar scripts/ui-shots.sh       # the Claude slash commands: picker, arguments, confirmation (191-193; 190 is the vitals shot)
#   ONLY=search scripts/ui-shots.sh   # palette search across PRs, Feed, Diary, learnings (170-172)
#   ONLY=rail scripts/ui-shots.sh     # user groups, rail search, Move to group, drag (180-182, 184)
#   ONLY=nav scripts/ui-shots.sh      # the six views in a row: ctrl+1..6, tab / shift+tab, ctrl+, (120, 121)
#   ONLY=prs scripts/ui-shots.sh      # the PRs view (122-123), fix CI to the wizard (157-158)
#   ONLY=watch scripts/ui-shots.sh    # PR watch: watched rows (280), approve-all confirm (281), approve selected (282)
#   ONLY=feed scripts/ui-shots.sh     # the Feed view (124-125)
#   ONLY=updates scripts/ui-shots.sh  # the Updates drawer: chip closed, open with mixed results, a run's result in the inspector, the routines filter (260-263)
#   ONLY=artifacts scripts/ui-shots.sh # the Artifacts drawer: inspector block, drawer open, quick look (270-272)
#   ONLY=cloud scripts/ui-shots.sh    # 02, 33, the cloud status tree (141-143) and tree folding (147-148)
#   ONLY=cloudguide scripts/ui-shots.sh # the "Try cloud discovery" guide: top, a failing step, the hook step (144-146)
#   ONLY=cloudapi scripts/ui-shots.sh # the session list of the claude login (`cloud_api`): tree, a real child, a phone session (150-152)
#   ONLY=handoff scripts/ui-shots.sh  # a cloud session asks to run locally: card + usage pill, the local terminal, the result preview (154-156), the needs-me queue (159)
#   ONLY=slack scripts/ui-shots.sh    # the "Post to Slack thread" dialog: filled form, partial failure with retry (220-221)
#   ONLY=ledger scripts/ui-shots.sh   # the Ledger view (126-129)
#   ONLY=diary scripts/ui-shots.sh    # the Diary view, its prompt and the memory overlay (130-135)
#   ONLY=settings scripts/ui-shots.sh # the Settings view, a form edit, save and undo (136-140)
#   ONLY=attach scripts/ui-shots.sh   # attachments: clipboard images as chips, the image strip, the large view (210-212; needs xclip)
#   ONLY=stage-sizes scripts/ui-shots.sh # stage 360-370 (phase 16.8): 1024, 760, 1600, 760x600, zoom 200 %, light, 2,000 fleet, first-run card; ONLY=stage takes them too
#   ONLY=stage-edge scripts/ui-shots.sh  # stage edge states (spec §17): 304-306, 309, 310, 371-374, 376-378 (NEIL_DEMO_QUEUE, _FLIP, _ALL_DOWN, _TOLD, _MISSED, _ALLOW); ONLY=stage takes them too
#   ONLY=stage-compare scripts/ui-shots.sh # classic | stage composites (16.8) in docs/design/redesign/before-after/
#   ONLY=stage scripts/ui-shots.sh    # the stage layout: the skeleton (300); phase 7 hosted Triage: ask, selected, stray-key lock, handled, stuck (302, 303, 307, 308, 346; NEIL_LAYOUT=stage); phase 8 watched ask (330, 331; NEIL_DEMO_WATCHED=1), hand-off, cloud not checked, opened still waits, no link (332-335), a failed session (380), the watch pane (337); phase 10b Sessions lens: 313, 316, 317, 315, 348 (filter), 349 (title open), 314, 336, 347 (1024) (314 and 347 restart the display at 1920x1080 and 1024x768); phase 11 Queue lens: 318, 319 (Handled), 350 (filter here), 351 (PR lens); phase 12: 312 (the menu with its band); phase 13 panes: 320 (split), 324 (three panes at 1920x1080), visits 321-323, 325 (stacked at 1600); phase 14 other kinds: 326-329, 340-342 (PR, approve confirm, refused, run, config, two Neil items, run-locally confirm; ONLY=stage-other takes only these); phase 15.5 setup and safe mode on the stage: 352, 353; phase 15 lenses and triage: 343 (Workflows lens), 344 (cancel window; NEIL_DEMO_SEND_DELAY=30), 345 (Triage at 1920x1080). phase 17 edge states (ONLY=stage-edge takes only these): 304 (all clear), 305 (answered elsewhere), 306 (not sent), 309 (filtered), 310 (stale), 371 (long question), 372 (only item skipped), 374, 376-378 (unknown screen, storage and untested items, Allow rules lens, away digest), 373 (an ended session: Ended ok…, next steps; NEIL_DEMO_QUEUE=ended)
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
# The "moved" tint (3 s) on a rail row and the "(Ns ago)" sentence of an ended session:
MASKS[44-ended-next-steps]="0,236,280,278 480,400,920,440"
MASKS[45-follow-up-wizard]="0,236,280,278 480,400,920,440"
# Feed: the "HH:MM" of every event and its "Nh ago" move with the wall clock (events are seeded
# relative to now): a looser budget for these two shots.
# 79: renders 20 k px differently in a full run than alone (the repair page's focus ring after a
# file rewrite); 07d: a late BackSpace under load moves the wizard one step.
BUDGETS[79-setup-repair-next]=30000; BUDGETS[07d-wizard-back]=130000
BUDGETS[260-updates-closed]=30000; BUDGETS[261-updates-open]=30000; BUDGETS[262-updates-session-result]=30000; BUDGETS[263-updates-routines]=30000
BUDGETS[270-artifacts-closed]=30000; BUDGETS[271-artifacts-open]=30000; BUDGETS[272-artifacts-quicklook]=30000
BUDGETS[124-feed]=30000; BUDGETS[125-feed-read]=30000
MASKS[37-notices]="426,150,1020,240"      # "sent Ns ago" column of the trace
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

ONLY=${ONLY:-}
start_x "$W" "$H"
if [[ -z "$ONLY" ]]; then
# 1. Empty state: real app, example config, fresh data dir. NEIL_NO_SETUP: no setup badge
#    (it would depend on this machine's detection).
sed "s|^data_dir = .*|data_dir = \"$TMP/data\"|" examples/neil.toml >"$TMP/neil.toml"
NEIL_NO_SETUP=1 launch --config "$TMP/neil.toml"; fit "$W" "$H"
shot 01-empty
stop

# 2. Demo fleet (`neil demo`: in-memory sessions on the fake backend, real orchestrator,
#    so answers and lines travel the real guarded path and a scripted agent reacts).
launch demo; fit "$W" "$H"
shot 02-fleet                    # auto-selected needs-you session: numbered decision card + terminal
click 120 210; park              # stalled session whose terminal is not hosted here
shot 03-not-attached
key i                            # refused in words: nothing was sent
shot 04-refused-toast
click 120 252; park              # "Paginate list endpoints": live, working, PR with a problem
sleep 1.0                        # let the terminal settle at the pane's size
shot 05-working-pr-problem
key question; sleep 1.0
shot 06-help                     # grouped sections, paged to the window height
typ "arch"                       # typing searches keys and labels; nothing reaches an action
sleep 1.5                        # the debug build needs ~1 s to lay the modal out again
shot 06b-help-search
key Escape; key Escape           # first Esc clears the query, the second closes
sleep 1.0                        # the debug build closes the modal before the next chord
key ctrl+k; sleep 0.6       # wizard: first choice is highlighted, Enter takes it
shot 07-wizard
typ "zzz"                        # inline validation: no repo matches, Enter would refuse in words
shot 07e-wizard-invalid
key BackSpace BackSpace BackSpace
key Return                       # repo taken: where does it run? the profile's default first
shot 70-spawn-where
key Return; typ "Add rate limiting to /login"
shot 07b-wizard-task
key ctrl+a 2>/dev/null || true
for _ in $(seq 27); do DISPLAY=$DISP xdotool key BackSpace; done; sleep 3.0   # all 27 land before the next one
key BackSpace                    # Backspace on the empty input: one step back, old pick highlighted
shot 07d-wizard-back
key Escape
key slash; typ "web"
shot 07c-filter                  # `/` narrows the fleet as you type; the chip clears it
key Escape
key u
shot 08-unread-filter
key u                            # unread filter off again
click 120 168; park              # a working child (context pill is past the warning threshold)
key i; typ "keep the old refresh token valid for 60s"
shot 09-line-input
key Return; sleep 0.8
shot 10-line-sent
key ctrl+p                       # command palette: actions for this session, then every session
shot 16-palette
typ "sno"
shot 17-palette-query            # fuzzy: snooze commands first
key Escape
click 120 252; park              # "Paginate list endpoints"
key p; key m; sleep 0.5          # pin + mute through the overlay verb: marks in the rail
key e; typ "waiting for the infra fix"
shot 18-note-input
key Return; sleep 0.6
shot 19-pinned-muted-note
key m; key p; sleep 0.6          # back to normal
click 120 168; park
key w; sleep 0.6                 # rule trace in the inspector
shot 20-why
key w
key x                            # terminate asks first
shot 21-confirm-terminate
key n
key g                            # first session in the needs-you queue
DISPLAY=$DISP xdotool mousemove 420 262; sleep 0.4   # hover option 2 of the menu
shot 11-decision-hover
park
key 1; sleep 1.2                 # number key = that option; the row moves and is marked
shot 12-answered                 # toast "Sent option 1 ✓", card gone, session working
key s; sleep 0.4                 # order by name: rows stay put from now on
shot 22-stable-order
key s
key c; sleep 0.4                 # fold the selected session's group
shot 23-group-folded
key c
click 120 406; park              # finished session: last events instead of a terminal
shot 13-ended
key a                            # archive asks first
shot 24-confirm-archive
key y; sleep 0.8
shot 25-archived
pick() { key ctrl+p; typ "$1"; key Return; park; }   # select a session by name
key ctrl+shift+a; sleep 0.8      # Archived drawer: its own group at the end of the rail
pick "Document"
shot 29-archived-drawer
key a; sleep 0.8                 # `a` on an archived session brings it back, no question
shot 30-unarchived
key ctrl+shift+a; sleep 0.6
pick "Bump dep"
key space; key space; sleep 0.3  # Space marks and walks down
shot 31-marks
key a                            # one question for all marked; running ones are skipped
shot 32-confirm-bulk
key n; key Escape
pick "Rotate auth"
key h; sleep 0.4                 # fold the child sessions into their parent
shot 33-subtree-folded
key l
key shift+z                      # snooze for…: presets or a typed duration
typ "90m"
shot 34-snooze-prompt
key Return; sleep 0.8
shot 35-snoozed
key z; sleep 0.5                 # wake again
pick "Paginate"
key Prior; sleep 0.6             # PgUp: terminal history; the header says so
shot 36-scrollback
key End
# --- it5 triage (agent B): inbox, answer-and-go, ended next steps, bulk marks, undo --------
pick "Add token"                 # a working child: tell the scripted agent to ask something
key i; typ "ask me before re-running"
key Return; sleep 1.4            # a second pending y/n prompt: the inbox now has two items
key shift+i; sleep 0.8           # inbox: opens on row 1, the longest-waiting one; context under the question
shot 41-inbox
key s; sleep 1.6                 # skip: on to the next item, nothing is answered (keys held 0.8 s)
shot 42-inbox-skip
key y; sleep 1.0                 # answer it: Neil goes on to the next waiting session, keys held
shot 43-inbox-advanced
key Escape; sleep 0.4
pick "Document"                  # ended session with a merged PR: next steps instead of a dead end
shot 44-ended-next-steps
key f; sleep 0.5                 # follow-up: the spawn wizard with the repo already chosen
shot 45-follow-up-wizard
key Escape
pick "Bump dep"
key shift+j; key shift+j; sleep 0.3   # range mark: Shift+J extends the marks while moving
key p; sleep 1.0                 # pin every marked session through the overlay verb
shot 46-bulk-pin
key p; key Escape; sleep 0.5     # unpin, clear the marks
pick "Document"
key a; key y; sleep 1.0          # archive: the toast offers an undo for 8 s
shot 47-archive-undo
key ctrl+z; sleep 1.0            # Ctrl+Z restores exactly what was archived
shot 48-undone
pick "Paginate"
key shift+n; sleep 0.4           # what Neil notified you about
shot 37-notices
key Escape
key ctrl+t; sleep 0.6            # light theme
key g
shot 38-light
key ctrl+p
shot 39-light-palette
key Escape
key w; sleep 0.6
shot 40-light-why
key w
key ctrl+t; sleep 0.4
# --- it5 polish (agent C): footer fitting, zoom, inspector paging -------------------------
fit 1100 700; park
shot 50-footer-1100              # hint bar fitted to the width (labels dropped, never clipped)
fit 760 600
shot 51-footer-760
fit "$W" "$H"; park
key ctrl+equal; key ctrl+equal; key ctrl+equal    # zoom 130 %: layout maths follow (no inspector below 1100 logical px)
shot 52-zoom-130
key ctrl+0
key ctrl+minus; key ctrl+minus; park              # zoom 80 %
shot 53-zoom-80
key ctrl+0; park
key w; sleep 0.6                                  # rule trace overflows the inspector: paged
shot 54-inspector-why
key bracketright                                  # `]` pages the inspector down
shot 55-inspector-paged
key w; park
pick "Paginate"                                   # the session with a long log behind it
key ctrl+f; typ "case_0"                          # 9 matches in its scrollback
key Return; key ctrl+g; park                      # second match: header tag "match 2/7", row highlighted
shot 56-search
key ctrl+y; sleep 0.8                             # copy the visible page (toast says how many lines, or why not)
shot 57-copied
key Escape; key Escape; park                      # clear the search again
# --- it7: profiles (the demo has "Work" and "Personal") and claude.ai jump points ---------
key shift+p; sleep 0.6           # profile picker: the palette narrowed to the profiles
shot 60-profile-picker
key Return; sleep 0.8            # first hit: Personal; new sessions run as it, running ones keep theirs
shot 61-profile-switched
key ctrl+k; sleep 0.6            # the wizard says who it spawns as and offers only what Personal allows
shot 62-wizard-profile
key Escape
key ctrl+shift+p; sleep 0.8      # fleet: this profile only
shot 63-profile-filter
key ctrl+shift+p; sleep 0.6
key shift+p; key Down; key Return; sleep 0.6   # back to Work
pick "Rotate auth"               # a session that printed its claude.ai link: inspector button
key shift+o; sleep 0.6           # opened (the demo opens nothing; the link is checked and reported)
shot 64-claude-opened
pick "Add token"                 # no link yet: honest, nothing opened
key shift+o; sleep 0.6
shot 65-claude-no-link
key ctrl+p; typ "claude"         # palette: the session page and claude.ai itself
shot 66-palette-claude
key Escape; park
pick "Dark mode"                                  # back to the session that was selected
key bracketright; park                            # browser checks (Narro, scripted adapter): verdict, findings, thumbnail
shot 58-narro-result
key bracketleft
key b; typ "https://pr-212.preview.acme.dev/settings"   # `b`: the URL prompt; nothing runs before Enter
shot 59-narro-prompt
key Escape; park
# --- it8: local sessions, schedules, anu (the demo has one local session) ------------------
pick "Fix flaky"                 # local + cloud badges in the rail; the inspector says where and in which dir
shot 71-local-inspector
key ctrl+shift+k; sleep 0.6      # spawn-local wizard: repo, task, then the directory on this machine
key Return; typ "Reproduce the upload flake locally"
key Return; typ "~/code/acme-api"
shot 72-spawn-local-dir
key Escape; park
key ctrl+p; typ "schedule"       # scheduled workflows: run now, enable / disable, next run in the detail
shot 73-palette-schedules
typ " enable"; key Return; sleep 0.6   # enable weekly-triage: toast
shot 74-schedule-enabled
key ctrl+p; typ "anu"            # Post to anu (as the active identity) and the other identity
shot 75-palette-anu
key BackSpace BackSpace BackSpace; typ "post to anu"
key Return; sleep 0.6            # the compose box: first line is the headline, `key: value` lines are fields
typ "kind: release"; key shift+Return
typ "url: https://acme.dev/releases/1.4"; key shift+Return
typ "version: 1.4.0"; key shift+Return
typ "Acme API 1.4: cursor pagination on every list endpoint"; key shift+Return
typ "List endpoints page with an opaque cursor; offsets still work until 2.0."
shot 76-anu-compose
key Return; sleep 1.0            # Enter only previews (local, redacted, with a confirm code)
shot 77-anu-preview
key Return; sleep 1.0            # Enter in the preview posts; the demo sends nothing and says so
shot 78-anu-posted
key Escape; park
fit 1000 700
key g; key j; key k              # selection changes at a narrow width (inspector not rendered)
shot 14-narrow
fit 700 520                      # the rail no longer fits: the page holding the selection is shown
shot 15-compact
fit 700 360                      # shorter still: "more" markers page the rail
shot 27-fleet-window
key g; sleep 0.4
shot 28-fleet-window-next
fit 700 520
key ctrl+p; typ "bump"
shot 26-compact-palette
key Escape
stop
# Fleet grouped by profile (demo-only knob: the group rule's `by = "profile"`).
NEIL_DEMO_GROUP=profile launch demo; fit "$W" "$H"
shot 67-fleet-by-profile
stop
fi
if [[ -z "$ONLY" || "$ONLY" == setup ]]; then
# --- onboarding (`NEIL_DEMO_SETUP`: fixture detection, writes only into the demo dir) -------
NEIL_DEMO_SETUP=plan launch demo; fit "$W" "$H"; sleep 0.8
shot 80-setup-plan               # first start without a config: the plan opens by itself
key Return; sleep 0.6            # Profiles: the built-in profile
key 2; sleep 0.4                 # local sessions: Enter would write exactly this key
shot 82-setup-profiles
key Return; sleep 1.2            # saved (into the demo dir): toast with undo, on to Agents
shot 86-setup-agents
key Return; sleep 0.6            # Work folders: the best detected folder is prefilled
shot 110-setup-workdirs
key Return; sleep 1.2            # saved; Repositories: detected ones, GitHub ones loading
shot 83-setup-repos
key Return; sleep 1.2            # saved; Integrations: gh / Narro state, the hub is one key away
shot 111-setup-integrations
key Return; sleep 0.6            # Notifications
shot 84-setup-notify
key Return; sleep 0.6            # Keys: bindings that shadow a built-in key
shot 112-setup-keys
key Return; sleep 0.8            # the summary
shot 85-setup-summary
stop
NEIL_DEMO_SETUP=missing launch demo; fit "$W" "$H"; sleep 0.8
sleep 0.8                        # setup opens on its own at the first page that needs you: Agents, Claude missing
shot 81-setup-claude-missing
stop
NEIL_DEMO_SETUP=empty launch demo; fit "$W" "$H"; sleep 0.8
park
shot 87-setup-empty              # plan seen before: empty fleet, badge and setup checklist
key ctrl+p; typ "setup"
shot 89-palette-setup
key Escape
stop
NEIL_DEMO_SETUP=safe launch demo; fit "$W" "$H"; sleep 0.8
shot 88-safe-mode                # two broken layers: every problem, quick fix where certain
stop
NEIL_DEMO_SETUP=partial launch demo; fit "$W" "$H"; sleep 1.5
shot 98-setup-partial            # a valid file, nothing required open: the rail checklist, no overlay
stop
NEIL_DEMO_SETUP=broken launch demo; fit "$W" "$H"; sleep 1.5
shot 99-setup-repair             # an invalid file: setup opens on the repair page
key Return; sleep 1.5            # fix the first problem; the next one is listed
shot 79-setup-repair-next
stop
fi
if [[ -z "$ONLY" || "$ONLY" == pick ]]; then
# --- picking folders and repositories (onboarding §12; fixed demo answers) ---------------
NEIL_DEMO_SETUP=plan launch demo; fit "$W" "$H"; sleep 0.8
key Return; key 2; key Return; sleep 1.2; key Return; sleep 0.6   # local; Work folders
key b; sleep 1.0                 # browse: the demo's picker answers ~/clients/acme
shot 92-setup-workdirs-browse
key a; typ "~/s"                 # type a path: folder completions under the box
key Down; sleep 0.4
shot 93-setup-workdirs-complete
key Escape; key Return; sleep 1.5   # saved; repositories: local rows, then GitHub ones
shot 94-setup-repos-github
stop
NEIL_DEMO_SETUP=nogh launch demo; fit "$W" "$H"; sleep 0.8
key Return; sleep 0.6; key Return; sleep 0.6; key Return; sleep 0.6; key Return; sleep 1.2
shot 97-setup-repos-no-gh        # gh not logged in: local rows and how to sign in
stop
launch demo; fit "$W" "$H"; sleep 0.8
key ctrl+k; typ "api"; sleep 1.2 # configured matches at once, then the background search
park
shot 95-new-session-repo-search
key Return; key Return; typ "Fix the flaky test"; key Return; sleep 1.0   # spawn: remembered
key ctrl+k; sleep 0.8
park
shot 96-new-session-repo-recent  # the last pick comes first, tagged recent
key Escape
# The prompt is a real editor: soft wrap at the dialog width, caret and selection.
key ctrl+k; typ "api"; key Return; key Return; sleep 0.6
typ "Rework the login flow so that a failed password attempt never reveals whether the account exists, rate limit by address and by account, and add a regression test for each path"
key shift+Return; typ "Second paragraph: keep the existing error copy and update the docs."
park
shot 144-new-session-long-prompt # wrapped lines inside the box, the caret on the second paragraph
key shift+Home                   # select back to the start of the visual line
park
shot 145-new-session-selection   # highlighted selection with contrast text, caret at its end
key Escape
stop
fi
if [[ -z "$ONLY" || "$ONLY" == integrations ]]; then
open_hub() { key ctrl+6; sleep 1.2; for _ in 1 2 3 4 5 6 7; do key j; done; key Return; sleep 1.5; }   # Ctrl+, opens Settings
# --- integrations hub (`NEIL_DEMO_INTEGRATIONS`: fixed reports, fake tests and writes) ------
NEIL_DEMO_INTEGRATIONS=mixed launch demo; fit "$W" "$H"; sleep 1.0
park
open_hub   # the hub from Settings → Integrations: worst first, header counts
shot 100-integrations-hub
key Escape; key ctrl+p; typ "connect github"; key Return; sleep 1.0
key t; sleep 1.2                 # connected: what was found and where, then the live test
shot 101-integration-connected
key Escape; key Escape
key ctrl+p; typ "connect anu"; key Return; sleep 1.2   # focus on the missing token
typ "two words"                  # masked; a value with spaces is refused while typing, with the reason
shot 102-integration-token
key Escape; key Escape
key ctrl+p; typ "connect browser checks"; key Return; sleep 1.0
key t; sleep 1.2                 # error: the problem, why, the fix command; the failed test
shot 103-integration-error
key Escape; key Escape
key ctrl+t; sleep 0.6; key Return; sleep 1.2   # the list in the light theme (Settings still on Integrations)
shot 104-integrations-light
key Escape; key ctrl+t; sleep 0.6
key ctrl+p; typ "connect"        # every integration from the palette
shot 105-palette-connect
key Escape
stop
fi
if [[ -z "$ONLY" || "$ONLY" == search ]]; then
# --- search everything: the palette lists PRs, Feed, Diary and learnings with the commands --
launch demo; fit "$W" "$H"; sleep 2.0
park
key ctrl+p; typ "snapshots"; sleep 2.0
shot 170-palette-search-learning   # a learning, tagged `learning`; Enter shows the Diary
key Escape
key ctrl+p; typ "fix"; sleep 2.0
shot 171-palette-search-mixed      # commands and sessions first, then PR / feed / diary rows
key Return; sleep 1.5
shot 172-palette-search-opened     # Enter navigates: the view, its list filtered to the hit
stop
fi
if [[ -z "$ONLY" || "$ONLY" == nav ]]; then
# --- the six views (`neil demo` seeds every one; view switching: docs/UX.md "Views") ---------
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+3; sleep 1.5
key Tab; sleep 1.2              # Tab: next view (Ledger), shift+Tab goes back
key ctrl+p; typ "feed"; sleep 0.8
shot 120-palette-views           # the palette lists the views as "go to" commands
key Escape
key ctrl+1; sleep 1.0
key ctrl+comma; sleep 1.2        # Settings
shot 121-settings-by-chord
stop
fi
if [[ -z "$ONLY" || "$ONLY" == prs ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+2; sleep 1.8
shot 122-prs                     # needs me / waiting / mine, not from Neil / review requested
key j; sleep 0.8
shot 123-prs-detail
key f; sleep 1.5                 # fix CI on my own PR: the wizard opens on the repository's next open step
shot 157-prs-fix-ci-wizard
key Return; sleep 1.0            # take the default place (local or cloud is the user's choice here)
shot 158-prs-fix-ci-task         # the task step holds the text GitHub gave: read it, edit it, Enter starts
stop
fi
if [[ -z "$ONLY" || "$ONLY" == watch ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+2; sleep 1.8
key m; sleep 0.8                 # watched filter: All -> Mine
key m; sleep 0.8                 # Mine -> Others
key m; sleep 0.8                 # back to All
shot 280-prs-watched             # watched label: others' and mine, ready or why not (demo data)
key ctrl+shift+a; sleep 1.0
shot 281-prs-approve-all-confirm # approve all: count + titles, ready and not mine only
key Escape; sleep 0.6
for _ in $(seq 12); do key j; done  # the first watched row (headers count): ready, not mine
key space; sleep 0.6
key j; key j; sleep 0.6          # not ready (changes requested): marked, then skipped
key space; sleep 0.6
key alt+a; sleep 1.0
shot 282-prs-approve-selected-confirm # marked: one to approve, one skipped with its reason
key Escape; sleep 0.6
stop
fi
if [[ -z "$ONLY" || "$ONLY" == feed ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+3; sleep 1.8
key j; sleep 0.8
shot 124-feed                    # one row per subscription event, unread first
key space; sleep 0.8; key j; key space; sleep 0.8   # Space: mark read and move on
shot 125-feed-read
stop
fi
if [[ -z "$ONLY" || "$ONLY" == updates ]]; then
launch demo; fit "$W" "$H"; sleep 2.5
park
shot 260-updates-closed          # top-bar chip "updates N": workflow results and subscription events not read
key shift+u; sleep 1.0
shot 261-updates-open            # the drawer: failed / ok / running runs and subscription events, newest first
key Escape; sleep 0.6
key j j j; sleep 1.5             # to "Paginate list endpoints" (STUCK): a run's claude step started it
key bracketright bracketright; sleep 0.8   # page the inspector down to the result
shot 262-updates-session-result  # the selected session was started by a run: its result under "Workflow results"
key shift+u; sleep 0.8
key f f f; sleep 0.8             # filter: all → workflows → subscriptions → routines
shot 263-updates-routines        # one row per cloud routine (demo data): last run, run count, freshness line
stop
fi
if [[ -z "$ONLY" || "$ONLY" == artifacts ]]; then
launch demo; fit "$W" "$H"; sleep 2.5
park
key ctrl+p; typ "Rotate auth"; key Return; park; sleep 1.2
key bracketright; sleep 0.8      # page the inspector down past Vitals and Session
shot 270-artifacts-closed        # inspector block "Artifacts" after Pull request: the session's published / linked pages
key shift+w; sleep 1.0
shot 271-artifacts-open          # the drawer: newest first, published / linked, local / cloud, session, age; note and "as of"
key space; sleep 1.2             # the newest row is a published local markdown file: quick look as plain text
shot 272-artifacts-quicklook
stop
fi
if [[ -z "$ONLY" || "$ONLY" == cloud ]]; then
# --- opt-in cloud status layer: discovered rows, subagent leaves, true vs inferred child ------
launch demo; fit "$W" "$H"; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
if [[ "$ONLY" == cloud ]]; then
  shot 02-fleet
  pick "Rotate auth"; key 1; sleep 1.2   # answer the card first, as the full run does
  sleep 3.5; key h; sleep 0.4; shot 33-subtree-folded; key l   # past the 3 s "moved" tint
fi
pick "Split the router mod"      # busy root: children (true + inferred) and two subagent leaves
shot 141-cloud-tree              # Explore (running) and Plan (done, dimmed) leaves under the root
pick "Port the router"           # the true child: its Branch row names the parent by status ref
shot 142-cloud-child-inspector
pick "Fix the import"            # same branch, no status ref: parent stays inferred
shot 143-cloud-inferred-inspector
pick "Retry with jitter"; key h; park
shot 147-tree-parent-folded      # h on a parent: children fold into it (+N)
key h; park
shot 148-tree-group-folded       # h again (a root): the group folds, its header is the cursor
key l; key l                     # l: the group opens, then the parent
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
if [[ -z "$ONLY" || "$ONLY" == cloudapi ]]; then
# --- `cloud_api` source (`NEIL_DEMO_CLOUDAPI`: a seeded fleet, no claude is started) -----------
NEIL_DEMO_CLOUDAPI=1 launch demo; fit "$W" "$H"; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
pick "Migrate billing"           # running root with its two real children; waiting, failed, no-state and idle rows
shot 150-cloud-api-tree
pick "Update the webhook"        # a real child that waits for the user: state, branch and parent in the inspector
shot 151-cloud-api-child-waiting
pick "Triage the flaky"          # started on the phone, no commit and no branch yet
shot 152-cloud-api-phone-session
stop
fi
if [[ -z "$ONLY" || "$ONLY" == handoff ]]; then
# --- cloud to local hand-off (the demo's transcript reader; no claude is started) -------------
# The local terminal is a real shell: a fixed one, so the shot does not depend on this machine.
SHELL=/bin/bash NEIL_DEMO_CLOUDAPI=1 launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+p; typ "Update the webhook"; key Return; park; sleep 2.0
shot 154-cloud-asks-to-run-locally   # card in the inspector, words in the centre, usage pill on top
key shift+i; sleep 2.5                     # the needs-me queue: prompts, then "also waiting" with the cloud request card
shot 159-needs-me-queue
key Escape; sleep 0.5
key Return; sleep 3.0                # local terminal, command on the prompt line, not started
shot 155-cloud-local-terminal
key ctrl+u; typ "echo 'schema 4.2.0 regenerated: 38 endpoints'"; key Return; sleep 1.0
key ctrl+Return; sleep 1.5
shot 156-cloud-result-preview        # the exact text that would leave the machine
key Escape
stop
fi
if [[ -z "$ONLY" || "$ONLY" == ledger ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+4; sleep 1.8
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
# --- charts: inline strips (PRs, Feed, Ledger) and the Charts overlay (docs/CHARTS.md) -------
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+4; sleep 1.8
shot 173-ledger-charts           # tokens per hour and cost per day above the ledger detail
key ctrl+2; sleep 1.8
shot 174-prs-charts              # opened / merged per day, CI pass rate, time to merge
key ctrl+3; sleep 1.8
DISPLAY=$DISP xdotool mousemove 900 160; sleep 0.8   # hover: the readout shows the bucket's values
shot 175-feed-charts             # events per hour and the plugin's log levels (tsuga-metrics)
park
key ctrl+p; typ "charts"; key Return; sleep 1.2
key l l l; sleep 0.6             # keyboard cursor: h/l move it, j/k pick the chart
shot 176-charts-overlay
key Escape; key ctrl+t; sleep 0.6   # light theme
key ctrl+p; typ "charts"; key Return; sleep 1.2
key j j; sleep 0.6
shot 177-charts-overlay-light
stop
fi
if [[ -z "$ONLY" || "$ONLY" == sidebar ]]; then
# --- sidebar: Claude slash commands of a live local session (docs/design/right-sidebar.md 3.4) ---
launch demo; fit "$W" "$H"; sleep 1.0
key ctrl+p; typ "Paginate list"; key Return; park   # "Paginate list endpoints": live (fake terminal), Claude
sleep 1.5
shot 190-inspector-vitals        # right-sidebar 3.1: activity strip, context bar, tokens sparkline above the session card
key ctrl+p; typ "/"; sleep 1.2
shot 191-slash-picker            # the commands of the session: built-in, project, user
key Escape; key ctrl+p; typ "/review"; key Return; sleep 1.0
shot 192-slash-args              # /review takes an argument: the prompt is filled, the hint is on the label
key Escape; sleep 0.6
key ctrl+p; typ "/clear"; key Return; sleep 1.0
shot 193-slash-confirm           # /clear cannot be undone: asked first
key Escape
stop
fi
if [[ -z "$ONLY" || "$ONLY" == slack ]]; then
# --- slack: post a root message and its first thread reply (docs/SLACK_THREADS.md) ----------
launch demo; fit "$W" "$H"; sleep 1.5
key ctrl+p; typ "Post to Slack"; key Return; sleep 1.0
typ "#team-dev"; key Tab; key ctrl+a; typ "@Claude CI is red on PR 12, please look"; key Tab
key ctrl+a; typ "Details: the build job fails in crate neil-ui; last green commit was a1b2c3d."; sleep 0.8
shot 220-slack-thread-dialog      # channel, short root, thread details; nothing is sent yet
key Return; sleep 1.2
shot 221-slack-thread-partial     # demo: root posted, reply failed; r retries the reply only
stop
fi
if [[ -z "$ONLY" || "$ONLY" == attach ]]; then
# --- attachments (docs/ATTACHMENTS.md): a live local session names an image it wrote ---------
convert -size 960x540 gradient:'#1e3a5f'-'#3b82c4' -fill white -font DejaVu-Sans -pointsize 54 \
  -gravity center -annotate +0-40 'expiry tests: coverage 87%' -pointsize 28 -annotate +0+40 'auth crate, 57 new lines' \
  "$TMP/coverage.png"
convert -size 800x480 xc:'#f3f4f6' -fill '#ffffff' -draw 'rectangle 40,40 760,440' -fill '#dc2626' \
  -font DejaVu-Sans -pointsize 30 -annotate +80+120 'Error: token expired' "$TMP/login-error.png"
NEIL_DEMO_ATTACH="$TMP/coverage.png" launch demo; fit "$W" "$H"; sleep 1.0
key ctrl+p; typ "Add token expiry"; key Return; park
sleep 2.0
DISPLAY=$DISP xclip -selection clipboard -t image/png -i "$TMP/login-error.png"
key ctrl+p; typ "Attach the clipboard image"; key Return; sleep 1.5
key ctrl+p; typ "Attach the clipboard image"; key Return; sleep 1.5; park
shot 210-attach-chips            # two images staged above the terminal; the strip below shows what the session wrote
key t; key Return; sleep 1.0; key Escape; park   # Enter in the terminal sends the paths first: the chips go
shot 211-image-strip
click 420 815; sleep 1.5
shot 212-image-view              # a click on a preview opens the large view (made off the UI thread)
key Escape
stop
fi
if [[ "$ONLY" == stage || "$ONLY" == stage-other ]]; then
if [[ "$ONLY" == stage ]]; then
# --- stage layout, phase 1: the Line and the classic center pane (demo data) -----------------
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
shot 300-stage-skeleton
stop
# --- stage phase 7: hosted Triage on the queue head (spec §6.2, §6.5, §9.7, §17) ----------------
# The keys are the ones each state needs, in one run: the ask on the head,
# a stray text key (lock card), Esc to unlock, `y` (selected, not sent),
# then Enter and Esc (handled). Demo data only; no demo switch is needed for these states.
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
for _ in $(seq "$STAGE_STUCK_DOWNS"); do key Down; done; sleep 1.0
shot 346-stage-triage-stuck      # warn head with STUCK, reason card, failing output, no answer keys
stop
# --- stage phase 8: a watched ask (spec §7, §7.2; demo data only) -----------------------------------
# NEIL_DEMO_WATCHED=1 puts "Rotate auth tokens" (a claude.ai session: last message, recap, PR #482,
# checks, commits; attach offered) at the queue head; Down steps through "Port retry queue" and
# "Dark mode" (no question stored, attach off). The keys are Neil's; nothing is sent anywhere.
NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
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
NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
key Return; sleep 1.5            # open the head's page: it is set aside and the next item comes
shot 332-stage-after-hand-off    # notice `opened … set aside 10 min   Ctrl+Z put back`, Set aside in the right column
stop
# NEIL_DEMO_CLOUD_DOWN=1: the cloud's last good read is 6 min old and no newer one comes (row 6).
NEIL_DEMO_CLOUD_DOWN=1 NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
shot 333-stage-cloud-not-checked # head note `cloud state 6m old`, Line chip `stale: cloud 6m`, `oldest ≥`
stop
# NEIL_DEMO_HANDOFFS=1: the demo's first state has two hand-offs of the past (the stage's own maps,
# seeded with the first board read): "Rotate auth tokens" opened 10 min ago and still waiting (back in
# the queue with `opened 10m ago · still waits`, on the stage) and "Dark mode" opened 100 s ago (the row
# of Set aside).
NEIL_DEMO_HANDOFFS=1 NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 3.5
park
shot 334-stage-opened-still-waits
stop
# "Sync the changelog": a session found on GitHub only (no claude.ai link), stuck through a failed check.
NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
STAGE_NOLINK_DOWNS=${STAGE_NOLINK_DOWNS:-3}   # it is the 4th item of the queue (Rotate auth tokens, Dark mode, Port retry queue)
for _ in $(seq "$STAGE_NOLINK_DOWNS"); do key Down; sleep 0.6; done; sleep 1.0
shot 335-stage-no-link           # card "Neil found this session on GitHub only…", Shift+O, no Enter / Alt+Enter
stop
# 380 (task 8.5; 349 is the lens title row of phase 10b): "Port retry queue" failed on claude.ai (the 3rd item of the queue): the card with the
# status detail as the reason, `Alt+Enter` and `f`; evidence in Activity, Changed, Checks and Commits.
NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
STAGE_FAILED_DOWNS=${STAGE_FAILED_DOWNS:-2}
for _ in $(seq "$STAGE_FAILED_DOWNS"); do key Down; sleep 0.6; done; sleep 1.0
shot 380-stage-watched-stuck     # warn head STUCK, card FAILED ON CLAUDE.AI with the reason, Alt+Enter, f
stop
# 337 (task 8.6): the watch pane. "Add request tracing" is a watched session that works (not in the queue):
# Alt+S opens the Sessions lens, `/` and the filter word pick the row (`request`: the one match; `tracing` also
# finds rows of the phase 10b lens by their text), Down goes to the list, Enter opens it as a
# Focus stage: strip, state block, Activity, Changed, and the side with Checks, Facts, State today.
NEIL_DEMO_WATCHED=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+s; sleep 0.8; key j; sleep 0.4   # the peek follows after 120 ms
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+g; sleep 0.8
key slash; typ "here"; key Down; sleep 1.0
shot 350-stage-filter-here
stop
# 351: the PR lens (Alt+R), its first ready row selected.
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+r; sleep 1.0
shot 351-stage-lens-prs
stop
# --- stage phase 12: the menu with its band (spec §9.6, §8.2; task 12.3) -------------------------
# 312: a session opened from the Sessions lens is a Focus stage; the strip names the oldest ask that
# waits. `,` opens the menu: the find field, the band (boxed kind, title, repo, age, `+n more`, and
# the strip's two chords `Ctrl+Shift+L look` · `Ctrl+Shift+N not now`), then the map.
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+v; sleep 1.5
shot 320-stage-focus-split
stop
# 324: 1920 wide has room for three panes: the ask, then two more items opened from the Queue lens
# of each new pane (Down to the next row, Enter opens it in that pane).
start_x 1920 1080
WSIZE=1920x1080 NEIL_LAYOUT=stage launch demo; fit 1920 1080; sleep 2.0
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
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
WSIZE=1600x900 NEIL_LAYOUT=stage launch demo; fit 1600 900; sleep 2.0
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
WSIZE=1920x1080 NEIL_DEMO_FLEET=2000 NEIL_LAYOUT=stage launch demo; fit 1920 1080; sleep 4.0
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
WSIZE=1024x768 NEIL_DEMO_FLEET=2000 NEIL_LAYOUT=stage launch demo; fit 1024 768; sleep 4.0
park
key alt+s; sleep 1.0; key j; sleep 2.5
shot 347-stage-lens-sessions-1024
stop
start_x "$W" "$H"
# phase 15.5: setup and safe mode hosted on the stage (same demo switches as 87 and 88).
NEIL_DEMO_SETUP=missing NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 1.5
park
shot 352-stage-setup             # "No sessions yet." and the setup checklist in the stage frame
stop
NEIL_DEMO_SETUP=safe NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 1.5
shot 353-stage-safe-mode         # the NEIL pane: banner, every problem, the keys; `o` open the fix
stop
# 343 (task 15.1): the Workflows lens (Alt+O): Enter opens the first workflow's runs, Enter its first
# run's steps, so the output of the first step shows in the centre.
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
key alt+o; sleep 1.0
key Return; sleep 0.8; key Return; sleep 1.0
shot 343-stage-lens-workflows
stop
# 344 (task 15.3): the cancel window. NEIL_DEMO_SEND_DELAY=30 writes `stage_send_delay_s = 30` to the demo's
# prefs; `y` selects on the head ask, Enter starts the window, so the card shows "Sending … at hh:mm:ss".
NEIL_DEMO_SEND_DELAY=30 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
sleep 1.0
key y; sleep 0.8
key Return; sleep 1.5
shot 344-stage-cancel-window
stop
# 345 (task 15.4): the wide stage at 1920x1080: the Triage pane with the up-next column and the fleet table.
start_x 1920 1080
WSIZE=1920x1080 NEIL_LAYOUT=stage launch demo; fit 1920 1080; sleep 2.5
park
shot 345-stage-triage-wide-1920
stop
start_x "$W" "$H"
fi
# --- stage phase 14: the other queue kinds (spec §6.1, §6.3, §17 rows 8, 9, 16, 17; demo data only) ---
# ONLY=stage-other takes only these. The queue of the plain demo is: ask, stuck, stuck, run
# (release-notes), ask, then the PRs 301, 302, 303 and 88; `Down` n times shows the n-th of them (each
# Down sets the one it leaves at the end). NEIL_DEMO_NEIL=1 puts two Neil items and a config change in front.
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3 4 5; do key Down; done
shot 326-stage-triage-pr           # PR 301 to approve: ready card, description, first files, checks; `You opened 0 of 23 files.`
key d; for _ in 1 2 3 4; do key Next; done; key d   # the diff view, four files paged to, back to the evidence
key shift+a; sleep 1.0
shot 327-stage-approve-confirm     # the confirm over the pane: pinned to the head, `You opened 4 of 23 files.`, Ctrl+Enter accept
stop
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3 4 5 6 7; do key Down; done
key shift+a; sleep 1.0
shot 328-stage-approve-refused     # PR 303 (changes requested): `Not approved` card with the gate's reason; nothing was sent
stop
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
for _ in 1 2 3; do key Down; done
shot 329-stage-triage-run          # the failed run: steps and output; run facts, sessions started; Shift+R rerun, l log, o
stop
NEIL_DEMO_NEIL=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 3.0
park
shot 341-stage-two-neil-items      # head `1 of 2 Neil items`, what is wrong, the other Neil item, `10 others wait`, the last-known fleet, the fix
for _ in 1 2 3 4 5; do key Down; done
shot 340-stage-triage-config       # the change by Claude: the diff, the keep or discard card; k keep, Shift+X discard..., d diff
stop
# 342: a cloud session asks to run a command locally (the handoff demo): Shift+S opens the confirm, the command is pasted, never run.
SHELL=/bin/bash NEIL_DEMO_CLOUDAPI=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 3.0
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
if [[ "$ONLY" == stage || "$ONLY" == stage-edge ]]; then
FLIP="$TMP/flip"
NEIL_DEMO_QUEUE=clear NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
shot 304-stage-all-clear          # row 1: `Clear`, "Nothing needs you.", what is moving now, start chips
stop
NEIL_DEMO_FLIP_FILE="$FLIP" NEIL_DEMO_FLIP=elsewhere NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0                        # past the focus hold
key y; sleep 0.8                 # a selection is drawn on the head ask
: >"$FLIP"; sleep 2.0            # the session's own terminal answers it
key Return; sleep 1.0            # Enter on the selection: nothing is sent
shot 305-stage-answered-elsewhere # row 11: "Answered elsewhere. Nothing was sent from here."
stop
rm -f "$FLIP"
NEIL_DEMO_FLIP_FILE="$FLIP" NEIL_DEMO_FLIP=question NEIL_DEMO_SEND_DELAY=30 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
sleep 1.0
key y; sleep 0.8
key Return; sleep 1.0            # the answer waits in the cancel window
: >"$FLIP"; sleep 2.5            # the question on the screen changes meanwhile
key Return; sleep 1.0            # Enter, "send now": the window finds another question and sends nothing
shot 306-stage-not-sent          # row 13: "Not sent — the question on the screen changed…", selection cleared, no advance
stop
rm -f "$FLIP"
NEIL_DEMO_QUEUE=filtered NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 3.0   # starts with the Work profile filter on
park
shot 309-stage-filtered           # row 2: `Filtered`, "Nothing in Work needs you.", the warn card for what Personal holds
stop
NEIL_DEMO_ALL_DOWN=1 NEIL_DEMO_QUEUE=clear NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 3.0
park
shot 310-stage-stale              # row 4: `Stale`, "Cannot check anything", the sources' reasons, answer keys off, `r`
stop
NEIL_DEMO_QUEUE=long NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
shot 371-stage-long-question      # §6.2: a long question cut at 3 lines, seven numbered options
stop
NEIL_DEMO_QUEUE=one NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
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
NEIL_DEMO_QUEUE=unknown NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
shot 374-stage-unknown-screen     # an ask Neil could not read: its own words, no question text, no answer keys
stop
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
key ctrl+shift+space; sleep 1.0; typ "mute notif"; key Down; key Return; sleep 1.0
park
shot 375-stage-notifications-muted # the Line chip `notifications: muted` (until restart)
stop
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
key alt+s; sleep 1.2; key bracketright; key c; sleep 1.0; park
shot 379-stage-lens-group-folded   # §12.4 `c`: the group head folded (▸, counts), selected; `c unfold` in the action row
stop
NEIL_DEMO_TOLD=1 NEIL_DEMO_QUEUE=clear NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 8.0
park
shot 376-stage-storage-untested   # two Neil items: data may not be saved (disk full) and an untested Claude version
stop
NEIL_DEMO_ALLOW=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
park
key ctrl+shift+space; sleep 1.0; typ "allow rules"; key Down; key Return; sleep 2.0
shot 377-stage-allow-rules        # the Allow rules lens: the suggestion with its evidence (3 asks in 3 sessions over 2 days)
stop
NEIL_DEMO_MISSED=3 NEIL_DEMO_QUEUE=clear NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
sleep 4.0   # the demo reports the window away (2 s) and back
park
shot 378-stage-away-digest        # all clear with "3 notifications while you were away"
stop
# 373: NEIL_DEMO_QUEUE=ended: the process of a hosted session ended (the fake backend's own exit path). Its
# row in the Sessions lens says "Ended ok after …" with the next steps (row 23). `Enter` on it shows the
# pane with "This terminal ended …" (row 24); the backend drops the screen at exit, so that grid is empty.
NEIL_DEMO_QUEUE=ended NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.5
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
if [[ "$ONLY" == stage || "$ONLY" == stage-sizes ]]; then
stage_at() { # name width height: the queue head at that size
  local name=$1 w=$2 h=$3
  start_x "$w" "$h"
  WSIZE="${w}x${h}" NEIL_LAYOUT=stage launch demo; fit "$w" "$h"; sleep 2.5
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
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
for _ in $(seq 10); do key ctrl+equal; done; sleep 1.0; park
shot 365-stage-triage-zoom-200       # 1440 at 200 %: the compact class of 720 logical px
stop
NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
key ctrl+t; sleep 1.0; park
shot 366-stage-triage-light
key alt+s; sleep 1.2; park
shot 367-stage-lens-sessions-light
key Escape; sleep 0.6; key ctrl+shift+space; sleep 1.0
shot 368-stage-menu-light
stop
start_x 1920 1080
WSIZE=1920x1080 NEIL_DEMO_FLEET=2000 NEIL_LAYOUT=stage launch demo; fit 1920 1080; sleep 4.0
park
shot 369-stage-triage-2000-1920      # the Line and the queue head with 2,000 sessions
stop
start_x "$W" "$H"
NEIL_DEMO_INTRO=1 NEIL_LAYOUT=stage launch demo; fit "$W" "$H"; sleep 2.0
park
shot 370-stage-first-run-card        # §9.7: old keys and new ones, once; Esc closes it
stop
fi
# --- stage phase 16.8: classic | stage composites of the same demo state (ONLY=stage-compare) ---
# Left: NEIL_LAYOUT=classic, right: NEIL_LAYOUT=stage, same binary and demo data, at 1024, 1440
# (dark and light) and 1920 with 2,000 sessions. Written to docs/design/redesign/before-after/.
if [[ "$ONLY" == stage-compare ]]; then
mkdir -p "$TMP/before" "$TMP/after"
pair() { # name width height light(0/1) [VAR=value...]
  local name=$1 w=$2 h=$3 light=$4 lay kv; shift 4
  for kv in "$@"; do export "${kv?}"; done
  for lay in classic stage; do
    start_x "$w" "$h"
    WSIZE="${w}x${h}" NEIL_LAYOUT=$lay launch demo; fit "$w" "$h"; sleep 3.0
    if [[ "$light" == 1 ]]; then key ctrl+t; sleep 1.0; fi
    park
    if [[ "$lay" == classic ]]; then DISPLAY=$DISP import -window root "$TMP/before/$name.png"
    else DISPLAY=$DISP import -window root "$TMP/after/$name.png"; fi
    stop
  done
  for kv in "$@"; do unset "${kv%%=*}"; done
}
pair 20-start-1440 1440 900 0
pair 21-start-1024 1024 768 0
pair 22-start-light 1440 900 1
pair 23-fleet-2000-1920 1920 1080 0 NEIL_DEMO_FLEET=2000
start_x "$W" "$H"
BEFORE="$TMP/before" AFTER="$TMP/after" DEST=docs/design/redesign/before-after \
  LBEFORE="CLASSIC" LAFTER="STAGE" TITLE="Stage layout: classic and stage, same demo state" \
  INTRO="Left: \`NEIL_LAYOUT=classic\`. Right: \`NEIL_LAYOUT=stage\`. Same binary, demo data only. From \`ONLY=stage-compare scripts/ui-shots.sh\` (phase 16.8)." \
  scripts/before-after-compose.sh
fi
if [[ -z "$ONLY" || "$ONLY" == rail ]]; then
# --- rail: user groups with state bars and sparklines, search, Move to group, drag -----------
launch demo; fit "$W" "$H"; sleep 2.0
park
shot 180-rail-groups             # "Auth epic" and "Billing": state bars, 24 h token sparklines
key slash; typ "#479"; sleep 1.0
shot 181-rail-search             # fuzzy search over title, repo, branch, #PR, group, output
key Return; sleep 0.6
key Escape; sleep 0.6
key shift+g; sleep 1.0
shot 182-rail-move-to            # "Move to group…": the list of groups, plus "New group…"
key Escape; sleep 0.6
# 183-rail-drag is not scripted: xdotool pointer moves do not arm the rail's drag under
# Xvfb (it only selects text); the drag is covered by tests/groups.rs.
park
key ctrl+t; sleep 1.0            # light theme
shot 184-rail-groups-light
stop
fi
if [[ -z "$ONLY" || "$ONLY" == diary ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+5; sleep 1.8
shot 130-diary                   # weeks, days and sessions with their topic and summary
key j; key l; key j; sleep 0.8   # day, into the detail, second session
key shift+t; sleep 1.0
shot 131-diary-topic-prompt      # the prompt for an area / topic (new ones are created)
key Escape; sleep 0.6
key shift+l; typ "Keep handlers under 40 lines"
shot 132-diary-learning-prompt
key Escape; sleep 0.6
key shift+m; sleep 1.5
shot 133-memory-overlay          # read-only: CLAUDE.md and Claude's memory files
key Escape; sleep 0.6
key v; sleep 1.0
shot 134-diary-topics            # the same sessions by area / topic
stop
fi
if [[ -z "$ONLY" || "$ONLY" == settings ]]; then
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+6; sleep 1.8
shot 136-settings                # the sections of the config; the demo edits a file in its own dir
key j; key j; key Return; sleep 0.8
shot 137-settings-entries
key Return; sleep 0.8; key Return; sleep 1.0   # fields; edit the first one
typ "xy"
shot 138-settings-edit           # the draft is checked while you type
key Return; sleep 1.2
shot 139-settings-draft          # "1 change" on the tab and the section; Ctrl+S writes the file
key ctrl+s; sleep 2.5
key ctrl+z; sleep 2.5            # undo the last save
shot 140-settings-undo
stop
fi
if [[ -z "$ONLY" || "$ONLY" == feedback ]]; then
# --- "Send feedback to Neil" (the demo's fixed environment facts; no browser is started) ----
launch demo; fit "$W" "$H"; sleep 1.0
park
key ctrl+p; typ "send feedback"
shot 230-palette-feedback
key Return; sleep 1.5            # the empty dialog: kind, title, details, preview with the environment
shot 231-feedback-empty
typ "Palette loses focus after Esc"; key Tab
typ "Open the palette, press Esc twice. Mail me at jane@example.com, see /home/jane/work/app."
key Tab; key Tab; sleep 0.8      # focus on the send button; the preview shows what was hidden
shot 232-feedback-filled
key Escape
# AI drafting (the demo's fixed draft stands in for the model): a short note, then Ctrl+G
key ctrl+p; typ "send feedback"; key Return; sleep 1.5
key Tab; key Tab; typ "palette loses focus after Esc"
key ctrl+g; sleep 2.0            # title and details written, "Drafted by AI" note, still editable
shot 233-feedback-ai-draft
key Escape
# An agent's draft waits in the needs-me queue; opening it fills the dialog for review
key shift+i; sleep 0.8
shot 234-feedback-queue
click 720 690; sleep 2.0         # the "Feedback draft from ..." row
shot 235-feedback-agent-draft
key Escape
stop
fi
if [[ -z "$ONLY" || "$ONLY" == redesign ]]; then
# --- round-3 rail on `NEIL_DEMO_FLEET=<n>` (n extra synthetic sessions, see demo.rs) --------
WSIZE=1280x800 NEIL_DEMO_FLEET=63 launch demo; fit 1280 800; sleep 2.0
park
shot 240-rail-rows               # sections, ready line, group heads, fold lines, last line
key g; sleep 0.6
shot 242-rail-sections           # `g`: first waiting row selected
stop
WSIZE=1280x800 NEIL_DEMO_FLEET=200 launch demo; fit 1280 800; sleep 3.0
park
shot 243-rail-200-budget         # 200 extra sessions: the rail stays within its row budget
stop
# Table views: `j`/`k` walk every rail line (section heads, ready line, group heads, folds).
# ASSUMPTION (63 fleet: 5 needs rows, 4 stuck rows, groups Auth/Billing, folds acme/api first,
# acme/docs second): stops are the NEEDS YOU head, 5 needs rows, the STUCK head, 4 stuck rows,
# the ready line (11 steps), 2 group heads + rows, then the fold lines (16 = acme/api group head, whose table lists its quiet sessions). Counts come from the demo data (seeds + 63-fleet mix); if the
# demo mix changes, adjust the TABLE_* step counts.
TABLE_READY=${TABLE_READY:-11}   # steps from the NEEDS YOU head to the ready line
TABLE_FOLD=${TABLE_FOLD:-16}     # steps from the NEEDS YOU head to a quiet fold line
WSIZE=1280x800 NEIL_DEMO_FLEET=63 launch demo; fit 1280 800; sleep 2.0
park
key k; sleep 0.6                 # the start selection is the oldest waiting row (WP10): one step up is the NEEDS YOU head
shot 250-table-waiting
for _ in $(seq "$TABLE_READY"); do key j; done
shot 251-table-ready
for _ in $(seq $((TABLE_FOLD - TABLE_READY))); do key j; done
shot 249-table-fold
key l; sleep 0.6                 # `l` opens the group and its quiet fold for this run
shot 244-rail-folds
stop
fi
if [[ -z "$ONLY" || "$ONLY" == info ]]; then
# --- session info panel (`NEIL_DEMO_INFO`: "Paginate list endpoints" printed `/context`) ----
NEIL_DEMO_INFO=1 launch demo; fit "$W" "$H"
click 120 252; park; sleep 1.0   # live session with a PR (7 failing checks) and a /context report
key shift+s; sleep 1.0
shot 90-session-info             # environment, context bar + legend, connectors (—), the PR
key shift+s; key ctrl+p; typ "session info"
shot 91-palette-info             # the same panel from the palette
stop
fi
if [[ -z "$ONLY" || "$ONLY" == redesign ]]; then
# --- UI redesign round 3 (docs/design/ui-redesign/round-3.md §7), 1280 x 800, demo data -----
# WP2/WP9/WP12 brief shots run on `NEIL_DEMO_BRIEF` (Paginate: cloud row with failed CI; the
# local "Fix flaky upload test" has ended). Other packages add their shots (240-259) here.
start_x 1280 800
WSIZE=1280x800 NEIL_DEMO_BRIEF=1 launch demo; fit 1280 800; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
pick "Fix the import"            # owner's case: cloud, watch-only, quiet, 12 commits, no PR
shot 241-brief-cloud-quiet
sleep 1.0                        # WP6: the detail loader fills RECAP, COMMITS, FILES (demo lists)
shot 247-brief-commits-files
pick "Port the router"           # WP6: the compare call answered 403: one yellow block names it
sleep 1.0
shot 248-brief-block-failed
pick "Paginate list"             # CI failed on #479: checks first, what fix CI sends
shot 253-brief-ci-failed
pick "Fix flaky upload"          # ended local session: result, next steps, scrollback
shot 259-brief-exited-local
stop
WSIZE=1280x800 NEIL_DEMO_CLOUDAPI=1 launch demo; fit 1280 800; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
pick "Triage the flaky"          # a cloud session asks: Neil cannot send the answer here
shot 245-brief-question
stop
WSIZE=1280x800 launch demo; fit 1280 800; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
pick "Rotate auth"; sleep 1.0
key 1; sleep 0.8                 # D1: the digit selects; nothing is sent until Enter
shot 246-brief-question-selected
stop
# WP8/WP10: the start view of the 63 fleet: oldest waiting row selected, "since you left",
# the other profile's waiting count in the top bar, source ages in the footer.
WSIZE=1280x800 NEIL_DEMO_FLEET=63 launch demo; fit 1280 800; sleep 2.0
park
shot 254-start-since-you-left
shot 252-topbar-two-profiles
key slash; typ "no such session"
shot 255-zero                    # filter without a match
stop
# WP11: width classes and the light theme on the owner's case.
start_x 1920 1080
WSIZE=1920x1080 NEIL_DEMO_BRIEF=1 launch demo; fit 1920 1080; sleep 1.0
park
pick() { key ctrl+p; typ "$1"; key Return; park; }
pick "Fix the import"; sleep 1.0
shot 256-brief-1920              # rail 360, inspector 340, commits and files side by side
stop
start_x 1024 800
WSIZE=1024x800 NEIL_DEMO_BRIEF=1 launch demo; fit 1024 800; sleep 1.0
park
pick "Fix the import"; sleep 1.0
shot 257-brief-narrow            # rail 260, no inspector: one context line under the header
stop
start_x 1280 800
WSIZE=1280x800 NEIL_DEMO_BRIEF=1 launch demo; fit 1280 800; sleep 1.0
park
pick "Fix the import"; key ctrl+t; sleep 1.0
shot 258-brief-light
stop
start_x "$W" "$H"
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
