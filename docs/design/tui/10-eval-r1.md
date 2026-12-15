# 10 Evaluation round 1: study (2026-12-11, lane stage/tui8-eval)

Base: [`05-lanes.md`](05-lanes.md), [`07-best-practices.md`](07-best-practices.md),
[`08-local-repos.md`](08-local-repos.md), [`09-config-sync.md`](09-config-sync.md). This note
does not repeat them. It lists what exists, what the owner asked for, and where the two
differ. Round 2 ([`10-eval-r2.md`](10-eval-r2.md)) decides; round 3
([`10-eval-r3-plan.md`](10-eval-r3-plan.md)) plans. No product code changes in this lane.

Facts: [R] read in the repository, [D] read in vendor documentation (Claude Code docs,
opencode docs), [I] inference, to be verified by the lane that builds on it.

Product frame: Neil is a power tool. It does not replace a CLI, a terminal or Claude Code.
It connects them: structure (projects → activities), focus, never forget a session, finish
pull requests.

## 1. Use cases this round is judged against

| # | Use case | Meaning |
|---|---|---|
| U1 | Structure | Every piece of work (local or cloud session, PR, subscription, command watch, terminal) sits in a project. Adding one is one or two keys. |
| U2 | Find | "Where was that session about X?" is answered in seconds, across all projects. |
| U3 | Focus | The screen shows what needs me first. Colour and glyphs mean the same thing everywhere. |
| U4 | Never forget | A waiting session or a ready PR cannot stay unseen, in any project. |
| U5 | Finish PRs | From "CI red" to "merged" with the state readable at a glance. |
| U6 | Drive a session | Type, attach, answer, without leaving Neil and without unsafe shortcuts. |
| U7 | Trust | Nothing answers by accident. Nothing is allowed beyond what I scoped. No secret is read. |
| U8 | Learn | Keys are visible where they work. Settings show all that can change. The site explains all of it. |

## 2. Inventory [R]

Main screen: the three lanes (Projects | Activities | Details), `views/lanes/`. The classic
Stage and the lenses stay reachable through Ctrl+K and the Alt chords.

| Area | Files | Opened by | Main keys |
|---|---|---|---|
| Projects lane | `lanes/mod.rs`, `rows.rs` | default | `n N r d x m a L Q S`, `h l` fold, `.` menu |
| Activities lane | `lanes/mod.rs`, `rows.rs`, `status.rs` | Tab | `Enter o x u m c a L Q` |
| Details lane | `lanes/view.rs`, `watchlog.rs`, `term/*` | Tab, `→` | `Enter`/`i` type, `Ctrl+g Esc` leave, `[ ]` tabs, `/` scrollback find |
| Add-activity picker | `lanes/picker.rs` | `a` | type filters, `Space` marks, `Enter` adds |
| New local session | `lanes/local.rs` | `L` | repos → folder → profile → model → prompt |
| Subscriptions | `lanes/subs.rs` | `S` | `n e p d` |
| Profiles / quick session | `lanes/profiles.rs` | `Q` | `Enter e n r d` |
| Context menu | `lanes/menu.rs` | `.`, Shift+F10, right click | row letters |
| Home pages | `home/*` | Ctrl+K only | projects, plan, accounts, prompts |
| Stage panes | `stage/*`, `left.rs`, `line.rs` | Ctrl+K "classic stage" | `y n 1-9 i t f a e w o d` |
| Lenses | `lens/*` | `Alt+G S R O F L D`, `1`-`8`, `Alt+,` | `/` filter, `j k`, `Enter`, `Space` |
| Layers | `layers/*` | Ctrl+K menu, `?` help, Ctrl+N wizard, setup, sync, reset, confirm | per layer |
| Dialogs | `dialogs/*` | `Shift+M`, `Shift+U`, `Alt+I`; the rest by command | per dialog |

Two key systems exist: the Stage chord table (`neil-ui/src/stage/keys.rs`) and the classic
registry (`neil-ui/src/registry.rs`, user `[[bind]]`). The lanes keys are hard-coded in
`lanes/mod.rs` (`key()`); only their footer hints live in `keys::lanes`. They are not in
`?` help and cannot be rebound.

