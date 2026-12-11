# Neil — UX design

This file describes the window of Neil as it is: the Stage. The full specification is
[design/redesign/stage-spec.md](design/redesign/stage-spec.md). The design history is in
`docs/design/redesign/` and in git.

Companion to `SPEC.md` §9 and `PLAN.md`. Scope: the desktop GUI (`neil-ui`, feature `gui`).
Safety invariants (`PLAN.md` §7) outrank everything here: answers only through a fresh
guard, no write paths beyond compiled shapes, secrets never shown or logged.

## 1. Who uses it and for what

One developer supervising 3–20 cloud sessions (or many more) while doing other work. They
glance, act, leave.

| # | Workflow | Where |
|---|---|---|
| W1 | **Triage**: which session needs me? | the Line, the Triage pane, `Down`, `Alt+G` |
| W2 | **Answer** a yes/no or numbered ask | the decision card: `y` `n` or `1`–`9` select, `Enter` sends |
| W3 | **Send a line** to a session | `i` (reply), type, `Ctrl+Enter` |
| W4 | **Type into the session** like a terminal | `Alt+Enter`; `Ctrl+Shift+T` leaves |
| W5 | **Start** a session | `Ctrl+K` |
| W6 | **Read the terminal** of a session | `t` in a session pane |
| W7 | **Pull requests**: review, approve, start a session on one | `Alt+R`, `Shift+A`, `f` |
| W8 | **Find** a session, a pull request or a command | `,` then type a name; `/` in a pane or lens |
| W9 | **Housekeeping**: archive, terminate, pin, mute, snooze, note | keys on the object; `.` lists them |
| W10 | **Why is it here?** | `w` |
| W11 | **Learn the keys** | the action row, `.`, `?` or `F1` |

## 2. Principles

1. **Attention is the product.** Red ("needs you") is the only loud thing on screen. The rest
   is quiet until it matters.
2. **Keyboard first, pointer complete.** Every action has a key. Every key can be found: the
   action row shows what works now, `.` lists the keys of the object, `?` shows all. All three
   come from the live registry.
3. **Never a blank pane.** An empty state says what it is and the one key that fills it.
4. **Nothing answers by accident.** An answer key works only as the first key after a key
   that types nothing. `Enter` sends only what is drawn as selected.
5. **Honest state.** Not-live, queued, failed and stale are stated in words. A refusal (stale
   guard, no prompt) shows as a notice, never silently. Colour is never the only signal.
6. **Logic is testable.** The GUI shell only maps view-model structs (`neil_ui::view`) to
   elements. Decisions live in feature-free modules with unit tests.

## 3. Visual system (`crates/neil-ui/assets/neil.css`)

Dark and light themes (`Ctrl+T`), low-chroma surfaces. Colour is reserved for meaning. Tokens
are `--cv-*` custom properties; the list and the contrast minimums are in stage-spec §15 and
checked by `contrast.rs`.

- **Type.** UI: Inter, then DejaVu Sans. Mono: JetBrains Mono, then DejaVu Sans Mono. Sizes 13 / 12 / 11 px.
- **Blue** (`--acc`) means focus and selection only. **Red** marks asks, the decision card,
  the away card and the ask strip only.
- **Boundaries.** Every control (key cap, option, field, check box) has a 1 px `--ctl` border.
  A focused pane has a 2 px `--acc` border.
- **Smallest text 11 px, smallest target 24 px high.**
- **Zoom** `Ctrl+=` `Ctrl+-` `Ctrl+0`.

**Marks** (shape and colour, so they survive colour-blindness and grey-scale):

| State | Mark | Colour |
|---|---|---|
| asks | filled square | red |
| stuck | hollow square | yellow |
| moving | filled dot | green |
| review | two bars | teal |
| quiet | ring | grey |
| pending | two posts | violet |

A mark means a session state. Any other kind (pull request, run, config change, Neil item)
is a boxed word. Check results are words (`passed`, `running`, `queued`).

## Stage

The Stage is the window layout of Neil, and the only one. The classic layout (a list of
views with a rail, an inspector and a footer) was removed in PLAN phase 17.

`global.layout = "stage"` is the default and needs no line in `neil.toml`. `NEIL_LAYOUT=stage`
does the same for one run. `classic`, in the file or in the variable, opens the Stage and
shows one notice that the classic layout is gone.

### The parts

- **Line.** The one bar at the top, 32 px high. It counts what waits for you, the oldest
  item, and the fleet: how many sessions are moving, in review or quiet. A notice sits at
  its right end and names the last act.
- **Stage.** Everything under the Line. It shows one thing at a time.
- **Triage.** The default. The oldest item that waits for you is on the stage, in one
  pane. Answer it there, or go to the next one with `Down`.
- **Focus.** One to three panes, each for one object: a session, a pull request, a run, a
  config change. Focus is what you see after you open something from a list.
- **Lens.** A full list: queue, sessions, pull requests, workflows, feed, ledger, diary and
  settings. Artifacts and notices are lenses too. `Enter` on a row opens it on the stage.
  `Esc` goes back.
- **Strip.** The status row under the head of each session pane in Focus. It names the
  session's state and the keys that act on it right now.
- **Menu.** `,` opens the menu. It has every action, grouped, with its key. A find field
  at its top filters the list. `.` lists the keys of the object in front of you.

### Words you will see

- **Waits** means the item needs you: a question, a permission, a stuck session, a review.
- **Handled** means you acted on it. Neil keeps the last 20 acts. The text of a question
  or an answer is never kept there.
- **Opened** means you opened a session on claude.ai. Neil does not know if you answered
  there, so the item is set aside, not answered.
