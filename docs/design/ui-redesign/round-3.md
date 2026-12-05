# UI redesign, round 3: one meaning per key, one place per fact, final candidate

Status: design only, 2026-12-05. No product code. Basis: [round-2.md](round-2.md)
([round-1.md](round-1.md) for history and the scenarios S1-S10). Scope: desktop GUI
(`crates/neil-ui/src/gui`, `assets/neil.css`). All names and numbers are demo data.

**Verdict: ready to implement.** Rounds 4-6 are not needed as design rounds. §8 says what
stays open and where it gets decided.

Mockups (static HTML, flex only, no script): [`mockups/round-3/`](mockups/round-3/).
`node build.cjs` in that directory writes the HTML again and renders the PNGs.

| Shot | State |
|---|---|
| `01-cloud-brief-1280.png` | The owner's case: cloud session, watch-only, quiet |
| `02-cloud-brief-1920.png` | Same at 1920: commits and files side by side |
| `03-cloud-asks-armed-1280.png` | Cloud session asks; option 1 is selected, not sent |
| `04-ci-failed-1280.png` | Stuck: CI failed on the session's PR |
| `05-fold-table-1280.png` | Quiet fold selected: read-only table, bulk archive |
| `06-local-terminal-1920.png` | Local attached session |
| `07-ready-table-1280.png` | "45 ready for review" line selected |
| `08-fleet-200-1280.png` | 200 sessions, 20 wait: attention budget, groups closed, bucket table |
| `09-cloud-brief-light-1280.png` | Light theme |
| `10-cloud-brief-narrow-1024.png` | Under 1100 px: no inspector, one context line |
| `11-states.png` | Loading, empty, back-off, failed block, question states, start |

`scripts/ui-shots.sh` was not run (design round; it needs a GUI build). §7 lists the shots
each work package adds to it.

## 1. Attack on round 2

Each scenario was walked through the round-2 mockups: keys, eye path, time to a decision.

| Scenario | Round-2 walk | Finding |
|---|---|---|
| S1 morning triage | `g` `Enter` `g` `Enter` … | **`Enter` sends "answer 1" unread.** The key that focuses a terminal and opens a PR wizard also sends an answer that cannot be taken back. A reflex loop answers questions blind. |
| S1 / S10 app start | Start selects the oldest question. User presses `1` for "needs you" bucket. | **`1` sends an answer.** Digits mean "bucket" or "answer" by selection, and the start state is the dangerous one. Round 2 listed this as open question 2; it is a defect. |
| S1 | Eyes: tab badge "3" → segment "3" → section "NEEDS YOU 3" | The same count three times in 120 px. The segmented control costs 34 px (1.4 rows) and five keys, and the rail is already sorted by bucket. |
| S2 question | Row shows a blue pill "2" next to a red square | A number without a unit. The wait is the signal. |
| S2 at 300 px | "asks: Which palette…" | No repo on the row (only at 360 px). With several repos this is the first thing needed. "asks:" repeats the red square. |
| S4 owner's case | Eyes: chip "quiet 15m" → verdict "Quiet for 15 min after 12 commits" → inspector "12 ahead of main" → card "12 on claude/split-router" → timeline "12 pushes" | "12" five times, "quiet 15m" twice, the branch twice. The verdict repeats the chip and gives no answer to "must I act?". |
| S4 | Ring mark, age "3m", chip "quiet 15m", newest commit "3m" | Contradiction. Round 2 did not define the age column or what "moving" means for a watch-only session (open question 3). |
| S4 | Lower 40 % of the center is empty at 1280, 55 % at 1920 | Better than today, but the next question ("what did it change?") is not answered. |
| S4 | "watch-only" header, then a button "attach here" | The button contradicts the header. |
| S5 CI | `Enter` "fix CI: send the log to the session" | Sends a message without showing it. Also 4 green check rows for one red. |
| S6 profile | Top bar shows only the active profile | **Questions in the other profile are invisible.** With two profiles half the fleet can wait unseen. |
| S9 bulk | Button "x mark rows", but `j/k` moves the rail | The table has no cursor. The button cannot work as drawn. The skip reason is a yellow line far from its row. |
| S3 / S9 | Ready fold opens a table that copies the PRs view | Open question 6. |
| 20 questions open | 8 + 4 rows of 40 px + heads = 540 of 706 px | 6 rows left for 8 groups. The caps are constants; they must come from the height. |
| all | Group bar (48 px) next to "4 moving · 9 quiet" | Same fact twice, 3-4 extra nodes per group. "Ready" (blue) is in the bar but the rows are not in the group. |
| all | Fold row: ring + caret right. Group: caret left. | The ring means "quiet session" elsewhere. Two ways to say "opens". |
| all | Header "as of 40s" and footer "cloud 40s" | Same fact twice in the normal case. |
| inspector | "Tokens: unknown (cloud)", "Note: e to add", "PULL REQUEST: None" | Rows without a fact. |

