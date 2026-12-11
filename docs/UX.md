# Neil — UX design

This file describes what `neil` shows in a terminal: the Stage. The full specification is
[design/redesign/stage-spec.md](design/redesign/stage-spec.md); the TUI decisions are in
[design/tui/](design/tui/). The design history is in `docs/design/redesign/` and in git.

Companion to `SPEC.md` §9 and `PLAN.md`. Scope: the terminal UI (`crates/neil-tui`, views
over the view-models of `neil-ui`). It is cell based: sizes are columns and rows, colour is
the terminal's. Safety invariants (`PLAN.md` §7) outrank everything here: answers only
through a fresh guard, no write paths beyond compiled shapes, secrets never shown or logged.

## 1. Who uses it and for what

One developer supervising 3–20 cloud sessions (or many more) while doing other work. They
glance, act, leave.

| # | Workflow | Where |
|---|---|---|
| W1 | **Triage**: which session needs me? | the Line, the Triage pane, `Down`, `Alt+G` |
| W2 | **Answer** a yes/no or numbered ask | the decision card: `y` `n` or `1`–`9` select, `Enter` sends |
| W3 | **Send a line** to a session | `i` (reply), type, `Ctrl+S` |
| W4 | **Type into the session** like a terminal | `Alt+Enter`; `Ctrl+g` `Esc` leaves |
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
6. **Logic is testable.** The terminal views only map view-model structs (`neil_ui::view`) to
   elements. Decisions live in feature-free modules with unit tests.


## 3. Visual system

Dark and light themes (`Ctrl+T`), from one tone map (`neil_tui::ui::tone`) over the theme
tokens of `neil-ui`. Colour is reserved for meaning, and is never the only signal.

- **Blue** (accent) means focus and selection only. **Red** marks asks, the decision card,
  the away card and the ask strip only.
- **Boundaries.** A focused pane has a stronger border than the others.
- **Size.** Neil needs at least 80 columns by 24 rows; a smaller terminal shows one line
  saying so instead of a squeezed screen.
- **Mouse.** Clicks and the wheel work where the terminal reports them. Every clickable
  thing also has a key, and a click never answers a session. Zoom is the terminal's own.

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

The Stage is the screen layout of Neil, and the only one.

`global.layout = "stage"` is the default and needs no line in `neil.toml`. `NEIL_LAYOUT=stage`
does the same for one run. `classic`, in the file or in the variable, opens the Stage and
shows one notice that the classic layout is gone.

### The parts

- **Line.** The one bar at the top, one row high. It counts what waits for you, the oldest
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

### First run

The first start shows a card that lists the main keys. `Esc` closes it. It does not come back.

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
 Line: Neil ▾ Triage │ 75 waiting · oldest ≥ 2d  ■ asks  □ stuck  PR run config │ fleet │ usage
 pane head: position · mark · title · repo · here because …
 ┌ left column ┐┌ body: the main column ─────────────────┐┌ facts column ┐
 └─────────────┘└────────────────────────────────────────┘└──────────────┘
 action row: key chips for the object in its state ·········  .  ,
```

The Line is the only fixed chrome. The layout depends on the terminal width in columns:

| Class | Columns | Panes at most | Left column | Facts column |
|---|---|---|---|---|
| compact | under 100 | 1 | overlay | overlay |
| narrow | 100–139 | 2 | 26 cells | overlay |
| mid | 140–199 | 2 | 30 cells | 36 cells |
| wide | 200 and more | 3 | 30 cells | 44 cells |

- A pane shows one object: a hosted session, a watched session, a pull request, a run, a
  config change or a lens. An overlay column opens over the stage and closes with `Esc`.
- When the class shrinks, panes close from the right and go to `back`.
- The action row and the cards come from one chip list per object and state. A chip shows
  only when its key acts now. `.` and `,` are never dropped.
- Every chip, Line segment, row, tab and pane head can be clicked. The wheel scrolls the
  pane under the pointer.
- Neil never shows the question, an option or a command of a session in the Line, a peek or
  a strip.
- `Ctrl+Q` quits from anywhere, terminal focus included. Neil restores the terminal modes
  on exit and on panic.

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
  `Ctrl+S` writes the config file), `settings: reset the value`, `settings: show the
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
your checkouts use ssh; `<name>-<owner>` if the name is taken); `Ctrl+S` clones off the UI
thread with progress in the toast (`cancel the clone` stops it and removes the partial folder),
then goes on. Neil reads no token: plain `git` with your credential helper. `add its checkout in
Settings…` opens Settings → Repositories on the slug. `scheduled`, `profile…`, `notices`, `artifacts`, `allow rules`, `what can I do`, `only what I can
answer here`, `setup`, `integrations`, `charts`, `try cloud discovery`, `open the config
file`, `check the config`, `show Neil's paths`.

