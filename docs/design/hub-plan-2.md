# Hub plan 2: Neil as the central hub for agent work

Status: plan, pass 2 of 3. No code yet. This file is self-contained and
replaces `hub-plan-1.md`. Planner 3 refines it into `hub-plan-3.md`.

Marks used in this file:

- **[checked]**: read in the code, or measured on a real transcript, in this pass.
- **(verify)**: not checked. The implementer must check it before relying on it.

## 0. Decisions

Provisional answers from the user to the open questions of plan 1 are built in:

1. The cloud hook and the setup script are removed. A hook-free "activity"
   signal replaces them (`in_cloud → cloud_active → cloud_pr`). §8.
2. The ledger shows tokens always. USD is a labelled estimate with a toggle. §5.
3. Several profiles and no `default_profile`: warning, first profile wins. §7.1.
4. Diary depth is 2 (area → topic). §6.
5. The end-of-session summariser is off by default, opt-in per profile, on a
   cheap model, with a budget cap. §6.3.
6. The PRs view shows PRs of Neil sessions **and** PRs that request my review
   or that I wrote, read through the local `gh`. §4.3.
7. Setup and the integrations hub move into Settings. §7.5.

Decisions new in this pass:

8. The existing screen is **not** moved into a `views/sessions` module. It
   stays where it is and becomes the Sessions view by a dispatch at the top of
   the reducer and the renderer. New views get their own modules. §3.2.
9. All new migrations land in **one** early workstream. Migrations are applied
   by array position, so parallel branches cannot each add one. §9.
10. A real line editor is a prerequisite for Settings. Text fields today are
    append-only buffers. §3.5.
11. Settings edits go to a **draft**. Nothing is written until `ctrl+s`. The
    draft is validated live and shown as a diff. §7.3.
12. Typed field metadata is added to `config/docs.rs`. The current `FIELDS`
    table cannot drive a form. §7.2.
13. USD estimates are computed when read, not stored. A price change needs no
    rebuild. §5.3.

## 1. Review of plan 1

### 1.1 The "unverified" list

| Item | Result |
|---|---|
| `tab` free in Normal mode | **[checked]** Free. `tab` and `shift+tab` are unbound in Normal and dropped (`gui/app.rs` ~1180). Two limits: with help open, `tab` opens Capabilities (`keymap.rs:704`); in `Mode::Terminal` every key except `ctrl+shift+t` goes to the PTY, and Claude needs `tab` there. So `tab` cannot be the only way to switch views. |
| `ctrl+1..6` | **[checked]** Unbound. To work while the terminal has focus they must be handled before the mode check, as zoom is (`gui/app.rs:1011-1022`). Whether Dioxus Native delivers `ctrl+digit` on all three platforms: **(verify)**. |
| Transcript dedupe by message id | **[checked]** One API message is written as one line per content block. Each line repeats the same `message.id`, `requestId` and an identical `usage` object. Summing lines counts 2-3 times too much. Take one usage per `message.id`. |
| Sub-agent transcript location | **[checked]** Separate files: `<projects dir>/<session id>/subagents/agent-<id>.jsonl`, with `isSidechain: true` and their own model (often a cheaper one). A `.meta.json` sits beside each. The main file has no sub-agent usage. |
| `Claude-Session` trailer on cloud commits | **[checked, partly]** Present on the last four cloud commits of this repository. But the trailer comes from an instruction in the session prompt, and that instruction says that the user's own rules take precedence. It is best effort, not a guarantee. Also found: **several sessions push to the same branch** (this branch holds commits of four sessions). A branch is not a session. |
| Teleported transcript holds earlier usage | **(verify)** Not testable from a cloud container. The design treats it as "partial" until proven (§5.2). |
| `session_events` trim policy | **[checked]** There is none. No `DELETE`, prune or `VACUUM` exists for it. Sessions are archived, never deleted. The diary's raw material is safe today. |

### 1.2 Wrong or stale claims in plan 1

- "Unknown environment at spawn gives an empty id silently." Wrong.
  `orchestrator.rs:715-717` returns a config error. Only the implicit
  `default` yields an empty id, on purpose. That work item is dropped.
- "`docs/CONFIG.md` omits `[[subscription]]` and the project-file
  restriction." Wrong. Both are documented (lines 108-122, 203-211). Only the
  rule "the implicit environment vanishes" is missing.
- "Generic form driven by `FIELDS`." Not possible as written. `FieldDoc` has
  `path, summary, default (text), tier, step`. It has no type, no allowed
  values and no hot/restart flag. `bridges` has no entries.
- "Reserve migration numbers 0008-0010 to avoid collisions." Does not help.
  `migrate.rs` applies a hand-ordered array and stores its length in
  `user_version`. Two branches that each add "the next" migration corrupt
  each other's databases.
- "The web surface is read-only." Not exactly. `POST /api/answer` exists,
  behind a verb gate and a nonce. The true statement is: the web has no
  config route, and gets none.
- "New views register a capability." The capability coverage test covers
  config sections and CLI commands only. A view with no config and no command
  is invisible to it. The action registry test must cover views.
- "`pr_trackers` already holds the data" for a PRs view. The UI model holds a
  light `PrView` (repo, number, light, stage) for every session, and the full
  `PrInfo` for the selected session only.
- The `usage` table of plan 1 has a primary key with `NULL` columns. SQLite
  does not treat two `NULL`s as equal, so the key would not prevent
  duplicates.

### 1.3 Gaps

- No answer for text input. Every field is `push_str`/`pop` with a decorative
  caret. No cursor movement, no paste in the wizard or palette. A settings
  form on that base is unusable for prompts and paths.
- No scope model for keys. The keymap resolves by `Mode` only. Six views need
  view-local keys, and `[[bind]]` needs a way to name the view.
- No save model for Settings (when is the file written, what if the file
  changed on disk, what does a half-finished edit look like).
- Subscription events are stored under one hidden, archived host session
  (`Db::sub_host`). The feed has no read state. Whether those events pass the
  `Redactor` is **not confirmed**; they are appended outside the orchestrator
  `emit()`. The audit requires it.
- `write()` accepts any path. "Settings writes only the user config" is not
  enforced by the writer.
- The cloud environment id is hidden in the GUI by the secret audit. An
  editor for it needs a display rule.
- No empty or error states. No behaviour on narrow windows for six tabs.
- Feed, Inbox and Notices are three lists with similar names. Plan 1 does not
  say how they differ.

### 1.4 Over-engineering removed

- Moving 6,000 lines (`view.rs`, `actions.rs`, `gui/app.rs`) into
  `views/sessions` "with no behaviour change" is the riskiest diff in plan 1
  and delivers nothing. Dropped (decision 8).
- Byte-offset cursors with carried message state. Replaced by "re-read the
  whole file when size or mtime changed". Transcripts are megabytes; the
  parser reads a few fields per line. Idempotent and much simpler.
- `git ls-remote` shape plus a per-commit API call for activity. Replaced by
  two `gh api` paths that support ETags (§8).
- Learnings `status = applied` and `target`. A learning is proposed,
  accepted or rejected. "Apply" is an action, not a state.
- Stored `usd_est`.

## 2. Principles