- **Clear** means nothing waits and Neil could check every source. **Filtered** means a
  filter hides what waits. **Stale** means the sources could not be checked, so what you
  see may be old.

### Keys that answer

- A key that types text never answers by itself. An answer key (`y`, `n`, `1` to `9`)
  works only as the first key after a key that types nothing.
- A stray letter locks the pane: nothing is sent, and the card says "Keys are off". `Esc`
  turns them on again.
- `Enter` sends only what is drawn as selected.
- Things that leave Neil or cannot be undone have a confirm. `Ctrl+Enter` accepts it
  (`Ctrl+J` in a terminal without the kitty keyboard protocol). Any other key closes
  the confirm and does nothing else.
- The digits `1` to `8` open the lenses only where no object has the keyboard (the stage
  with no item, a lens). On an object a digit is an answer key or a stray key.
- `Ctrl+Z` takes back your last act where Neil can.

### First run

The first time you start the Stage, a card lists the keys that moved from the classic
layout. It is the notice of the switch. `Esc` closes it. It does not come back.

### Keys with no object in focus

The table is generated from the key registry. Keys of an object (a session, a pull request)
are shown by `.` on that object.

<!-- stage-keymap:begin -->
| Key | Action |
|---|---|
| `,` | menu |
| `Ctrl+K` | menu |
| `Ctrl+P` | menu |
| `F10` | menu |
| `Ctrl+Shift+Space` | menu |
| `Alt+G` | queue |
| `Alt+S` | sessions |
| `Alt+R` | pull requests |
| `Alt+O` | workflows |
| `Alt+F` | feed |
| `Alt+L` | ledger |
| `Alt+D` | diary |
| `Alt+,` | settings |
| `Ctrl+,` | settings |
| `Alt+V` | split right |
| `Alt+C` | close pane |
| `Alt+B` | facts column |
| `Tab` | next pane |
| `Shift+Tab` | previous pane |
| `Down` | next |
| `PgUp` | page up |
| `PgDn` | page down |
| `/` | find inside the pane |
| `.` | all actions |
| `?` | help |
| `F1` | how do I… |
| `Esc` | back |
| `Ctrl+Z` | take back my last act |
| `Ctrl+N` | new session… |
| `Shift+P` | profile… |
| `Alt+Shift+P` | filters off |
| `Ctrl+Shift+P` | filters off |
| `Ctrl+T` | theme |
| `Alt+Shift+L` | look |
| `Ctrl+Shift+L` | look |
| `Alt+Shift+N` | not now |
| `Ctrl+Shift+N` | not now |
| `Alt+Shift+C` | copy |
| `Ctrl+Shift+C` | copy |
| `Alt+Shift+V` | paste |
| `Ctrl+Shift+V` | paste |
| `1` | queue |
| `2` | sessions |
| `3` | pull requests |
| `4` | workflows |
| `5` | feed |
| `6` | ledger |
| `7` | diary |
| `8` | settings |
<!-- stage-keymap:end -->

Regenerate the table after a key changes: `UPDATE_DOCS=1 cargo test -p neil-ui --test docs_ux`.

## Layout

```
┌ Line 32 ── Neil ▾ Triage │ 75 waiting · oldest ≥ 2d  ■ asks  □ stuck  PR run config │ fleet │ next … │ usage ┐
├ pane head: position · mark · title · [CLOUD] · repo · PR · here because ────────────────────────────────────┤
│ tab strip (shells)            hosted sessions in Focus only                                                  │
│ strip                         session panes in Focus only: the state and the keys that act now               │
│ body: main column                                             │ facts column                                 │
├ action row: key chips for the object in its state ··········· .  , ──────────────────────────────────────────┤
```

The Line is the only fixed chrome. The window opens at 1400×900 (minimum 480×320).
The layout depends on the window width:

| Class | Width | Panes at most | Triage | Lens |
|---|---|---|---|---|
| compact | under 900 | 1 | stacked: card, evidence, facts row | one column and a peek foot |
| narrow | 900–1099 | 1 | main and right column | one column and a peek |
| mid | 1100–1599 | 2 | main and right column | one column and a peek; from 1320 two columns |
| wide | 1600 and more | 3 | main, up next, right column | two columns and a peek |

- A pane shows one object: a hosted session, a watched session, a pull request, a run, a
  config change or a lens. Zoom changes the class: 200 % at 1440×900 is compact.
- When the class shrinks, panes close from the right and go to `back`.
- The action row and the cards come from one chip list per object and state. A chip shows
  only when its key acts now. `.` and `,` are never dropped.
- Every chip, Line segment, row, tab and pane head can be clicked. The wheel scrolls the
  pane under the pointer.
- Neil never shows the question, an option or a command of a session in the Line, a peek or
  a strip.

### The Line

The Line counts what waits (`75 waiting · oldest ≥ 2d`), by kind: Neil items, asks, stuck
sessions, and pull requests, runs and config changes. It shows the fleet (moving, review,
quiet), the profiles when there are several, the age of each source, the next items and the
usage of the plan (`5h 62% · 7d 31%`). `[opened] n` counts asks you opened on claude.ai.
Chips appear only when true: `settings: unsaved`, `notifications: muted`, a profile or
lens filter, `stale: cloud 6m`. A segment is a button. When the Line is narrow it drops the
least important segments first. It never drops the menu button, the mode, the total, asks,
stuck, `[opened]`, a stale chip or a filter chip.

### Triage and Focus

Triage puts one queue item in one pane. The head says why it is here (`here because: oldest
ask (2d)`). The stage never changes by itself: a new arrival changes the Line only. An item
that was resolved elsewhere says so and waits for a key. `Down` takes the next item.