**Post to anu.** `post to anu…` opens a dialog that says which identity it posts as. Write
the post (`Enter` is a new line). `Ctrl+S` shows the preview; nothing is posted yet.
`Ctrl+S` again posts exactly what the preview shows. Change the text and the preview
is gone: `Ctrl+S` shows a new one. `anu: use identity …` switches the identity.

**Claude slash commands.** With a Claude session of yours in focus, the menu also lists its
slash commands (`/compact`, `/context`, and the commands and skills of the repository). Type
`slash` to see them all, or `/` and a name. `Enter` puts the command into the reply field
(on an ask) or the follow up field, where the cursor is. Nothing is sent until `Ctrl+S`.
In the field, `Ctrl+P` opens the menu over it.

**Profiles in setup.** "Add a profile" asks for the name, then for the Claude login folder
(`~/.claude-<name>` by default, written as `profiles.<name>.claude_config_dir`; `Esc` there
cancels the add). A folder another profile uses is refused (a profile with none set uses
`~/.claude`). The highlighted profile's row shows its folder; `y` copies the sign-in line
`CLAUDE_CONFIG_DIR=<folder> claude` (then `/login`, typed by the person). "Already signed in
here" shows when a login file is in the folder (presence only; no file is read).

**Help.** `F1` opens the quick sheet "How do I…" (in terminal focus `F1` goes to the program; use `Ctrl+g` `Space`, then `help`). It lists
tasks in your words with their key, made from the keymap (a key that does not exist is never
shown). One row per key: `Alt+Enter` reads "type in it · claude.ai if cloud". A task with no
key shows `, then`: open the menu and type the task. `Tab` goes to the Keys and What can I do
tabs; `?` opens help. `.` lists the keys of the object in front of you, with
words. It never holds an answer key. `Enter` in that list acts only on a row chosen with
`Up`, `Down` or a click.

**Layers.** `Esc` goes back one layer: it unlocks, clears a selection, closes a confirm, field,
visit or dialog, clears marks, then pops `back`. A confirm is a bar over the bottom of the
pane. `Ctrl+S` accepts it. Every other key closes it and does nothing else. A dialog
(`Ctrl+K` new session, resume, run workflow, edit config with Claude) uses `Tab` for the next
field, `Ctrl+S` to start and `Esc` to close; the draft is kept.

## Keys per view