- **Local only.** No secret, token or new network call goes to a cloud or web
  session. New reads use the user's own `gh` login through a compiled `Shape`.
  The summariser and "Configure with Claude" are local `claude` processes.
- **The audit stays valid.** `docs/design/secret-exposure-audit.md`: config
  has no secret fields; the writer refuses secret-named keys; the cloud
  environment id is never shown in full; the web has no config route; every
  stored or shown string passes `Redactor`; secrets go through stdin,
  keychain or env only.
- **Config layers.** Settings writes `~/.config/neil/neil.toml` (or the XDG
  path) and nothing else. `./neil.toml` stays display-only. Stronger layers
  are shown, not edited.
- **Private claude.ai endpoints are off-limits.**
- **Derived over stored.** New tables only where no data exists.
- **Honest numbers.** An estimate is labelled. Unknown is shown as unknown,
  never as 0.
- **Keyboard-first.** Every action has a key or a palette entry, a test
  proves it, and no flow needs the pointer.

## 3. Shell: views, keys, text input

### 3.1 Top bar and switching

The 40px top bar keeps its height. View tabs go at the left, after the brand.
Light pills and filter chips stay at the right.

```
 Neil  1 Sessions 3  2 PRs 2  3 Feed 5  4 Ledger  5 Diary  6 Settings !    ●2 need you ●1 review ●4 working   [unread] [archived]
 ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 list (280)            │ detail                                                  │ inspector (300)
                       │                                                         │
 ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 PRS  j/k move  enter session  o open  s start review  v group  / filter  ? help                          ctrl+1..6 views
```

- The digit before each tab is its key hint. The number after it is a badge:
  Sessions = needs-me, PRs = PRs that need me, Feed = unread events,
  Settings = `!` when the config has problems, a pending restart or an
  integration that needs attention. Ledger and Diary have no badge.
- The active tab is underlined in the accent colour. No other chrome.
- Width rules extend `hints::fit_top_bar`: below 1100px the tab labels
  shorten to `1 Ses 2 PRs 3 Feed 4 Led 5 Dia 6 Set`; below 760px to digits
  with badges only (`1·3 2·2 3·5 4 5 6!`). Chips drop before tabs shorten.
- The top-bar chips "setup" and "Integrations · N need you" are removed. The
  Settings badge replaces them.
- The footer starts with the view name as the mode badge, then view hints
  built from the live keymap (existing `footer_hints` mechanism).

Switching:

| Keys | Action | Works in |
|---|---|---|
| `ctrl+1` … `ctrl+6` | go to view | everywhere, also with terminal focus and in overlays (handled before the mode check) |
| `tab` / `shift+tab` | next / previous view | Normal mode, no overlay open, no field in edit |
| `` ` `` | back to the previous view | Normal mode |
| `ctrl+,` | Settings (today: integrations hub) | everywhere |
| `g` | next needs-me; jumps to Sessions first | every view |
| `ctrl+p` → "Go to …" | every view, every Settings section, every topic | everywhere |

Feel:

- Switching is instant. Each view keeps its own selection, scroll, filter and
  list mode for the life of the process. Coming back shows exactly what was
  left. Nothing reloads on switch; data refreshes in the background.
- The selected **session** is global. `enter` on a PR, ledger row or diary
  entry that belongs to a session selects that session and goes to Sessions.
  `` ` `` returns to the row you came from.
- `ctrl+1..6` from terminal focus leaves the terminal and switches. Going
  back to Sessions does not re-enter the terminal; `t` does, as today.
- `esc` peels layers inside a view (edit → form → filter). At the bottom it
  does nothing. It never changes view.
- Overlays (palette, help, wizard, inbox, notices, confirm) open over any
  view and close back to it.

### 3.2 View shell without a rewrite

- Add `enum View { Sessions, Prs, Feed, Ledger, Diary, Settings }` and
  `UiState.view`, `UiState.prev_view`, and one state struct per new view.
- `actions::reduce`: view-switch actions are handled first. If
  `view != Sessions` and the mode is `Normal`, the action goes to
  `views::<name>::reduce`. Everything else is today's code, untouched.
- `gui/app.rs`: the three-pane body is rendered by `views::<name>` when
  `view != Sessions`. Top bar, footer and overlays are shared.
- New code lives in `neil-ui/src/views/<name>/{model,reduce,view}.rs` and
  `neil-ui/src/gui/views/<name>.rs`. A view stream owns its directory and
  adds one enum arm in each of three shared files.
- Each view exposes the same small trait-like surface: `list rows`,
  `detail`, `inspector`, `footer hints`, `empty state`. The shared list
  widget gives `j/k`, `/` filter, paging and selection to every view.

### 3.3 Key scopes

Today a chord resolves by `Mode`. Add a second dimension for Normal mode:

- Scope `global`: the same in every view.
- Scope `view:<name>`: only in that view.
- Existing session keys (`a` archive, `x` terminate, `y/n/1-9` answers, `t`
  terminal, `p`, `m`, `z`, …) become scope `view:sessions`. They do nothing
  elsewhere, so a view may reuse the letter.
- `[[bind]]` gets an optional `view = "prs"`. Without it the binding is
  global. Duplicate detection is per (chord, scope); a view binding may not
  shadow a global one. `[[bind]]` is restart-only today and stays so.

Global keys, same meaning in every view:

| Key | Meaning |
|---|---|
| `j` / `k`, arrows | move in the focused pane |
| `h` / `l` | fold / unfold in a tree list; in Settings: section list ↔ form |
| `enter` | open: go to the session, or edit the field |
| `o` | open the selected thing in the browser (PR, event source, claude.ai) |
| `/` | filter the list (type-ahead; `enter` keeps, `esc` clears) |
| `v` | cycle the list mode of the view (free today) |
| `r` | refresh the view's data now (free today) |
| `[` / `]` | scroll the inspector (today) |
| `?` | help, scoped: the view's keys first, then global |
| `esc` | peel one layer |

### 3.4 Action registry (prerequisite)

Six hand-maintained lists exist **[checked]**: `default_bindings`
(`keymap.rs:445`), `Action::parse` (:327), the `NAMES` array (:560), palette
`commands()` (`palette.rs:73`), `help::sections` (`help.rs:96`),
`view::help_sections` (`view.rs:981`). About 110 `Action` variants. Existing
tests cover chord duplicates and one help subset only.

One static table: `ActionSpec { action, name, label, default_chords, scope,
palette: bool, help_section, why_hidden: Option<&str> }`. The six lists are
derived from it, one list per commit so each step is reviewable. Tests:

- every `Action` variant has exactly one spec (parameterised variants by a
  representative);
- `parse(name(a)) == a` for every spec;
- every spec is in the palette, or carries `why_hidden`;
- every spec is in help;
- no duplicate chord inside a scope, no view chord that shadows a global one;
- every `View` has a go-to action, a palette entry and a help section.

### 3.5 Line editor (prerequisite)

A renderer-free `LineEdit { text, cursor }` in `neil-ui`, with one GUI
widget. Keys: left/right, `ctrl+left/right` by word, home/end, backspace,
delete, `ctrl+w` delete word, `ctrl+u` clear, `ctrl+v` paste (through the
existing `clip.rs`), `enter` commit, `esc` cancel. Multi-line fields
(prompts): `shift+enter` adds a line, up/down move by line, and `ctrl+e`
opens the value in `$EDITOR` through a temp file as the escape hatch.

