# Hub plan 3 (final): Neil as the central hub for agent work

Status: final, implementation-ready. Replaces `hub-plan-2.md` and
`hub-plan-1.md`. Implementer sessions execute §7 directly: one session per
stream, one brief per session.

Read order for an implementer: §1 (decisions), §6 (rules for all streams),
your brief in §7, then the sections your brief names.

## 1. Final decisions

User answers (provisional, the user may override):

| # | Decision |
|---|---|
| D1 | Cloud hook, setup script, `refs/neil`, states `cloud_busy/idle/done` are removed. Hook-free activity replaces them: `in_cloud → cloud_active → cloud_pr`. |
| D2 | Ledger: tokens always shown. USD is a labelled estimate with a toggle. |
| D3 | Several profiles and no `default_profile`: warning, first by name. Same rule for several environments and no default: warning, first entry. |
| D4 | Diary depth 2 (area → topic). |
| D5 | Summariser: opt-in per profile, cheap model, budget cap, off by default. |
| D6 | PRs view: Neil PRs + review requested + authored. External rows limited to configured repos by default; a toggle shows everything `gh` can see. |
| D7 | Setup checklist and integrations hub are reached from Settings. |
| D8 | Learnings: full list in Ledger (list mode), per-topic list in Diary. Same rows, two views. |
| D9 | Memory: a shortcut opens the repo `CLAUDE.md`; a read-only list shows Claude's local memory files for the repo. No editing in v1. |
| D10 | The cloud environment id (`env_…`) is an identifier, not a secret. Shown in full in the local GUI and CLI. No masking. It still never reaches the web surface (the web has no config route). |
| D11 | Budget: `[ledger] daily_warn_usd`, unset by default. When set, one notification per day when the day's total passes it. |
| D12 | `tab` / `shift+tab` cycle views outside terminal focus, next to `ctrl+1..6`. |

Decisions of this pass:

| # | Decision | Why |
|---|---|---|
| D13 | The existing screen stays where it is and becomes the Sessions view by one dispatch (plan 2, decision 8). | Unchanged. |
| D14 | **All schema changes land in stream S3, all migrations in stream S1**, both in wave 1. | `migrate.rs` applies an array by position; `schema.rs`, `docs.rs`, `capabilities.rs` are single files. Later streams only read. |
| D15 | View-local actions are **not** added to the shared `Action` enum by view streams. The shell (S4) adds `Action::Prs(prs::Act)`, `Action::Feed(..)`, `Action::Ledger(..)`, `Action::Diary(..)`, `Action::Settings(..)`; each `Act` enum and its `SPECS` table live in the view's own directory. | View streams in wave 3 then touch no shared `neil-ui` file. |
| D16 | App-side data for a view lives in `apps/neil-desktop/src/hub/<view>.rs` (loader + background task). S4 creates the five stubs and the single call site. | Same reason, for `wire.rs` / `main.rs`. |
| D17 | Typed field metadata (`FieldDoc.kind`) moves from the config stream to the Settings stream (S5). | Only the Settings form needs it. S3 hard-codes the small reference table the writer needs. |
| D18 | `LineEdit` supports multi-line text. `$EDITOR` integration is cut. `ctrl+e` opens the config file with the OS opener that Neil already uses for URLs and files. | Neil is a GUI app; a terminal editor has no terminal to run in. |
| D19 | Setup checklist and integrations hub are **not** re-hosted inside the Settings panes. The Settings sections "Get started" and "Integrations" show a summary and `enter` opens the existing overlay. | Both are 1,300-2,900-line modal overlays with their own key handling. A visual merge is high risk, low value. |
| D20 | Subscription cost: keep `total_cost_usd` (already parsed, dropped at `subscribe.rs:70`). Tokens are stored only if the envelope has a `usage` object; else 0 and the row shows USD only. | The connector parses no `usage` today and no fixture has it. |

Cut from plan 2 (not in any stream):

- Web read-only Ledger / Diary pages (plan 2 C4). The web surface is not touched at all.
- Subscriptions hot reconcile. `subscription` stays restart-only; Settings shows the restart banner.
- Keys rebinding UI. Settings → Keys is a read-only table from the registry; `ctrl+e` opens the file.
- Workflow templates, `t` run now from Settings. Workflows section = list + open file.
- Writer `move`; typed writer ops for `attention`, `queue`, `bind`, `source`, `state`, `wizard`, `flow`, `group`, `write`. These sections stay "structured read-only + open file".
- `neil config diff`, `neil config undo` (the GUI has `shift+d` and `ctrl+z`).
- Ledger CSV export key, "median wait in needs-me", "sessions per week". `neil ledger --json` covers export.
- Diary topic rename / archive keys, "inherited from another session on the same PR". Inheritance is: user → parent session → none.
- "Start a session to add it to CLAUDE.md" as a learning apply target. Apply = append to a profile prompt (a Settings draft) or copy.
- In-app notice for users who installed the hook (cannot be detected). CHANGELOG and docs say what to delete.
- `session_events(kind, id)` index (add only if measured slow).

## 2. Verification results

Items plan 2 left open, checked in this pass against the code:

| Item | Result |
|---|---|
| Do subscription events pass `Redactor` before storage? | **Yes.** `apps/neil-desktop/src/subscribe.rs:302-318` (`record`): `source::redacted(e)` at :305, then `append_event`, then bus publish. Every kind goes through `record`. `last_error` is redacted at :151 with a test. No fix needed. Feed may read these rows as they are. |
| Does a user config that names removed cloud states fail to load? | **No.** `validate.rs:145-174` only compiles expressions. State names and event kinds inside expressions are plain strings; nothing cross-checks them. Built-in states (`defaults.toml`) have no cloud state at all; `in_cloud`, `cloud_pr`, `cloud_busy/idle/done` exist **only** in `examples/neil.toml`. A user copy keeps loading; the removed states just never match. No repair quick fix. |
| Subscription envelope token usage | Only `is_error`, `subtype`, `result`, `total_cost_usd` are parsed (`connector.rs` ~160-205). See D20. |
| Existing key/value table | None. `ui_kv` is new. |
| `tab` in Normal mode | Unbound; falls through to `None => {}` at `gui/app.rs:1198`. Free. |
| `ctrl+,` | Bound to `OpenIntegrations(None)` (`keymap.rs:434,492`). Rebinds to "go to Settings". |
| `GhApiGet` ETag | Supported (`shape.rs:221,473-477`). Activity uses it. |
| `sessions cloud-hook` in the capability registry | Not listed separately. Removal needs no capability change. |
| Cloud environment id display today | Shown nowhere in GUI, web or doctor. No test asserts it is hidden. D10 changes the audit text (S5). |

Still open. Each has a rule so no stream blocks on it:

| Item | Rule |
|---|---|
| Dioxus Native delivers `ctrl+digit`, `ctrl+,`, `` ` `` on Linux, macOS, Windows? | S4 starts with a spike. Fallback `alt+1..6`. `tab`, `shift+tab` and the palette always work. |
| `claude --resume`: same transcript file or a new one? | Parser reads both `<neil id>.jsonl` and `<session_resume.claude_session_id>.jsonl` when they differ. Dedupe by `message.id` across files. |
| Teleported transcript holds the cloud turns' usage? | Coverage `partial`, shown as `≥`. |
| Trailer id form (`session_…` vs stored `cse_…`); `claude/` branch prefix fixed? | No match → no event; search-based discovery continues as today. |
| opencode local usage record | Coverage `none` → `unknown`. Not examined. |
| Claude's local memory directory for a repo (`<claude dir>/projects/<cwd slug>/memory/*.md`)? | S8 checks on a real machine layout; if absent, the list shows "No memory files" and only the `CLAUDE.md` shortcut works. |

## 3. UX specification

Layout rule for every view: list | detail | inspector. Inspector hides at
≤1100px, list narrows to 200px at ≤760px (existing rules).

Shared states: **Loading** shows the last known rows at once plus "updating"
in the footer. **Error** is one line at the top of the list in the warning
colour with cause and helping key; last good data stays, marked with its
age. **Empty** is one sentence and one key.

### 3.1 Shell

```
 Neil  1 Sessions 3  2 PRs 2  3 Feed 5  4 Ledger  5 Diary  6 Settings !    ●2 need you ●1 review ●4 working   [unread] [archived]
 ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 list (280)            │ detail                                                  │ inspector (300)
 ───────────────────────────────────────────────────────────────────────────────────────────────────────────────────────────
 PRS  j/k move  enter session  o open  s start  v group  / filter  ? help                                 ctrl+1..6 views
```

- Digit = key hint. Badge: Sessions = needs-me count, PRs = PRs that need
  me, Feed = unread, Settings = `!` (config problem, pending restart,
  integration needs attention, setup incomplete) or `●` (unsaved draft).
- Active tab underlined in the accent colour.
- `hints::fit_top_bar`: below 1100px labels shorten (`1 Ses 2 PRs 3 Feed 4
  Led 5 Dia 6 Set`); below 760px digits with badges only. Chips drop before
  tabs shorten.
- The top-bar chips "setup" and "Integrations · N need you"
  (`view.rs:566-622`) are removed; the Settings badge replaces them.
- Footer: view name as the mode badge, then hints from the live keymap.

| Keys | Action | Works in |
|---|---|---|
| `ctrl+1` … `ctrl+6` | go to view | everywhere, also terminal focus and overlays (handled before the mode check, next to zoom at `gui/app.rs:1028-1040`) |
| `tab` / `shift+tab` | next / previous view | Normal mode, no overlay, no field in edit |
| `` ` `` | back to the previous view | Normal mode |
| `ctrl+,` | Settings | everywhere |
| `g` | next needs-me; jumps to Sessions first | every view |
| `ctrl+p` → "Go to …" | views and Settings sections | everywhere |

- Each view keeps selection, scroll, filter and list mode for the life of
  the process. Nothing reloads on switch.
- The selected session is global. `enter` on a row that belongs to a
  session selects it and goes to Sessions; `` ` `` returns.
- `ctrl+1..6` from terminal focus leaves the terminal. Returning to
  Sessions does not re-enter it (`t` does).
- `esc` peels layers inside a view. At the bottom it does nothing.
- Overlays open over any view and close back to it.

Key scopes: `global` or `view:<name>`. Existing session keys become
`view:sessions`. Duplicate detection is per (chord, scope); a view chord
may not shadow a global one. `[[bind]]` gets optional `view = "prs"`.

Global keys in every view: `j/k`/arrows move; `h/l` fold or pane switch;
`enter` open; `o` open in browser; `/` filter; `v` cycle list mode; `r`
refresh; `[` `]` scroll inspector; `?` help (view keys first); `esc` peel.

### 3.2 Sessions (view 1)

Unchanged, plus (all in S8):

- Inspector: `tokens 1.2M in / 48k out · ~$3.10 est.` or `cost unknown (cloud)`.
- Inspector: `topic  payments / retries` when set.
- Cloud rows: `last push 12m ago` when activity is known.
- `shift+t` assign topic, `shift+l` add learning, `shift+m` memory overlay (§3.6).

Inbox (`shift+i`, sessions that wait for me) and Notices (`shift+n`, sent
desktop notifications) stay overlays. Feed is the view for subscription
events. The three names appear in `docs/UX.md` with this one-line contrast.

### 3.3 PRs (view 2)

```
 PRs · needs me (3)        │ acme/api #482  Retry webhook delivery                   │ PROBLEMS
 ▸ NEEDS ME                │ ● checks failed   2 of 14                               │  ci: test-integration
   ● api #482 checks fail  │ stage  draft ─ ready ─ [review] ─ approved ─ merged     │  review: changes requested
   ◐ api #479 review me    │ author me · branch claude/retry-webhook · +212 −40      │ LINKED
 ▸ WAITING                 │ checks                                                  │  session  Retry webhooks
   ○ api #480 in review    │  ✗ test-integration   3m                                │  cost     ~$3.10 est.
 ▸ MINE, NOT FROM NEIL     │  ✓ lint, build, unit (12)                               │  age      2d 4h
 ▸ REVIEW REQUESTED        │                                                         │
```

- List modes (`v`): by attention (default) → by repo → by stage → flat by
  last update. Groups fold with `h/l`.
- Neil PRs: the board's `PrView` (`neil-board/src/board.rs:7`) of every
  session, also archived sessions while the PR is open. Detail: full
  `PrInfo` (`neil-ui/src/model.rs:478`) for the selected row.
- External rows: two read-only shapes, `gh search prs --author=@me
  --state=open --json …` and `--review-requested=@me`. `@me` is a literal
  in the shape. Polled every 5 minutes and on `r`. Stored in `ext_prs`.
  Rows that are already a Neil PR are not listed twice. Titles pass
  `Redactor` before storage.
- `shift+f` toggles "configured repos only" (default on) ↔ "everything gh
  can see". The choice is kept in `ui_kv` (`prs.external_all`).
- External detail shows only what the search returns (title, author,
  state, draft, updated). No per-PR fetch for external rows.

Keys (`view:prs`): `enter` Neil PR → select session, go to Sessions;
external → same as `o`. `o` open in browser. `s` start a session: spawn
wizard with repo and `PR #n: title` prefilled (reference only, never
comment text). `shift+f` scope toggle.

Read-only plus "start". Comment / ready / auto-merge stay in Sessions.

Empty: "No open pull requests. Sessions that open a PR appear here."
`gh` missing or logged out: "GitHub CLI is not signed in. `ctrl+,` →
Integrations." Rate-limited: external groups show "paused until 14:05".

### 3.4 Feed (view 3)

```
 Feed · unread (5)             │ gh.review  acme/api #482                        │ SUBSCRIPTION api-prs
 TODAY                         │ @sam requested changes · 2h ago                 │  kind    github
 ● 14:02 api-prs  review #482  │                                                 │  state   running
 ● 13:40 api-prs  ci failed    │ "can we cap the backoff at 5 minutes?"          │  last    14:02 ok
 YESTERDAY                     │ source  github.com/acme/api/pull/482#…          │  runs    12 / 48 today
   17:30 api-prs  merged #470  │                                                 │  spend   $0.42 today
```

- Source: `session_events` of the subscription host session
  (`Db::sub_host`, `neil-storage/src/subs.rs:99`), kinds `gh.*`,
  `claude.message`, `sub.failed`, `sub.recovered`, `sub.budget_exhausted`.
  Already redacted at write (§2). No new event store.
- List modes (`v`): by time → by subscription → unread only.
- Unread: watermark `feed.read_upto` (event id) in `ui_kv`. Opening the
  view marks nothing. `space` marks the row and all older rows read;
  `shift+space` marks all.
- Detail is untrusted text, rendered plain. Only the event's own source
  URL opens (`o`).

Keys (`view:feed`): `enter`/`o` open source; `s` start a session (repo and
PR reference only); `m` pause / resume the row's subscription (existing
action); `space`, `shift+space`; `a` → Settings → Subscriptions.

Empty, no subscriptions: "No subscriptions. `a` adds one." With
subscriptions: "No events yet. Last check 14:02." Subscription in error:
its group shows the redacted `last_error`.

### 3.5 Ledger (view 4)

```
 Ledger · this week  ‹ , . ›   │ SESSION               MODEL        IN    OUT  CACHE   ~USD    RESULT   │ BY MODEL
 ▸ Mon 30 Nov   3.1M   ~$9.20  │ Retry webhooks        opus-5.5   1.2M   48k   8.1M   3.10    merged   │  opus    71%
 ▾ Wed  2 Dec   5.8M  ~$14.70  │  └ sub-agents (4)     haiku-5.5  0.3M   12k   0.2M   0.08             │  sonnet  22%
     Retry webhooks            │ Cloud: docs refresh   –          unknown             –       PR open  │ EFFICIENCY
     Cloud: docs refresh       │ sub: api-prs (12 runs)             –                  0.42 ✓           │  $/merged PR  ~4.10
 ▸ Thu  3 Dec   1.0M   ~$2.60  │ TOTAL  7.4M in · 0.2M out · 31M cache   ~$19.4 est. + $0.42 actual     │  no-PR share  18%
```

- List modes (`v`): days of the period → sessions by cost → by model → by
  profile → by repo → **Learnings** (§3.6).
- `,` / `.` previous / next period. `shift+,` / `shift+.` cycle the size:
  day, week, month, all.
- `$` toggles USD columns for the process (`[ledger] show_usd` is the
  start value). USD cells carry `~`; header: "API-equivalent estimate,
  prices as of <date>". Values Claude reported (`✓`) are summed
  separately. Never one mixed total.
- Cloud and opencode sessions show `unknown`, sorted last, counted in
  "3 sessions without cost data". `partial` shows `≥ 1.2M`.
- `enter` goes to the session.
- Inspector: share by model; cost per merged PR; share of sessions that
  ended without a PR; "transcript lines skipped: 0".

Empty: "No usage recorded yet. Usage is read from local Claude transcripts
after a session's first turn." Unreadable transcript dir: the line names
the profile and the directory.

CLI: `neil ledger [--period day|week|month|all] [--by day|model|session|repo|profile] [--json]`.

Budget (D11): when `daily_warn_usd` is set and today's estimate + actual
passes it, send one notification of kind `budget_warn` per local day
(guard: `ui_kv` key `ledger.warned_day`).

### 3.6 Diary (view 5), learnings, memory

```
 Diary · timeline              │ Wed 2 Dec                                                 │ TOPIC payments / retries
 ▾ WEEK 49                     │ Retry webhooks                      payments / retries    │  sessions  6 · since 12 Nov
   Thu 3 Dec  (2)              │  api · 2h 10m · merged #482 · ~$3.10                      │  merged    3 PRs
 ▸ Wed 2 Dec  (3)              │  "Backoff was unbounded; capped at 5 min, added jitter."  │  cost      ~$11.40
   Tue 1 Dec  (1)              │  note: follow up on dead-letter queue                     │ LEARNINGS (2)
 ▸ WEEK 48                     │ Fix flaky test                      (no topic)            │  ✓ integration tests need REDIS_URL
                               │  web · 35m · no PR · ~$1.20                               │  ? prefer rebase over merge
```

- An entry is a session. Detail lists the sessions of the selected day,
  week or topic: title, repo, duration, outcome, cost, summary if any,
  note (`user_overlay.note`).
- List modes (`v`): timeline (weeks → days) → topics (area → topic, then
  "No topic" by repo).
- `/` searches all sessions, also archived: title, repo, PR title, note,
  summary, topic.
- `l` / `enter` moves focus into the detail; `enter` there goes to the
  session.

Keys (`view:diary`): `shift+t` assign topic (type-ahead; typing `area /
topic` creates what is missing); `e` edit note (existing action);
`shift+l` add learning; `shift+m` memory; `y` / `n` accept / reject a
proposed (`?`) topic or summary.

Learnings: `kind` ∈ `learning | rule | todo`; `status` ∈ `proposed |
accepted | rejected`; `origin` ∈ `user | summariser`. Capture with
`shift+l` (one line; optional prefix `rule: …`); redacted before storage.
Shown in Ledger list mode "Learnings" (all, newest first, `/` filter) and
in the Diary inspector for the selected topic. Keys on a learning: `y`
accept, `n` reject, `e` edit, `ctrl+y` copy, `shift+a` apply = open
Settings with a draft that appends the text to `profiles.<p>.prompt`.

Memory overlay (`shift+m`, Sessions and Diary, for the selected session's
repo): row 1 `CLAUDE.md` of the repo path (`enter` opens it with the OS
opener; "no CLAUDE.md" when absent). Below: read-only list of files in
Claude's local memory directory for that repo and profile; `enter` shows
the file as plain text in the overlay, passed through `Redactor`. Nothing
is written, nothing is injected into a prompt.

Empty: "No sessions yet." Topics mode without topics: "No topics. Select
a session and press `shift+t`."

Summariser (optional, D5): see S8.

### 3.7 Settings (view 6)

```
 Settings                      │ Environments                                    2 changes │ default_environment
 GET STARTED     7/9  !        │   ID          CLOUD ENVIRONMENT    USED BY                │  Environment for sessions
 ─ YOU                         │ ▸ default ★   (Claude's default)   3 repos                │  that name none.
   Profiles        2           │ + staging     env_01Hx…full id     –           new        │  default  first entry
 ▸ Environments    2  ●        │ ── staging ──────────────────────────────────────         │  set in   user config
   Repositories    5           │   id               staging                                │  applies  now
 ─ AUTOMATION                  │   cloud env id     env_01Hx…full id                       │ VALIDATION
   Subscriptions   1           │   prompt           (empty)                                │  ✓ draft is valid
   Workflows       3           │   default          [ ] make default                       │ WHERE USED
   Notifications               │                                                           │  nothing yet
 ─ INTEGRATIONS    1 !         │
 ─ APP  Keys · Ledger · Web · Backup · Updates · Advanced
 SETTINGS  j/k move  enter edit  a add  d delete  shift+d diff  ctrl+s save (2)  esc discard  c ask Claude
```

Keys (`view:settings`): `j/k` move; `l`/`enter` section → form, on a
field: edit; `h`/`esc` back, in an edit: cancel; `space` toggle bool /
cycle enum / tick list item; `a` add, `d` delete (asks, shows where used,
offers "reassign to … and delete"); `shift+r` rename id (references
rewritten in the same save); `*` make default; `x` reset field (removes
the key); `t` test where one exists (notification); `shift+d` diff;
`ctrl+s` save; `ctrl+z` undo last save (existing `Undo`); `c` "Configure
with Claude" (existing local session); `ctrl+e` open the user config file
with the OS opener.

Draft model:

- Entering Settings loads the user file's text and the layered result.
- Every edit changes an in-memory `Edits` draft. After each edit the draft
  is rendered and validated (`render`; `render_repair` in safe mode). The
  inspector shows the result; an invalid field shows its message on the row.
- Header and footer show the change count. Changed rows are marked; new
  rows `+`; deleted rows struck through.
- `esc` at section level with a draft asks once: save, discard, keep
  editing. Leaving the view keeps the draft (`●` on the tab). Quitting
  with a draft asks.
- After a save: hot keys apply through the existing hot reload.
  Restart-only sections (`hot.rs:25-41`: `global.data_dir`, `source`,
  `subscription`, `surface`, `web`, `bind`, `wizard`, `write`, `bridges`,
  `integrations`, `backup`, `update`) raise "Restart to apply: … " and `!`.
- Each field shows the effective value and its origin (`Origins`). A value
  from a stronger layer is read-only and says where it is set. Keys that
  `./neil.toml` tried to set and that were ignored are listed in Advanced.
  The project file is never written.

Sections, v1:

| Section | Editor |
|---|---|
| Get started | Summary `7/9` and the open steps. `enter` opens the existing setup overlay (D19). Opens by itself on first run and in safe mode. |
| Profiles | list + form: name, `claude_config_dir`, `home`, agent, allowed environments (tick list), allowed repos (tick list), default environment (picker), notify kinds, prompt, `summarise`. `*` sets `global.default_profile`. |
| Environments | list + form: id, cloud environment id (plain, D10), prompt, default. See below. |
| Repositories | list + form: slug, path, environment (picker, "inherit" first), match, prompt, policy, review flow. |
| Subscriptions | list + form by kind. Row state from the `subscriptions` table. `m` pause. Save → restart banner. |
| Workflows | read-only list of files in `~/.config/neil/workflows` (name, schedule, last run, trust). `enter` run log (existing `wf_log`), `ctrl+e` open file. |
| Notifications | form: enabled, only when unfocused, urgency, sound, dedupe, rate limit, quiet hours, kinds table, rules. `t` sends the test notification. |
| Integrations | Summary of the 12 cards and their state. `enter` opens the existing hub overlay (D19). |
| Keys | read-only table from the action registry: action, chords, scope; `/` filter. |
| Ledger | `show_usd`, `daily_warn_usd`, price overrides. |
| Web, Backup, Updates | generic form from `FieldDoc`. |
| Advanced | `global`, `light`, `thresholds`, `overlay`, `prompts`: generic forms. All other sections: structured read-only view with validation results, plus `c` and `ctrl+e`. "Ignored project keys" list. |

Environments:

- No entry: one grey row `default (built in) · Claude's default cloud
  environment · replaced when you add an environment`. Not editable.
- `a` adds. On the first entry "make default" is ticked. The inspector
  states the consequence before saving ("5 repos and all profiles will
  use `staging`").
- `d` on an entry in use lists the users and offers reassign + delete.
- Empty cloud id = Claude's own default environment; the form says so.
  The inspector explains where to find the id on claude.ai.

States: **First run**: opens on Get started; nothing is written until the
first `ctrl+s`; the file is created 0600. **Safe mode** (config does not
load): the app opens Settings; problems first with their quick fixes
(`1-9`), then `b` restore `.bak`, then `ctrl+e`; forms save through
`render_repair` (allowed when no new problem is added); Sessions tab says
why sessions cannot start. **Read-only** (file not writable, or
`--config`): forms read-only, header says why. **File changed on disk**:
banner + `r` reload without a draft; with a draft `write_user` fails with
`Changed` and the UI offers "reload and re-apply" or "discard". **Hot
reload rejected**: last good config stays active; banner links to the
problem list.

## 4. Data model

### 4.1 Migrations (S1 only, one commit, appended to `MIGRATIONS` in order)

```
-- 0008_usage.sql
usage_day(owner_kind TEXT NOT NULL,    -- session | subscription | summariser
          owner_id   TEXT NOT NULL,
          day        TEXT NOT NULL,    -- local date of the message
          model      TEXT NOT NULL,    -- '' when unknown
          sidechain  INTEGER NOT NULL,
          input, output, cache_read, cache_write_5m, cache_write_1h, messages INTEGER NOT NULL,
          usd_actual REAL,
          PRIMARY KEY(owner_kind, owner_id, day, model, sidechain))
usage_file(path TEXT PRIMARY KEY, session_id TEXT NOT NULL, size, mtime, skipped INTEGER NOT NULL,
           cli_version TEXT, coverage TEXT NOT NULL, parsed_at)      -- coverage: full | partial

-- 0009_diary.sql
topics(id INTEGER PRIMARY KEY, parent_id NULL, title NOT NULL, created_at, archived_at NULL)
session_topic(session_id PRIMARY KEY, topic_id NOT NULL, origin NOT NULL)   -- user | inherited | proposed
session_summary(session_id PRIMARY KEY, text, origin, model, created_at)    -- user | proposed | accepted
learnings(id INTEGER PRIMARY KEY, session_id NULL, topic_id NULL, kind, text, status, origin, created_at, decided_at NULL)

-- 0010_hub.sql
ext_prs(repo, number, role,            -- role: author | review
        title, url, author, state, draft, updated_at, fetched_at, PRIMARY KEY(repo, number, role))
ui_kv(key TEXT PRIMARY KEY, value TEXT NOT NULL)
```

No `NULL` in any key. A later stream that needs a column must not add a
migration; it reports back and the change is scheduled after the wave.

### 4.2 Ledger sources and parser

| Source | Data |
|---|---|
| Local transcript `<CLAUDE_CONFIG_DIR or ~/.claude>/projects/<cwd, non-alnum → ->/<session id>.jsonl` | per `assistant` line: `message.id`, `message.model`, `message.usage.{input_tokens, output_tokens, cache_read_input_tokens, cache_creation_input_tokens, cache_creation.{ephemeral_5m,ephemeral_1h}_input_tokens}`, `timestamp`, `isSidechain`, `version` |
| Sub-agents `<same dir>/<session id>/subagents/agent-*.jsonl` | same format, `isSidechain: true`, own model |
| Subscription run | `total_cost_usd`; tokens if `usage` is present (D20) |
| Cloud, opencode | nothing → coverage `none` |

Neil passes `--session-id <neil id>` (`orchestrator.rs:754`); the profile's
config dir comes from `profile.launch_env()`.

Parser rules:

- Read only the fields above. Never read or store `message.content`.
- One usage per `message.id` (lines repeat it); take the last.
- Read the main file, every file in `subagents/`, and the resume-id file
  if it differs. Dedupe by `message.id` across them.
- Whole-file re-read when `(size, mtime)` in `usage_file` changed; replace
  that session's rows in one transaction. Idempotent.
- A line that does not parse is skipped and counted. Unknown fields are
  ignored. Missing `usage` → message counted with zero tokens.
- When `cache_creation.*` is absent, all of `cache_creation_input_tokens`
  counts as `cache_write_5m`.
- Fixtures: real transcript shapes with content stripped, one per known
  CLI version.

USD estimate: `Σ tokens × price(model)`, computed at read time. Built-in
table per model-id prefix with an `as_of` date; longest prefix wins. User
override `[ledger.prices."<prefix>"] input, output, cache_read,
cache_write_5m, cache_write_1h` (USD per million tokens). Unknown model →
tokens shown, USD `unknown`. Not modelled, stated in the docs: fast mode,
service tiers, server tool fees, batch discounts; notional on a flat-rate
plan. The implementer takes the current prices from the public Anthropic
pricing page and writes the date into `as_of`.

### 4.3 Config additions (S3 only)

```toml
[ledger]                       # user layer only (not in CWD_ALLOWED), hot
show_usd = true
# daily_warn_usd = 20.0        # unset = off
[ledger.prices."claude-opus-5"]
input = …  output = …  cache_read = …  cache_write_5m = …  cache_write_1h = …

[diary]                        # user layer only, hot
summary_model = "haiku"
summary_budget_usd = 0.02
summary_max_per_day = 50

[profiles.work]
summarise = false

[[bind]]
key = "s"  action = "prs.start"  view = "prs"     # view is optional
```

Plus: notify kind `budget_warn` (`schema.rs:532` `NOTIFY_KINDS`, 8 → 9, and
`neil-bridge/src/notify.rs` `Kind`).

### 4.4 Resolver fix (S3)

The trap: the implicit `default` environment exists only while
`environments` is empty (`profile.rs:72-90`), but
`global.default_environment` and `repos[].environment` default to the
literal `"default"` (`schema.rs:26-28,58-59,179-180`) and are validated
against the list (`validate.rs:57-72`).

Rule: **a default never names something a user edit can remove.**

- Both fields become `Option<String>`, unset by default. A file that says
  `"default"` explicitly keeps its meaning.
- Resolution: `repos[].environment` → profile default → global default →
  entry with id `default` → the only entry → the first entry plus warning
  "several environments, none is the default" → the implicit one when the
  list is empty. The profile allowlist filters candidates in every step.
- An explicit reference to an unknown id stays a hard error.
- `global.default_profile` unset with several profiles: warning, first by
  name. The runtime error at `profile.rs:53-57` becomes that warning. An
  unknown name stays an error.
- `cloud_env_id`: shape check only (id character set). No network check.

### 4.5 Writer (S3)

Today (`onboard/write.rs`): `Edits { sets, add_repos, remove_repos,
repo_paths, remove }`, `render`, `render_repair`, `write(path, text) ->
Undo`, secret-name refusal in `apply` (:383-387).

Add:

- Typed ops keyed by id for `environments`, `repos`, `subscription`
  (arrays of tables) and `profiles` (map): `add`, `update`, `remove`,
  `rename`.
- A fixed reference table (`RefKind::{Environment, Profile, Repo}`):
  `global.default_environment`, `repos[].environment`,
  `profiles.*.default_environment`, `profiles.*.environments[]`,
  `global.default_profile`, `profiles.*.repos[]`. `rename` rewrites every
  reference in the same render. `remove` is refused while references exist
  and returns the list; the caller may pass `reassign_to`.
- `write_user(env, edits, base_hash) -> Result<Undo, WriteError>`:
  resolves `user_config_path()` (`load.rs:416`) itself, refuses any other
  target, fails with `WriteError::Changed` if the file's hash differs from
  `base_hash`. The free-path `write()` stays for `neil init` and tests.
- The secret-name refusal also covers keys created by the typed ops.

CLI on the same ops: `neil config set <key> <value>`, `unset <key>`,
`add <section> [--id x] [k=v …]`, `rm <section> <id> [--reassign-to y]`,
`rename <section> <old> <new>`. Each validates, prints the diff, writes
through `write_user`.

### 4.6 Cloud activity (S7)

Two new read-only `ApiPath` variants on `GhApiGet` (ETag supported):

1. `repos/<r>/git/matching-refs/heads/claude/` → `claude/*` heads with
   SHAs. One call per repo per poll, only for repos with a session whose
   state is `in_cloud` or `cloud_active`.
2. For a new or moved head: `repos/<r>/commits?sha=<branch>&per_page=10`.
   Parse every `Claude-Session:` trailer; check with `valid_session_id`
   (`claude_ai.rs:17`); match against stored cloud session ids. Each
   commit is matched alone (several sessions may share a branch).

On a match emit `session.cloud_activity { branch, sha, at }` through the
redacting path (`source::redacted`). `examples/neil.toml` gets a
`cloud_active` state (entered on that event; left by `thresholds` idle
time or `session.cloud_pr`). With the branch known, PR discovery tries
`GhPrList --head <branch>` first and confirms by trailer or session id in
the PR body; else the existing `GhPrSearch` continues. No trailer match →
nothing emitted. Activity cannot say "waiting for you"; `shift+o` and
teleport remain for that.

## 5. Removal list (S3, first commit)

| What | Where | Action |
|---|---|---|
| Hook module | `crates/neil-core/src/cloud_hook.rs` (whole file), `crates/neil-core/src/lib.rs:5` | delete |
| Shape | `crates/neil-runner/src/shape.rs`: `GitLsRemoteStatus` (:231-233), name `git_ls_remote_status` (:302), exec arm (:484-488+) | delete |
| Shape tests | `crates/neil-runner/tests/shape.rs` :70, :92, :243-245 | delete |
| CLI | `apps/neil-desktop/src/cli.rs:171-181` `SessionsCmd::CloudHook {dir, write, setup_script}`; `sessions.rs` `fn cloud_hook` (:39-80), early return (:86-92), arm (:126-130) | delete |
| Poller | `apps/neil-desktop/src/source.rs`: field `cloud_status` (:49-50), `fn cloud_statuses` (:159-217), call (:314), test `cloud_status_marker_becomes_an_event_once_per_change` (:752-785); the `session.cloud_status` event kind | delete. **Keep** `fn cloud_pr` (:220) and `session.cloud_pr` (:354). |
| Example states | `examples/neil.toml`: comment + `cloud_busy`, `cloud_idle`, `cloud_done` (:123-139); in `[[attention]] cloud_result` (:165-169) drop the `cloud_idle` / `cloud_done` terms, keep `cloud_pr` | edit |
| Test count | `crates/neil-core/tests/config_load.rs:25` `state.len()` 13 → 10 | edit |
| Docs | `docs/CLOUD_FOLLOW.md`: hook sections (~:92, :96-130, :114-121, :161-164 step 5) | delete; keep `in_cloud` / `cloud_pr` text |
| CHANGELOG | `CHANGELOG.md:9` (Unreleased feature bullet for the hook) | replace by a breaking-change line (below) |

Not affected: `README.md`, `site/`, `scripts/`, `docs/CAPABILITIES.md`,
`capabilities.rs`.

Config compatibility (verified, §2): no loader change. A user config
copied from the old example still loads; its `cloud_busy/idle/done` states
never match and its `cloud_result` rule still fires on `cloud_pr`. Add one
test that proves it: a config with the three old states and the old
`cloud_result` expression validates with no error.

CHANGELOG text: "Removed: `neil sessions cloud-hook` (also `--write`,
`--setup-script`), the `refs/neil/*` status poller and the example states
`cloud_busy`, `cloud_idle`, `cloud_done`. The cloud git proxy rejects the
refs the hook pushed. If you installed it: delete the hook file and the
settings entry that `--write` added in your repositories (name the exact
paths from `cloud_hook.rs` before deleting it) and remove the setup script from your cloud
environment. Old state entries in your config are harmless and can be
deleted."

Done check: `grep -rn "cloud_hook\|cloud-hook\|refs/neil\|GitLsRemoteStatus\|cloud_status\|cloud_busy\|cloud_idle\|cloud_done\|setup.script" --include='*' crates apps docs examples README.md site scripts`
finds only `CHANGELOG.md`, `docs/design/hub-plan-*.md` and the new
compat test.

## 6. Rules for every stream

**Gates.** All must pass before each push:

```
rustc --version                                  # must be 1.100.1 (rust-toolchain.toml says "stable"; use `cargo +1.100.1` if the default differs)
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p neil-desktop --features full
```

**Capabilities.** If you add a config section, a CLI command or a
capability: update `crates/neil-core/src/capabilities.rs`, then run
`cargo test -p neil-core --test capabilities print_table -- --ignored --nocapture`
and paste the output between the `<!-- capabilities:begin/end -->` markers
in `docs/CAPABILITIES.md`. `committed_table_matches_generated` enforces it.

**Docs.** Update the `docs/` page your brief names. Add one line under
"Unreleased" in `CHANGELOG.md` (conventional-commit style commits; the
changelog is the only file every stream appends to: on a rebase conflict
keep both lines).

**Secret audit** (`docs/design/secret-exposure-audit.md`) stays true:

- No secret field in config; the writer refuses secret-named keys.
- Every string that is stored, published on the bus, shown in a
  notification or logged passes `Redactor` first. New storage writes of
  text from GitHub, transcripts, the summariser or the user go through
  `Redactor::redact` / `redact_json`.
- Nothing in this plan touches `apps/neil-desktop/src/web.rs`. No config
  route, no new web field.
- Secrets go through stdin, keychain or env only. No new network call and
  no secret reaches a cloud or web session; new reads use the local `gh`
  through a compiled `Shape`; `claude` runs are local processes.
- Private claude.ai endpoints are not called.
- If your stream changes a statement of the audit, edit the audit in the
  same commit (only S5 is expected to: D10).

**Config layers.** Only `~/.config/neil/neil.toml` (the XDG user path) is
written, only through `write_user`. `./neil.toml` is display-only and is
never written. New sections are user-layer only (not in `CWD_ALLOWED`,
`load.rs:167-178`).

**Keyboard-first.** Every new action has an `ActionSpec` (name, label,
default chord or palette entry, scope, help section). The registry tests
prove it. No flow needs the pointer.

**TDD.** Write the acceptance tests of your brief first, see them fail,
then implement. Renderer-free logic (reducers, models, parsers) is tested
in `crates/*/tests` or unit tests; GUI code stays thin.

**File ownership.** Change only the files your brief lists under "Owns".
If you need a change elsewhere, stop and report it; do not edit.

**Git.** Work on `claude/adoring-franklin-auyz4s`. Small commits. Before
each push: `git fetch origin claude/adoring-franklin-auyz4s && git rebase
FETCH_HEAD`. Never force-push. No pull request.

**No scope growth.** Items in the "Cut" list of §1 are out. Finish with a
short report: commits, tests added, anything you could not verify.

## 7. Workstreams

### 7.1 DAG

```
wave 1 (parallel)   S1 data foundation     S2 UI foundations     S3 removal + config core
wave 2 (alone)      S4 view shell                      ← S2, S3
wave 3 (parallel)   S5 Settings ← S4,S3    S6 Ledger + Feed ← S4,S1,S3    S7 PRs + cloud activity ← S4,S1,S3
wave 4 (alone)      S8 Diary, learnings, memory, Sessions additions, summariser   ← S5, S6, S7
wave 5 (alone)      S9 demo data, screenshots, UX docs                            ← S8
```

| ID | Name | Deps | Model | Size |
|---|---|---|---|---|
| S1 | Data foundation: migrations, storage accessors, transcript parser, prices, subscription cost | – | sonnet | M |
| S2 | UI foundations: action registry with scopes, `LineEdit` | – | sonnet | L |
| S3 | Cloud-hook removal + config core: schema additions, resolver fix, writer ops, `neil config` CLI | – | opus | L |
| S4 | View shell: `View`, tabs, switching keys, per-view seams and stubs | S2, S3 | opus | L |
| S5 | Settings view: typed `FieldDoc`, draft model, forms, safe mode | S4, S3 | opus | XL |
| S6 | Ledger view + Feed view + `neil ledger` + budget warning | S4, S1, S3 | sonnet | L |
| S7 | PRs view + external PR poller + cloud activity | S4, S1, S3 | sonnet | L |
| S8 | Diary view, learnings, memory overlay, Sessions additions, summariser | S5, S6, S7 | sonnet | L |
| S9 | Demo data, screenshots, `docs/UX.md`, README | S8 | sonnet | M |

Sizes: M ≈ one session, L ≈ one long session, XL ≈ may need a second
session (S5 has a marked split point).

Smallest useful cut if scope must shrink: S1-S5 + the Ledger half of S6.
Next: S7. Last: Feed, S8, S9.

File ownership per wave (no file appears twice inside a wave):

| Wave | Stream | Owns |
|---|---|---|
| 1 | S1 | `crates/neil-storage/**`; new `crates/neil-core/src/ledger/**` + its `pub mod` line in `neil-core/src/lib.rs` (S3 removes a different line of that file: see note); `crates/neil-subscribe/src/connector.rs`; `apps/neil-desktop/src/subscribe.rs`; `docs/SUBSCRIPTIONS.md` |
| 1 | S2 | `crates/neil-ui/**` (whole crate) |
| 1 | S3 | `crates/neil-core/src/config/**`, `crates/neil-core/src/onboard/write.rs`, `crates/neil-core/src/cloud_hook.rs`, `crates/neil-core/src/capabilities.rs`, `crates/neil-core/tests/**`, `crates/neil-runner/**`, `crates/neil-bridge/src/notify.rs` (+ its tests), `apps/neil-desktop/src/{cli.rs,main.rs,sessions.rs,source.rs}`, new `apps/neil-desktop/src/config_cmd.rs`, `examples/neil.toml`, `docs/{CONFIG.md,CLOUD_FOLLOW.md,NOTIFICATIONS.md,CAPABILITIES.md}` |
| 2 | S4 | `crates/neil-ui/**`, `apps/neil-desktop/src/{wire.rs,main.rs}`, new `apps/neil-desktop/src/hub/**` |
| 3 | S5 | `crates/neil-ui/src/views/settings/**`, `crates/neil-ui/src/gui/views/settings.rs`, `apps/neil-desktop/src/hub/settings.rs`, `crates/neil-core/src/config/docs.rs`, `crates/neil-core/tests/config_docs.rs`, `docs/CONFIG.md`, `docs/ONBOARDING.md`, `docs/design/secret-exposure-audit.md`, `docs/design/onboarding.md` |
| 3 | S6 | `crates/neil-ui/src/views/{ledger,feed}/**`, `crates/neil-ui/src/gui/views/{ledger,feed}.rs`, `apps/neil-desktop/src/hub/{ledger,feed}.rs`, `apps/neil-desktop/src/{cli.rs,main.rs}`, new `apps/neil-desktop/src/ledger_cmd.rs`, `crates/neil-core/src/capabilities.rs`, `docs/CAPABILITIES.md`, new `docs/LEDGER.md`, `docs/SUBSCRIPTIONS.md` |
| 3 | S7 | `crates/neil-ui/src/views/prs/**`, `crates/neil-ui/src/gui/views/prs.rs`, `apps/neil-desktop/src/hub/prs.rs`, `crates/neil-runner/**`, `crates/neil-github/**`, `apps/neil-desktop/src/source.rs`, `crates/neil-orchestrator/src/cloud_follow.rs`, `examples/neil.toml`, `crates/neil-core/tests/config_load.rs`, `docs/CLOUD_FOLLOW.md` |
| 4 | S8 | `crates/neil-ui/**` except `views/{settings,prs,feed}`; new `crates/neil-core/src/diary/**`; `apps/neil-desktop/src/hub/{diary,ledger}.rs`; new `apps/neil-desktop/src/summarise.rs`; `apps/neil-desktop/src/wire.rs`; new `docs/DIARY.md` |
| 5 | S9 | `apps/neil-desktop/src/demo.rs`, `scripts/ui-shots.sh`, `docs/screenshots/**`, `docs/UX.md`, `README.md`, `site/**` |

Note on `neil-core/src/lib.rs` in wave 1: S1 adds one `pub mod ledger;`
line, S3 deletes the `pub mod cloud_hook;` line. Two different single
lines; this is the one accepted shared touch besides `CHANGELOG.md`.

### 7.2 Briefs

Each brief is self-contained. Prefix every brief with: *"You implement one
workstream of `docs/design/hub-plan-3.md` in the repository `neil` on
branch `claude/adoring-franklin-auyz4s`. Read §1, §6 and the sections the
brief names. §6 (gates, audit, ownership, git) is binding."*

---

#### S1: Data foundation

**Goal.** All new tables, their storage accessors, the transcript usage
parser, the price table, and kept subscription cost. No UI, no CLI.

**Read.** §4.1, §4.2, D20.

**Owns.** See table (wave 1, S1). Migrations owned: `0008_usage.sql`,
`0009_diary.sql`, `0010_hub.sql` (all three; nobody else adds one).

**Do.**

1. Add the three migration files and append them to `MIGRATIONS` in
   `migrate.rs` in one commit.
2. Storage accessors in new files `neil-storage/src/{usage,diary,hub}.rs`:
   replace a session's `usage_day` rows in one transaction; get/put
   `usage_file`; aggregate queries by day / session / model for a date
   range; CRUD for topics (depth 2 enforced: a topic with a parent cannot
   be a parent), `session_topic` (a `user` row is never overwritten by
   `inherited`/`proposed`), `session_summary`, `learnings`; upsert/list/
   prune `ext_prs`; `ui_kv` get/set.
3. `neil-core/src/ledger/`: `parse` (rules of §4.2; pure function over a
   reader, returns per-(day, model, sidechain) sums + skipped count +
   CLI version), `paths` (transcript and sub-agent paths from config dir,
   cwd, session id, optional resume id), `prices` (built-in table with
   `as_of`, longest-prefix lookup, overrides passed in as a plain map;
   this stream does not read the config schema), `estimate`.
4. `connector.rs`: also parse an optional `usage` object from the
   envelope (tolerant). `subscribe.rs:70`: stop dropping the cost; write a
   `usage_day` row with `owner_kind = subscription`, `usd_actual`, and
   tokens when present.

**Acceptance tests (write first).**

- `migrate`: a fresh DB and a DB at version 7 both reach version 10;
  running twice is a no-op.
- `parse`: fixture with 3 lines sharing one `message.id` counts usage
  once; a sub-agent file is summed with `sidechain = 1` and its own model;
  a broken line is skipped and counted; missing `usage` counts a message
  with zero tokens; `message.content` is never present in any output
  struct (compile-level: no such field).
- `parse` + storage: re-ingesting the same file twice gives identical
  rows; main file + resume file with overlapping `message.id`s do not
  double count.
- `prices`: longest prefix wins; override beats built-in; unknown model →
  `None`.
- `diary` storage: creating a child under a child is refused; `user`
  origin survives an `inherited` write.
- `subscribe`: a reply with `total_cost_usd = 0.0012` yields a
  `usage_day` row with `usd_actual = 0.0012`.
- `ext_prs`: upsert is idempotent on `(repo, number, role)`.

**Docs.** `docs/SUBSCRIPTIONS.md` (cost is recorded). CHANGELOG line.

**Model / size.** sonnet, M.

---

#### S2: UI foundations

**Goal.** One action registry that derives the six hand-kept lists, with a
scope field; a renderer-free line editor and its widget. No key changes
for users.

**Read.** §3.1 (key scopes paragraph).

**Owns.** `crates/neil-ui/**`.

**Do.**

1. New `neil-ui/src/registry.rs`: `ActionSpec { action, name, label,
   default_chords, scope: Scope, palette: bool, help_section, why_hidden:
   Option<&'static str> }`, `enum Scope { Global, View(ViewId) }`,
   `enum ViewId { Sessions, Prs, Feed, Ledger, Diary, Settings }`. All
   existing session-only actions get `View(Sessions)`; today nothing
   else exists, so behaviour is unchanged.
2. Derive, **one list per commit**: `default_bindings` (`keymap.rs:445`),
   `Action::parse` (:327), the `NAMES` array (:561), palette `commands()`
   (`palette.rs:73`), `help::sections` (`help.rs:96`),
   `view::help_sections` (`view.rs:981`).
3. Keymap resolution takes a scope: a chord resolves in `View(current)`
   first, then `Global`. With only Sessions existing, results equal
   today's.
4. New `neil-ui/src/lineedit.rs`: `LineEdit { text, cursor, multiline }`.
   Keys: left/right, `ctrl+left/right` by word, home/end, backspace,
   delete, `ctrl+w`, `ctrl+u`, paste (text handed in by the caller from
   `clip.rs` `paste`), `enter` commit, `esc` cancel; multiline:
   `shift+enter` new line, up/down by line, `ctrl+enter` commit. Cursor
   moves by grapheme. One GUI widget in `gui/widgets.rs` that draws text
   and caret. No selection.
5. Do not retrofit the wizard, palette or note fields.

**Acceptance tests (write first).**

- Every `Action` variant has exactly one spec (parameterised variants by
  a representative).
- `parse(name(a)) == a` for every spec.
- Every spec is in the palette or has `why_hidden`; every spec is in help.
- No duplicate chord inside a scope; no view chord shadows a global one.
- Golden test: `default_bindings()`, palette command names and help
  section contents before and after the refactor are equal (snapshot
  taken in the first commit, before any change).
- `LineEdit`: one test per key; multi-byte and combining characters;
  word motion over punctuation; paste of multi-line text into a
  single-line field keeps the first line only.

**Docs.** None user-visible. CHANGELOG: one "refactor" line.

**Model / size.** sonnet, L.

---

#### S3: Cloud-hook removal + config core

**Goal.** Remove the dead cloud hook. Add every config field the hub
needs. Fix the default-environment trap. Give the writer id-keyed
operations and a user-file-only entry. Expose them as `neil config`
subcommands.

**Read.** §5 (removal list), §4.3, §4.4, §4.5, D3, D10, D11, D14.

**Owns.** See table (wave 1, S3). Migrations: none.

**Do, in this commit order.**

1. **Removal** exactly as §5, with the compat test and the done-check grep.
2. **Schema additions** (§4.3): `[ledger]`, `[ledger.prices]`, `[diary]`,
   `profiles.<p>.summarise`, `bind.view`, notify kind `budget_warn`
   (also `neil-bridge` `Kind`, `ALL`, `as_str`, tests, `cli.rs:281` doc
   string, `docs/NOTIFICATIONS.md`). `FIELDS` entries in `docs.rs` for
   every new leaf. Capability entries for sections `ledger` and `diary`.
   Regenerate `docs/CAPABILITIES.md`. Validation: `bind.view` must be one
   of `sessions|prs|feed|ledger|diary|settings`; prices ≥ 0;
   `daily_warn_usd` > 0 when set.
3. **Resolver fix** (§4.4), with the docs correction in `docs/CONFIG.md`
   (implicit-environment rule).
4. **Writer** (§4.5).
5. **CLI** (§4.5) in new `apps/neil-desktop/src/config_cmd.rs`; `cli.rs`
   and `main.rs` get the variants and the dispatch arm only.

**Acceptance tests (write first).**

- Removal: compat test of §5; `config_load` state count is 10.
- Class guard: start from the default config and from
  `examples/neil.toml`; for `environments`, `repos`, `subscription`,
  `profiles` apply "add one entry", "rename one entry", "remove one
  unreferenced entry" through the writer; every result validates.
- Regression for the trap: default config + first `[[environments]]`
  entry with id `staging` validates and sessions resolve to `staging`.
- Resolution order: one test per step of §4.4, including the allowlist
  filter and the "several, none default" warning (a warning, not an error).
- `default_profile`: two profiles, none chosen → first by name + warning.
- Writer: `rename` of an environment rewrites all six reference paths;
  `remove` of a referenced id returns the reference list; with
  `reassign_to` it succeeds; a typed op that would create a key containing
  `token|secret|password|api_key` fails with `WriteError::Secret`.
- `write_user`: refuses a path other than `user_config_path()`; fails
  with `Changed` when the file changed after `base_hash` was taken; file
  mode is 0600; comments and unknown keys survive.
- Layer rule: a `[ledger]` or `[diary]` table in `./neil.toml` is ignored
  and reported (extend `tests/cwd_layer.rs`).
- CLI (integration, temp HOME): `neil config add environments --id
  staging cloud_env_id=env_abc` then `neil config check` passes; `neil
  config rename environments staging prod` rewrites a repo reference;
  `neil config rm environments prod` on a referenced entry exits non-zero
  and lists users.
- `capabilities` tests pass with the regenerated table.

**Docs.** `docs/CONFIG.md`, `docs/CLOUD_FOLLOW.md`,
`docs/NOTIFICATIONS.md`, `docs/CAPABILITIES.md`, CHANGELOG (breaking line
of §5 + feature lines).

**Audit.** The writer still refuses secret-named keys (test above). The
CLI prints `cloud_env_id` in diffs; that is allowed (D10). Do not edit the
audit file; S5 does.

**Model / size.** opus, L. (Resolver semantics and the reference graph
are design-sensitive.)

---

#### S4: View shell

**Goal.** Six views exist and switch by keyboard. Sessions is today's
screen, untouched in behaviour. The five new views are placeholders with
their empty states. Every seam later streams need is in place, so that no
wave-3 stream edits a shared file.

**Read.** §3.1, D13, D15, D16, D12.

**Owns.** `crates/neil-ui/**`, `apps/neil-desktop/src/{wire.rs,main.rs}`,
new `apps/neil-desktop/src/hub/**`.

**Do.**

1. **Spike first (time-box: half a day).** In the running app, log
   whether `ctrl+1..6`, `ctrl+,` and `` ` `` arrive as key events on your
   platform. If `ctrl+digit` does not, use `alt+1..6` as the default
   chords. Write the result into `docs/UX.md` (one paragraph) and the
   final report.
2. `UiState.view`, `prev_view`. `actions::reduce`: view-switch actions
   first; if `view != Sessions` and mode is `Normal`, dispatch to
   `views::<name>::reduce`. `gui/app.rs`: the body is rendered by
   `gui::views::<name>` when `view != Sessions`. Handle the go-to-view
   chords before the mode check (next to zoom, `gui/app.rs:1028-1040`) so
   they work with terminal focus; leaving the terminal on switch.
3. Global actions with specs: `view.go:<name>` ×6, `view.next`,
   `view.prev` (`tab`, `shift+tab`; Normal mode, no overlay, no edit),
   `view.back` (`` ` ``). `ctrl+,` → Settings. `g` jumps to Sessions
   first. Palette "Go to …" entries.
4. For each new view create `neil-ui/src/views/<name>/mod.rs` with:
   `pub enum Act { Noop }`, `pub const SPECS: &[ActionSpec]`,
   `pub struct State`, `pub struct Data`, `pub fn reduce(..)`, list /
   detail / inspector / footer / empty-state functions, and
   `neil-ui/src/gui/views/<name>.rs`. Add `Action::Prs(prs::Act)` etc. to
   the shared enum **once**; the registry aggregates `views::*::SPECS`.
   Wire `bind.view` from config into scope resolution.
5. Shared list widget for views: `j/k`, paging, `/` filter (uses
   `LineEdit`), fold with `h/l`, selection kept per view.
6. Top bar: tabs, badges, width rules (extend `hints::fit_top_bar`).
   Remove the "setup" and "Integrations" chips (`view.rs:566-622`); the
   Settings badge `!` is computed from the same `SetupInfo` /
   integrations state. Footer: view name badge + hints from the live
   keymap. Help: view section first.
7. App seam: `apps/neil-desktop/src/hub/mod.rs` with `HubCtx` (db handle,
   bus, config snapshot, redactor, shape runner) and, per view,
   `hub/<name>.rs` exposing `pub fn spawn(ctx)` (background task, may be
   empty) and `pub fn load(ctx) -> views::<name>::Data`. `wire.rs` calls
   them in exactly one place; a bus message type lets a hub task say
   "data for view X changed". Stubs return empty data.
8. Persist the last view in `ui_kv` (`ui.last_view`) and restore it on
   start (not in safe mode or first run: those open Settings).

**Acceptance tests (write first).**

- Reducer: `view.go:prs` from Sessions sets `view = Prs`, `prev_view =
  Sessions`; `view.back` swaps; `view.next` cycles 6 → 1.
- From `Mode::Terminal`, the go-to chord switches the view and leaves
  terminal mode; `tab` in `Mode::Terminal` still goes to the PTY.
- `tab` with an overlay open, or with a `LineEdit` in edit, does not
  switch.
- Selection and filter of view A survive A → B → A.
- Registry: every `ViewId` has a go-to action, a palette entry and a help
  section (extends the S2 tests); a `[[bind]]` with `view = "prs"`
  resolves only in PRs; a view bind that shadows a global chord is a
  conflict.
- `fit_top_bar`: snapshot tests at 1400, 1000 and 700px.
- A session-scoped key (`a` archive) does nothing in another view.
- All existing `neil-ui` tests pass unchanged (Sessions behaviour).
- Each placeholder view renders its empty-state sentence (§3.3-3.7).

**Docs.** `docs/UX.md`: a "Views" section (switching table of §3.1, the
Inbox / Notices / Feed contrast). CHANGELOG.

**Model / size.** opus, L. Lands alone; wave 3 starts only after it is
pushed.

---

#### S5: Settings view

**Goal.** The user reads and edits the user config in the app, by
keyboard, through a validated draft.

**Read.** §3.7 (all of it), §4.4, §4.5, D10, D17, D18, D19.

**Owns.** See table (wave 3, S5).

**Do.**

1. **Typed metadata** in `config/docs.rs`: add `kind` to `FieldDoc`:
   `Bool | Int{min,max} | Float | Text | MultiText | Path | Duration |
   Time | Enum(&[&str]) | Ref(RefKind) | List(&FieldKind) | Opaque`.
   `Enum` values come from the existing constants (`NOTIFY_KINDS`,
   `NOTIFY_URGENCIES`, `GITHUB_EVENTS`, …), not copies. `RefKind` is the
   enum S3 added to the writer. "Applies now / on restart" is read from
   `hot::classify`, not stored. No `masked` flag (D10).
2. Draft model and generic form (one row per field by `kind`; `LineEdit`
   for text; pickers for `Ref`; tick lists for `List(Ref)`), diff view,
   save / discard / undo, stale-file flow, restart banner, origin display
   and read-only stronger layers.
3. Sections in this order: Environments, Profiles, Repositories (typed
   list + form) → **split point** → Notifications, Ledger, Web / Backup /
   Updates and Advanced generic forms, Subscriptions, Keys (read-only
   table from the registry), Workflows (read-only list), Get started and
   Integrations (summary + `enter` opens the existing overlay through the
   existing `OpenSetup` / `OpenIntegrations` actions; do not edit
   `setup.rs` or `integrations.rs`).
4. First run, safe mode, read-only, changed-on-disk and rejected-reload
   states (§3.7).
5. Palette "Go to Settings → <section>" entries (in your `SPECS`).
6. All writes go through `write_user`. Nothing else writes config from
   this view.

**Acceptance tests (write first).**

- Metadata: every leaf of `neil config schema --json` has a `FieldDoc`
  with a `kind`, or is in a short `OPAQUE` list with a reason
  (extends `tests/config_docs.rs`).
- Draft: an edit changes the draft, not the file; the change count is
  right; `x` removes the key; discard restores; an invalid value shows
  the validator's message and blocks `ctrl+s`.
- Environments: adding the first entry ticks "make default" and the
  rendered file validates (the trap regression, through the view);
  deleting a referenced entry lists users; "reassign and delete" yields a
  valid file; rename rewrites references.
- Profiles: with two profiles and no default, the warning row is shown;
  `*` writes `global.default_profile`.
- Stronger layer: a field set by `$NEIL_CONFIG` renders read-only with
  its origin; `enter` does not open an editor.
- Project layer: the rendered save never contains a path under the
  working directory; a test asserts the only write target is
  `user_config_path()`.
- Stale file: file changed between load and save → `Changed` state;
  "reload and re-apply" produces the merged valid result.
- Safe mode: with a broken config, the reducer starts in Settings; a save
  that adds no new problem is accepted; one that adds a problem is
  refused.
- Restart banner: a change in `web.*` sets the banner and the `!` badge;
  a change in `notify.*` does not.
- Secret refusal: trying to add a map key named `api_token` shows the
  writer's refusal text and leaves the draft unchanged.
- `cloud_env_id` is rendered in full in the form and in the diff.

**Audit.** Edit `docs/design/secret-exposure-audit.md` in the same commit
that first shows the id: (a) in "Scope", move "cloud environment id" out
of the secret list with the note "identifier, not a credential (see
finding 6)"; (b) replace the "Checked and clean" line by: "Cloud
environment id: shown in the local GUI Settings view and by `neil config`
(identifier, user decision). Not on the web surface: the web has no
config route and `/api/session/{id}/info` shows Neil's environment name
only." Add a test that the web board / session-info JSON for a session
with an environment contains no `env_` id.

**Docs.** `docs/CONFIG.md` ("Editing in the app"), `docs/ONBOARDING.md`
(setup is reached from Settings), `docs/design/onboarding.md` §9
correction. CHANGELOG.

**Model / size.** opus, XL. If one session is not enough, stop at the
split point with all gates green and report; a second session takes the
rest with this same brief.

---

#### S6: Ledger view, Feed view, `neil ledger`, budget warning

**Goal.** Usage is ingested in the background and shown; subscription
events are readable with an unread mark.

**Read.** §3.4, §3.5, §4.2, D2, D11, D20. (Learnings list mode is S8.)

**Owns.** See table (wave 3, S6).

**Do.**

1. `hub/ledger.rs`: ingestion task using S1's parser: on session exit,
   on start for sessions whose transcript changed since `usage_file`,
   every 60s for running local sessions. Off the UI thread. Coverage:
   `full` local, `partial` teleported, none for cloud / opencode.
2. Ledger view per §3.5 (list modes except Learnings, periods, `$`
   toggle, totals with estimate and actual kept apart, unknown rows last,
   inspector numbers).
3. `neil ledger` CLI in new `ledger_cmd.rs` (+ variant and dispatch arm);
   capability entry; regenerate `docs/CAPABILITIES.md`.
4. Budget warning: after each ingestion pass, if `daily_warn_usd` is set
   and today's total (estimate + actual) passed it and
   `ui_kv["ledger.warned_day"]` is not today → send `budget_warn`
   through the existing notifier, then set the key.
5. `hub/feed.rs` + Feed view per §3.4 (query host-session events by kind,
   watermark in `ui_kv`, list modes, keys; `m` and `s` call existing
   actions).

**Acceptance tests (write first).**

- Ingestion: a temp claude dir with a fixture transcript + sub-agent file
  → expected `usage_day` rows; a second pass with unchanged files does no
  writes; a grown file replaces rows.
- Ledger model: period navigation (`,` `.` and size cycling) yields the
  right date ranges incl. week and month borders; totals never add
  `usd_actual` into the estimate; a model without price shows tokens and
  USD `unknown`; cloud sessions are listed last and counted in the
  "without cost data" line; `partial` renders `≥`.
- `$` toggle hides every USD column and the USD inspector lines; tokens
  stay.
- CLI: `neil ledger --json --by model --period all` on a seeded temp DB
  equals a golden JSON; `--by session` includes a sub-agents sub-row.
- Budget: unset → never notifies; set and passed → exactly one
  notification per local day across two ingestion passes.
- Feed: with 5 events and watermark at the 2nd, unread count is 3;
  `space` on the 4th sets the watermark to it; `shift+space` → 0; opening
  the view changes nothing; "unread only" mode lists the right rows.
- Feed renders event text as plain text: a payload containing a URL and
  markup produces no link action other than the event's own source URL.
- Registry tests pass with your `SPECS`.

**Audit.** The ledger reads token counts only (parser has no content
field). Feed shows rows that were redacted at write time (§2); add no
unredacted path. Notification text of `budget_warn` contains numbers only.

**Docs.** New `docs/LEDGER.md` (sources, what the estimate omits,
`[ledger]` keys, CLI). `docs/SUBSCRIPTIONS.md` (Feed). CHANGELOG.

**Model / size.** sonnet, L.

---

#### S7: PRs view, external PR poller, cloud activity

**Goal.** One list of every PR that concerns the user; cloud sessions
show push activity without a hook.

**Read.** §3.3, §4.6, D1, D6.

**Owns.** See table (wave 3, S7).

**Do.**

1. Shapes in `neil-runner/src/shape.rs`: `GhSearchPrs { role: Author |
   ReviewRequested }` (literal `@me`, fixed `--json` field list, `--limit
   100`); `ApiPath::MatchingRefs(RepoSlug)` (prefix `heads/claude/` is a
   constant) and `ApiPath::BranchCommits(RepoSlug, BranchName)` with a
   validating `BranchName` newtype. Names in `NAMES`, argv tests in
   `tests/shape.rs`.
2. `hub/prs.rs`: poll both searches every 5 minutes and on `r`; redact
   titles; upsert `ext_prs`; prune rows not seen; back off on rate limit
   and expose "paused until".
3. PRs view per §3.3: merge Neil PRs (board `PrView`, archived sessions
   with open PRs included) with `ext_prs`, dedupe by (repo, number),
   groups and list modes, scope toggle `shift+f` kept in `ui_kv`, keys.
4. Cloud activity per §4.6 in `source.rs` (+ `cloud_follow.rs` for the
   branch-first PR discovery). `examples/neil.toml`: add the
   `cloud_active` state and extend the queue / light entries that list
   `in_cloud` so the new state is treated the same; fix the state count
   in `config_load.rs`.

**Acceptance tests (write first).**

- Shapes: exact argv for both searches and both API paths; a branch name
  with shell or ref metacharacters is rejected by `BranchName`.
- Poller (fake runner): search JSON → `ext_prs` rows; a title containing
  a token-like string is stored masked; a PR that left the result set is
  pruned; a rate-limit error sets "paused until" and keeps old rows.
- Model: a PR present as Neil PR and as authored external appears once,
  under the Neil group; scope toggle off shows a repo that is not in the
  config, on hides it; each list mode orders a fixed fixture as expected.
- `enter` on a Neil PR selects its session and switches to Sessions;
  on an external PR it emits the open-URL action. `s` opens the wizard
  with repo and `PR #n: title` only.
- Activity (fake runner): two sessions on one branch, commits with two
  different trailers → one `session.cloud_activity` per session, each
  once per SHA; a commit without trailer → no event; a trailer that fails
  `valid_session_id` → no event; a 304 → no second call and no event.
- Activity events pass `source::redacted` (assert via the existing
  redaction test pattern).
- Example config loads; a session receiving `session.cloud_activity`
  enters `cloud_active` and leaves it on `session.cloud_pr`.

**Audit.** Only the local `gh` is used, through compiled shapes. No write
shape is added. Stored titles are redacted (stricter than audit finding
10, which stays accepted for `upsert_pr`).

**Docs.** `docs/CLOUD_FOLLOW.md` (activity: what it means, what it cannot
tell, best-effort trailer). `docs/UX.md` is S9's. CHANGELOG.

**Model / size.** sonnet, L.

---

#### S8: Diary, learnings, memory, Sessions additions, summariser

**Goal.** Sessions become a browsable history with topics and learnings.
The Sessions view gains cost, topic and activity lines.

**Read.** §3.2, §3.6, D4, D5, D8, D9.

**Owns.** See table (wave 4, S8).

**Do, in this order (each step ends green; stop after any step if the
session runs out).**

1. Diary view: timeline and topics modes, detail, cross-session search,
   topic assignment (`shift+t`, type-ahead, creates `area / topic`),
   inheritance from the parent session at session creation, note edit.
2. Learnings: capture (`shift+l`), storage through `Redactor`, Diary
   inspector list, Ledger list mode "Learnings" (add the mode inside
   `views/ledger`), accept / reject / edit / copy, apply → switch to
   Settings with a draft appending to `profiles.<p>.prompt` (uses the
   draft API S5 exposes; if it is not reachable from outside
   `views/settings`, report it and fall back to copy).
3. Sessions additions (§3.2): cost line, topic line, "last push" text;
   `shift+t`, `shift+l`, `shift+m` in scope `view:sessions`.
4. Memory overlay (§3.6). Check the real memory directory layout first;
   record what you found in `docs/DIARY.md`.
5. Summariser (optional part; skip and report if steps 1-4 used the
   session): new `apps/neil-desktop/src/summarise.rs`. Runs when a session
   of a profile with `summarise = true` ends. Local `claude -p` through
   the subscription connector's process machinery: `--tools ""`,
   `--no-session-persistence`, `--max-turns 1`, `--max-budget-usd
   <diary.summary_budget_usd>`, `--model <diary.summary_model>`,
   `--setting-sources user`, cwd = Neil's data dir, the profile's
   `CLAUDE_CONFIG_DIR`. Input: session title, first prompt, PR titles,
   existing topic titles; all redacted, length-capped, wrapped as data.
   Output: strict JSON `{ summary (≤200 chars), topic, learnings[≤3] }`;
   anything else is discarded. Everything is stored as `proposed`. Cost →
   `usage_day` (`owner_kind = summariser`). Day cap and budget checked
   before the run; one notice when the cap is reached.

**Acceptance tests (write first).**

- Diary model: sessions on fixed dates group into the right ISO weeks and
  days (local time, year border included); topics mode nests depth 2 and
  lists "No topic" by repo; archived sessions are included.
- Search finds a session by note text, PR title and topic title.
- Topic picker: typing `payments / retries` creates area and topic once;
  a second identical entry reuses them; a child of a child is refused.
- Inheritance: a session with `parent_id` whose parent has a topic gets
  an `inherited` row; a later `user` assignment replaces it; a later
  inherited write does not replace `user`.
- Learnings: `rule: x` is stored with kind `rule` and text `x`; text with
  a token-like string is stored masked; `y`/`n` set status and
  `decided_at`; the same row is visible in Ledger mode and in the Diary
  inspector of its topic.
- Sessions inspector: local session with usage shows the tokens line;
  cloud session shows `cost unknown (cloud)`.
- Memory overlay: lists `CLAUDE.md` when present; lists `*.md` of the
  memory dir; file text shown through `Redactor`; no action in the
  overlay writes a file.
- Summariser: disabled profile → no process spawned; argv contains the
  flags above (fake spawner); non-JSON or over-long output is discarded;
  valid output creates `proposed` rows only; the day cap blocks run N+1;
  the prompt contains no unredacted token from a fixture title.

**Audit.** Summaries, learnings and memory file text are untrusted and
are rendered as plain text; none is placed in a prompt except by the
user's own apply + save. The summariser runs locally with the user's
profile; no secret and no new network target.

**Docs.** New `docs/DIARY.md` (topics, learnings, memory, summariser
config and cost). `docs/PROFILES.md` (`summarise`). CHANGELOG.

**Model / size.** sonnet, L. Use opus for step 5 only if the prompt /
output contract needs design work.

---

#### S9: Demo data, screenshots, user docs

**Goal.** `neil demo` shows every view with believable data; screenshots
and user docs match the app.

**Owns.** See table (wave 5, S9).

**Do.**

1. `demo.rs`: seed `usage_day`, topics, `session_topic`, a few learnings
   and summaries, `ext_prs`, subscription events, and a `ui_kv` watermark.
2. `scripts/ui-shots.sh`: one `ONLY=` target per view (`prs`, `feed`,
   `ledger`, `diary`, `settings`), following the existing guard pattern
   (line 118 and the blocks at 373-471). Regenerate screenshots.
3. `docs/UX.md`: rewrite around the six views (per-view key tables from
   the live registry, states, width rules). `README.md` and `site/`: the
   hub in one short section each.

**Acceptance tests.**

- A demo-mode test builds the demo DB and asserts every view's `load`
  returns non-empty data.
- A docs test (or extend an existing one) asserts every view-scoped
  default chord listed in `docs/UX.md` exists in the registry.
- `scripts/ui-shots.sh` runs with each new `ONLY=` value.

**Audit.** Demo data contains no real ids, emails or tokens.

**Model / size.** sonnet, M.

## 8. Risks

- **Dioxus Native is alpha** (`=0.8.0-alpha.4`): key delivery, long-form
  scrolling, focus. S4 spikes the keys first; `alt+digit` fallback.
- **Transcript format is private.** Tolerant parser, fixtures per
  version, visible skipped-line count, tokens before USD.
- **An estimate read as a bill.** `~`, header label, price date, actual
  values summed apart.
- **Resolver change** alters where sessions go only for configs that are
  invalid today (several environments, no explicit default).
- **S5 size.** Marked split point; generic forms cover most sections.
- **S8 depends on a draft API of S5** for "apply learning". Fallback: copy.
- **Wave-3 isolation depends on S4's seams** (D15, D16). If a wave-3
  stream finds it must edit a shared file, it stops and reports; the fix
  goes into a small follow-up on the shell, not into the view stream.
- **Prompt injection through stored text** (feed, summaries, learnings,
  memory files). Plain-text rendering; prefill limited to references;
  nothing enters a prompt without the user sending it.

## 9. Needs a user decision

None blocks a stream. Defaults taken here, to confirm or override:

1. **Summariser placement.** It is the last, optional step of S8 and is
   skipped if the session runs out. Say so if it should be a guaranteed
   deliverable (then it becomes its own stream after S8).
2. **Setup and integrations in Settings** are reached from Settings but
   keep their overlay UI (D19), instead of being redrawn inside the
   Settings panes.
3. **Cut list** of §1: web Ledger/Diary pages, hot subscription reload,
   key rebinding UI, CSV export, topic rename/archive. Name any that must
   come back.
4. **`ctrl+,`** changes from "integrations hub" to "Settings".
5. **Rust version.** The gates say 1.100.1; the repository pins only
   `stable`. Pinning `rust-toolchain.toml` to `1.100.1` would make the
   gate exact (not done by any stream).
