# UI redesign, round 1: use every pane for the decision at hand

Status: design only, 2026-12-05. No product code. Scope: desktop GUI (`crates/neil-ui/src/gui`,
`crates/neil-ui/assets/neil.css`). Builds on [sidebar.md](../sidebar.md),
[right-sidebar.md](../right-sidebar.md), [cloud-discovery.md](../cloud-discovery.md),
[cloud-api.md](../cloud-api.md). All names and numbers below are demo data.

Reference shots of the current state: `143-cloud-inferred-inspector` (the problem case),
`180-rail-groups`, `190-inspector-vitals`, `02-fleet`, `159-needs-me-queue`.

## 1. What is wrong today

Measured on the 1440x900 shots (rail 280 px, center 835 px, inspector 300 px):

| Area | Finding |
|---|---|
| Center, cloud discovered | 835 px (58 %) show 3 lines of text and 3 key hints. The facts the user wants (commits, PR, checks, recap) are in the 300 px inspector or nowhere. |
| Rail row | 280 px - dot - badge leaves about 140 px for the title: 18 characters. `DISCOVERED` costs 80 px on every row and says the same thing 50 times. |
| Rail titles | Title = `<branch> · <last subject>`; conventional-commit prefixes (`feat(cloud): …`) use the 18 characters, so rows look identical. |
| Rail order | 3 rows that need the user sit among 60 quiet ones; 35 rows are behind "↓ 35 more". Urgency is only a dot colour. |
| Top bar | Chips are counters, not controls. "63 sessions" is no decision. Filters (unread, archived, notices) are far right, unrelated to the chips. |
| Inspector | 10 equal key/value rows repeat the header (State, Status, Repo, Where, Age). "session cloud activity ×40" is noise. "No pull request tracked" is a dead end. |
| Footer | Hints only. No sync freshness, although cloud state is polled and can be minutes old. |

Root cause: **one layout for every session kind.** The layout was made for a local terminal.
A session without a terminal needs a different center, and a fleet of 63 needs a rail that
ranks, not lists.

## 2. Scenarios

What must be visible NOW, without a key press.

| # | Scenario | Must see now | Today |
|---|---|---|---|
| S1 | Morning triage, 60+ sessions changed overnight | Count and list of "needs you", then "ready for review", then failures; everything else folded | Flat tree, paged |
| S2 | One session waits for input | The question, the options, how long it has waited, one key to answer | Good for local (decision card); cloud: only a red dot |
| S3 | PR review queue (45 PRs) | PR title, checks, diff size, age; next/previous without leaving the keyboard | PRs view exists; from Sessions it is a 300 px card |
| S4 | Watch many cloud sessions | Which moved in the last 15 min, which are stuck, which finished | "DISCOVERED · 2d" on every row |
| S5 | CI fails on a session's PR | Failing check name, first error line, "fix CI" action | Problem chip in the PR card |
| S6 | Switch profile (Work / Personal) | Which profile the fleet shows, spend per profile, one key to switch | Chip "profile: Work", far right |
| S7 | Find one session among 200 | Type 3 letters, see distinct titles, Enter | Rail search works; titles do not differ |
| S8 | Local session ended | What it did, diff, PR, next step | Next-steps card exists; keep |
| S9 | Bulk clean-up (archive 30 stale cloud rows) | What is marked, total, one confirm | Marks exist; center ignores them |
| S10 | Nothing selected / app start | The fleet's state and the next action | Empty center |

## 3. Principles

1. **The center shows the best available view of the selected thing.** Terminal when Neil has
   one; otherwise a *brief* built from data Neil already holds. Never an explanation of why
   there is nothing.
2. **The rail ranks.** Attention first, quiet rows folded into one line per group. A row says
   what differs from its neighbours.
3. **Say a fact once.** Header, rail and inspector do not repeat State / Repo / Age.
4. **Chips are filters.** Every counter in the top bar scopes the rail on click / key.
5. **Constraints stay.** Flex only (no grid, no sticky, no scroll API: panes stay paged), no
   text-overflow (truncate in the view model), no per-frame work that grows with the fleet,
   all I/O on the blocking thread (never-block rule), frame view-model at 2000 sessions
   stays under 2 ms.

## 4. Layout by area

### 4.1 Top bar

```
Neil  1 Sessions 2 PRs 3 Feed 4 Ledger 5 Diary 6 Settings │ [● 3 need you] [● 45 review] [● 1 failing] [● 6 working] [63 all] │ local 9 · cloud 54 │ ⚑ filters 1 │ Work ▾  5h 62% · 7d 31%
```

* **Attention chips are a segmented filter.** Click or `Alt+1..5` scopes the rail to that
  bucket; the active chip is filled; `Esc` returns to "all". "63 sessions" becomes the "all"
  segment. New segment **failing** (PR problem: CI failed, conflict) split from "review".