Selection is out of scope (blitz has no selection API, `docs/UX.md:189`).
Settings uses `LineEdit` from the start. Retrofitting the wizard, palette
and note fields is optional follow-up work and is not on the critical path.

## 4. View specifications

Every view uses list | detail | inspector with the existing rules: the
inspector hides at ≤1100px, the list narrows to 200px at ≤760px.

Shared states:

- **Loading**: the list shows its last known rows at once. A small "updating"
  mark in the footer; no spinner that blocks keys.
- **Error**: one line at the top of the list in the warning colour, with the
  cause and the key that helps (`r` retry, `ctrl+,` settings). The last good
  data stays visible and is marked with its age.
- **Empty**: one sentence that says why it is empty and one key that changes
  that. Texts are listed per view.

### 4.1 Sessions (view 1)

Unchanged. Additions:

- Inspector info block gets a cost line: `tokens 1.2M in / 48k out · ~$3.10
  est.` or `cost unknown (cloud)`.
- Inspector shows the topic, if one is set: `topic  payments / retries`.
- `shift+t` assign topic, `shift+l` add learning (both free today).
- Cloud rows show `last push 12m ago` when activity is known (§8).

### 4.2 Three lists that must not be confused

| Name | What | Where |
|---|---|---|
| Inbox (`shift+i`) | sessions that wait for my answer | overlay, unchanged |
| Notices (`shift+n`) | which desktop notifications Neil sent | overlay, unchanged |
| Feed (view 3) | events from subscriptions (GitHub, Claude connectors) | view |

### 4.3 PRs (view 2)

```
 PRs · needs me (3)        │ acme/api #482  Retry webhook delivery                   │ PROBLEMS
 ▸ NEEDS ME                │ ● checks failed   2 of 14                               │  ci: test-integration
   ● api #482 checks fail  │ stage  draft ─ ready ─ [review] ─ approved ─ merged     │  review: changes requested
   ● web #91  changes req. │ author me · branch claude/retry-webhook · +212 −40      │
   ◐ api #479 review me    │ last comment  @sam 2h: "can we cap the backoff?"        │ LINKED
 ▸ WAITING                 │                                                         │  session  Retry webhooks
   ○ api #480 in review    │ checks                                                  │  cost     ~$3.10 est.
 ▸ MINE, NOT FROM NEIL     │  ✗ test-integration   3m                                │  age      2d 4h
   ○ infra #12 approved    │  ✓ lint, build, unit (12)                               │
 ▸ REVIEW REQUESTED        │ sessions                                                │
   ◐ docs #7 from @lee     │  Retry webhooks · done · 2d                             │
```

List modes (`v`): by attention (default, above) → by repo → by stage → flat
by last update. Groups fold with `h/l`.

Rows and sources:

- **Neil session PRs**: from the board's `PrView` of every session, also
  archived sessions while the PR is open. Detail uses the full `PrInfo`,
  loaded for the selected row (the same query the session detail uses).
- **Mine, not from Neil** and **Review requested**: two new read-only shapes,
  `gh search prs --author=@me --state=open --json …` and
  `gh search prs --review-requested=@me --state=open --json …`. `@me` is a
  literal in the shape (the `Login` newtype rejects it, and no login is
  needed). Polled every 5 minutes and on `r`. Stored in `ext_prs` (§9).
  Rows that are already a Neil session PR are not listed twice.
- A toggle `shift+f` limits external rows to repos in the config (default
  on). Titles and comments pass `Redactor` before storage.

Keys (scope `view:prs`):

| Key | Action |
|---|---|
| `enter` | Neil PR: select the session, go to Sessions. External PR: same as `o`. |
| `o` | open the PR in the browser (existing `OpenPr`) |
| `s` | start a session for this PR: the spawn wizard opens with repo and "PR #n: title" prefilled. Only the reference is prefilled, never comment text. |
| `v`, `/`, `r`, `h/l` | list mode, filter, refresh, fold |

Existing write actions on a session's PR (comment, ready, auto-merge) stay
in Sessions in the first cut. The PRs view is read-only plus "start".

Empty: "No open pull requests. Sessions that open a PR appear here." With
`gh` missing or logged out: "GitHub CLI is not signed in. `ctrl+,` →
Integrations → GitHub." Search rate-limited: the two external groups show
"paused until 14:05", Neil PRs keep working.

### 4.4 Feed (view 3)

```
 Feed · unread (5)             │ gh.review  acme/api #482                        │ SUBSCRIPTION api-prs
 TODAY                         │ @sam requested changes · 2h ago                 │  kind    github
 ● 14:02 api-prs  review #482  │                                                 │  state   running
 ● 13:40 api-prs  ci failed    │ "can we cap the backoff at 5 minutes?"          │  last    14:02 ok
 ● 11:15 mail     2 messages   │                                                 │  events  1,204
 YESTERDAY                     │ source  github.com/acme/api/pull/482#…          │  runs    12 / 48 today
   17:30 api-prs  merged #470  │ linked  session "Retry webhooks"                │  spend   $0.42 today
```

- Source: `session_events` of the subscription host session, kinds `gh.*`,
  `claude.message`, `sub.failed`, `sub.recovered`, `sub.budget_exhausted`.
  No new event store.
- List modes (`v`): by time (default) → by subscription → unread only.
- Unread: a watermark (`feed.read_upto` = event id) in `ui_kv`. Opening the
  view does not mark anything. `space` marks the row and all older rows
  read; `shift+space` marks all read. Simple on purpose; per-event state can
  come later.
- Detail text is untrusted and redacted. It is rendered as plain text. No
  link in it is followed; only the event's own source URL opens with `o`.

Keys (scope `view:feed`): `enter` go to the linked session, or `o` when there
is none; `o` open source; `s` start a session (prefill: repo and PR
reference only); `m` pause / resume the subscription of the row (existing
action, today palette-only); `space`, `shift+space` read marks; `u` unread
only.

Empty, no subscriptions: "No subscriptions. `a` adds one." (`a` goes to
Settings → Subscriptions → new.) Empty, with subscriptions: "No events yet.
Last check 14:02." Subscription in error: its rows group shows the redacted
`last_error` and "`ctrl+,` to fix".

Prerequisite check: prove that subscription events pass `Redactor` before
`append_event`. If they do not, fix that first; it is an audit violation
today, independent of this plan.

### 4.5 Ledger (view 4)