These are the keys of an object or of a lens (stage-spec §12.3 and §12.4). The global keys
are in the table of the chapter [Stage](#stage). `.` shows the keys of the object in
front of you. Rebind with `[[bind]]`.

| Object | Keys |
|---|---|
| Queue item or session | `Down` next · `Shift+Down` snooze · `Shift+Up` pin · `Shift+Right` mute |
| Any object with a related one | `Shift+O` the related object beside |
| Hosted ask, yes/no | `y` `n` select · `Enter` send · `i` reply (`Ctrl+S` sends) |
| Hosted ask, numbered | `1`–`9` select · `Enter` send · `i` reply |
| Hosted session | `t` terminal view · `Alt+Enter` type in it · `f` follow up… · `a` archive… · `Shift+X` terminate… · `e` note · `w` why · `b` browser check… · `o` open elsewhere · `[` `]` facts page · `Alt+T` new shell · `Alt+X` close shell · `Alt+H` history · `Alt+1`–`5` shell tab · `Shift+PgUp` `Shift+PgDn` scroll the terminal · `End` back to live · `/` find in its history |
| Watched ask or session | `Enter` or `Alt+Enter` open on claude.ai · `r` check now · `Shift+D` attach here… (when offered) · `a` · `e` · `w` · `[` `]` |
| Run-locally request | `Shift+S` open a shell with it… · `Shift+X` skip… · `i` result field |
| Pull request | `Shift+A` approve… · `Shift+M` auto-merge… · `f` start a session on it… · `d` diff · `o` open |
| Workflow run | `Shift+R` rerun… · `l` log · `f` · `o` |
| Config change | `k` keep · `Shift+X` discard… · `d` diff |
| Neil item | `o` open the fix |
| Confirm | `Ctrl+S` accept · every other key closes it |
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
confirm that names the pull request (or lists them all), and `Ctrl+S` writes. Each write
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

`t` shows a session's terminal in the pane: a cell grid painted from the session's output
(`neil-vt`), in process; there is no tmux and no external terminal window. The keys stay
with Neil. The keyboard goes to the terminal only by `Alt+Enter`, by `Alt+T` (new shell
tab), by a click in the terminal, or by `Esc` back to a snapshot that had it. Neil never
gives the keyboard by itself.

In terminal focus every key goes to the session as an xterm sends it: text in any script,
`Enter`, `Shift+Enter` (a new line in Claude Code's prompt), `Backspace`, `Tab`,
`Shift+Tab`, `Esc`, arrows, `Home` `End`, `PgUp` `PgDn`, `Insert`, `Delete`, `F1`–`F12`,
modifier combinations, `Ctrl+<key>` control codes, `Alt` as an `ESC` prefix. Claude's own
dialogs and menus are answered there directly.

Only these stay Neil's. `Ctrl+Q` quits. `Ctrl+g` is the prefix: the next key is Neil's, and
`Ctrl+g` `Ctrl+g` sends one `Ctrl+g` to the program. The prefix works in every terminal.

| After `Ctrl+g` | Action |
|---|---|
| `Esc` or `t` | leave the terminal |
| `Space` | the menu |
| `l` | look: open the item the strip names (a visit) |
| `n` | not now: put the strip's item off; it stays in the queue |
| `c` · `v` | copy · paste |
| `z` | full screen for the pane |
| `/` | find in the terminal's history |
| `PgUp` · `PgDn` | scroll the history |
| `[` · `]` | previous, next shell tab |
| `s` | new shell |

Any other key after `Ctrl+g` is dropped. In a terminal with the kitty keyboard protocol
the `Ctrl+Shift` chords do the same without the prefix: `Ctrl+Shift+T` leave,
`Ctrl+Shift+Space` menu, `Ctrl+Shift+L` look, `Ctrl+Shift+N` not now, `Ctrl+Shift+C`
`Ctrl+Shift+V` copy and paste. A terminal sends the same byte for `Ctrl+Shift+<key>` as for
`Ctrl+<key>`, so these chords exist only where the protocol is on; every action also has a
legacy-safe key (`Alt+Shift+<key>` or the prefix). `Ctrl+S`, Neil's commit key, goes to the
program in terminal focus; Neil commits only outside the terminal. Older commit chords
(`Ctrl+J`, `Alt+Enter`, and the kitty protocol's `Ctrl+⏎`) still work as aliases and
are not shown.

**Commit, help and Esc (all layouts).**

- `Ctrl+S` is the commit key: it accepts a confirm and sends a field that leaves Neil
  (reply, new session, resume, run, Slack, anu post, feedback). Every terminal sends it
  without the kitty protocol. Outside a confirm or a field it does nothing; in terminal
  focus it is the program's. `keys.commit` (Settings → Keys) moves it to another chord a
  terminal sends as itself (`ctrl+` one of `b f l o r s`, `alt+<letter>`, `f2`–`f9`); every hint follows.
- A lanes confirm says what it does in words ("Delete project acme/widgets and 2
  sub-projects? y deletes, any other key cancels"). `y` or `Ctrl+S` answers; any other key,
  `Enter` too, cancels and the status says "cancelled".
- `?` over the lanes lists the focused lane's keys first, then the lanes' global keys.
  `F1` does the same inside the lanes dialogs (add activity, new local session,
  subscriptions, session profiles), where `?` is a typed character.
- Esc clears typed text, else closes the innermost thing, else moves focus one lane left. It
  never quits. `q` is never "back".
- `Alt+U` uses the local terminal's output as the result (it was `Ctrl+⏎`).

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

## Setup, integrations and restart

### Setup and safe mode

Neil never needs a config to start. No config file means built-in defaults. Neil shows a
setup plan once; `NEIL_NO_SETUP=1` turns that off. The same steps exist on the command line
as `neil init` and `neil doctor`. Setup never asks for secrets. Open the pages again by name:
`setup` in the menu. Steps: [ONBOARDING.md](ONBOARDING.md).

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
dialog. Re-checks and tests run off the UI thread and never block keys.

- **List**: header such as "2 need you · 7 connected · 3 off". `j` `k` move, `Enter` opens,
  `t` tests the row, `T` tests every connected one, `r` re-checks, `Esc` closes.
- **Connected card**: each found fact with its source, and the test output.
- **Needs setup**: numbered steps to get the token, `o` opens the page, a masked field
  (bullets and a length, never a character; paste with `Ctrl+g` `v` or your terminal's paste). `Enter` stores the secret,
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

Offer: one stderr line at start (`neil: N session(s) from the last run can be resumed`), a notice on the Stage and the menu command `resume session…`. CLI: `neil sessions list [--json]` and `neil sessions resume [<id> | --all]` (no argument on a terminal asks per session; the command hosts the sessions until they end, like `neil spawn`; it needs Neil not to be running, otherwise resume from Neil). Resume runs `claude --resume <id>` in the stored directory, re-checked against the profile's `work_dirs`.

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
| `Enter` | new line in a multi-line field; `Ctrl+S` sends |
| click | place the caret (`Shift`+click selects) |

`Ctrl+K` is "new session…" in every field. It does not delete to the end of the line. On
macOS `Cmd` works as `Ctrl` for A/C/X/V/Z. Text soft-wraps at the field width.