* **Where toggle** `local 9 · cloud 54`: click cycles all / local / cloud.
* **One "filters" chip** holds unread only, archived, notices, muted. Shows the count of
  active filters. Opens a small list (same widget as the palette list).
* **Profile is a control at the right edge** with the spend next to it (spend belongs to the
  profile). `Ctrl+Shift+P` (existing picker). With "all profiles" the spend shows the worse one.
* Narrow window: chips drop their words first ("● 3"), then the where toggle folds into filters.

### 4.2 Left rail

Width 280 → **320 px** default (user-resizable later; stored). Three changes give titles
about 34 characters instead of 18.

```
SESSIONS                         / filter
▾ NEEDS YOU  3                              ← fixed section, never paged out
● Rotate auth tokens             asks  4m
  acme/api · cloud · Work
● Dark mode                      asks 12m
  acme/web · cloud · #91
● Fix flaky upload            stalled  2h
  acme/api · local
▾ acme/api  ▬▬▬▭  2 working · 1 review   14
● Paginate list endpoints       #479 ✓  7s
  working · cloud
● Split the router module            30m
  3 on this branch · cloud
◦ retry: cap the backoff              1h
◌ 9 quiet · cloud · newest 2d          ▸   ← fold row, one line
▾ acme/web  ▬▭▭▭  1 review              5
…
↓ 12 more  ]
```

1. **"Needs you" section on top**, built from the same bucket as the top-bar chip (needs you,
   stalled, failing CI). Sorted by waiting time, longest first. A session listed here is not
   repeated in its group. The section is outside the paged window, capped at 6 rows
   ("+N more" opens the bucket filter).
2. **No location / discovery badge.** `CLOUD`, `LOCAL`, `DISCOVERED`, `RUNNING`, `DONE` leave
   the title line. Location is a word in the sub-line ("cloud", "local"). "Discovered" is not
   a state the user acts on: a watch-only session gets a hollow dot `◦` and a dim title.
   The right end of the title line holds only what differs: PR number + check mark, the
   unread count, and the relative time. Width of that slot: fixed 64 px, right aligned.
3. **Distinct titles** (view model, `view::row_title`): strip the branch part, strip a
   conventional-commit prefix (`feat(cloud): `, `docs: `); when the group is not the repo,
   keep the scope as the first word. If a `cloud_api` title exists it wins. Truncate at the
   end with `…`, at a word boundary where one is within 4 characters.
4. **Quiet fold.** In each group, sessions that are quiet/stale/done, not pinned, not unread,
   older than `rail.quiet_after` (default 6 h) fold into one row: "◌ 9 quiet · cloud ·
   newest 2d". `Enter`/`→` unfolds for this run; stored per group like collapse. In the
   owner's case 63 rows become about 15.
5. **Sub-line carries state in words**, not repo when the group is the repo: "working ·
   cloud", "review · #479 checks ok", "quiet 2d · cloud". The needs-you section shows repo,
   because it mixes repos.
6. **Density toggle** (`Ctrl+Shift+D`, stored): comfortable 42 px two-line rows, or compact
   26 px one-line rows (dot, title, right slot). Compact shows about 30 rows at 900 px.
7. **Inferred siblings** ("same branch") collapse by default into "3 on this branch" on the
   root's sub-line; `→` unfolds. Subagent leaf rows stay as they are.
8. Group header keeps the state bar and counts, drops the sparkline when the rail is under
   300 px. Tokens sparkline per row moves to compact-off only and only for local sessions
   (cloud cost is unknown: do not draw a flat line).

### 4.3 Center: one of six views

`gui/app.rs` picks the view from the selection (`CenterKind`, pure function in `view.rs`).
All share one header line: `● title   state-chip        repo · branch · age`.

**A. Local, attached (terminal).** As today. Change: the decision card stays the first block;
the header gains the context percentage (already there) and nothing else.

**B. Local, exited.** Keep the next-steps card (`44-ended-next-steps`). Add above it a
*result strip*: exit state, duration, files changed (+/-), PR link. Scrollback below.

**C. Cloud, followable (Neil can attach or the cloud API follows it).** Brief (see D) plus a
*live block* at the top: the pending question with its options when the session asks
(`151-cloud-api-child-waiting`), else the last recap lines. `Shift+D` attach here stays the
primary action.