```
 Ledger · this week  ‹ , . ›   │ SESSION               MODEL        IN    OUT  CACHE   ~USD    RESULT   │ BY MODEL
 ▸ Mon 30 Nov   3.1M   ~$9.20  │ Retry webhooks        opus-5.5   1.2M   48k   8.1M   3.10    merged   │  opus    71%
 ▸ Tue  1 Dec   0.4M   ~$1.05  │  └ sub-agents (4)     haiku-5.5  0.3M   12k   0.2M   0.08             │  sonnet  22%
 ▾ Wed  2 Dec   5.8M  ~$14.70  │ Fix flaky test        sonnet-5.5 0.9M   31k   4.0M   1.20    no PR    │  haiku    7%
     Retry webhooks            │ Cloud: docs refresh   –          unknown             –       PR open  │
     Fix flaky test            │ sub: api-prs (12 runs)             –                  0.42 ✓           │ EFFICIENCY
     Cloud: docs refresh       │                                                                        │  $/merged PR  ~4.10
 ▸ Thu  3 Dec   1.0M   ~$2.60  │ TOTAL  7.4M in · 0.2M out · 31M cache   ~$19.4 est. + $0.42 actual     │  no-PR share  18%
```

- List modes (`v`): days of the period (default) → sessions by cost → by
  model → by profile → by repo → **Learnings** (§6.4).
- `,` / `.` previous / next period. `shift+,` / `shift+.` cycle the period
  size: day, week, month, all.
- `$` toggles the USD columns (also `[ledger] show_usd`). Tokens are always
  shown. USD cells carry `~`; the header says "API-equivalent estimate,
  prices as of <date>". Values reported by Claude itself (subscription runs,
  summariser) carry `✓` and are summed separately. Never one mixed total.
- Cloud sessions and opencode sessions show `unknown`, sorted last, and are
  counted in a line "3 sessions without cost data".
- `enter` goes to the session. `e` exports the current table as CSV to the
  data dir and shows the path.
- Inspector: share by model, the four efficiency numbers (cost per merged
  PR, sessions per week, median wait in needs-me, share of sessions that
  ended without a PR), and parser health: "transcript lines skipped: 0".

Empty: "No usage recorded yet. Usage is read from local Claude transcripts
after a session's first turn." Error (transcript dir unreadable): the line
names the profile and the directory.

CLI parity: `neil ledger [--period week] [--by model|session|repo|profile]
[--json]`.

### 4.6 Diary (view 5)

```
 Diary · timeline              │ Wed 2 Dec                                                 │ TOPIC payments / retries
 ▾ WEEK 49                     │                                                           │  sessions  6 · since 12 Nov
   Thu 3 Dec  (2)              │ Retry webhooks                      payments / retries    │  merged    3 PRs
 ▸ Wed 2 Dec  (3)              │  api · 2h 10m · merged #482 · ~$3.10                      │  cost      ~$11.40
   Tue 1 Dec  (1)              │  "Backoff was unbounded; capped at 5 min, added jitter."  │
   Mon 30 Nov (4)              │  note: follow up on dead-letter queue                     │ LEARNINGS (2)
 ▸ WEEK 48                     │                                                           │  ✓ integration tests need
 ▸ WEEK 47                     │ Fix flaky test                      (no topic)            │    REDIS_URL set
                               │  web · 35m · no PR · ~$1.20                               │  ? prefer rebase over merge
```

- An entry is a session. The detail lists the sessions of the selected day,
  week or topic: title, repo, duration, outcome, cost, the one-line summary
  if one exists, and the user's note (`user_overlay.note`).
- List modes (`v`): **timeline** (weeks → days, default; needs no setup) →
  **topics** (area → topic, then "No topic" grouped by repo).
- `/` searches across all sessions, also archived: title, repo, PR title,
  note, summary, topic. This is the first cross-session search in Neil.
- Focus moves into the detail with `l` or `enter` to pick one session; then
  `enter` goes to it in Sessions.

Keys (scope `view:diary`): `shift+t` assign topic (type-ahead picker; typing
`area / topic` creates what is missing); `e` edit the note (existing
action); `shift+l` add a learning; `shift+r` rename the selected topic; `d`
archive an empty topic; `y` accept / `n` reject a proposed topic or summary
(marked `?`).

Empty: "No sessions yet." Topics mode with no topics: "No topics. Select a
session and press `shift+t`."

### 4.7 Settings (view 6)

```
 Settings                      │ Environments                                    2 changes │ default_environment
 GET STARTED     7/9  !        │                                                           │  Environment for sessions
 ─ YOU                         │   ID          CLOUD ENVIRONMENT    USED BY                │  that name none.
   Profiles        2           │ ▸ default ★   (Claude's default)   3 repos                │
 ▸ Environments    2  ●        │ + staging     env_…a3f9            –           new        │  default  first entry
   Repositories    5           │                                                           │  set in   user config
 ─ AUTOMATION                  │ ── staging ──────────────────────────────────────         │  applies  now
   Subscriptions   1           │   id               staging                                │
   Workflows       3           │   cloud env id     env_…a3f9                              │ VALIDATION
   Notifications               │   prompt           (empty)                                │  ✓ draft is valid
 ─ INTEGRATIONS    1 !         │   default          [ ] make default                       │
 ─ APP                         │                                                           │ WHERE USED
   Keys · Ledger · Web · Backup│                                                           │  nothing yet
   Updates · Advanced          │                                                           │
 ─────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 SETTINGS  j/k move  enter edit  a add  d delete  t test  shift+d diff  ctrl+s save (2)  esc discard  c ask Claude
```

Full design in §7. Keys (scope `view:settings`):

| Key | Action |
|---|---|
| `j/k` | move in the section list, or between rows and fields in the form |
| `l` / `enter` | section list → form; on a field: edit |
| `h` / `esc` | form → section list; in an edit: cancel the edit |
| `space` | toggle a boolean, cycle an enum, tick a list item |
| `a` / `d` | add / delete an entry (delete asks, and shows where it is used) |
| `shift+r` | rename the entry id; references are rewritten in the same save |
| `*` | make the entry the default (environments, profiles) |
| `x` | reset the field to its default (removes the key from the file) |
| `t` | test, where a test exists (notification, subscription check, `gh`) |
| `shift+d` | show the draft as a diff of the file |
| `ctrl+s` | save the draft |
| `ctrl+z` | undo the last save (existing `Undo` action and writer `Undo`) |
| `c` | "Configure with Claude" for this section (existing local session) |
| `ctrl+e` | open the user config file in `$EDITOR` |

Empty and error states are in §7.6.

## 5. Ledger data

### 5.1 Sources

| Source | Data | State |
|---|---|---|
| Local Claude transcript `<CLAUDE_CONFIG_DIR or ~/.claude>/projects/<cwd, non-alnum → ->/<session id>.jsonl` | per `assistant` line: `message.id`, `message.model`, `message.usage.{input_tokens, output_tokens, cache_read_input_tokens, cache_creation_input_tokens, cache_creation.{ephemeral_5m,ephemeral_1h}_input_tokens, server_tool_use, service_tier, speed}`, `timestamp`, `isSidechain`, `version` | **[checked]** on a real file. No USD. |
| Sub-agents `<same dir>/<session id>/subagents/agent-*.jsonl` | same line format, `isSidechain: true`, own model | **[checked]** |
| Subscription run | `total_cost_usd` of the JSON envelope; token usage in the envelope **(verify)** | parsed in `connector.rs:204`, dropped at `subscribe.rs:70` **[checked]**. Runs use `--no-session-persistence`, so there is no transcript. |
| Summariser run (§6.3) | same envelope | new |
| Workflow `claude` step | starts a normal Neil session | covered by row 1 |
| Cloud session | nothing local | `unknown` |
| Teleported session | a new local transcript appears (`cloud_follow.rs` finds it by file name). Whether it holds the cloud turns' usage: **(verify)** | `partial` until verified |
| opencode session | not examined **(verify)** | `unknown` |