Activity kinds (`neil_core::project::ActivityKind`): Local, Cloud, Terminal, Pr, Slack,
WatchPr, WatchCmd. Stored as strings, never renamed. Agents of a Local session
(`neil_core::local::Agent`): Claude, Opencode.

## 3. The ten owner items: what exists, what is missing

### 3.1 Text search with `/` [R]

- `/` does nothing in the Projects and Activities lanes (`key()` returns `None`).
- `/` elsewhere: scrollback find in a terminal, a filter in each lens, settings, notices.
- Ctrl+K searches commands, board sessions and PRs. It does not search projects or
  activities.
- `neil-ui/src/search_all.rs` (corpus search) and `rail_search.rs` (session index) exist
  from the GUI time. Neither covers the lanes data.
- Data already in memory: `Snapshot.projects` (name, note, repos), `Snapshot.acts` (kind,
  key, title, repo, account), `lanes.refs` (branch names, PR number and title), prompts
  (name, body), PR subscriptions, the board's `SessionView` (title, branch, work_dir).
- Missing: an index over these, a result list, a jump that selects the project and the
  activity (unfolding parents). The first prompt of a session is not in the snapshot.

### 3.2 Settings opens empty [R]

- `Msg::Open` sets `open`, then loads through `hub.load(ViewId::Settings)` on a job. Until
  `Loaded` runs `rebuild()`, the model is `Model::default()`: no sections, only the three
  action rows (Setup repositories, Config sync, Reset Neil).
- If `app.jobs` is `None`, or the hub returns `None`, the model stays empty for good. The
  only cue is a muted status text.
- `tests/settings.rs` builds the model with a test loader, so the test never sees the empty
  path. The 37 sections and every `docs::FIELDS` path are covered once data arrives.
- Not in Settings today: `bridges.slack`, `bridges.slack_threads`; everything in
  `ui-prefs.toml` (theme, auto-advance, send delay, group-by, intro); opaque keys have a
  read-only view plus a TOML edit (`c`, `Ctrl+E`), no form.

### 3.3 Colours [R]

- Views name one of 15 roles of the kit (`vendor/cascivo-tui/src/class.rs`). No colour
  literal outside `term/pane.rs`. Good base.
- There is no purple. Merged uses `Accent`. In the default `terminal` theme Accent, Success,
  Info and Focus are the same green, so open, merged, running and idle look alike.
- Already as GitHub: open green, draft grey, closed red, conflict red, CI pending yellow,
  pass green, fail red, approved green, changes requested red.
- Glyph gaps under `NO_COLOR`: session "needs me" and "waiting" both `?`; Stage marks
  Blocked and Stuck both `■`, Ready and Flowing both `●`; the PRs lens rows have one glyph
  set and no colour; a subscription has no state glyph in the Activities lane.

### 3.4 Ctrl+Enter [R]

- Meaning today: "commit". It accepts every confirm (`CONFIRM` scope, with `ctrl+j`), sends
  in fields (`FIELD_REPLY`, with `alt+enter`), starts dialogs (new session, resume, run,
  Slack, Anu post, feedback), and is `Action::LocalResult` in the classic registry.
- Hard-coded text: `layers/confirm.rs`, `lens/prs.rs`, `stage/pr.rs`, `dialogs/mod.rs`,
  `dialogs/feedback.rs`, `ui/textarea.rs`, `neil-ui/src/stage/{strip,pane,commit}.rs`.
- Tests: `stage_safety.rs` alone names it 234 times; goldens `keys.txt`, `stage_keys.txt`,
  `registry.txt`; about ten snapshots. Docs: `UX.md` (15), three site pages.
- `Alt+Enter` is taken outside fields (open on claude.ai, type in it). Some terminals use
  Alt+Enter for fullscreen too. `Ctrl+J` is newline in the text area. `Ctrl+S` is free in
  the Stage table and means "save" in the classic settings view.

### 3.5 Attach files and images to a local session [R][D]

