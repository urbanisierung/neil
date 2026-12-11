# 10 Evaluation round 2: decisions (2026-12-11, lane stage/tui8-eval)

Base: [`10-eval-r1.md`](10-eval-r1.md). This note critiques round 1, sets priorities and
gives one design per owner item. Round 3 ([`10-eval-r3-plan.md`](10-eval-r3-plan.md)) turns
it into lanes. Fact tags as in round 1: [R] repository, [D] vendor docs, [I] inference.

## 1. Critique of round 1

- Round 1 treats items 5 and 6 as missing features. They are built. The real gap is that
  the lanes do not lead to them. The work is small and is mostly keys, rows and hints.
- "Settings opens empty" has two readings: the short window before data arrives, and a
  load that never succeeds. Round 1 could not tell which one the owner saw. The design
  must remove both, and the lane must first reproduce it in a live run.
- Round 1 lists the Ctrl+Enter test count (234 in one file) as a cost. It is not, if
  `ctrl+enter` stays bound as a silent alias: only hints, goldens and snapshots change.
- The cloud side of item 9 has no answer path at all. Round 1 says so but does not draw
  the consequence: grants are for local Claude sessions in this round. Say it to the owner
  in the UI, not only in a doc.
- The use cases lack a number. Added here: U2 is met when any activity is reached in at
  most `/` + 4 typed characters + Enter on demo data; U1 when every kind is at most two
  keys from the lanes.

## 2. Priorities

| P | Item | Why | Size |
|---|---|---|---|
| 1 | Ctrl+Enter replacement (4) | Blocks every confirm for the owner. | S, wide |
| 1 | Settings never empty (2) | Looks broken. | S |
| 1 | Find with `/` (1) | The largest gap against U2. | M |
| 2 | GitHub colours, glyph gaps (3) | Daily reading of PR state. | S |
| 2 | Add-activity keys, opencode and attach in the lanes (8, 6, 5) | Features exist; make them reachable. | M |
| 2 | Needs-you across projects (10) | U4 "never forget". | S |
| 3 | Session grants (9) | High value, highest risk; needs a real `claude` to verify. | L |
| 3 | Site (7) | Must describe the result of the others; lands last. | M |

## 3. Decisions

### E1. Commit key: `Ctrl+S`

| Option | Result |
|---|---|
| `Alt+Enter` everywhere | Taken outside fields (open on claude.ai, type in it). Some terminals take it for fullscreen, the same class of problem. Rejected. |
| `Ctrl+J` everywhere | Newline in the text area; a raw LF from a paste without bracketed mode would accept a confirm. Keep only where it is today. Rejected as primary. |
| `Ctrl+D` | EOF in a PTY, "discard" in feedback. Rejected. |
| **`Ctrl+S`** | Free in the Stage table, already "save" in classic settings, a legacy control code (0x13) every terminal sends without kitty. Raw mode turns XOFF off. **Chosen.** |

- `Ctrl+S` = "commit" in the `CONFIRM` scope, in every field scope that sends
  (`FIELD_REPLY`, new session, resume, run, Slack, Anu post, feedback) and in
  `ui/textarea.rs`. One word in all hints: `Ctrl+S confirms` / `Ctrl+S sends`.
- `Ctrl+Enter`, `Ctrl+J` (confirm) and `Alt+Enter` (fields) stay bound and are no longer
  shown. Existing tests keep passing; a terminal that eats Ctrl+Enter loses nothing.
- The safety rule "no habitual key accepts a confirm" holds: `Ctrl+S` is not Enter, `y` or
  a key of the row under the confirm. Add one `stage_safety` case: `Ctrl+S` outside a
  confirm or field does nothing.
- `Ctrl+S` is held back from the PTY only while a confirm or a Neil field has the keys. In
  terminal focus it goes to the shell as before.
- `Action::LocalResult` moves from `ctrl+enter` to `alt+u` (free). The `[[bind]]` config
  can change it.
