# UI redesign, round 2: stable frame, ranked rail, a verdict in the center

Status: design only, 2026-12-05. No product code. Basis: [round-1.md](round-1.md). Scope:
desktop GUI (`crates/neil-ui/src/gui`, `assets/neil.css`). All names and numbers are demo data.

Mockups (static HTML, flex only, no script): [`mockups/round-2/`](mockups/round-2/).
`node build.cjs` in that directory writes the HTML again and renders the PNGs.

| Shot | State |
|---|---|
| `01-cloud-brief-1280.png`, `02-cloud-brief-1920.png` | Cloud session, watch-only (the owner's case) |
| `03-cloud-asks-1280.png` | Cloud session asks a question |
| `04-ci-failed-1280.png` | CI failed on the session's PR |
| `05-fold-table-1280.png` | A fold row is selected: table and bulk actions |
| `06-local-terminal-1920.png` | Local attached session |
| `07-states.png` | Loading, empty, no match, back-off, block error, first run, app start |

Current UI for comparison: `docs/screenshots/143-cloud-inferred-inspector.png`,
`180-rail-groups.png`, `159-needs-me-queue.png`. `scripts/ui-shots.sh` was not run in this
round (it needs a full GUI build and apt packages); the committed shots are the reference.

## 1. Review of round 1

Round 1 found the right root cause (one layout for all session kinds) and the right rail
ideas (no badges, clean titles, attention on top, quiet fold). These parts do not hold:

| # | Round 1 | Problem | Round 2 |
|---|---|---|---|
| 1 | Hide the inspector for brief, overview, marks | `j/k` over mixed rows changes the center width on each step: full relayout and a jumping frame. A hand toggle adds state. | **The frame never changes.** Three panes always. The inspector changes content, not presence. |
| 2 | Brief has two columns and its own right column | It rebuilds the inspector inside the center. | Brief is one column (two only from 1100 px center width). PR, same branch, facts stay in the inspector. |
| 3 | NOW card starts with "Watching only: this session runs in the cloud" | Still an explanation. Breaks round 1's own principle 1. | First line is a **verdict**: one sentence from facts. "watch-only" is one word in the header. |
| 4 | ACTIVITY bars (pushes per hour) | Decoration. The commit list shows the same times. | Cut. |
| 5 | Six center views, plus overview with three card columns | The overview is a third copy of "needs you" (chip, rail section, inbox). | Four views. No overview: with sessions, something is always selected (§3.6). |
| 6 | 5 chips + where toggle + filters chip + profile in the top bar | About 1360 px of content. Does not fit 1280. Chips scope the rail but sit far from it. | Bucket segments move to the **rail head**. Top bar: views with badges, profile with spend. |
| 7 | `Alt+1..5`, `Ctrl+Shift+D`, `Ctrl+Shift+B` | `keymap.rs` avoids Alt (Option on a Mac types a character). `ctrl+shift+d` is bound. | Plain `1`-`4`, `0` in Normal mode (free). No density key, no inspector key. |
| 8 | Density toggle: 42 px two-line or 26 px one-line | A setting for a problem the design can solve. | One density: 24 px rows. The sub-line (40 px row) shows only where it carries a fact: attention rows. |
| 9 | Quiet fold after 6 h | Time is the wrong test. A session that finished 10 min ago and was read is quiet; one that pushed 7 h ago and was not read is news. | Fold on **seen and unchanged** (§3.2). |
| 10 | "failing" as a fifth bucket | No colour left. Failing CI and a stalled session need the same thing: someone must look, nobody is asked. | One bucket **stuck** (yellow): stalled, CI failed, conflict. |
| 11 | Right slot "#479 ✓ 7s" in 64 px; marks `◦ ◌ ▬ ✓` | Does not fit at 11 px. Glyphs depend on font fallback in blitz. | Right slot: check square (8 px, CSS) + age (30 px). PR number goes to the sub-line or brief. All marks are CSS boxes. Only the fold carets are glyphs, as today. |
| 12 | Brief pages with `]` / `[` | The inspector uses these keys. Two pagers in one frame. | The brief does not page. The view model gives each list the rows that fit; the rest is one link line. |
| 13 | Multi-select panel as its own view | Good idea, used once. | One **table** view serves marks, a fold row and a group header (§3.5). |
| 14 | Detail load on selection | Not specified. `j` held down over 200 rows would start 200 loads. | §5: paint from the board, load detail after 120 ms rest, drop stale results. |

Answers to round 1's open questions:

1. Fold rule: seen and unchanged, no time setting.
2. No compact density. The needs-you section always exists.
3. Keep the inspector in every state, same width.
4. No commit +/-. The PR card shows the PR's total, which the tracker has.
5. Keys: see row 7. `.` (actions list) is free and stays.

## 2. Principles (changed from round 1)

1. **Stable frame.** Pane positions and widths depend on the window width only, never on
   the selection.
2. **Verdict first.** Each center view starts with one sentence that states what happened
   and what is open. Then the primary action. Then the evidence.
3. **`Enter` is the primary action** of the center: focus the terminal, give the first
   answer, start "fix CI", create the PR, archive the set. The filled button shows it.
4. **A row earns its second line.** One line by default; a sub-line only for the fact that
   makes the row urgent (the question, the failed check).
5. **Fold on knowledge, not on time.** What the user saw and that did not change is one line.
6. Unchanged: say a fact once; flex only; no paging API; no per-frame work that grows with
   the fleet; all I/O on the blocking thread; view model for 2000 sessions under 2 ms.

## 3. Layout

### 3.1 Frame and widths

```
┌ top 36 ─ Neil  1 Sessions(3) 2 PRs(45) 3 Feed 4 Ledger 5 Diary 6 Settings      Work ▾ 5h ▬ 62% 7d ▬ 31% ┐
│ rail            │ center                                         │ inspector        │
│ head + segments │ header 44: mark title [state chip]   repo · where · as of │                  │
│ NEEDS YOU       │ verdict                                        │ PULL REQUEST     │
│ STUCK           │ [Enter primary] [other] [other]                │ SAME BRANCH      │
│ ready fold      │ evidence blocks                                │ FACTS            │
│ groups + folds  │                                                │ TIMELINE         │
└ footer 28 ─ NORMAL  hints for this center kind                          ● cloud 40s · GitHub 12s ┘
```

| Window | Rail | Inspector | Center | Brief columns |
|---|---|---|---|---|
| under 1100 | existing narrow layout (`14-narrow`) | hidden | rest | 1 |
| 1100-1599 (1280) | 300 | 280 | 700 at 1280 | 1 |
| 1600 and up (1920) | 360 | 340 | 1220 at 1920 | 2 |

The app knows the window width; it sets one class on `.app` (`w-s`, `w-m`, `w-l`). No media
query is needed. 700 px center holds an 80-column terminal at 12 px mono.

**Top bar.** View tabs carry the attention badge (Sessions: needs-you count, red; PRs: ready
count, blue), so the count is visible from every view. Right: profile control with the 5 h and
7 d meters (`Ctrl+Shift+P`, existing). Nothing else. Notices and freshness are in the footer;
unread/archived/muted filters are in the rail filter (`/` then `is:unread`, existing search
syntax to be extended) and the palette.

### 3.2 Rail

Head: `SESSIONS   local 9 · cloud 54  [/]`, then one segmented control with five parts:
needs you, stuck, ready, moving, all. Each part: mark, count, key digit. Keys `1`-`4`, `0` =
all, `Esc` = all. The where text is a click target (cycles all / local / cloud).

Order, top to bottom (the list is still one paged window; nothing scrolls):

1. **NEEDS YOU**: all sessions that wait for the user. 40 px rows: title, unread, age of the
   wait; sub-line is the question or permission text, cut by the view model. Sorted oldest
   wait first. At 360 px the sub-line adds the repo.
2. **STUCK**: stalled, CI failed, conflict. 40 px rows; sub-line names the cause.
3. **Ready fold**: one 24 px line "45 ready for review · oldest 3d". The PRs view is the
   place to review; the rail does not list 45 PRs. Selecting the line shows the table (§3.5).
4. **Groups** (repo or user group, as today): header 24 px with name, "4 moving · 9 quiet",
   state bar. Rows 24 px: mark, title, check square, age. Children indent 10 px with a line.
5. **Quiet fold** per group: "9 quiet · newest 2d". `l` / `→` unfolds for this run.
6. Last line: "all 63 shown as 18 rows · 51 folded".

Rules:

* A session in NEEDS YOU or STUCK is not repeated in its group. It moves only when its bucket
  changes; the selection follows the session, not the position (`22-stable-order` rule kept
  inside each section).
* Caps: NEEDS YOU 8 rows, STUCK 4, then "+N more" (key `1` / `2` shows the bucket alone).
* **Fold rule.** A row folds when its bucket is quiet or done, it is not pinned, and
  `last_change <= max(last_seen, first_discovered)`. `last_seen` is set when the row was
  selected for 1 s or more. Sessions that were quiet when Neil first discovered them start
  folded. A push, a question, a CI result or a new PR state sets `last_change` and unfolds
  the row with an unread dot.
* Titles: round 1 §4.2 item 3 unchanged (strip branch and commit prefix; cloud title wins).
  300 px rail gives 30 characters, 360 px gives 38.
* No location or discovery badge. Location is in the center header and inspector.

Marks (shape and colour; the word is in the sub-line, chip or header):

| Mark | Meaning | Bucket |
|---|---|---|
| red square | waits for you (question, permission) | needs you |
| yellow square | blocked by a problem (stalled, CI failed, conflict) | stuck |
| blue dot | PR ready for review | ready |
| green dot | moving (output or push in the last 15 min) | moving |
| grey ring | quiet, done or watch-only | (folds) |
| right slot square: green / red / yellow outline | checks ok / failed / running | |

Square = blocked, dot = flowing, ring = at rest: readable without colour.

### 3.3 Center: four views

`CenterKind` is a pure function of the selection. Shared header: mark, title, state chip,
then `repo · where · PR · as of <age of the data>`. "as of" turns yellow over 5 min.

| Kind | Selection | Verdict (example) | `Enter` |
|---|---|---|---|
| **Terminal** | local, attached | none: the terminal is the content | focus terminal |
| **Brief** | any session without a live terminal: cloud (followed or watch-only), local exited | "Quiet for 15 min after 12 commits. No pull request yet." | see below |
| **Table** | fold row, ready fold, group header, or marks exist | "9 sessions, 8 safe to archive. 1 has an open PR." | first bulk action (with the existing confirm) |
| **Zero** | no sessions, or filter/bucket without rows | "No sessions yet." | new session |

**Brief.** Blocks in this order; a block without data is not drawn:

1. Verdict, from a fixed set of templates over board facts (no model call).
2. Action row. Primary by state: asks → `answer 1`; CI failed → `fix CI: send the log to the
   session`; ready → `open PR`; quiet without PR → `create PR…`; exited local →
   first next step (`44-ended-next-steps`).
3. **The block that carries the action**: QUESTION (text, options with keys `1` `2`, `i` to
   type; red card) or CHECKS (failed check first with its first error lines; yellow card).
4. BEFORE IT ASKED (last 3 state events) when a question is open; else RECAP (claude.ai
   recap, when the profile's reader is ok).
5. COMMITS: as many rows as fit (6 at 800 px), then "N more · `o` open branch".

Round 1's kinds B, C, D are this one view: an exited local session adds the result strip to
the verdict ("Ended ok after 41 min. 14 files, +310 −120.") and SCROLLBACK as the last block.
Where Neil cannot answer a cloud question itself, the primary is `Shift+O answer on claude.ai`.

**Table.** Verdict, bulk actions (`a` archive, `m` mute, `x` mark rows, `l` unfold in rail),
one table (title, branch, PR, age), then one line per reason an action skips rows. Marks made
with `x` anywhere show the same view until `Esc`. Group header selected: the same table over
the whole group, sorted by bucket.

### 3.4 Inspector

Same position in all views. Content by kind:

| Kind | Blocks, in order |
|---|---|
| Terminal | Vitals → Pull request → Subagents → Same branch → Timeline → Facts → `p` `z` `.` |
| Brief | Pull request (stage steps, one summary line) → Same branch → Facts → Timeline → `p` `z` `.` |
| Table | Selection (counts by where and PR state) → Why folded |
| Zero | Setup status (sources, last sync, notices) |

Facts never repeat the header: Branch, Started, Profile, Tokens, Note, Directory, Agent.
Timeline folds repeats into a span ("12 pushes since Thu 14:02"); state changes stay single.
Only three keys are shown; `.` opens the full action list (palette widget). When the checks
are in the center (CI failed), the PR card is one line plus the stage steps.

### 3.5 Footer

Left: mode, at most 7 hints for the center kind (`hints.rs` gets the kind). Right: one
freshness text per source, "● cloud 40s · GitHub 12s"; yellow over 5 min; red with the reason
and next try in back-off ("cloud: rate limited · next try 40s"); then the notices count.

### 3.6 Start, empty, loading, error (`07-states.png`)

| State | Behaviour |
|---|---|
| App start, sessions exist | Never an empty center. Selection = oldest needs-you row, else the last selected, else the newest changed. One line under the first block: "Since you left (14h): 3 asked · 2 stuck · 11 PRs became ready · 9 finished." |
| First board read | Rail skeleton rows, "reading…". Keys work. |
| Bucket empty | "Nothing needs you." + counts of the other buckets + keys. |
| Filter without match | "No session matches “x”." + `Esc` clear, `Ctrl+P` search everything. |
| Source in back-off | Rows keep the last state; rail head and footer show the age and reason. |
| Brief detail loading | Verdict and header paint from the board at once; list blocks show skeleton lines of the final height. |
| Brief block failed | That block turns yellow with the cause and the place to fix it. Other blocks stay. No modal. |
| No sessions | Zero view: `Ctrl+K` new session, cloud discovery guide. |

## 4. Keyboard flow

| Key | Action | Note |
|---|---|---|
| `j` / `k` | next / previous rail row (rows, fold rows, group headers) | existing |
| `h` / `l` | fold / unfold | existing |
| `g` | next needs-you, then stuck | existing key; add stuck after needs-you is empty |
| `1` `2` `3` `4` `0` | bucket filter: needs you, stuck, ready, moving, all | new; Normal mode, Sessions view only |
| `Enter` | primary action of the center | meaning now depends on `CenterKind` |
| `1` `2` in a QUESTION | answer option | only while the selected session asks; then bucket keys are off. Open question 2. |
| `.` | all actions for the selection | new, free |
| `/` | rail filter | existing |
| `x`, `a`, `m`, `z`, `p` | mark, archive, mute, snooze, pin | existing |
| `]` / `[` | inspector page | existing; the brief does not use them |

Morning triage (S1) is: `g` `Enter` `g` `Enter` … until the red badge is 0, then `3` or
`Ctrl+2` for reviews, then select a quiet fold and `a`.

## 5. Perf and blitz notes

* **Selection never waits.** Frame after `j`: header, verdict, action row and inspector come
  from the board row in memory. The detail (commits, recap, check log) loads on the blocking
  thread after the selection rests 120 ms; the request carries a generation number and a
  result for an older generation is dropped. One cache entry per session, replaced on sync.
* Sections, fold rule, verdict text, title cleaning, rows-that-fit: pure functions in
  `view.rs`, computed in `read_board`, inside the 2000-session / 2 ms bench. The fold rule
  needs `last_seen` per session: one integer column, written at most once per second.
* Two row heights only (24, 40), so the paged window stays arithmetic. Section caps bound the
  40 px rows to 12.
* DOM size: 63 sessions render as 18 rows (was 28 visible of 63, two lines each). 2000
  sessions with 40 groups render as groups + folds + attention rows, under 80 nodes.
* CSS in the mockups is the blitz subset: flex, fixed sizes, `overflow: hidden`,
  `white-space: nowrap`, borders, `inset box-shadow` for the selection bar (replace with a
  2 px child if blitz lacks it). `flex-wrap` is used only on the states sheet, not in the app.
* Contrast: faint text on the panel is the existing `--cv-fg-faint`; red and yellow cards use
  the existing soft backgrounds. Check the new yellow card text with `contrast.rs`.

## 6. Change list, by value per effort

| # | Change | Scenario | Effort | Files |
|---|---|---|---|---|
| 1 | Rail rows: one line, no badges, check square + age, clean titles | S4 S7 | S | `fleet.rs`, `view.rs`, `neil.css` |
| 2 | Brief v1 from board data only: verdict, action row, `Enter` primary, inspector order and facts diet | S4 (owner's shot) | M | `app.rs`, new `brief.rs`, `view.rs`, `inspector.rs` |
| 3 | Rail sections NEEDS YOU and STUCK with sub-line; `g` covers stuck | S1 S2 S5 | M | `view.rs`, `fleet.rs`, `needs.rs` |
| 4 | Quiet fold with the seen-and-unchanged rule; ready fold | S1 S4 | M | `view.rs`, `fleet.rs`, storage (`last_seen`) |
| 5 | Rail head segments, keys `1`-`4` `0`; top bar reduced to tabs + profile | S1 S3 S6 | S | `app.rs`, `widgets.rs`, `registry.rs` |
| 6 | Footer freshness and notices; "as of" in the header | S4 | S | `app.rs`, `hints.rs` |
| 7 | Brief QUESTION and CHECKS blocks | S2 S5 | M | `brief.rs`, PR tracker (first error lines) |
| 8 | Table view for fold row, group header, marks | S9 | M | new `table.rs`, `bulk.rs` |
| 9 | Width classes (300/280, 360/340), two-column brief | all | S | `app.rs`, `neil.css` |
| 10 | Detail loader with rest delay and generation; COMMITS and RECAP blocks (`cloud_commits` table from round 1) | S4 | M | discovery source, storage, `brief.rs` |
| 11 | Start selection and "since you left" line; zero and error states | S1 S10 | S | `app.rs`, `view.rs` |
| 12 | Exited local session as a brief (result strip, scrollback block) | S8 | M | `brief.rs`, `terminal.rs` |

Cut from round 1: fleet overview, density toggle, inspector toggle, activity bars, commit
+/-, the "failing" bucket, the where toggle and filters chip in the top bar.
Items 1-2 fix the owner's screenshot. 3-6 fix triage at 60 or more sessions.

## 7. Open questions for round 3

1. At 1920 the brief leaves the lower half of the center empty (`02`). Fill it (diff stat of
   the PR, the parent's last lines, sibling briefs side by side), or accept the space?
2. `1` / `2` mean "answer" in a question and "bucket" elsewhere. Is the mode switch safe, or
   should answers stay on `y` / `n` / `Enter` and options on `Shift+1..9`?
3. A watch-only session that pushed 3 min ago: grey ring (watch-only) or green dot (moving)?
   Round 2 draws the ring for "quiet 15 min" and the dot for children that still push. Is the
   15 min line right for cloud sessions that are polled every few minutes?
4. `last_seen` after 1 s of selection: does `j` held down mark rows as seen by accident, and
   should "seen" need the brief detail to have loaded?
5. NEEDS YOU cap of 8 at 800 px leaves 10 rows for groups. With 20 questions open, is the
   bucket key enough, or should groups fold fully while the section is over the cap?
6. The table for the ready fold duplicates the PRs view. Jump to the PRs view instead?
7. Light theme and the narrow layout (under 1100) were not drawn in this round.
8. PRs, Feed, Ledger, Diary, Settings: only the frame changes apply. Do they need the
   verdict-first pattern too (PRs detail is the first candidate)?