Neil passes `--session-id <neil id>` to local Claude sessions
(`orchestrator.rs:754`) **[checked]**, and the id is a UUID v7, so the path
is known. The profile's `CLAUDE_CONFIG_DIR` comes from
`profile.launch_env()`. Whether `claude --resume` continues the same file or
starts a new one: **(verify)**; `session_resume.claude_session_id` is the
second id to look for.

### 5.2 Parser rules

- Read only the fields listed above. Never read or store `message.content`.
  No new secret surface.
- One usage per `message.id`. Lines with the same id repeat the same usage
  **[checked]**; take the last, in case a version writes growing values.
- For a session, read the main file, every file in `subagents/`, and the
  file of the resume id if it differs.
- Whole-file re-read: keep `(path, size, mtime)` in `usage_file`. If either
  changed, parse the file again and replace that session's rows in one
  transaction. Idempotent; no offsets.
- A line that does not parse is skipped and counted. Unknown fields are
  ignored. Missing `usage` → the message is counted with zero tokens and the
  file is flagged.
- Keep real transcript fixtures per Claude version in the tests, with
  content stripped. Record `version` in `usage_file`.
- Runs on session exit, on app start for sessions changed since the last
  run, and every 60s for running sessions. Off the UI thread.
- Coverage per session: `full` (local), `partial` (teleported), `none`
  (cloud, opencode). The UI shows `partial` as "≥ 1.2M".

### 5.3 USD estimate

- `usd = Σ tokens × price(model)`, computed when read.
- Built-in price table per model-id prefix with an `as_of` date, longest
  prefix wins. User override:
  `[ledger.prices."claude-opus-5"] input = …, output = …, cache_read = …,
  cache_write_5m = …, cache_write_1h = …` (USD per million tokens).
- Unknown model → tokens shown, USD `unknown`, and one notice names the
  model so the user can add a price.
- Not modelled, and said so in the docs: fast mode (`usage.speed`), service
  tiers, server tool fees, batch discounts. On a flat-rate plan the value is
  notional.
- `[ledger] show_usd = true`. The `$` key changes it for the session only.

`[ledger]` is a new config section: user layer only (not in `CWD_ALLOWED`),
hot, with `FIELDS` entries and a capability entry (the coverage test
requires it).

### 5.4 Tables

```
usage_day(owner_kind TEXT NOT NULL,   -- session | subscription | summariser
          owner_id   TEXT NOT NULL,   -- session id | subscription id | session id
          day        TEXT NOT NULL,   -- local date of the message
          model      TEXT NOT NULL,   -- '' when unknown
          sidechain  INTEGER NOT NULL,
          input, output, cache_read, cache_write_5m, cache_write_1h, messages  INTEGER NOT NULL,
          usd_actual REAL,            -- only where Claude reported it
          PRIMARY KEY(owner_kind, owner_id, day, model, sidechain))
usage_file(path TEXT PRIMARY KEY, session_id, size, mtime, skipped, cli_version, parsed_at)
```

No `NULL` in the key. Per day and model is enough for every table in §4.5.

## 6. Diary, summaries, learnings

### 6.1 Topics

```
topics(id, parent_id NULL, title, created_at, archived_at NULL)
session_topic(session_id PRIMARY KEY, topic_id, origin)        -- user | inherited | proposed
```

- Depth 2, enforced in code: a topic with a parent cannot be a parent.
- Assignment order: user (`shift+t`) → inherited from `parent_id` →
  inherited from another session on the same PR → none.
- A `user` row is never overwritten. `proposed` rows show `?` and need `y`.
- Archiving a topic keeps its sessions assigned; it only hides the topic
  from the picker. Deleting is not offered.

### 6.2 Retention

`session_events` is never trimmed and sessions are never deleted
**[checked]**. The plan adds no trimming. It adds one sentence to
`docs/` and one test: if trimming is ever added, it may remove `vt.*` events
only. The diary depends on `session.*` and `pr.*`.

### 6.3 Summariser (optional, off by default)

```
session_summary(session_id PRIMARY KEY, text, origin, model, created_at)  -- origin: user | proposed | accepted
```

- Config: `profiles.<p>.summarise = false`; `[diary] summary_model =
  "haiku"`, `summary_budget_usd = 0.02` (per run), `summary_max_per_day =
  50`. All in the user layer.
- Runs when a session of an opted-in profile ends. A local `claude -p`
  through the subscription connector's process machinery: `--tools ""`,
  `--no-session-persistence`, `--max-turns 1`, `--max-budget-usd`,
  `--setting-sources user`, cwd = Neil's data dir, the profile's
  `CLAUDE_CONFIG_DIR`. Nothing runs in a cloud or web session.
- Input: session title, first prompt, PR titles, existing topic titles. All
  redacted, capped in length, and wrapped as data.
- Output: strict JSON `{ summary (≤200 chars), topic (existing id or "area
  / topic"), learnings[≤3] }`. Anything else is discarded. All of it is
  stored as `proposed` and is untrusted text until the user presses `y`.
- Its cost goes to `usage_day` with `owner_kind = summariser`. The day cap
  and the budget are checked before the run. When the cap is reached, one
  notice says so.
- Without the summariser the diary still works: `e` writes the note by hand.

### 6.4 Learnings

```
learnings(id, session_id NULL, topic_id NULL, kind, text, status, origin, created_at, decided_at NULL)
```

- `kind` ∈ `learning | rule | todo`. `status` ∈ `proposed | accepted |
  rejected`. `origin` ∈ `user | summariser`.
- Capture: `shift+l` (Sessions, Diary) opens a one-line editor; a kind
  prefix is optional (`rule: …`). Text passes `Redactor` before storage.
- Home: Ledger list mode "Learnings" (all, newest first, filter by status,
  topic, repo), and the Diary inspector for the selected topic.
- Keys there: `y` accept, `n` reject, `e` edit, `ctrl+y` copy,
  `shift+a` **apply**:
  - "Add to a profile prompt": opens Settings with a draft that appends the
    text to `profiles.<p>.prompt`. The user sees the diff and saves.
  - "Start a session to add it to CLAUDE.md in repo X": the spawn wizard,
    prefilled. A local session; the user sends it.
- Cut, as in plan 1: automatic application, Neil-owned memory injected into
  sessions, mirroring Claude's memory files. Injected text would be a path
  from session output into future prompts.

## 7. Config in the app

### 7.1 Fix the trap class in the resolver

The trap **[checked]**: the implicit `default` environment exists only while
`environments` is empty (`config/profile.rs:75-99`).
`global.default_environment` (`schema.rs:59,73`) and `repos[].environment`
(`schema.rs:180`) default to the literal `"default"` and are validated
against the list (`validate.rs:58-72`). The first `[[environments]]` entry
with another id breaks two values the user never wrote.

Rule: **a default never names something a user edit can remove.**

- `global.default_environment` and `repos[].environment` become unset by
  default (`Option`). `profiles.<p>.default_environment` is already an
  `Option`.
