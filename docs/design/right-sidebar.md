> **Superseded (phase 5, GUI removed):** see docs/design/tui/.

# Right sidebar (inspector): analysis, prior art, design

Scope: the right pane of the Sessions view (`crates/neil-ui/src/gui/inspector.rs`, blocks and
paging in `view::inspector_blocks`). The info pane (`i`, `gui/info.rs`) and the left session list
are out of scope.

## 1. What it shows today

Top to bottom, for the selected session:

1. **Asks you to run locally** card (cloud hand-off), when present.
2. **Session** card: 10 to 14 key/value rows of equal weight (State, Status, Repo, Where, Branch,
   Agent, Directory, Age, Terminal, Context, Unread, Flags, Note, profile and diary rows), then
   attention tags, then action chips (pin, mute, snooze, why, archive, terminate).
3. **Why this state** (only while toggled): rule trace and the rules checked on the last event.
4. **Pull requests**: one card per PR (stage steps, problems, indicators, policy, URL).
5. **Browser checks** (Narro results).
6. **Timeline**: the 14 newest events as a flat text list.

The pane pages by measured block heights (`inspector_page`), so every block must stay small.

### Problems

- **No hierarchy.** The three questions a user has when they glance at a session (does it need
  me, is it progressing, is it about to run out of context or money) are answered by plain text
  rows of the same weight as "Agent: claude" and "Terminal: live".
- **No trend.** One cannot tell whether a session has worked for the last hour or has waited on
  the user for 40 minutes. The timeline is 14 rows of text and repeats (`working`, `idle`,
  `working`, ...) push useful events out.
- **Context is a number.** "Context 62%" gives no threshold cue until `vt.context_high` fires.
- **Cost is invisible per session.** Neil stores per-session hourly token rows
  (`usage_hour_session`) but shows them only fleet-wide in the Ledger.
- **Acting stops at Neil's verbs.** There is `/compact` and free-text lines, but no fast way to run
  Claude's own commands (`/review`, `/context`, project commands in `.claude/commands`, skills).

## 2. Prior art

| Product | Pattern | Lesson for Neil |
|---|---|---|
| VS Code, Zed inspectors / outline | Contextual to the selection; collapsible sections; most-used first | Order by decision value; keep low-value facts out of the first screen |
| Linear issue panel | Property chips at the top, activity feed below, repeated activity grouped | Header of compact signals + actions; group repeated timeline rows |
| GitHub PR sidebar / merge box | Checks summary with status icons; one primary call to action for the blocking condition | The blocking condition and its one action go first |
| Datadog, Grafana side panels | "Golden signals": current value + sparkline + threshold colour | Each vital = number + tiny trend + colour only when it matters |
| Claude Code `/context`, Cursor context meter | Context window shown as a filled bar with a percent | A bar with thresholds reads faster than a number |
| Conductor, Devin | Per-workspace status strip, step timeline, diff stats | A time-allocation strip shows progress versus waiting at a glance |
| Claude Code / Cursor / Slack `/` menus | Fuzzy list of commands with descriptions and argument hints | Commands are discoverable, typed with arguments, sent as a line |

Outside the box: the most actionable fact about an agent session is **how long it has been waiting
on you**, not its age. A time-allocation strip (working / waiting on you / idle) over the last two
hours answers both "is it progressing" and "how long have I blocked it" without reading.

## 3. Design

### 3.1 Vitals block (new, first block of the inspector)

One compact card, one pageable block (`InspBlock::Vitals`), shown only when it has data:

- **Activity strip** (last 2 h, or since start): segments coloured working (accent), waiting on
  you (red: `vt.decision`, `vt.blocked` until cleared), idle (muted). Caption: the current run,
  for example "Waiting on you · 12m" or "Working · 4m". Derived from the `vt.*` events already in
  `SessionDetail::events`; no new I/O.
- **Context bar**: percent of the context window, amber from 70 %, red from 85 % (the
  `vt.context_high` level). Replaces the "Context" text row.
- **Tokens sparkline**: this session's tokens per hour over the last 24 h, from
  `usage_hour_session`, drawn with the chart primitive (`chart.rs`, no axes), with the 24 h total.
  Read in the detail loader (blocking thread), never on the UI thread.

### 3.2 Session card

Unchanged facts, minus the Context row (now in Vitals). For a live Claude session, one more chip:
**"/ Commands"**, which opens the command picker (3.4).

### 3.3 Timeline

Consecutive repeats of the same event collapse into one row with a count ("working ×4"), so the
14 rows reach further back.

### 3.4 Claude slash commands

**Decision: support them natively, with the existing guarded line path.** Facts:

- A Claude Code slash command is plain text typed into the agent's prompt and sent with Enter
  (`/review 123`). Built-ins (`/compact`, `/clear`, `/cost`, `/context`, `/review`, ...), custom
  commands (`.claude/commands/**/*.md` in the project and in `~/.claude/commands`, a subfolder
  gives `dir:name`, front matter `description` and `argument-hint`) and skills
  (`.claude/skills/<name>/SKILL.md`, front matter `name` and `description`) are all invoked this way.
- Neil already sends `/compact` through `Orchestrator::compact` and free-text lines through
  `Orchestrator::send_line` (guarded, local surface only for a leading `/`). A slash command is a
  `Cmd::SendLine`. No new protocol, no new orchestrator verb, remote surfaces stay refused.

The picker:

- **Open**: palette entry "Claude commands" or the "/ Commands" chip. It opens the palette with
  `/` typed; the selected live Claude session's commands are palette items (`/review`, detail
  `built-in · Review a pull request`). Typing `/` in the normal palette finds them too.
- **Discovery**: built-in list, then project and user commands and skills, scanned on a blocking
  thread when the selection changes. Only front matter of `.md` files under `commands/` and
  `skills/` is read (at most 4 KiB per file, 300 entries); never settings, credentials or other
  files. Plugin commands are not scanned (their layout is version-specific): type them, the free
  entry "Send `/…` as typed" sends any line that starts with `/`.
- **Arguments**: a command with an `argument-hint` (or a built-in that takes one) opens the line
  prompt filled with `/name ` and shows the hint; Enter sends.
- **Guard**: `/clear` (and its aliases), `/exit`, `/logout`, `/rewind` ask for confirmation first.
  Commands that open an interactive menu in the terminal (`/model`, `/config`, `/mcp`, ...) say so
  in their detail.
- **Where**: only for a session Neil can type into (a guard is issued) whose agent is Claude.

## 4. Not done, on purpose

- No CI timeline per PR in the sidebar: the PR card's stage steps already show the pipeline and the
  PRs view has the charts.
- No cost in dollars per session in Vitals: token rows carry no price; the Ledger owns pricing.