- Setting: `keys.commit = "ctrl+s"` (Settings → Keys), read at start, so an owner with
  another conflict can move it. Values are limited to chords reachable without kitty
  (the `keys.txt` rule).
- Lanes confirms (`y`) do not change. They now say the effect in words and answer a wrong
  key with "cancelled" (E10).

### E2. Settings never empty

- On `Open`, build the model from `Data::default()` at once: all sections and rows exist,
  values show `…` until `Loaded`. The right pane says "Reading settings…".
- A failed load is an error state in `danger` with the reason and `r` to retry. The three
  action rows stay usable.
- The lane first reproduces the owner's case in a live run (`neil` with a real hub, then
  `neil demo`) and records the cause in its handoff. Suspects [R]: `app.jobs` is `None`, or
  the hub returns no settings in that mode.
- Expose the rest: a section "Bridges" (`bridges.slack`, `bridges.slack_threads`); a
  section "This device" for `ui-prefs.toml` (theme, auto-advance, send delay, group-by,
  intro), written through the prefs writer, not the config writer, and marked "not synced";
  `keys.commit` (E1); `find.*` and `grants.*` (E3, E9) come with their lanes.
- Opaque keys keep the structured view; the row hint names the keys (`c`, `Ctrl+E`).
- Guard test: every path of `docs/neil.schema.json` has a Settings row or is in one
  explicit exempt list with a reason. A new config key fails the test until placed.

### E3. Find: `/` across all projects

- `/` in the Projects and Activities lanes opens the find bar at the bottom of the lanes
  (a field; the input rule of `07` §5 applies). Ctrl+K gets "lanes: find". In Details
  with terminal focus `/` stays the scrollback find.
- The Activities lane becomes the result list while the bar is open: one row per hit,
  `project path › activity`, the matched field in words (`branch`, `PR #41`, `prompt`,
  `repo`), the usual status column. Hits update per key.
- Corpus (all in memory after a snapshot load): project name, note, repositories;
  activity title, key, repository, account, kind word; branch names; PR number (`#41`,
  `41`) and title; saved prompt name and body; PR subscription repository and label;
  board title, branch and working folder of a session. Session first prompts: only if the
  snapshot can carry them without a new query per key (one column read in the existing
  snapshot job, capped at 200 characters); else left out and recorded.
- Match: every word must occur (case-folded substring); rank with the existing
  `neil_ui::palette::score`, then needs-you first, then newest. At most 50 rows shown,
  "n more" below.
- Index: one lowercase string per row, built on the job that loads the snapshot, held in
  an `Arc`; the loop only scans. Budget: 5,000 rows under 200 µs per key (bench row).
- Keys in the bar: text types; `↑ ↓` move; `Enter` jumps (selects the project, unfolds the
  parents, selects the activity, focus on Activities) and closes; `Alt+Enter` is not used;
  `Tab` switches scope "all projects" / "this project"; `Alt+A` includes archived;
  `Esc` clears the text, then closes and restores the selection held before.
- A hit on a project selects the project. A hit on a branch or PR child row selects that
  row.
- Not in scope: content of terminal scrollback, transcripts, the classic corpus search.

### E4. Colours as GitHub

- One table, `views::status`, is the only place that maps a state to a role and a glyph.
  `rows.rs`, `stage/pr.rs`, `lens/prs.rs` and the Stage marks read it.

| State | Colour | Glyph |
|---|---|---|
| PR open | green (`Success`) | `○` |
| PR draft | grey (`Muted`) | `◌` |
| PR merged | **purple** (new) | `●` |
| PR closed | red (`Danger`) | `⊘` |
| Conflicts | red | `≠` |
| CI pending | yellow (`Warning`) | `◔` |
| CI pass / fail | green / red | `✓` / `✗` |
| Approved / changes requested / review required | green / red / yellow | `✔` / `↺` / `?` |
| Session waiting for input or permission | yellow | `?` |
| Session needs me (blocked decision) | red | `‼` |
| Session working / idle / done / failed / stalled | green / grey / grey / red / yellow | `▶` `◦` `✓` `✗` `‖` |
| Stage marks blocked / stuck / ready / flowing / rest | red / yellow / blue / green / grey | `■` `▲` `◆` `●` `○` |
| Subscription with ready PRs / none / paused / error | green / grey / grey / red | `●n` `○` `‖` `!` |
| Session grant active (E9) | yellow | `⚿` (fallback `g` at `Ansi16`/no UTF-8) |