- Resolution for a session: `repos[].environment` → profile default →
  global default → the entry with id `default` → the **only** entry → the
  first entry, with a warning "several environments, none is the default" →
  the implicit one when the list is empty. The profile allowlist
  (`profiles.<p>.environments`) filters the candidates in every step.
- An explicit reference to an unknown id stays a hard error, with the
  existing quick fix.
- Layers: a stronger layer may drop an environment id (`narrow.rs`). The
  same resolution applies; an unset default cannot break.
- `global.default_profile` with several profiles and no value: warning,
  first profile by name (answer 3). The runtime failure at
  `profile.rs:53-57` becomes the same warning. An unknown name stays an
  error.
- Guard test for the class: start from the default config and from
  `examples/neil.toml`; for every list or map section apply "add one
  entry", "rename one entry", "remove one unreferenced entry" through the
  writer; assert that each result validates.
- `cloud_env_id`: validate the shape only (non-empty when set, the
  character set of an id). No network check.
- Docs: correct `docs/design/onboarding.md` §9; add the implicit-environment
  rule to `docs/CONFIG.md`.

Other members of the class, handled by the writer (§7.3), not the resolver:
`web.view[].queue` → queue name; `notify.rules` → attention name;
`profiles.<p>.repos` → repo slug; `profiles.<p>.environments` → environment
id.

### 7.2 Typed field metadata

Extend `FieldDoc` (`config/docs.rs`, 127 entries today):

```
kind: Bool | Int{min,max} | Float | Text | MultiText | Path | Duration | Time(HH:MM)
    | Enum(&[&str]) | Ref(RefKind) | List(&FieldKind) | Expr | Map | Opaque
masked: bool        -- shown as …last4 after entry (cloud_env_id)
```

- `Enum` values come from the existing constants (`NOTIFY_KINDS`,
  `NOTIFY_URGENCIES`, `GITHUB_EVENTS`, group `by`, …), not copies.
- "Applies now / on restart" is **not** stored here. It is read from
  `hot::classify` so there is one source.
- `Ref(RefKind)` (environment, profile, queue, attention, repo, notify
  kind) gives pickers and the reference graph from one declaration.
- Test: every leaf of `neil config schema --json` has a `FieldDoc` with a
  `kind`, or is in a short "opaque, edit as file" list with a reason. This
  also closes the `bridges` gap.

### 7.3 Writer

`onboard::write::Edits` today **[checked]**: `sets` (dotted path → value,
creates plain tables, cannot create an array element), `add_repos`,
`remove_repos`, `repo_paths`, `remove` (paths with `name[i]`). Atomic write
with `.bak`, mode 0600, `Undo`. Refuses key names that contain token,
secret, password, api_key. `render` validates; `render_repair` accepts a
result that adds no new problem.

Extensions:

- Typed operations keyed by id, not by index: `add`, `update`, `remove`,
  `rename`, `move` for the arrays of tables (`environments`, `repos`,
  `subscription`, `attention`, `queue`, `bind`, `source`, `state`,
  `wizard`) and the maps (`profiles`, `flow`, `group`, `write`). `repos`
  folds its special cases into the same form.
- Reference graph from `Ref` kinds. `rename` rewrites every reference in
  the same write. `remove` is refused while references exist and returns
  the list; the caller may pass `reassign_to`.
- `write_user(edits)`: the only entry the Settings view and the CLI use. It
  resolves `user_config_path()` itself and refuses any other target. The
  free-path `write()` stays for `neil init` and tests.
- Stale-file check: `write_user` takes the hash of the text the draft was
  built on. If the file changed on disk, it fails with `Changed`; the UI
  offers "reload and re-apply my changes" or "discard".
- Comments and unknown keys are preserved (toml_edit), as today.

CLI on the same operations: `neil config set <key> <value>`, `unset <key>`,
`add <section> [--id x] [k=v …]`, `rm <section> <id> [--reassign-to y]`,
`rename <section> <old> <new>`, `diff` (what the last save changed), `undo`.
Each prints the diff and validates before writing. This makes the writer
testable without a GUI and gives "Configure with Claude" a safer tool than
free file edits.

### 7.4 Draft model

- Entering Settings loads the user file's text and the layered result.
- Every edit changes an in-memory `Edits` draft. After each edit the draft
  is rendered and validated in memory (`render`; `render_repair` in safe
  mode). The inspector shows the result; an invalid field shows its message
  on the row.
- The form header and the footer show the count of changes. Changed rows
  carry a mark; new rows `+`, deleted rows struck through.
- `shift+d` shows the diff of the file text. `ctrl+s` writes. `esc` at the
  section level with a draft asks once: save, discard, keep editing.
- Leaving the view with `ctrl+1..6` keeps the draft. The Settings tab shows
  `●`. Quitting with a draft asks.
- After a save: hot keys apply at once through the existing hot reload.
  Restart-only sections (`source`, `subscription` until §7.5 changes it,
  `surface`, `web`, `bind`, `wizard`, `write`, `bridges`, `integrations`,
  `backup`, `update`, `global.data_dir`) raise a persistent line "Restart
  to apply: web, bind · `shift+q` restart now" and the `!` badge.
- `ctrl+z` restores the bytes of the previous save (`Undo`). One level.

### 7.5 Sections

Value shown per field: effective value, and where it comes from (`Origins`:
default, system, user, project, env, explicit). A value from a stronger
layer than the user file is read-only and says "set by `$NEIL_CONFIG`
(/path)". A key that `./neil.toml` tried to set and that was ignored is
listed in "Advanced → Ignored project keys" with the reason. The project
file is never written.

| Section | Editor | Notes |
|---|---|---|
| Get started | the existing setup checklist (9 pages: Config, Profiles, Agents, WorkDirs, Repos, Integrations, Notify, Keys, Review), reused as the body of this section | Opens by itself on first run and in safe mode. Shows `7/9`. Each page links to its full section. |
| Profiles | list + form: name, `claude_config_dir`, `home`, agent, allowed environments (tick list), allowed repos (tick list), default environment (picker), notify kinds, prompt, `summarise` | `*` sets `global.default_profile`. The first profile becomes the default automatically. With several and none marked, the warning of §7.1 shows here with the `*` hint. |
| Environments | list + form: id, cloud environment id (masked), prompt, default | See below. |
| Repositories | list + form: slug, path, environment (picker, "inherit" first), match, prompt, policy, review flow | Folder picker by typed path with completion. |
| Subscriptions | list + form by kind (GitHub: repo, events tick list, interval; Claude connector: prompt, model, budget, max runs per day, interval) | Row state from the `subscriptions` table: paused, last run, last error, runs today, spend today. `t` = check now (`neil sub check`), `m` = pause. Becomes hot: the runner reconciles tasks by id on reload (stop removed, start added, restart changed). Fallback if that slips: restart banner. |
| Workflows | list of files in `~/.config/neil/workflows`: name, schedule, last run, trust state | `enter` run log (existing `wf_log`), `t` run now, `a` new from a template, `ctrl+e` edit the file, `c` edit with Claude. No visual step editor. |
| Notifications | form: enabled, only when unfocused, urgency, sound, dedupe, rate limit; quiet hours (start, end, allow critical); a table of kinds (enabled, urgency, sound); rules (attention → kind) | `t` sends the test notification (existing `TestNotify`). |
| Integrations | the existing hub (12 cards), reused as the body | Secrets keep going through the keychain / stdin flow. Never a config value. |
| Keys | table from the action registry: action, chords, scope; filter | `enter` then press the new chord; conflicts are shown before saving. Writes `[[bind]]`. Restart-only today. |
| Ledger | `show_usd`, price overrides table | |
| Web, Backup, Updates | generic form from `FieldDoc` | |
| Advanced | `global`, `light`, `thresholds`, `overlay`, `prompts` as generic forms. `state`, `flow`, `attention`, `queue`, `group`, `surface`, `write`, `wizard`, `source`: structured read-only view with validation results, plus `c` and `ctrl+e` | First cut. A list editor for `attention` and `queue` (with live expression check) is the next step if the user wants it. |