**D. Cloud, discovered only (the owner's case).** The **session brief** replaces the empty
page. Two columns, flex row; the inspector is hidden for this kind (§4.4), so the brief has
about 1100 px.

```
◦ Fix the import paths   [quiet 15m]                         acme/api · claude/split-router · Work
┌ NOW ────────────────────────────────────────────────┐ ┌ FACTS ───────────────────┐
│ Watching only: this session runs in the cloud.      │ │ Started   Thu 14:02      │
│ Last push 3m ago · 12 commits · no PR yet           │ │ Last push 3m ago         │
│ [Shift+O open on claude.ai] [Shift+D attach here]   │ │ Commits   12             │
│ [Ctrl+Shift+R create PR…]   [a archive]             │ │ Siblings  2 on branch    │
└─────────────────────────────────────────────────────┘ │ Tokens    unknown (cloud)│
┌ ACTIVITY  last 24 h ────────────────────────────────┐ │ Note      —              │
│ ▂▂▁ ▁▅▇▇▃ ▁▁▁▁▁▁▁▁ ▂▆▇▅  (pushes per hour)          │ │ [p pin][m mute][z snooze]│
└─────────────────────────────────────────────────────┘ │ [e note][w why]          │
┌ COMMITS  12 ────────────────────────────────────────┐ └──────────────────────────┘
│ 3m   Fix the import paths                  +42 -7   │ ┌ PULL REQUEST ────────────┐
│ 21m  Move router tests next to the module  +120 -98 │ │ none yet                 │
│ 48m  Split router into read and write      +310 -12 │ │ Branch is 12 ahead of    │
│ 1h   Add module skeleton                   +64 -0   │ │ main. [create PR…]       │
│ ↓ 8 more  ]                                         │ └──────────────────────────┘
└─────────────────────────────────────────────────────┘ ┌ SAME BRANCH ─────────────┐
┌ RECAP (claude.ai) ──────────────────────────────────┐ │ ● Split the router  30m  │
│ Split the router into two modules; tests moved.     │ │ ◦ Port router tests 20m  │
│ Open: update the docs table.                        │ └──────────────────────────┘
└─────────────────────────────────────────────────────┘
```

With a PR, the PULL REQUEST card moves to the left column, first after NOW, at full width:
stage steps, each check as a row (name, state, duration), the first failing check expanded
with its first error line and the action "fix CI" (S5; wizard exists: `157-prs-fix-ci-wizard`).

Blocks and their data:

| Block | Source | New I/O |
|---|---|---|
| NOW | row state + `session.cloud_activity` + PR tracker | none |
| ACTIVITY | commit times per hour, `chart.rs` bars | none if commit times are stored (below) |
| COMMITS | subject, time of the session's commits | **new**: discovery already reads `commits?sha=…&per_page=50`; store the newest 20 (subject redacted, time, sha7) per session in one table. +/- needs one more call per commit: leave out in the first cut. |
| RECAP | `cloud_api` recap, when the profile's reader is ok | none (`156-cloud-result-preview` path) |
| PULL REQUEST | existing PR tracker | none |
| SAME BRANCH | inferred siblings from the board | none |

The brief pages like the inspector (`inspector_page`, measured block heights); `]` / `[`.
Blocks without data are not drawn (no "none" cards, except PULL REQUEST, which carries the
"create PR" action).

**E. No selection / app start: fleet overview.** Three columns of cards, from the board that
is already built: *Needs you* (question + waiting time, `Enter` opens, `y/n` answers where
allowed), *Ready for review* (PR, checks, size), *Moving now* (sessions active in the last
15 min). Below: one line per profile (sessions, spend). `g` jumps to the first card. This is
S1 and S10; `Shift+I` inbox stays the step-through mode of the same data.

**F. Multi-select (marks).** The center shows the marked set: a table (title, repo, state,
age), totals ("30 sessions · 28 quiet · 2 with open PR"), the bulk actions as buttons with
keys (archive, mute, snooze, move to group, pin), and a warning line for rows an action
skips ("2 have an open PR: not archived"). Replaces the terminal while marks exist; `Esc`
clears marks.

### 4.4 Right panel (inspector)

* **Hidden for D, E, F** (their content is in the center). Center gets the width.
  `Ctrl+Shift+B` toggles it by hand for A-C (stored).
* For A-C, order: **Vitals → Pull request → Actions → Timeline → Facts**. The facts card
  (the key/value list) drops rows the header shows (State, Status, Repo, Where, Age) and
  moves to the end: 10-14 rows become 4-6 (Branch, Agent, Directory, Profile, Topic, Note).
* **Actions are one row of icon-less key chips**, primary first, by kind: local attached
  `t type · i line · / commands`; cloud `Shift+O claude.ai · Shift+D attach`. Pin, mute,
  snooze, note, why go behind "more" (`.` opens the list). Terminate and archive stay last.
* **Timeline**: `session cloud activity ×40` becomes one derived row "12 pushes · first Thu
  14:02 · last 3m ago". Rule: an event kind that only repeats is shown as a span, and state
  changes (asked, answered, PR opened, CI failed) are never folded.
* **"No pull request tracked"** is replaced by the action "create PR…" or left out.

### 4.5 Footer (status bar)

```
NORMAL │ j/k move · Enter open · g next needs-you · / filter · Ctrl+K new · ? help        cloud synced 40s ago · gh ok · 2 notices
```

* Left: mode and at most 6 hints for the current center kind (hints already come from
  `hints.rs`; add the kind as input).
* Right, new: **freshness** of the cloud/GitHub poll ("synced 40s ago", amber over 5 min, red
  with the reason when a source is in back-off) and the notices count (moves here from the
  top bar). Click opens Setup status.

### 4.6 Other views (brief)

* **PRs**: reuse the brief's PULL REQUEST block as the detail pane; add the same attention
  segments in the top bar (failing / review / approved). `j/k` + `Enter` opens the session.
* **Feed**: group consecutive events of one session (same rule as the timeline).
* **Ledger / Diary / Settings**: no layout change this round. The profile control and
  freshness in the frame apply to all views.

## 5. Perf and implementation notes

* `CenterKind`, rail sections, quiet fold, title cleaning: pure functions in `view.rs`,
  computed in `read_board` on the blocking thread, covered by the "frame view-model at 2000
  sessions" bench (budget 2 ms). Title cleaning is done once per board read, not per frame.
* The needs-you section is a second small window (≤ 6 rows) in `FleetWindow`; the main
  window gets fewer rows. Nothing scrolls.
* The brief reuses `InspBlock` + `inspector_page`: add block kinds `Now`, `Commits`,
  `Activity`, `Recap`, `Siblings`; render in a new `gui/brief.rs`; two flex columns
  (`flex: 2` / `flex: 1`, `min-width: 0`).
* New storage: `cloud_commits(session_id, sha7, at, subject)` capped at 20 per session,
  written by the discovery source, read in the detail loader. Subjects pass the redactor.
* CSS: only flex, fixed heights for rows, `overflow: hidden; white-space: nowrap`. No grid,
  sticky, `text-overflow`, `:has`, transitions.
* Contrast: the hollow dot and dim title must pass `contrast.rs` in both themes; state is
  always also a word (sub-line or chip), never colour alone.

## 6. Change list, by value per effort

| # | Change | Scenario | Effort | Files |
|---|---|---|---|---|
| 1 | Rail: remove location/discovery badges, right slot (PR, unread, time), location in sub-line | S4 S7 | S | `fleet.rs`, `view.rs`, `neil.css` |
| 2 | Rail: clean titles (strip branch + commit prefix, prefer cloud title) | S7 S4 | S | `view.rs` |
| 3 | Session brief for cloud discovered (NOW, PR, SAME BRANCH, FACTS, actions); hide inspector for it | S4 | M | `app.rs`, new `brief.rs`, `view.rs`, `neil.css` |
| 4 | Rail: "Needs you" section on top | S1 S2 | M | `view.rs`, `fleet.rs` |
| 5 | Rail: quiet fold per group | S1 S4 | M | `view.rs`, `fleet.rs`, prefs |
| 6 | Top bar: chips as segmented filter, "failing" bucket, where toggle, filters chip | S1 S3 S5 | M | `app.rs`, `widgets.rs`, `keymap.rs` |
| 7 | Timeline spans; inspector order and facts diet; actions row | S2 S4 | S | `inspector.rs`, `view.rs` |
| 8 | Brief: COMMITS + ACTIVITY (needs `cloud_commits`) and RECAP | S4 | M | storage migration, discovery source, `brief.rs` |
| 9 | Footer freshness + notices | S4 | S | `app.rs`, `hints.rs` |
| 10 | Fleet overview for no selection | S1 S10 | M | new `overview.rs` |
| 11 | Multi-select panel | S9 | M | `app.rs`, `bulk.rs` |
| 12 | Compact density, rail width 320 | S7 | S | `neil.css`, prefs |
| 13 | Followable cloud live block; exited result strip | S2 S8 | M | `brief.rs`, `terminal.rs` |

Items 1-3 fix the owner's screenshot. 4-6 fix triage at 60+ sessions.

## 7. Open questions for round 2

1. Quiet fold default: 6 h, or "everything not touched since the last time the user looked"?
2. Should the needs-you section also exist in compact density, or does the filter chip do?
3. Hide the inspector for brief kinds, or keep a 220 px facts column there? (This round: hide.)
4. Commit +/- in the brief costs one GitHub call per commit: worth it, or only on the PR?
5. Key choices `Alt+1..5`, `Ctrl+Shift+D`, `Ctrl+Shift+B`, `.` are proposals: check against
   `keymap.rs` and terminal passthrough before building.