- Purple: one style in `ui/theme.rs`, `merged()`. Truecolor `#a371f7` on dark, `#8250df`
  on light; 256 colours: 141 / 98; 16 colours: magenta; `NO_COLOR`: none (the glyph `●`
  carries it). Neil's own row painters take a style, so no kit change is needed. [I] If a
  kit widget in the path only takes a role, the lane patches the vendored kit with one
  extra role and records it in `PATCH.md`.
- Idle moves from `Info` to `Muted`: in the default theme Info is the same green as
  working. Unread stays `Info`.
- Every glyph in one column is unique. A unit test asserts it per column, and a
  `NO_COLOR` snapshot of the status rows exists at 80x24.
- The PRs lens rows get the same state column as the lanes.

### E5. Attach in the lanes

- Keep the engine (staging, chips, bracketed paste on Enter). Add the way in:
  - Activities lane, on a local session: `@` opens "Attach file…" (path field with
    completion from the session's working folder and `$HOME`); `Ctrl+V` attaches the
    clipboard image. Both stage; the chip count shows on the row and in Details.
  - Details with terminal focus: `Ctrl+g @` and `Ctrl+g v` do the same (plain keys belong
    to the terminal). A terminal paste keeps its current rule (image if the clipboard has
    one, else text).
  - The Details footer shows `Ctrl+g @ attach` while a local session has the keys.
- Staged files go out with the next Enter in that session, as today. A chip can be removed
  (`Backspace` on the chip list in Details, existing).
- Agent-aware token: Claude gets a path for an image and `@path` for a file. opencode gets
  `@path` for both [I]; the lane verifies with a real `opencode`, and if images do not
  load, the image row is refused for opencode with a clear message.
- No clipboard helper (Neil over SSH, bare Linux console): the row says so and offers the
  path field. Neil does not read the clipboard through OSC 52.
- Cloud sessions: refused as today, with the reason and "open on claude.ai" (`o`).

### E6. opencode in the lanes

- No new `ActivityKind`. An opencode session is a Local activity whose session has
  `agent = opencode`. A new kind would split every list and migration for no gain.
- `a o` (E8) and a row "New opencode session" in the picker start one through the local
  flow, with an Agent step that is shown only when more than one agent is installed
  (`opencode_bin` resolves). `default_agent` preselects.
- The row mark shows the agent: `●` Claude, `◇` opencode; Details says `Agent opencode`.
- Honest limits in Details, in words: "no prompt detection (may be waiting)", "resume not
  supported". Resume: the lane checks `opencode --help` for a continue/session flag; if
  present and stable, `Enter` on a failed opencode session resumes it, else the message
  stays.
- No discovery of opencode sessions started outside Neil in this round (its HTTP API
  exists [D]; a later lane can use it read-only).
- Grants, allow rules and context % stay Claude-only and say so.

### E7. Site

- Landing sections: Overview, **Lanes** (projects → activities → details), **Activities**
  (the kinds, with the keys), Find, Finish PRs (status glyph legend, subscriptions),
  Sessions (profiles, quick session, attach, opencode, grants), Safety, Keyboard, Install.
- `nav.json` groups every published page: Start, Concepts (lanes, projects, activities,
  profiles), Use (find, attachments, subscriptions, workflows, shells, cloud follow,
  notifications), Integrations (Slack threads, Anu, Narro, plugins, opencode,
  integrations), Configure (config, config sync, capabilities, backup, deeplinks),
  Trust (security, grants), Project (spec, ux, plan, faq, releasing…). "More" ends empty.
- New user docs (under `docs/`, so the app repo and the site share them): `LANES.md` (from
  the how-tos of `05-lanes.md`), `FIND.md`, `GRANTS.md`; `ATTACHMENTS.md`, `OPENCODE.md`
  updated by their lanes. `site/docs/terminal-ui.md` and `keyboard.md` are rewritten for
  the lanes.
- Tests in `site/tests/site.rs`: no page in "More"; the landing has the new anchors; no
  page says "Ctrl+Enter"; `keyboard.md` names every key of the keymap table in section 4
  (a fixture list in the site test, copied from `keys::lanes`).
- Demo data only (`acme/widgets`, `demo-a`). No screenshots with real names.

### E8. Add any activity: `a` + letter

| Option | Result |
|---|---|
| One capital per kind (`C T P W O`) | Collides with Stage chords (`Shift+P` profile) and uses up the capitals. Rejected. |
| **`a` opens the picker; a letter there starts the kind** | The picker is the which-key popup: each start row shows its letter. No new lane key. **Chosen.** |

- With the picker open and its filter empty: `l` local Claude session, `o` opencode
  session, `c` cloud session, `t` terminal, `p` watch PR, `w` watch command, `s`
  subscription, `k` Slack thread (opens the Slack dialog for this project), `q` quick
  session from a profile. `L`, `Q`, `S` stay as direct keys.
- The input rule holds: at the picker's top level there is no text field; inside a group
  (filter active) letters type.
- The menu (`.`) lists the same rows with the two-key form as hint (`a t`).

### E9. Session grants (scoped auto-allow)

Name: **grant**. A grant lets Claude Code skip one kind of permission prompt, in one
session, for a limited time. It is not an allow rule and never enters a config file.

| Property | Design |
|---|---|
| Scope | One exact tool name (`mcp__<server>__<tool>`, no wildcard) plus pinned arguments: a list of (JSON pointer, exact value). A call matches when the tool is equal and every pinned value is equal. Example: `mcp__slack__post_message`, `/channel = C123`, `/thread_ts = 171…`. The message text is not pinned. |
| Minimum | At least one pinned argument. "Any arguments" does not exist in this round. A tool call with no scalar argument cannot get a grant. |
| Session | Exactly one Neil session id. Not inherited by a resume into a new id, a sub-session or another project. |
| Expiry | Default 60 min, choices 15 min / 1 h / 4 h / "until the session ends"; hard cap 8 h (`grants.max_minutes`, config can only lower it). Optional use limit. An ended or archived session drops its grants. |
| Visible | Row glyph `⚿` on the session; Details lists each grant in words with time left and use count; a status chip `⚿ 2` while any grant is live; every use writes a `grant.used` event (tool, pinned values, no body); the first use per grant toasts. |
| Revocable | Details: select the grant, `d` revokes at once (no confirm; revoking only narrows). Ctrl+K "grants: revoke all". Allow lens: a "Session grants" section lists all live grants. |
| Never silent beyond scope | No match, expired, revoked, Neil not reachable, or a slow answer: the hook prints nothing and Claude Code shows its normal prompt. Neil never answers "deny" and never changes the input. |
| No secrets | Stored: tool name, pointers, pinned values (ids), times, counts. Pinned values pass the redactor; a value the redactor flags cannot be pinned. Unpinned arguments are never stored or logged. Neil reads no token. |

Engine (local Claude sessions):

- The per-session settings file Neil already passes with `--settings` gets one more hook:
  `PermissionRequest`, matcher `mcp__.*`, command `neil hook-grant`. [D] The hook runs
  only when Claude Code would show a prompt, so a deny or ask rule of the user or the
  organisation always wins, and a call that needs no prompt never reaches Neil.
- `neil hook-grant` reads the hook JSON on stdin, sends `{session, nonce, tool_name,
  tool_input}` to Neil over the existing per-session unix socket (a request with a reply;
  today's hints are one-way), waits at most 300 ms, and prints
  `{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}}`
  only when Neil says a live grant matches. In every other case it prints nothing and
  exits 0.
- Neil matches in memory on the orchestrator side, off the UI thread. The same request
  also tells Neil the tool and arguments of the pending prompt, held in memory for the
  create dialog.
- Fallback if `PermissionRequest` in a `--settings` file does not run [I]: the same
  command as a `PreToolUse` hook with `permissionDecision: "allow"`. The lane verifies
  with a real `claude` first and records which one ships.
- Nothing is written to `~/.claude`, the repository or the worktree. The settings file is
  0600 in a 0700 folder and is removed at session end, as today.

Creating a grant:

- Only while a session waits on a permission prompt for an MCP tool, and only in the local
  TUI (a new `Verb::Grant`, closed to the web and remote surfaces).
- Key `G` on the waiting session (Activities or Details) opens the dialog: the tool, each
  scalar argument as a checkbox row (identifier-like ones pre-checked: names ending in
  `id`, `channel`, `thread`, `ts`, `repo`, `number`; long text never pre-checked and shown
  cut), the duration, the sentence that will be true ("Allow `slack · post_message` to
  channel C123, thread 171…, in this session, for 60 min"), and `Ctrl+S` to create.
- Creating a grant also answers the pending prompt with "Yes" once, through the existing
  guarded `answer` path. It never picks "Yes, and don't ask again".
- Storage: table `session_grant` (migration, additive), so a Neil restart keeps the list
  visible and revocable. Rows of ended sessions are deleted on load.

Out of scope, stated in the UI: cloud sessions (no answer path in Neil yet), opencode (no
hook layer), Bash and file tools (the allow rules and Claude Code's own modes cover
them), tools marked "requires user interaction" (Claude Code prompts regardless).

### E10. View improvements

| # | Change | Use case |
|---|---|---|
| V1 | Needs-you roll-up: every project row shows `●N` for the rows under it that need you (today only sub-project groups do). `g` jumps to the next needs-you row across all projects (forward, wraps); the Projects title shows the total. | U4 |
| V2 | Lanes keys in `?` help: help reads the `keys::lanes` hint tables for the focused lane first, then the global keys. | U8 |
| V3 | Lanes modals (picker, local, subs, profiles): `F1` opens help, the footer shows the modal's keys through `keys::lanes::fit`. Plain `?` stays a typed key in filters. | U8 |
| V4 | Confirms in words: "Delete project acme/widgets and 2 sub-projects? y deletes, any other key cancels", in `warning` bold; a cancelled confirm says "cancelled". | U7 |
| V5 | Lane status: errors in `danger`, results in `muted` (split `lanes.status` into a kind + text). | U3 |
| V6 | Zoom: `z` gives the focused lane the full width; `z` or `Esc` returns. | U6 |
| V7 | PR Details: first line "Blocked by: CI failing (lint), 1 change requested" or "Ready to merge"; `o` opens the PR, `O` the failing check's page. | U5 |
| V8 | Esc rule, one sentence, in help: Esc clears typed text, else closes the innermost thing, else moves focus one lane left; it never quits. `q` is never "back". | U8 |
| V9 | Home pages: no new keys. Accounts and prompts move under Settings rows that open them; "plan" stays on Ctrl+K. | U1 |

Deferred (recorded, not planned): one keymap table for the lanes with `[[bind]]` support,
which-key after any prefix, discovery of opencode sessions, cloud permission answers.

## 4. Keymap consistency table (lanes, after this round)

Same key, same meaning in Projects, Activities and Details (outside terminal focus).

| Key | Meaning | New | Owner lane |
|---|---|---|---|
| `Tab` / `Shift+Tab`, `h j k l`, arrows | focus and move | | |
| `Enter` | open / show / type in terminal | | |
| `o` / `O` | open in browser / open the failing check | `O` | look |
| `/` | find across projects (terminal focus: scrollback find) | yes | find |
| `g` | next row that needs you, all projects | yes | find |
| `a` | add activity; then `l o c t p w s k q` | letters | keys |
| `L` `Q` `S` | local session, quick session, subscriptions | | |
| `n` `N` `r` `d` `m` `x` `u` `c` | project and activity edits as today | | |
| `.` | context menu | | |
| `@` / `Ctrl+V` | attach file / clipboard image to the selected local session | yes | agents |
| `G` | grant for the waiting session | yes | grants |
| `z` | zoom the focused lane | yes | look |
| `?` / `F1` | help (F1 also in modals) | F1 in modals | keys |
| `Esc` | clear, else close, else lane left | rule | keys |
| `Ctrl+S` | commit: accept a confirm, send a field | yes | keys |
| `Ctrl+g` + `Esc` / `@` / `v` | terminal focus: leave / attach file / attach image | `@ v` | agents |
| `Ctrl+K`, `Ctrl+Q` | menu, quit | | |

Checked against the Stage table [R]: `g` is "next needs me" in the classic registry (same
meaning); `z`, `@`, `G` are unbound in the lanes; `Ctrl+S` is unbound in the Stage table.
`Ctrl+V` in the lanes is outside a text field, so the input rule is not touched; in a
field it stays paste.

## 5. Conflicts and risks

| Risk | Mitigation |
|---|---|
| Six lanes edit `lanes/mod.rs` `key()` and `keys::lanes`. | Each lane adds only its own match arms and hint rows, as listed in the table above. No lane restructures `key()`. |
| Snapshots: colours change the role layer of many goldens; hints change footers. | Merge order look → keys first; later lanes regenerate their own areas after merging `stage/tui2` in. A lane never hand-edits another area's snapshot. |
| `Ctrl+S` swallowed by a terminal with flow control forced on. | `keys.commit` setting; the old aliases still work. |
| A grant allows more than the owner thinks (an argument not pinned). | Minimum one pin; the sentence in the dialog lists what is pinned and says "any text"; every use is an event; default 60 min. |
| Hook in a `--settings` file not honoured, or settings snapshot at start. | The hook is installed for every Claude session at spawn (it does nothing without a grant), so no reload is needed. Verified against a real `claude` before any UI work. |
| Hook latency on every MCP prompt. | 300 ms cap, then the normal prompt. The hook only runs when a prompt would appear. |
| Purple unreadable on some schemes. | 16-colour magenta is the terminal's own; glyph carries the state. |
| Find index memory at 5,000 rows. | One string per row, about 100 bytes: under 1 MB; built off the loop. |
| Binary size gate (about 40 KB headroom after `07`). | Each lane measures with `scripts/size-gate.sh`; grants reuse the socket and the dialog kit; find reuses `palette::score`. If the gate fails, V6 and V7 are cut first. |
| The site describes features that slip. | Site lane merges last and removes sections whose lane did not land. |

## 6. Kit gaps (generic text for cascivo/cascivo#352)

To be posted by the parent, without project details:

> Three gaps met while building list-heavy screens on cascivo-tui 0.2.x:
> 1. The role set is closed (15). Apps that mirror an external status vocabulary need at
>    least one app-defined semantic colour (for example a purple "merged/done") with the
>    same depth quantization (truecolor / 256 / 16 / none) as built-in roles. A small
>    `Role::Custom(n)` slot or a theme-level "extra roles" table would do.
> 2. There is no filter/search input that owns typed keys while a sibling list keeps the
>    arrows. Every app re-implements "type to filter, arrows move, Esc clears then
>    closes". A `filter` widget with that contract, plus a scoring hook, would remove it.
> 3. Key handling has no prefix (two-key) sequences with a hint popup. A `sequence`
>    helper that shows the next keys after a prefix would cover which-key menus.