Environments in detail, because this is where the trap was:

- With no entry the list shows one grey row: `default (built in) ·
  Claude's default cloud environment`. It cannot be edited or deleted. It
  disappears when a real entry exists, and the row text says so:
  "replaced when you add an environment".
- `a` adds an entry. On the **first** entry "make default" is ticked. The
  inspector states the consequence before saving: "5 repos and all
  profiles will use `staging`."
- `d` on an entry in use lists the users and offers "reassign to … and
  delete". Deleting the last entry returns to the built-in row.
- `shift+r` renames and rewrites all references.
- Cloud environment id: typed or pasted in the editor, visible while
  editing, shown as `env_…a3f9` afterwards, everywhere. There is no reveal
  key. To change it, type it again. It never appears in the web surface,
  the diff view (masked there too), a notice or a log line. The inspector
  explains where to find the id on claude.ai. This keeps the audit's
  statement ("hidden from the GUI panel and the web") true.
- Empty id = Claude's own default environment; the form says so.

Writer safety in the form: a field name that the writer would refuse as
secret-like cannot be created (map keys in `write.<n>`, prompts are values
and are not scanned). The refusal text is shown as is.

### 7.6 States

- **First run** (no user config): Settings opens on "Get started". Nothing
  is written until the first `ctrl+s`; the file is created with mode 0600.
- **Safe mode** (config does not load): the app opens Settings, not
  Sessions. The section list shows the problems first, each with its quick
  fix (`1-9`, as today), then `b` restore `.bak`, then `ctrl+e`. The forms
  work on the raw file through `render_repair`: a save is allowed when it
  adds no new problem. Sessions cannot start; the Sessions tab says why.
- **Read-only config** (file not writable, or `--config` given): forms are
  read-only, the header says why, `ctrl+s` is disabled and says so.
- **File changed on disk**: banner "Config changed on disk · `r` reload"
  when there is no draft; the `Changed` flow of §7.3 when there is one.
- **Hot reload rejected the file**: the last good config stays active; the
  banner links to the problem list.

## 8. Cloud: remove the hook, add activity

Facts **[checked]**: the cloud git proxy refuses pushes to `refs/neil/*` and
writes to the commit-status API (tested by planner 1). `claude --cloud`
prints a `View: https://claude.ai/code/session_…` line; Neil stores that id
(`session_…` or `cse_…`). The branch is not known at creation. PR discovery
today is a full-text search for the session id (`Shape::GhPrSearch`).

### 8.1 Removal (certain, do first)

- `crates/neil-core/src/cloud_hook.rs` and its `pub mod` line.
- `neil sessions cloud-hook`, `--write`, `--setup-script`
  (`apps/neil-desktop/src/cli.rs`, `sessions.rs`).
- `Shape::GitLsRemoteStatus`, its `NAMES` entry, its tests
  (`neil-runner/src/shape.rs`, `tests/shape.rs`).
- `cloud_status` in `apps/neil-desktop/src/source.rs` (~157-216) and its
  tests; the `session.cloud_status` event kind.
- States `cloud_busy`, `cloud_idle`, `cloud_done` and the parts of rule
  `cloud_result` that name them, in `examples/neil.toml`.
- The hook half of `docs/CLOUD_FOLLOW.md`; a breaking-change line in
  `CHANGELOG.md`.
- A user config that still names the removed states must not fail to load.
  Check how unknown state names in `[[state]]`/`[[attention]]` behave
  **(verify)**; if they are errors, add a one-time repair quick fix.
- One notice for users who installed the hook: the two things to delete (the
  committed hook file, the setup script in the cloud environment).

### 8.2 Activity (small, optional, after removal)

Two new read-only `ApiPath` variants on the existing `GhApiGet` shape, both
with ETag support, so an unchanged repo costs no rate limit:

1. `repos/<r>/git/matching-refs/heads/claude/` → all `claude/*` heads with
   their SHAs. One call per repo per poll, only for repos that have a
   session in `in_cloud` or `cloud_active`. The branch prefix `claude/` is
   the default of cloud sessions **(verify it cannot be changed)**.
2. For a head that is new or moved: `repos/<r>/commits?sha=<branch>&per_page=10`
   → the last commits with messages. Parse every `Claude-Session:` trailer;
   check the id with `valid_session_id`; match it against stored
   `cloud_session_id`s. Several sessions on one branch are handled because
   every commit is matched on its own.

Then:

- Emit `session.cloud_activity { branch, sha, at }` for the matched session.
  State `cloud_active` = pushed within `thresholds` minutes; later the row
  shows "last push 12m ago".
- With the branch known, PR discovery uses the existing `GhPrList --head
  <branch>`, then confirms the PR by the trailer or the session id in the
  body, because a branch can carry several sessions.
- If no trailer matches (the user changed attribution, or the stored id is
  the `cse_…` form and the trailer uses `session_…` **(verify)**), nothing
  is emitted and today's search-based discovery continues. No guess by
  branch alone.
- The name is **activity**. It cannot say "waiting for you". The row keeps
  `shift+o` (open on claude.ai) and teleport for that.

Rejected transports, unchanged from plan 1: marker commits on the session
branch (pollutes history, triggers CI), PR comments from a hook (spam, write
path), a relay (needs a secret in the cloud session), private endpoints.

## 9. Storage migrations

`crates/neil-storage/src/migrate.rs` applies a hand-ordered array and sets
`user_version` to its length **[checked]**. Current last: `0007`. Therefore
**one workstream (A4) adds all three files in one commit, before any
parallel work starts.** Later streams only read and write these tables.

```
0008_usage.sql   usage_day, usage_file                                  (§5.4)
0009_diary.sql   topics, session_topic, session_summary, learnings      (§6)
0010_hub.sql     ext_prs, ui_kv
```

```
ext_prs(repo, number, title, url, author, role,        -- role: author | review
        state, draft, updated_at, fetched_at, PRIMARY KEY(repo, number, role))
ui_kv(key TEXT PRIMARY KEY, value TEXT)                -- feed.read_upto, last view, ledger period
```

A stream that later finds it needs a column adds `0011+` and must be the
only open branch that does so; the workstream table names that owner.
Workflow tables (`wf_*`) stay outside the migrations, as today.