Blitz check against `assets/neil.css` (what the current GUI already uses):

| Round-2 mockup CSS | In `neil.css` today | Round 3 |
|---|---|---|
| `box-shadow: inset 2px 0 0` (selection bar) | yes (`.group.sel`) | keep |
| `flex-wrap`, `letter-spacing`, `text-align`, `align-self`, `position: absolute` | yes | keep (wrap not used in the app frame) |
| `margin-top: auto` (rail last line) | no use | replaced by a `flex: 1` spacer |
| `:last-child`, `:first-child` rules | one `:first-child`, no `:last-child` | removed; a class where needed |
| `font-variant-numeric` | no use | removed; the age column has a fixed width |
| glyph `✕` in the table | glyphs depend on font fallback | CSS box. Only the carets `▸ ▾` stay, as today |
| theme colours as literals in rules | tokens | all colours are variables (a literal broke the light sheet in this round's first render) |

Perf risks found in round 2:

* Age text "25s" on a rail row forces a rail diff each second. With 200 sessions this is the
  one per-frame cost that grows with activity.
* `last_seen` "written at most once per second" is a storage write caused by a key press.
* The detail load has no cache bound and no prefetch: `g` always shows a skeleton first.
* Verdict and sub-line text for all sessions on every board read is wasted: at most 13 rows
  show a sub-line and one session shows a verdict.

## 2. Decisions

| # | Decision | Replaces |
|---|---|---|
| D1 | **`Enter` never sends.** On a question, a digit (or `Enter` for the recommended option) *selects* an option; the option shows "selected · not sent"; the second `Enter` sends; `Esc` clears. Actions that write elsewhere end in `…` and open the existing wizard or confirm (`create PR…`, `fix CI…`, `archive 8…`). | "Enter = answer 1" |
| D2 | **Digits belong to answers.** No bucket keys. | `1`-`4`, `0` buckets |
| D3 | **No segmented control.** The section heads are the counts. A section head and a "+N more" line are rail rows; selecting one shows the bucket as a table (`08`). The filter takes `is:asks`, `is:stuck`, `is:ready`, `is:moving`. | segments in the rail head |
| D4 | **The mark shows change, not capability.** Green dot: output or push within `max(15 min, 3 × poll interval)`. Ring: no change for longer. "watch-only" is a word in the header, never a mark. | open question 3 |
| D5 | **The age column is always "time since the last change"** (for a waiting row: since it asked). Under 1 min the rail shows "now"; seconds appear only in the center header. | undefined |
| D6 | **Unread is a 6 px blue dot**: "changed since you looked". Same test as the fold rule. No numbers. | blue count pill |
| D7 | **Attention sub-line starts with the short repo**: "web · Which palette for the charts?". No "asks:". Local sessions add "local". A stuck row names the cause and the PR; no check square on attention rows. | repo only at 360 px |
| D8 | **Verdict = what is open + whether you must act.** It never repeats the chip. "12 commits ahead of main, no pull request. Nothing waits for you." | "Quiet for 15 min after 12 commits…" |
| D9 | **Brief gets a FILES block** (changed files against the base, `+` / `−` per file, total). One GitHub compare call returns commits and files. 1280: commits (5) then files (5). 1920: side by side, 9 each. | empty lower half; open question 1 |
| D10 | **No filler.** Content starts at the top; what is left stays empty. No bars, no sibling briefs. | open question 1 |
| D11 | **The other profile's waiting count is in the profile control**: "Personal ■ 2". The bucket table's inspector repeats it with the switch key. | invisible |
| D12 | **The table is read-only.** Filled box = the bulk action takes the row; a kept row carries its reason as a tag in the row ("kept · PR open"). To change the set: `l` unfolds, `x` marks in the rail, the table follows the marks. | "x mark rows" |
| D13 | **Ready line**: selecting it shows the oldest PRs with check, repo, size (`07`); `Enter` opens the PRs view on the oldest. | open question 6 |
| D14 | **Attention budget from the height.** NEEDS YOU and STUCK together get at most 60 % of the rail rows; NEEDS YOU up to two thirds of that; unused rows go back. Then groups close to headers from the bottom until the page fits; the selected group stays open. | caps 8 and 4 |
| D15 | **Caret left = opens.** Fold lines and "+N more" lines start with `▸` where groups have it. No ring on a fold line. No group bar. | ring + right caret, `gbar` |
| D16 | **"as of" in the header only when stale** (older than 2 poll intervals, yellow). The footer always shows the source ages. | both always |
| D17 | **A row or block without a fact is not drawn**: no "Tokens: unknown", no "PULL REQUEST: None", no note hint (`e` is in `.`). | placeholder rows |
| D18 | **"Seen" = selected for 1.5 s with the window focused.** Kept in memory, written with the next board sync. The detail does not have to load. | open question 4 |
| D19 | **`Shift+D` is named "run locally…"** on a watch-only session (the existing hand-off). | "attach here" |
| D20 | **Narrow layout (under 1100)**: rail 260, no inspector, one 26 px context line under the header (branch, start, same-branch count, profile, `.`). | open question 7 |
| D21 | **Fix CI shows what it sends** (block "FIX CI SENDS") and the wizard confirms the text. Passed checks are one line. | blind send |

Kept from round 2 without change: stable three-pane frame and widths (300/280, 360/340), top
bar (tabs with badges, profile with meters), two row heights (24, 40), fold on "seen and
unchanged", marks as CSS shapes (square = blocked, dot = flowing, ring = at rest), four
center kinds (Terminal, Brief, Table, Zero), detail load after a 120 ms rest with a
generation number, no paging keys in the brief.

## 3. Final-candidate spec

### 3.1 Frame

| Window | Rail | Inspector | Center |
|---|---|---|---|
| under 1100 | 260 | none; context line (D20) | rest |
| 1100-1599 | 300 | 280 | 700 at 1280 |
| 1600 and up | 360 | 340 | 1220 at 1920; brief lists side by side |

Top 36 px: brand, six view tabs (Sessions badge = waiting count, red; PRs badge = ready
count, blue), profile control: name, 5 h and 7 d meters, then each other profile with a
waiting count above zero. Footer 28 px: mode, at most 6 hints for the center kind, source
ages right.

### 3.2 Rail

Top to bottom. One paged window; nothing scrolls.

| Part | Height | Content |
|---|---|---|
| Head | 30 | `SESSIONS`, "63 · local 9 · cloud 54" (click cycles all / local / cloud), `/` |
| NEEDS YOU head | 24 | count, "oldest 12m". Not drawn when the count is 0. Selectable (D3) |
| Waiting row | 40 | red square, title (bold), unread dot, age; sub-line per D7. Oldest first |
| "+N more wait for you" | 24 | when over budget (D14) |
| STUCK head, rows, more | same | yellow square; sub-line: repo, cause, PR |
| Ready line | 24 | `▸`, blue dot, "45 ready for review · oldest 3d" |
| Group head | 24 | caret, name, "3 moving · 1 quiet · 9 folded" (only counts above zero) |
| Session row | 24 | mark, title, unread dot, check square (ok / failed / running), age. Child: 10 px indent with a line |
| Quiet fold | 24 | `▸`, "9 quiet · newest 2d" |
| Last line | 22 | "63 sessions as 15 rows · 47 folded" |

A session is listed once: in NEEDS YOU, in STUCK, under the ready line, or in its group.
Fold rule, title cleaning and stable order are as in round 2 §3.2.

### 3.3 Center

Header 44 px: mark, title, state chip, then `repo · where · watch-only · PR` and, when
stale, "as of 6m".

| Kind | Selection | First line | `Enter` |
|---|---|---|---|
| Terminal | local, attached | the terminal | focus terminal |
| Brief | session without a live terminal | verdict (D8), or the QUESTION card | by state, below |
| Table | section head, more line, ready line, quiet fold, group head, marks | verdict with counts | first bulk action, with confirm |
| Zero | no sessions; filter without match | "No sessions yet." | new session |

Brief blocks, in order; a block without data is not drawn:

| State | Blocks | `Enter` (primary) | Other keys shown |
|---|---|---|---|
| asks, Neil can answer | QUESTION (options `1`-`9`, `i` type) → actions → BEFORE IT ASKED (3 events) → "Next after this: …" | select recommended; then send | `Esc`, `Shift+O`, `z` |
| asks, no channel | QUESTION + "Neil cannot send an answer to this session" | answer on claude.ai | `Shift+D`, `z` |
| CI failed | verdict → actions → CHECKS (failed first with 2 error lines; passed in one line) → FIX CI SENDS → COMMITS (3) | fix CI… | `o`, `Shift+O`, `z` |
| ready | verdict → actions → CHECKS (one line) → FILES → COMMITS | open PR | `Shift+O`, `a` |
| quiet, no PR (owner's case) | verdict → actions → RECAP → COMMITS → FILES | create PR… | `Shift+O`, `Shift+D`, `a` |
| exited local | verdict with result ("Ended ok after 41 min.") → next steps → FILES → SCROLLBACK | first next step | as `44-ended-next-steps` |

Verdict templates (pure function of board facts, no model call):

| Facts | Text |
|---|---|
| quiet, commits ahead, no PR | "N commits ahead of main, no pull request. Nothing waits for you." |
| quiet, no commits | "No commits yet. Last output 2h ago." |
| moving | "Working. N commits in the last hour." |
| CI failed | "1 of 5 checks failed on #479. The session is idle and does not know." |
| ready | "#479 is ready for review: 5 checks ok, +230 −41 in 6 files." |
| merged | "#479 merged 2d ago. Safe to archive." |
| fold table | "9 sessions, 8 safe to archive. 1 has an open PR." |
| bucket table | "20 sessions wait for you. 14 ask a question, 6 need a permission." |

Table: verdict, action row, one list with the rows that fit and "N more", one help line.
No cursor (D12). Columns by source: quiet fold and group (box, title, branch, PR, changed);
ready (check, title, repo, size, ready since); waiting (mark, session, waits for, repo, wait).

### 3.4 Inspector

| Kind | Blocks, in order |
|---|---|
| Terminal | Vitals → Pull request → Subagents → Same branch → Timeline → Facts → `p` `z` `.` |
| Brief | Pull request (only when one exists: title, stage steps, one line) → Same branch → Facts (Branch, Started, Parent; Asked when it asks) → Timeline (spans) → `p` `z` `.` |
| Table | Selection (counts) → one note: why folded / where to review / other profile |
| Zero | Sources, last sync, notices |

Under 1100 px the inspector is the context line; `.` lists everything else.

### 3.5 States (`11-states.png`)

Round 2 §3.6 holds, with these changes: no "bucket empty" state (a section with 0 rows is
not drawn); the question card has three states (nothing selected, selected, cannot answer);
"since you left" is the first line of the start view, above the block; a failed block names
both lists ("COMMITS AND FILES") because they come from one call.

## 4. Keys

| Key | Action | Change |
|---|---|---|
| `j` / `k` | next / previous rail row (rows, section heads, more lines, folds, group heads) | section heads are new stops |
| `h` / `l` | fold / unfold | as today |
| `g` | next that needs you, then stuck | as round 2 |
| `Enter` | primary action of the center; never sends on the first press (D1) | changed |
| `1`-`9` | select an answer option, only while a question is shown | digits have one meaning |
| `y` / `n` | existing guarded answer for yes/no and permissions | as today |
| `i` | type an answer | as today |
| `Esc` | clear a selected option, then marks, then filter | order defined |
| `.` | all actions for the selection | new, free today |
| `/` | rail filter, with `is:` tokens | tokens are new |
| `o`, `Shift+O`, `Shift+D`, `a`, `m`, `x`, `z`, `p` | as today | names in buttons follow D19 |

Removed against round 2: `1`-`4`, `0`. No new chord uses Alt.

Scenario walks on round 3:

| Scenario | Keys | Decision after |
|---|---|---|
| S1 triage, 3 waiting | `g` (question is the first block) → `Enter` `Enter` or `2` `Enter` or `i` → `g` … | read time + 2 keys per question; no blind send |
| S2 one question | none: start selects it | 0 keys to read, 2 to answer |
| S4 "what are my cloud sessions doing" | none: rail shows moving rows only, the rest folded | 1 glance; `j` on a row gives verdict, recap, commits, files |
| S5 CI | `g` → read 2 error lines → `Enter` → confirm | 3 keys |
| S6 other profile | none: "Personal ■ 2" → `Ctrl+Shift+P` | 1 key |
| S7 find one of 200 | `/` + 3 letters + `Enter` | as today, with clean titles |
| S9 archive 8 stale | `j` to the fold → `Enter` → confirm | 3 keys; kept row is tagged |
| 20 waiting | `j` to NEEDS YOU head → table → `Enter` oldest → `g` … | whole queue on one screen |

## 5. Perf and blitz rules for the implementation

1. Nothing in the rail changes more often than once per minute except a real state change
   (D5). Second-level ages exist once, in the center header.
2. `read_board` computes: sections, budget (D14), fold set, row text for visible rows only,
   sub-lines for at most 13 rows, the verdict for the selected session only. Bench target
   stays: 2000 sessions under 2 ms. Add a bench case "200 sessions, 20 waiting".
3. Selection paints from the board row in the same frame. Detail (compare call, recap,
   check log) loads on the blocking thread after a 120 ms rest; generation number; results
   for an old generation are dropped. Cache: 32 sessions, least recently used, entry replaced
   when the board row's `last_change` moves. The next `g` target is prefetched.
4. `last_seen` lives in memory and is flushed with the board sync (D18). No write on a key.
5. DOM: 63 sessions = 15 rail rows; 200 sessions = 20 rows. A table draws only rows that fit.
6. CSS: only what the table in §1 marks "keep". Skeletons are static boxes, no animation.
7. All colours are tokens; new pairs (yellow card text, red card text, tag, light theme
   faint text) go through `contrast.rs`.

## 6. Change list, ranked

Value per effort, highest first. S = under a day, M = one to three days.

| Rank | WP | Change | Scenarios | Effort |
|---|---|---|---|---|
| 1 | WP1 | Rail rows: one line, marks, clean titles, unread dot, age rule | S4 S7 | S |
| 2 | WP2 | Brief v1 from board facts: header, verdict, action row, inspector diet | S4 (owner's shot) | M |
| 3 | WP3 | NEEDS YOU and STUCK sections, sub-lines, budget, `g` covers stuck | S1 S2 S5 | M |
| 4 | WP4 | Quiet fold (seen and unchanged), ready line, group heads without bar | S1 S4 | M |
| 5 | WP5 | Question card with select-then-send; cannot-answer state | S1 S2 | M |
| 6 | WP6 | Detail loader, cache, prefetch; COMMITS, FILES, RECAP blocks | S4 | M |
| 7 | WP7 | Table view: fold, group, bucket, ready, marks | S9 S3 | M |
| 8 | WP8 | Top bar and footer: tab badges, other-profile count, source ages, hints by kind | S6 | S |
| 9 | WP9 | CHECKS and FIX CI SENDS blocks | S5 | S |
| 10 | WP10 | Start selection, "since you left", zero and error states | S10 | S |
| 11 | WP11 | Width classes, narrow context line, light theme tokens | all | S |
| 12 | WP12 | Exited local session as a brief | S8 | M |

WP1 + WP2 remove the owner's complaint. WP3 + WP4 make 60-200 sessions readable. WP1-WP4
have no dependency on new data. WP6 needs the compare call; WP5 needs the answer channel.

## 7. Work packages

Shots continue after 235 in `scripts/ui-shots.sh`, as a new group `ONLY=redesign`.

**WP1 Rail rows.** Files: `gui/fleet.rs`, `view.rs`, `assets/neil.css`.
Accept: no location or discovery badge in the rail; row is 24 px, one line; mark per D4;
age per D5 (unit test: 59 s → "now", a watch-only session with a push 3 min ago → green
dot); unread dot per D6; title cleaning has tests for branch and commit prefixes; rail text
is equal between two board reads 30 s apart without a state change (test).
Shot: `240-rail-rows.png` (63 demo sessions, 1280).

**WP2 Brief v1.** Files: `gui/app.rs`, new `gui/brief.rs`, new `brief.rs` (kind + verdict,
pure), `gui/inspector.rs`, `hints.rs`, `neil.css`.
Accept: selecting a discovered cloud session shows header, verdict, action row; the center
is never the old empty panel; `CenterKind` and every verdict template have unit tests; the
inspector draws no row without a value (D17); pane widths do not change while `j` moves
over mixed rows; `Enter` on "create PR…" opens the existing wizard.
Shot: `241-brief-cloud-quiet.png` (replaces the role of `143-cloud-inferred-inspector`).

**WP3 Attention sections.** Files: `view.rs`, `needs.rs`, `gui/fleet.rs`, `paging.rs`.
Accept: a waiting or stuck session is listed once, in its section; order is oldest wait
first and stable; sub-line per D7; budget per D14 with tests at 800 and 1080 px for 0, 3,
20 waiting; `g` goes to stuck rows when nothing waits; heads are not drawn at count 0.
Shots: `242-rail-sections.png`, `243-rail-200-budget.png`.

**WP4 Folds.** Files: `view.rs`, `gui/fleet.rs`, storage (`last_seen` column, migration),
`prefs.rs`.
Accept: fold rule tests (seen + unchanged folds; push after seen unfolds with dot; pinned
never folds; quiet at discovery starts folded); D18 timing test; `l` unfolds for the run;
ready sessions are under the ready line only; last line counts are right; no write to
storage from the key handler.
Shot: `244-rail-folds.png`.

**WP5 Question card.** Files: `gui/brief.rs`, `decision.rs`, `keymap.rs`, `registry.rs`,
`hints.rs`.
Accept: a digit selects and never sends; `Enter` sends only a selected option; `Esc`
clears; leaving the session clears the selection; with no answer channel the primary is
"answer on claude.ai" and digits do nothing; a test fails if a digit chord exists in
Normal mode outside a question.
Shots: `245-brief-question.png`, `246-brief-question-selected.png`.

**WP6 Detail loader and lists.** Files: discovery source (compare call with ETag),
storage (cache table), `gui/brief.rs`, `perf.rs`.
Accept: holding `j` over 200 rows starts at most one load per rest; a late result for an
older generation is dropped (test); cache bound 32 (test); blocks keep their height while
loading; a 403 turns only the list block yellow with the cause; no call on the UI thread.
Shots: `247-brief-commits-files.png`, `248-brief-block-failed.png`.

**WP7 Table view.** Files: new `gui/table.rs`, `bulk.rs`, `view.rs`.
Accept: selecting a fold, a section head, a more line, the ready line or a group head shows
the table; kept rows carry the reason tag; `Enter` runs the first bulk action through the
existing confirm; marks made with `x` change the table; only rows that fit are drawn.
Shots: `249-table-fold.png`, `250-table-waiting.png`, `251-table-ready.png`.

**WP8 Top bar and footer.** Files: `gui/app.rs`, `gui/widgets.rs`, `profiles.rs`,
`hints.rs`.
Accept: at 1280 the top bar fits with two profiles; the other profile's count shows only
above zero and comes from the board read, not a new poll; footer shows one age per source,
yellow over 5 min, red with reason in back-off; at most 6 hints.
Shot: `252-topbar-two-profiles.png`.

**WP9 Checks.** Files: `gui/brief.rs`, PR tracker (first error lines), `wizard.rs`.
Accept: failed check first with at most 2 error lines; passed checks in one line; "fix
CI…" opens the wizard with the text shown in FIX CI SENDS.
Shot: `253-brief-ci-failed.png`.

**WP10 Start and empty states.** Files: `gui/app.rs`, `view.rs`.
Accept: with sessions the center is never empty at start; selection order: oldest waiting,
last selected, newest changed; "since you left" shows once per start; filter without match
and no-sessions views as in `11-states`.
Shots: `254-start-since-you-left.png`, `255-zero.png`.

**WP11 Widths and themes.** Files: `gui/app.rs`, `neil.css`, `contrast.rs`.
Accept: one width class on `.app`; under 1100 the context line replaces the inspector; all
new colour pairs pass `contrast.rs` in both themes.
Shots: `256-brief-1920.png`, `257-brief-narrow.png`, `258-brief-light.png`.

**WP12 Exited local brief.** Files: `gui/brief.rs`, `gui/terminal.rs`, `next_steps.rs`.
Accept: an exited local session shows result verdict, next steps, files, scrollback; the
existing next-step keys work.
Shot: `259-brief-exited-local.png`.

## 8. Verdict

**Ready to implement.** The frame, the rail model, the four center kinds, the key map and
the states are stable; round 3 changed semantics and removed parts, it did not move panes.
Another HTML round would polish demo data, not find defects of this size.

Open points, each decided inside a work package, not in a design round:

| Point | Decided in | Fallback if it fails |
|---|---|---|
| Can Neil send an answer to a cloud session? | WP5 | the cannot-answer state is the only state for cloud |
| Does blitz page a window with mixed 24 / 40 px rows without drift? | WP3, first day | attention rows become 24 px with the sub-line in the center only |
| Compare call cost at 200 sessions (rate limit) | WP6 | load only on `Enter`, not on rest |
| Is 60 % the right attention budget? | WP3, on real fleets | one constant |
| "Moving" window for slow poll intervals | WP1 | one constant |

One review round is recommended **after WP1-WP4 are merged**, on real `ui-shots` output
instead of HTML: light theme contrast, the narrow layout, and whether the PRs, Feed and
Ledger views should take the verdict-first pattern (round 2, open question 8). That is a
review of shipped pixels, not round 4 of this design.