Focus shows one to three panes side by side. `Alt+V` splits. `Alt+C` closes. `Tab` and
`Shift+Tab` move the focus. `Shift+O` opens the related object (a session's pull request, a
pull request's session) in a pane beside. `Alt+B` turns the facts column on or off; `[` `]`
page it. Only the terminal of the focused pane is live. The other panes show a snapshot.

`Shift+PgUp` and `Shift+PgDn` scroll the terminal of a session back and forward; `End` goes
back to the live end. `/` finds text in the terminal's history: type, then `Enter` for an
older match and `Shift+Enter` for a newer one. `Down` leaves the field and keeps the search;
`Esc` clears it. In a terminal that has the keyboard these keys go to the program.

### The strip

Every session pane in Focus has the strip under its head. It shows one state at a time: idle,
scrolled back, a new ask, stuck, a Neil item, sent, not sent, opened, changed, stale. In
terminal focus it names the two chords that reach the next item: `Ctrl+Shift+L` look and
`Ctrl+Shift+N` not now. When the strip changes the item it names by itself, both chords are
held for 0.8 s.

`Ctrl+Shift+L` opens the named item as a **visit**: a short pane over the top rows of the
terminal, or a full pane. The terminal keeps running and its grid is not resized. `Esc` goes
back to the terminal. After a send the pane stays and shows `sent`; a late `Enter` or `y`
reaches nothing.

## Lenses, menu and help

A lens is a full list for one thing: queue, sessions, pull requests, workflows, feed, ledger,
diary, settings. Notices, artifacts and allow rules are lenses too; open them by name.

| Key | Lens |
|---|---|
| `Alt+G` | queue |
| `Alt+S` | sessions |
| `Alt+R` | pull requests |
| `Alt+O` | workflows |
| `Alt+F` | feed |
| `Alt+L` | ledger |
| `Alt+D` | diary |
| `Ctrl+,` | settings |

- The lens head holds the title, the filter field (`/`), the counts, the layout and sort, and
  the source ages. One or two list columns sit beside a peek that shows the selected row.
- `Enter` opens a row on the stage. `Esc` goes back. A lens in a Focus pane has one column.
- A lens opened by its key selects its first row that is not a group head. In Sessions that
  is the first row of "Needs you". The PR lens lists "ready to approve" first.
- The Sessions lens lists what needs you first, then the stale fold, your own groups, then
  one group per repository. Sessions with the same title are one row; `l` opens it. A group
  folds with `c`. `Space` marks, `Shift+J` and `Shift+K` extend the marks. Sessions is one
  list column beside its peek; a longer list pages.
- Local sessions Neil did not start (`claude agents --json`) are the last group, "Local, not
  started by Neil". One that waits for you is in "Needs you" and in its count.
- `o` on a cloud row opens that session on claude.ai, whether the cloud list works or not.
  When your organization refuses the cloud list, or claude is too old to list it, one strip
  under the head says so once, with the time of the last good list ("Cloud rows as of
  21:26"); those rows are greyed, ask nothing and go after a day. On a local row `o` opens
  claude.ai.
- The Workflows lens (`Alt+O`) groups "Scheduled" (scheduled workflows and cloud routines)
  and "Manual". It opens on the first scheduled row. Schedules read as words ("daily 02:30
  Berlin", "Mondays 09:00 Berlin"). The "Scheduled" head shows the runs this week, the
  failures and each next run; for a cloud routine it says "schedule on claude.ai" (Neil
  never asks claude.ai for it).
- A lens keeps its selection and filter while Neil runs. A draft in Settings is kept when
  you leave; the Line shows `settings: unsaved`.
- Settings: `Enter` on a text or number value opens a field with the value; `Enter` takes
  it into the draft, `Esc` cancels. Save and the rest are found by name while Settings is
  open: `settings: save the draft…`, `settings: undo the last save…` (each asks first;
  `Ctrl+Enter` writes the config file), `settings: reset the value`, `settings: show the
  draft as a diff`, `settings: add an entry…`, `settings: rename the entry…`, `settings:
  make the entry the default`.
- Diary and Ledger: pick a session with `l`, then by name `diary: assign a topic…`,
  `diary: add a learning…`, `diary: edit the note…`, `diary: memory files of the repo`. In
  the Ledger's learnings list (`v`): `ledger: edit the learning…`, `ledger: add a
  learning…`. On any session: `assign a topic…`, `add a learning…`. Each opens one field:
  `Enter` saves, `Esc` cancels.

**The menu.** `,`, `Ctrl+P` or `Ctrl+Shift+Space` opens one panel with a find field. With the
field empty it shows the map of the global keys (go, panes, Neil). A plain character is text
for the find field. Typing narrows a list of sessions, pull requests and commands. `Enter`
acts only on a row chosen with `Up` and `Down` or a click. A command with an outside effect
opens its dialog or confirm; `Enter` in the find field never runs it.

Commands with no key are found by name: `resume session…`, `run workflow…`, `edit config with
Claude…`, `work on it here…` (a cloud session that ended with a checkout: claude continues
it there; uncommitted changes get a worktree under Neil's data dir, nothing is stashed),
`work on this PR here…`, `assign a topic…`, `add a learning…`, `post to anu…`, `anu: use
identity …`, `new local session alongside…` (any cloud session with a known
branch and checkout, also while it runs: fetches the branch, makes a worktree under Neil's data
dir on a new local branch `neil/<id>-<n>` and starts a fresh claude there; the cloud session is
untouched, nothing is pushed, stashed or reset; several are allowed, the cloud row then says
"linked to N local sessions" and `Shift+O` opens the next). A cloud session found on claude.ai
has no folder of its own: the checkout is `[[repos]] path`, else a git checkout one level under the
profile's work_dirs whose `origin` is the repository (scanned once per config load, off the UI
thread; repositories outside the profile's scope are never looked for). With none, the key says
`No checkout of owner/name known: add it under Settings → Repositories (slug + path)` and, when
a work folder exists, opens a confirm naming `git clone <url> <work_dirs[0]>/<name>` (ssh URL if
your checkouts use ssh; `<name>-<owner>` if the name is taken); `Ctrl+Enter` clones off the UI
thread with progress in the toast (`cancel the clone` stops it and removes the partial folder),
then goes on. Neil reads no token: plain `git` with your credential helper. `add its checkout in
Settings…` opens Settings → Repositories on the slug. `scheduled`, `send F1 to the terminal`, `profile…`, `notices`, `artifacts`, `allow rules`, `what can I do`, `only what I can
answer here`, `setup`, `integrations`, `charts`, `try cloud discovery`, `open the config
file`, `check the config`, `show Neil's paths`.

**Post to anu.** `post to anu…` opens a dialog that says which identity it posts as. Write
the post (`Enter` is a new line). `Ctrl+Enter` shows the preview; nothing is posted yet.
`Ctrl+Enter` again posts exactly what the preview shows. Change the text and the preview
is gone: `Ctrl+Enter` shows a new one. `anu: use identity …` switches the identity.

**Claude slash commands.** With a Claude session of yours in focus, the menu also lists its
slash commands (`/compact`, `/context`, and the commands and skills of the repository). Type
`slash` to see them all, or `/` and a name. `Enter` puts the command into the reply field
(on an ask) or the follow up field, where the cursor is. Nothing is sent until `Ctrl+Enter`.
In the field, `Ctrl+P` opens the menu over it.

**Profiles in setup.** "Add a profile" asks for the name, then for the Claude login folder
(`~/.claude-<name>` by default, written as `profiles.<name>.claude_config_dir`; `Esc` there
cancels the add). A folder another profile uses is refused (a profile with none set uses
`~/.claude`). The highlighted profile's row shows its folder; `y` copies the sign-in line
`CLAUDE_CONFIG_DIR=<folder> claude` (then `/login`, typed by the person). "Already signed in
here" shows when a login file is in the folder (presence only; no file is read).

**Help.** `F1` opens the quick sheet "How do I…" from anywhere, a terminal too. It lists
tasks in your words with their key, made from the keymap (a key that does not exist is never
shown). One row per key: `Alt+Enter` reads "type in it · claude.ai if cloud". A task with no
key shows `, then`: open the menu and type the task. `Tab` goes to the Keys and What can I do
tabs; `?` opens help. `.` lists the keys of the object in front of you, with
words. It never holds an answer key. `Enter` in that list acts only on a row chosen with
`Up`, `Down` or a click.

**Layers.** `Esc` goes back one layer: it unlocks, clears a selection, closes a confirm, field,
visit or dialog, clears marks, then pops `back`. A confirm is a bar over the bottom of the
pane. `Ctrl+Enter` accepts it. Every other key closes it and does nothing else. A dialog
(`Ctrl+K` new session, resume, run workflow, edit config with Claude) uses `Tab` for the next
field, `Ctrl+Enter` to start and `Esc` to close; the draft is kept.

## Keys per view

These are the keys of an object or of a lens (stage-spec §12.3 and §12.4). The global keys
are in the table of the chapter [Stage](#stage). `.` shows the keys of the object in
front of you. Rebind with `[[bind]]`.

| Object | Keys |
|---|---|
| Queue item or session | `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute |
| Any object with a related one | `Shift+O` the related object beside |
| Hosted ask, yes/no | `y` `n` select · `Enter` send · `i` reply (`Ctrl+Enter` sends) |
| Hosted ask, numbered | `1`–`9` select · `Enter` send · `i` reply |
| Hosted session | `t` terminal view · `Alt+Enter` type in it · `f` follow up… · `a` archive… · `Shift+X` terminate… · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `[` `]` facts page · `Alt+T` new shell · `Alt+X` close shell · `Alt+H` history · `Alt+1`–`5` shell tab · `Shift+PgUp` `Shift+PgDn` scroll the terminal · `End` back to live · `/` find in its history |
| Watched ask or session | `Enter` or `Alt+Enter` open on claude.ai · `r` check now · `Shift+D` attach here… (when offered) · `a` · `e` · `w` · `[` `]` |
| Run-locally request | `Shift+S` open a shell with it… · `Shift+X` skip… · `i` result field |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` open |
| Workflow run | `Shift+R` rerun… · `l` log · `f` · `o` |
| Config change | `k` keep · `Shift+X` discard… · `d` diff |
| Neil item | `o` open the fix |
| Confirm | `Ctrl+Enter` accept · every other key closes it |
| Locked pane | `Esc` · `Ctrl+Z` · chords · pointer |

In a lens:

| Key | Action |
|---|---|
| `j` `k` arrows `PgUp` `PgDn` `Home` `End` | move |
| `h` `l` | fold, unfold |
| `[` `]` | previous, next group head (the Ledger: its period) |
| `Enter` · `Alt+Enter` | open the row on the stage · go type in it (session rows) |
| `Space` · `Shift+J` `Shift+K` | mark · extend marks |
| `/` · `v` · `s` | filter · layout · sort |
| `t` · `a` · `u` · `c` · `r` | terminal view · archive… · unread · collapse the group · refresh |
| `Shift+A` `Shift+M` `Ctrl+Shift+A` · `f` | PR lens: approve…, auto-merge…, approve all… · start a session on it… |
| `Shift+G` · `Ctrl+N` · `F2` · `Alt+J` `Alt+K` | Sessions lens: move to an own group (or a new one) · new group from the marks · rename the own group · move that group down, up |
| `Shift+F` | PR lens: scope (mine or all) |
| `Shift+A` `Shift+X` · `r` | Allow rules lens: allow…, revoke… · read the suggestions again |
| pointer | click selects · check box marks · `Shift`+click range · double click opens |

**Pull requests.** The PR lens has groups: needs me, waiting, mine, review requested, and
"watched" for a `pr_watch` source. Each watched row shows `✓` when it is ready or `○` with
the reasons it is not. Approving is always deliberate: `Shift+A` and `Ctrl+Shift+A` open a
confirm that names the pull request (or lists them all), and `Ctrl+Enter` writes. Each write
is pinned to the head commit you saw. Your own pull request is never approved; `Shift+M`
offers auto-merge. A repository whose policy does not allow the act says so. Nothing
approves from a schedule. See [WORKFLOWS.md](WORKFLOWS.md#approve-never-unattended).

**Cloud sessions.** A cloud session that Neil can only watch has no terminal and no answer
route. Its ask card opens the claude.ai page (`Enter`). Neil sets the item aside as
`opened` for 10 minutes and does not know if you answered. When a cloud session asks you to
run a command locally, `Shift+S` opens a shell in the session's checkout with the command
pasted and **not started**; you read it and press `Enter`. Neil never runs a command a cloud
session asks for. See [CLOUD_FOLLOW.md](CLOUD_FOLLOW.md).

**Marks.** `Space` marks a row (on a fold or a title row: all sessions in it). `Shift+J`,
`Shift+K` and `Shift+Down` `Shift+Up` extend the marks. With marks set, `a` archives the
marked rows after a confirm that lists them. `.` lists `snooze`, `pin` and `mute` for all
marked rows. `Esc` clears the marks. One bulk act is one undo entry.

**Empty and error states.** A lens or pane without rows says why in one sentence and names
one key. A failed load is one warning line with the reason (for example `Could not load checks
— …`). `Clear`, `Filtered` and `Stale` are different words; see the Stage chapter.

## Terminal focus (typing straight into a session)

`t` shows a session's terminal in the pane. The keys stay with Neil. The keyboard goes to the
terminal only by `Alt+Enter`, by `Alt+T` (new shell tab), by a click in the terminal, or by
`Esc` back to a snapshot that had it. Neil never gives the keyboard by itself.

In terminal focus every key goes to the session as an xterm sends it (`crate::termkeys`):
text in any script, `Enter`, `Shift+Enter` (a new line in Claude Code's prompt), `Backspace`,
`Tab`, `Shift+Tab`, `Esc`, arrows, `Home` `End`, `PgUp` `PgDn`, `Insert`, `Delete`, `F2`–`F12`,
modifier combinations, `Ctrl+<key>` control codes, `Alt` as an `ESC` prefix (not on macOS,
where Option types characters). Claude's own dialogs and menus are answered there directly.

Only these chords stay Neil's (stage-spec §12.2):

| Chord | Action |
|---|---|
| `Ctrl+Shift+T` | leave the terminal |
| `Ctrl+Shift+Space` · `F10` | the menu |
| `Ctrl+Shift+L` | look: open the item the strip names (a visit) |
| `Ctrl+Shift+N` | not now: put the strip's item off; it stays in the queue |
| `Ctrl+Shift+C` `Ctrl+Shift+V` | copy, paste (macOS also `Cmd+C`, `Cmd+V`) |
| `Ctrl+Enter` | held back: not sent to the terminal; the strip says why |
| `F1` | the quick sheet; `send F1 to the terminal` (by name) sends it to the program |

A terminal without the kitty keyboard protocol cannot send `Ctrl+Shift+<key>` (TUI plan E4).
There `Alt+Shift+T` `L` `N` `C` `V` do the same as their `Ctrl+Shift` twins, and `F10`
opens the menu. Zoom is the terminal's own.

Why `Ctrl+Shift`: a terminal sends the same byte for `Ctrl+Shift+<key>` as for `Ctrl+<key>`,
so no program needs it. A missed `Shift` sends `Ctrl+L` (redraw) or `Ctrl+N` (history),
which is harmless at a prompt. `Ctrl+Enter` is the same byte as `Enter` in a terminal, so no
program can depend on it.

Paste is wrapped in `ESC [200~` … `ESC [201~` only when the application enabled bracketed
paste, with every `ESC` dropped from the text. Otherwise it is sent as is with line ends as
`\r`. At most 512 KiB.

The wheel over the terminal is reported to the application when it asked for the mouse
(`DECSET 1000`–`1003`). Otherwise it scrolls Neil's history, and the next key typed returns
to the live screen. The session ending leaves terminal focus. A terminal that ended says so
and takes no keys; `Alt+T` opens a new shell.

Keys are written in order through one queue (`Orchestrator::send_keys`): local surface only,
gated like `send_line`, no guard (you see each keystroke land) and nothing recorded per key.
Sessions run with `TERM=xterm-256color` and `COLORTERM=truecolor` unless their profile sets
them.

## Key delivery

Section numbers `§` and codes K1 to K9 here name [design/redesign/stage-spec.md](design/redesign/stage-spec.md).

`neil keyprobe` opens a bare window and prints one tab-separated row per key event: state,
logical key, key without modifiers, physical key, text, location, repeat, modifiers. It uses
no renderer and no Neil code. It shows what the OS, the layout and the window system hand to
winit, which is all `keymap::chord_from_event` gets (stage-spec §13, K1 to K8). Press `Esc`
twice or close the window to stop.

```
cargo build -p neil-desktop --features gui
target/debug/neil keyprobe > keyprobe-<env>.tsv
target/debug/neil keyprobe --macos-option-as-alt        # macOS: left Option as Alt (`=both` for both)
```

Linux rows were run on Xvfb (X11, no window manager, no GNOME, no sway), 2026-12-07, winit
0.31.0-beta.4, by sending the keys with `xdotool key` (digit row and `-`/`=` by keycode, the
rest by keysym). The layouts were set by starting Xvfb with the layout as its default
(`Xvfb -xkbdir`), because `setxkbmap` exited 0 on this Xvfb and changed nothing. The rows are
replayed on `Platform::Linux` in `crates/neil-ui/tests/chords.rs` (`linux_x11_us_rows`,
`linux_x11_azerty_rows`, `linux_x11_qwertz_rows`); all give the chord of §12. GNOME and sway
with `Mod1` are not covered: see "To be run by the maintainer".

### Linux X11 (Xvfb): the same on US, French AZERTY and German QWERTZ

The last column is the chord `chord_from_event` returns on Linux.

| Pressed | Logical | Physical | Mods | Chord |
|---------|---------|----------|------|-------|
| `Alt` + `B C D F G H J K L O P R S T V X` | the letter | `KeyB` … `KeyX` | `alt` | `alt+<letter>` |
| `Alt+Enter` · `Ctrl+Enter` | `Enter` | `Enter` | `alt` · `ctrl` | `alt+enter` · `ctrl+enter` |
| `Shift+Down` `Up` `Right` | `ArrowDown` … | `ArrowDown` … | `shift` | `shift+down` … |
| `Ctrl+K` `P` `T` `N` | the letter | `KeyK` … | `ctrl` | `ctrl+<letter>` |
| `Ctrl+Shift+T` `L` `N` `C` `V` `P` | the capital (`T`) | `KeyT` … | `ctrl+shift` | `ctrl+shift+<letter>` |
| `Ctrl+Shift+Space` | `" "` | `Space` | `ctrl+shift` | `ctrl+shift+space` |
| `Super+L` | `l` (after a `Meta` press) | `KeyL` | `super` | `super+l` |

Some letters have the same logical key and a different physical key: `Ctrl+Z` is physical
`KeyZ` (US), `KeyW` (AZERTY), `KeyY` (QWERTZ); `Ctrl+Shift+A` is `KeyA` on US and QWERTZ,
`KeyQ` on AZERTY; `Ctrl+,` is `Comma` (US, QWERTZ) and `KeyM` (AZERTY). The chord is the
logical letter in all three.

### Linux X11 (Xvfb): where the layouts differ

Logical / physical, then the chord.

| Pressed | US | AZERTY (`fr`) | QWERTZ (`de`) | Chord |
|---------|----|---------------|---------------|-------|
| `Alt+1` | `1` / `Digit1` | `&` / `Digit1` | `1` / `Digit1` | `alt+1` |
| `Alt+2` | `2` / `Digit2` | `é` / `Digit2` | `2` / `Digit2` | `alt+2` |
| `Alt+3` | `3` / `Digit3` | `"` / `Digit3` | `3` / `Digit3` | `alt+3` |
| `Alt+4` | `4` / `Digit4` | `'` / `Digit4` | `4` / `Digit4` | `alt+4` |
| `Alt+5` | `5` / `Digit5` | `(` / `Digit5` | `5` / `Digit5` | `alt+5` |
| `Ctrl+0` (key 0, no Shift) | `0` / `Digit0` | `à` / `Digit0` | `0` / `Digit0` | `ctrl+0` |
| `Ctrl+=` | `=` / `Equal` | `=` / `Equal` | `Ctrl+Shift+0`: `=` / `Digit0`; or the `´` key: dead / `Equal` (K2) | `ctrl+=` |
| `Ctrl+-` | `-` / `Minus` | the 6 key: `-` / `Digit6` | the `-` key: `-` / `Slash` | `ctrl+-` |
| `Ctrl` + the key that is `-` on US | — | `)` / `Minus` | `ß` arrives as `Unidentified(0x00DF)` / `Minus` | `ctrl+)` · nothing |
| `[` | `[` / `BracketLeft` | `[` / `Digit5`, AltGr | `[` / `Digit8`, AltGr | `[` |
| `]` | `]` / `BracketRight` | `]` / `Minus`, AltGr | `]` / `Digit9`, AltGr | `]` |
| `,` | `,` / `Comma` | `,` / `KeyM` | `,` / `Comma` | `,` |
| `.` | `.` / `Period` | `.` / `Comma` + `shift` | `.` / `Period` | `.` |
| `/` | `/` / `Slash` | `/` / `Period` + `shift` | `/` / `Digit7` + `shift` | `/` |
| `?` | `?` / `Slash` + `shift` | `?` / `KeyM` + `shift` | `?` / `Minus` + `shift` | `?` |

### Linux X11 (Xvfb): German AltGr

AltGr is the right `Alt` key on `de`. Winit on X11 sends it as its own key press
(`Named(AltGraph)`, physical `Unidentified(Xkb(0x0054))`) and then the typed character with
the modifiers column empty (`-`): no `alt` flag is set, so no chord can form (K4).

| Pressed | Logical | Physical | Mods | Chord |
|---------|---------|----------|------|-------|
| `AltGr+Q` | `@` | `KeyQ` | `-` | `@` (a text key; text in a field) |
| `AltGr+8` | `[` | `Digit8` | `-` | `[` |
| `AltGr+9` | `]` | `Digit9` | `-` | `]` |
| `AltGr+7` | `{` | `Digit7` | `-` | `{` |
| `AltGr` + the `+` key | `~` | `BracketRight` | `-` | `~` |

### What the Linux rows show

- K3 and K8 hold: the letter on the key is the letter of the chord on all three layouts, and
  the digit chords read the physical key (`Alt+&` on AZERTY is `alt+1`).
- K4 holds on X11 by a different route than the flag: AltGr is never in `mods`, so no `alt`
  is set. `KeyMods.alt_graph` stays false on X11; the rows give the same chords with it set.
- §13.1 says `Ctrl+=` has no reachable form on QWERTZ. It has two: `Ctrl+Shift+0` and
  `Ctrl+´` (dead key, read as the physical `Equal`). `Ctrl+ß` gives nothing. Help may say
  `Ctrl+Shift+0` there. The `-` key (`Ctrl+-`) works.
- On AZERTY `.` and `/` need `Shift` and `[` `]` need AltGr. Shift is dropped for symbols and
  AltGr sets no flag, so all four are still the plain keys of §12. On AZERTY `Ctrl+-` is the
  6 key, and `Ctrl+0` is the 0 key without Shift (which types `à`).
- `Super+L` reaches the app: Xvfb has no window manager to take it. Desktops that take Super
  are why `keys.go_modifier = super` has the check of §13.4.
- Release rows carry the modifiers of the moment before the release. Only `Pressed` rows
  were used.

### K9: what the renderer shell did with keys

Before the vendored patch, `blitz-shell` 0.3.0-beta.6 (`src/window.rs`) handled six keys by
itself, by physical key, with no way for an app to turn them off:

| Chord | Upstream did |
|-------|--------------|
| `Alt+D` | drew a layout debug overlay |
| `Alt+H` | drew a hover highlight |
| `Alt+T` | printed the taffy layout tree to stdout |
| `Ctrl` or `Super` + `=` · `-` · `0` | zoomed the document by +0.1, -0.1, back to 1.0 |

After the patch (`vendor/blitz-shell/PATCH.md`) it handles none; the test
`renderer_shell_handles_no_key` guards it. The upstream rows come from the source, not from a
run of the unpatched shell. In the running app (patched, `neil demo`,
Xvfb with Mesa's software Vulkan driver, 2026-12-07): `Alt+T`, `Alt+D`, `Alt+H`, `Ctrl+=`,
`Ctrl+-` and `Ctrl+0` sent with `xdotool` left stdout empty and the app running. There was no
screenshot check of the overlays and no run of the unpatched shell as a control.

### Key probe (3.2): one row per environment

Rows of the key probe in "Key delivery". A row is measured when its probe file is in the
repository and its table is above.

| Environment | Result |
|-------------|--------|
| Linux X11 (Xvfb), US, French AZERTY, German QWERTZ | measured: see "Linux X11 (Xvfb)" above |
| Linux GNOME (Wayland) | not yet measured |
| Linux sway with `Mod1` | not yet measured |
| macOS, US, German, `--macos-option-as-alt` | macOS: not yet measured |
| Windows, US, German with AltGr, AZERTY | Windows: not yet measured |

### To be run by the maintainer

Not run yet; each needs that machine. Same steps everywhere:

1. Build: `cargo build -p neil-desktop --features gui`.
2. Run: `target/debug/neil keyprobe > keyprobe-<env>.tsv` (macOS Option rows:
   `target/debug/neil keyprobe --macos-option-as-alt > keyprobe-macos-optalt.tsv`). Click the
   window so it has the focus. The first line of the file names the OS, desktop, session and
   backend.
3. Press, in this order, one at a time (the digits on the physical digit row; if a chord has
   no key on the layout, press nothing and note it): `Alt+` each of
   `B C D F G H J K L O P R S T V X` · `Alt+1` `2` `3` `4` `5` · `Alt+Enter` · `Ctrl+=` ·
   `Ctrl+-` · `Ctrl+0` · `Ctrl+Shift+T` `Space` `L` `N` `C` `V` `P` `A` · `Ctrl+Enter` ·
   `Ctrl+K` `P` `Z` `T` `N` `,` · `Shift+Down` `Up` `Right` · `[` `]` `,` `.` `/` `?` ·
   `Super+L` (the Windows key; on macOS press `Cmd` in place of `Ctrl` for the `Ctrl` chords,
   in a second pass) · then the extra presses of your row below. Press `Esc` twice.
4. Paste the logical, physical and mods columns of the `Pressed` rows (not the modifier
   keys) into a new table under the environment line: OS and version, layout, window system,
   date.
5. Check each against §12. A row that gives a different chord, or none, is corrected in the
   one stage chord table in the registry, not in `chord_from_event`; add the row to
   `crates/neil-ui/tests/chords.rs` as the Linux rows are.

Extra presses per environment. "Expected" is a guess to compare with, not a result.

| Environment | Extra presses | Look for |
|-------------|---------------|----------|
| macOS, US | `Option+` each K8 letter, `Option+1`…`5`, `Option+[`, `Option+]` | Expected: logical is the Option character (`å ∫ ç ∂ …`), physical is the letter; K1 (2) reads the physical key. `Option+E I N U` are dead keys. |
| macOS, German | `Option+5`, `Option+6` (`[` `]`), `Option+L` (`@`), `Option+Q` | K1 (1): `[` `]` are keys of the object (§13.1). |
| macOS with `--macos-option-as-alt` | the K8 letters, `Option+1`…`5` | Expected: logical is the plain letter, mods `alt`, as on Linux. |
| Windows, US | `Alt+Space` (check nothing opens) | `Alt` letters delivered. A lone `Alt` press may move focus to the system menu. |
| Windows, German with AltGr | `AltGr+Q` (`@`), `AltGr+8` (`[`), `AltGr+9` (`]`), `AltGr+7` (`{`) | Expected: AltGr is `ctrl` plus right `alt`, which K4 reads as typed (`windows_alt_gr` in `chord_from_event`). Record the mods column exactly. |
| Windows, AZERTY | the digit keys with `Alt`, `Ctrl+Shift+0` | `alt+1`…`5` from the physical key. |
| Linux GNOME (Wayland) | the whole list, `Super+L`, `Alt+Tab`, `Alt+F1` | `backend=wayland`, `XDG_CURRENT_DESKTOP=GNOME`. `Super+L` locks the screen and is not expected to arrive; the `Alt` letters must. |
| Linux sway with `Mod1` | the whole list, once with `Mod4` and once with `Mod1` as `$mod` | With `Mod1` sway takes most `Alt` chords: record which arrive. `keys.go_modifier = super` is for this case. |



## Setup, integrations and restart

### Setup and safe mode

Neil never needs a config to start. No config file means built-in defaults. The GUI shows a
setup plan once; `NEIL_NO_SETUP=1` turns that off. The same steps exist on the command line
as `neil init` and `neil doctor`. Setup never asks for secrets. Open the pages again by name:
`setup` in the menu. Steps and shots: [ONBOARDING.md](ONBOARDING.md).

- **Plan**: five lines (Claude, where sessions run, repositories, notifications, pull
  requests), each with the detected value. `Enter` accepts all, `c` customizes, `r`
  re-checks, `Esc` skips.
- **Summary**: the exact file text and its path, shown before anything is written. `Enter`
  writes (the old file is kept as `.bak`). `Esc` writes nothing.
- **Clear stage**: with no session, a checklist shows the setup steps that are left.
- **Safe mode**: shown when the config is invalid. A banner lists every problem with file,
  line, key and a plain explanation. Existing sessions stay viewable and answerable.
  Spawning, workflows, bridges, web and plugins are off. Fix the file; when it is valid
  again Neil leaves safe mode (a restart may be needed).

### Integrations hub

Everything Neil talks to in one list, sorted worst first. Guide: [INTEGRATIONS.md](INTEGRATIONS.md).
Open it from Settings (`Ctrl+,`, entry "Integrations") or by name (`integrations`). It is a
modal. Re-checks and tests run off the UI thread and never block keys.

- **List**: header such as "2 need you · 7 connected · 3 off". `j` `k` move, `Enter` opens,
  `t` tests the row, `T` tests every connected one, `r` re-checks, `Esc` closes.
- **Connected card**: each found fact with its source, and the test output.
- **Needs setup**: numbered steps to get the token, `o` opens the page, a masked field
  (bullets and a length, never a character; `Ctrl+V` pastes). `Enter` stores the secret,
  saves the fields and runs the test.
- **Error**: each problem with its one fix; `Enter` does the first. `d` turns the entry
  off or on, `x` forgets the stored secret, `Esc` goes back.

### What can I do

`what can I do` (menu) lists every capability, grouped by category: title, one-line summary,
status (a word and a shape), where its settings come from (`user`, `project`, `system`,
`default`) and one action. `Enter` runs the row's action, `/` filters.

### Sessions left after a restart

When Neil stops (quit, crash, reboot) its sessions' terminals end with it. On the next start Neil keeps each such session's record (status `failed`, event `session.lost`) and marks it `resumable` or `not_resumable` with a reason:

- **Resumable:** a local Claude Code session that was started with `--session-id <its Neil id>` and whose working directory still exists.
- **Not resumable (record kept, reason shown):** cloud sessions, sessions that never started, sessions started before this feature (no stored id), opencode sessions, a missing working directory.

Offer: one stderr line at start (`neil: N session(s) from the last run can be resumed`), a notice in the window and the menu command `resume session…`. CLI: `neil sessions list [--json]` and `neil sessions resume [<id> | --all]` (no argument on a terminal asks per session; the command hosts the sessions until they end, like `neil spawn`; it needs Neil not to be running, otherwise resume from the window). Resume runs `claude --resume <id>` in the stored directory, re-checked against the profile's `work_dirs`.

Neil never kills a leftover process (a pid can be reused). It stores the pid and, on Linux, the process start time; if that same process still runs, resume is refused with the pid and you close it yourself. Where the start time is unknown (macOS, Windows) the check cannot tell, so close an old `claude` before resuming. Titles shown are the stored, redacted ones; no environment or secret is printed.

## Text fields

One editor for every text input. It takes keys before the keymap: editing keys never
trigger global shortcuts.

| Key | Does |
|---|---|
| `←` `→` / `Home` `End` | caret by character / to start or end of the line |
| `Ctrl`/`Alt`+`←` `→` | by word |
| `↑` `↓` | by visual line (in one-line fields they move the choice list) |
| `Shift`+any motion, `Ctrl+A` | select |
| `Ctrl+C` `Ctrl+X` `Ctrl+V` | copy, cut, paste (system clipboard) |
| `Backspace` `Delete`, `Ctrl+Backspace` | delete char / word left |
| `Ctrl+Z` | undo in the field |
| `Enter` | new line in a multi-line field; `Ctrl+Enter` sends |
| click | place the caret (`Shift`+click selects) |

`Ctrl+K` is "new session…" in every field. It does not delete to the end of the line. On
macOS `Cmd` works as `Ctrl` for A/C/X/V/Z. Text soft-wraps at the field width.