Indexes: `session_events(kind, id)` is added in `0010` if the feed query
(by host session and kind) is slow on a large log **(measure first)**.

## 10. Web surface

Unchanged trust model: loopback, launch token, verb gate, field allowlist,
redaction. It gets **no** Settings page and no config route, ever. Read-only
Ledger and Diary pages come last (workstream C4) through new allowlist
fields (`cost`, `topic`), off by default. Learnings and feed text are not
exposed in the first cut.

## 11. Workstreams

One implementer session each. "Owns" = files the stream may change freely.
Other files: register-only (one enum arm, one table row).

### Phase A: foundations, in parallel

| ID | Workstream | Owns | Done when |
|---|---|---|---|
| A1 | Action registry (§3.4), incl. the scope field and `[[bind]] view` | `neil-ui/src/{keymap,palette,help}.rs` | the six lists are derived; the six tests pass; no key changed |
| A2 | Config core: resolver fix (§7.1), typed `FieldDoc` (§7.2), writer operations + `write_user` + stale check (§7.3), `neil config set/unset/add/rm/rename/diff/undo` | `neil-core/src/config/`, `onboard/write.rs`, config part of `cli.rs`, `docs/CONFIG.md` | the class guard test passes; the schema-coverage test passes; adding an environment by CLI leaves a valid config |
| A3 | Cloud removal (§8.1) | `cloud_hook.rs`, `shape.rs` (removal only), `source.rs`, `sessions.rs`, `CLOUD_FOLLOW.md` | grep for the removed names finds only CHANGELOG and the plan files |
| A4 | Data: migrations 0008-0010 (§9), transcript ingestion (§5.2), subscription cost kept, price table, `[ledger]` section, `neil ledger` CLI. Also: prove or fix redaction of subscription events | `neil-storage` (new files), new `neil-core/src/ledger/`, `subscribe.rs` | `neil ledger --json` is correct on fixtures incl. duplicate lines and sub-agents |
| A5 | `LineEdit` + widget (§3.5) | new `neil-ui/src/lineedit.rs`, `gui/widgets.rs` (addition) | unit tests for every key; a demo field in `neil demo` |

A1 and A5 both touch `neil-ui` but different files. A3 and C3 both touch
`shape.rs`; C3 runs later.

### Phase B: shell, then views in parallel

| ID | Workstream | Depends | Owns |
|---|---|---|---|
| B0 | View shell (§3.1-3.3): `View`, tabs, badges, pre-mode `ctrl+1..6`, per-view state, shared list widget, six placeholder views with their empty states. **Lands alone.** | A1 | shared `neil-ui` files, `views/mod.rs` |
| B1 | Settings core: draft model, generic form, Profiles, Environments, Repositories, safe mode, Get started and Integrations hosted as sections | B0, A2, A5 | `views/settings` |
| B2 | PRs view, incl. the two `gh search` shapes and the `ext_prs` poller | B0, A4 | `views/prs`, `shape.rs` (addition) |
| B3 | Feed view, read watermark | B0, A4 | `views/feed` |
| B4 | Ledger view, cost line in the session inspector, CSV export | B0, A4 | `views/ledger` |
| B5 | Diary view: timeline, topics, assignment, cross-session search | B0, A4 | `views/diary` |

### Phase C

| ID | Workstream | Depends | Owns |
|---|---|---|---|
| C1 | Settings 2: Subscriptions (hot reconcile), Notifications, Keys rebind, Workflows, Ledger prices, Advanced | B1 | `views/settings`, `subscribe.rs` |
| C2 | Learnings (capture, list, accept, apply) and the summariser (§6.3) | B4, B5, B1 | `views/ledger` (Learnings mode), `neil-core/src/diary/` |
| C3 | Cloud activity (§8.2) | A3 | `shape.rs`, `source.rs` |
| C4 | Web read-only Ledger/Diary; `docs/UX.md` rewrite for views; screenshots (`scripts/ui-shots.sh`: one `ONLY=` target per view); README | all | `web.rs`, `docs/`, `scripts/` |

Every stream also delivers: registry entries (so palette and help are
covered by test), demo data for `neil demo`, a capability entry where it
adds a config section or a CLI command, the `docs/` page, a CHANGELOG line.

Smallest useful cut, if scope must shrink: A1-A5, B0, B1, B4, C1. Next: B2,
B5. Last: B3, C2, C3, C4.

## 12. Risks

- **Dioxus Native is alpha** (`=0.8.0-alpha.4`). Unknowns: delivery of
  `ctrl+digit` and `ctrl+,` per platform, scrolling a long form, focus.
  B0 starts with a one-day spike on these three; the fallback for
  `ctrl+digit` is `alt+digit` (also unbound today).
- **Transcript format is private.** Tolerant parser, fixtures per version,
  visible skipped-line count, tokens before USD.
- **An estimate read as a bill.** `~`, the header label, the price date,
  actual values kept apart.
- **Resolver change alters where sessions go** for a config with several
  environments and no explicit default (today: an error; after: the first
  entry and a warning). It only affects configs that are invalid today.
- **Hosting setup and hub inside Settings** may fight their own key
  handling (both are modal overlays now). If so, B1 keeps them as overlays
  opened from the section, and the visual merge moves to C1.
- **Merge conflicts.** B0 lands alone. A4 owns all migrations. Views own
  directories.
- **Prompt injection through stored text** (feed events, summaries,
  learnings). Rendered as plain text; never placed in a prompt without the
  user sending it; prefill is limited to references.
- **Privacy.** New stored data: token counts, topics, summaries, learnings,
  titles of external PRs. All pass `Redactor`. No message content is read.

## 13. Still unverified

1. Teleported transcript: does it contain the cloud turns with usage?
2. `claude --resume`: same transcript file or a new one?
3. Subscription JSON envelope: does it carry token usage next to
   `total_cost_usd`?
4. Trailer: always `session_…` form? Does it match the stored id when Neil
   holds a `cse_…` id? Can the `claude/` branch prefix change?
5. Dioxus Native key delivery for `ctrl+1..6`, `ctrl+,`, `` ` ``, on Linux,
   macOS, Windows.
6. Do subscription and source events pass `Redactor` before storage?
7. How does config load treat a user file that names the removed cloud
   states?
8. opencode: is there any local usage record?

## 14. Open questions for the user

1. **Learnings home.** This plan puts the full list in Ledger (as a list
   mode) and the per-topic list in the Diary inspector. Is that right, or
   should learnings be only in the Diary?
2. **"Memory".** Still cut: Neil does not own or inject memory. Is a
   read-only shortcut enough ("open this repo's CLAUDE.md in the editor"),
   or do you want more?
3. **External PRs scope.** Default: only repos in your config. Should the
   default be all repos your `gh` login can see?
4. **Cloud environment id.** Always masked after entry, no reveal key. To
   change it you type it again. Acceptable?
5. **Several environments, none marked default.** Warning and first entry
   (same rule as profiles). Or should that case stay an error?
6. **Budget warning.** Do you want `[ledger] daily_warn_usd` with a
   notification, or is the view enough?
7. **`tab` for view cycling.** It is free in Normal mode, but not in the
   terminal. Keep it next to `ctrl+1..6`, or use only the digits?