- Already built (`docs/ATTACHMENTS.md`): drag and drop onto the terminal, paste
  (clipboard image through `wl-paste`/`xclip`/`pngpaste`, no shell, timeout), Ctrl+K
  "Attach files…" and "Attach the clipboard image". Files are staged under
  `<data_dir>/attachments/<session>/` (25 MB, 10 files, 30 days), shown as chips, and
  written to the PTY as a bracketed paste on the user's Enter: a path for an image, `@path`
  for another file.
- Claude Code [D]: image paste with Ctrl+V (Alt+V on Windows/WSL), drag and drop, an image
  path in the prompt, `@path` for files. No launch flag attaches a file. The paste reads
  the clipboard of the host that runs `claude`.
- Gaps: no key in the lanes (owner did not find the feature); no hint in the Details
  footer; the token syntax is Claude's and is sent to opencode too; no attach from the
  Activities lane without entering the terminal; nothing when Neil itself runs over SSH
  (no clipboard helper).

### 3.6 opencode [R][D]

- opencode is not an activity kind, and it should not be: it is an agent of a Local
  session, and that is built (`neil-backend/src/local_opencode.rs`, config
  `opencode_bin`/`default_agent`, `neil spawn --agent`, the Stage wizard's agent step).
- The lanes cannot start one: `L` has no agent step, the picker has no opencode row, the
  row mark does not show the agent.
- Weaker than Claude: no prompt detection (only "maybe waiting"), no resume (refused), no
  session id, no allow rules, no context %, no discovery of sessions started outside Neil.
- opencode [D]: `opencode [dir]`, `opencode run`, an HTTP server with `GET /api/session`,
  `opencode debug paths db`. `--continue`/`--session` were not confirmed in the docs read.

### 3.7 Landing page [R]

- `site/` is its own workspace. Every `docs/*.md` already becomes a page; a page without a
  `nav.json` entry lands in "More" (about 25 pages do).
- The landing (`landing.cv`) and `site/docs/terminal-ui.md`, `keyboard.md` describe the old
  Stage. The word "lane" appears nowhere on the site.
- Not on the landing: lanes, projects and sub-projects, session profiles and quick
  session, subscriptions, config sync, attachments, opencode, onboarding and `neil reset`.
- `docs/design/*` is not published (correct). `05-lanes.md` holds the only user how-tos for
  the lanes.

### 3.8 Shortcuts to add activities [R]

- Direct keys: `L` local session, `Q` quick session, `S` subscriptions.
- Through `a` then a list row: cloud session, terminal, watch PR, watch command.
- Not addable from the lanes: Slack thread (dialog by command only), a PR by number
  outside a watch.

### 3.9 Scoped auto-allow for connector actions [R][D]

- Neil today: "allow rules" are exact read-only Bash commands per folder, kept in the user
  config, written into a per-session settings file (`<data_dir>/hooks/<id>.json`, 0600) and
  passed with `claude --settings`. No expiry, no session scope, no MCP tools, new sessions
  only. Async hooks (Stop, Notification, UserPromptSubmit) send wake hints over a unix
  socket with a nonce.
- A local prompt is read from the screen and answered through `Orchestrator::answer` with
  a fresh guard. A cloud session has no answer path in Neil (R1/R2 in `CLOUD_FOLLOW.md`
  are not built).
- Claude Code [D]:
  - Allow rules for MCP tools match the tool name only (`mcp__server__tool`,
    `mcp__server__*`). A rule cannot match arguments, so "this thread only" cannot be a
    settings rule.
  - Order: deny, then ask, then allow. A hook's allow does not override a deny or ask rule.
  - `PreToolUse` hook: stdin has `session_id`, `tool_name`, `tool_input`; output
    `hookSpecificOutput.permissionDecision` = `allow` | `deny` | `ask`.
  - `PermissionRequest` hook: runs when a prompt would be shown; output
    `decision.behavior` = `allow` | `deny`.
  - `--settings <file>` applies to one session and sits above user and project files.
    Hooks in it are implied, not stated. [I]
  - Tools marked "requires user interaction" always prompt.
- Missing in Neil: a grant with a scope (tool + argument values), a session, an expiry, a
  visible list, a revoke, and a synchronous hook that asks Neil.

### 3.10 All views against the use cases

| View | U | Finding | Severity |
|---|---|---|---|
| Lanes | U2 | No search. | High |
| Lanes | U4 | "Needs you" sorts first inside a project only. Another project's waiting session shows as `●N` on a sub-project group, not on a top-level project row; no key jumps to the next one. | High |
| Lanes | U8 | Keys are hard-coded, not in `?`, not rebindable. | Medium |
| Lanes modals (picker, local, subs, profiles) | U8 | They take every key; `?`/F1 and Ctrl+K do not work; the footer is empty. | Medium |
| Lanes confirms (`d`, `x`) | U7 | Any key but `y` cancels without a word. The prompt is muted text. | Medium |
| Lanes status line | U3 | Errors and results share one muted line at the lane bottom. | Medium |
| Details | U6 | 36 cells at 80 columns; no zoom. Attach has no key. | Medium |
| Details (PR) | U5 | Facts in words, good. No "what blocks the merge" line; no key to open the failing check. | Medium |
| Esc | U8 | Clears a filter, goes up, closes, or leaves the lane, by view. `q` goes back only in the picker. | Low |
| Home pages | U1 | Accounts, prompts and plan have no key and overlap the lanes. | Low |
| Stage / lenses | U3 | A second vocabulary of keys (`a` archive vs `a` add; `x` vs `Shift+X`). Fine while classic, but help mixes them. | Low |
| Settings | U8 | Empty on a failed load; prefs missing. | High |
| Subscriptions view | U5 | Good. A subscription has no row state in Activities. | Low |
| Site | U8 | Describes the previous product. | High |

## 4. What good tools do (from knowledge of the tools, not a new survey)

| Tool | Practice | Use for Neil |
|---|---|---|
| lazygit | `/` filters the focused list; `+` zooms a panel; a confirm names the object and the effect; `?` lists the keys of the focused panel. | `/` in lanes; zoom; confirms in words; lanes keys in `?`. |
| k9s | `/` filter and `:` jump to any resource kind; the header shows the keys of the current kind; colour is state only. | One find over all kinds; hints per kind; colour = state. |
| gh-dash | PR rows with fixed state columns and GitHub's own colours; sections are saved searches; `/` edits the search. | GitHub colours; the result list as fixed columns. |
| atuin | One prompt, results update per key, filter modes cycle with one chord (host, session, directory); Enter acts, Tab edits. | Scope toggle in find (all projects / this project); Enter jumps. |
| helix | Space menu: a prefix key shows the next keys in a popup; pickers preview the match; every picker has the same keys. | `a` + letter with the picker as the popup; one picker behaviour. |
| Common | Commit key is plain and terminal-safe. No tool needs a modifier+Enter chord. | Replace Ctrl+Enter with a key every terminal passes. |

## 5. Pain points, ranked

1. Settings can be empty (3.2). Blocks U8, looks broken.
2. No search across projects (3.1). Blocks U2.
3. Ctrl+Enter is taken by the owner's terminal (3.4). Blocks every confirm for them.
4. Waiting work in other projects is easy to miss (3.10). Weakens U4.
5. Merged equals open in colour (3.3). Weakens U3, U5.
6. Auto-allow has no safe scope (3.9). Owner answers the same prompt many times.
7. Attach and opencode exist but cannot be found from the lanes (3.5, 3.6).
8. Only one activity kind has a direct key (3.8).
9. The site shows the old product (3.7).
10. Lanes keys missing from help; modals trap `?` (3.10).

## 6. Open questions for round 2

- One commit key for confirms and fields, or two?
- Purple inside the kit (new role, vendor patch) or in Neil (one extra style)?
- Grant engine: `PermissionRequest` or `PreToolUse`? What must be pinned at least?
- Does find index session prompts, which need a storage read?
- Which lane may change `lanes/mod.rs` `key()` so that six lanes do not collide?
