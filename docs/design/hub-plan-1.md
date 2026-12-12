# Hub plan 1: Neil as the central hub for agent work

Status: plan, pass 1 of 3. No code yet. Planners 2 and 3 refine this file's
content into `hub-plan-2.md` / `hub-plan-3.md`; implementer sessions build from
the last one.

Every claim marked **(verify)** was not checked against a running system and
must be checked by the implementer before relying on it.

## 0. Summary of decisions

1. **Drop the cloud status hook.** The cloud git proxy refuses pushes to
   `refs/neil/*` and writes to the commit-status API. Remove the hook, the
   setup script and the `cloud_busy / cloud_idle / cloud_done` states. Replace
   them with a hook-free, read-only **branch activity** signal
   (`in_cloud → cloud_active → cloud_pr`). See §6.
2. **Views, not overlays.** Add six top-level views in the existing 40px top
   bar (Sessions, PRs, Feed, Ledger, Diary, Settings). All reuse the 3-pane
   skeleton. No new chrome. See §3.
3. **One action registry first.** Six hand-maintained key/command lists become
   one table. Tests then prove that every action is in the palette and in help.
   This is the prerequisite for "keyboard-first stays". See §3.4.
4. **Settings = structured editors on the existing `onboard::write` writer.**
   No new config format, no new writer. Fix the "default reference vanishes"
   class in the resolver, not only in the UI. See §5.
5. **Ledger from local transcripts, USD is an estimate.** Transcripts hold
   token usage per message and the model, but no USD. Subscription runs already
   return `total_cost_usd` and Neil throws it away. Cloud sessions have no
   local cost data: show "unknown", never 0. See §4.1.
6. **Diary is a view, not a second store.** It is sessions grouped under a
   small topic tree. Learnings are a short, human-accepted list. Automatic
   self-modification is cut. See §4.2, §4.3.

## 1. Current state and gaps per goal

### Goal 1: configure everything in the app

What exists:

- Comment-preserving writer: `crates/neil-core/src/onboard/write.rs`
  (`Edits`, `render` :299, `render_repair` :316, `write` :515; toml_edit,
  tmp+rename, `.bak`, `Undo`, secret-key refusal).
- Setup overlay with 9 pages (`neil-core/src/onboard/status.rs:23`,
  `neil-ui/src/setup.rs`, `gui/setup.rs:636`), integrations hub
  (`neil-ui/src/integrations.rs`), "Configure with Claude"
  (`neil-ui/src/configure.rs:28`), hot reload (`config/hot.rs`).
- Per-key docs and defaults: `config/docs.rs` (`FIELDS`). Layer origins:
  `config/origin.rs`.
- CLI: `neil config check|explain|path|schema|prompt` (read-only), `neil init`.

Gaps:

- `Edits` models repos and dotted scalar `sets` only. No helper for
  `[[environments]]`, `[[subscription]]`, `[[attention]]`, `[[bind]]`, or the
  `profiles` map. So no editor can add an environment today.
- No `neil config set`. The setup overlay is a first-run checklist, not a
  settings surface: environments, subscriptions, workflows and most of
  `[notify]` have no editor.
- **The trap** (`config/profile.rs:75-99`, `config/validate.rs:58-65`): the
  implicit `default` environment exists only while `environments` is empty.
  `global.default_environment` (`schema.rs:26`) and `repos[].environment`
  both default to the literal `"default"`. The first `[[environments]]` entry
  therefore invalidates two defaults the user never wrote.
  `docs/design/onboarding.md` §9 claims this cannot occur; that is wrong.
  A one-click quick fix exists (`neil-ui/src/model.rs:~830`) but it treats the
  symptom.
- Same class elsewhere: `global.default_profile` becomes *required* when a
  second profile is added (`validate.rs:~212`); `web.view[].queue` breaks when
  a queue is renamed.
- `cloud_env_id` has no validation at all; an unknown environment at spawn
  gives an empty id silently (`orchestrator.rs:715`).
- Subscriptions need a restart to apply. Workflows live in separate files
  (`neil-workflow/src/discover.rs:45-76`), tools in `tools.toml`.
- `docs/CONFIG.md` omits `[[subscription]]`, the implicit environment and the
  project-file restriction.

### Goal 2: hub UX, switching between views

What exists: one fixed 3-pane screen (`docs/UX.md` §4; rail 280px, inspector
300px) plus 15 modes and several overlay screens (`neil-ui/src/model.rs:7-66`).
No tabs, no router.

Gaps:

- PRs appear only under the selected session (`view::pr_cards`,
  `view.rs:2029`). There is no cross-session PR list, although `pr_trackers`
  already holds the data.
- Subscriptions: palette items with pause/resume only (`palette.rs:~496`).
  Their events (`gh.*`, `claude.message`) land in `session_events` and are
  never shown as a list.
- Structural: `view.rs` (2706 lines), `actions.rs` (2011), `gui/app.rs` (1609)
  are monoliths. Six new views built into them by parallel sessions will
  conflict on every merge.
- The web surface (`apps/neil-desktop/src/web.rs`) is separate server-rendered
  HTML; it shares only two helpers with the GUI.

### Goal 3: ledger (cost, learnings, memory)

- Interactive sessions run in a PTY. Neil captures **no** tokens and no USD.
  A workspace grep for `input_tokens`, `cache_read`, `stream-json` finds
  nothing.
- Subscription runs: `neil-subscribe/src/connector.rs:157-204` parses
  `total_cost_usd`; `apps/neil-desktop/src/subscribe.rs:70` binds it to
  `_cost` and drops it.
- Transcripts are located but never parsed
  (`neil-orchestrator/src/cloud_follow.rs:~250-335`, teleport id only).
- Nothing stores learnings or memory. `neil-narro`, `neil-anu`, `neil-rules`,
  `neil-plugin`, `neil-tools` do not hold cross-session knowledge. The only
  free text is `user_overlay.note`.

### Goal 4: keyboard-first

Good base: one `Action` enum and one `Keymap` (`neil-ui/src/keymap.rs:116,
423`), user bindings via `[[bind]]`, conflict report. Gap: `default_bindings()`
(:445), `Action::parse` (:327), `action_name` (:~560), palette `commands()`
(`palette.rs:~73`), help `sections()` (`help.rs:96`) and `view::help_sections`
(`view.rs:981`) are six separate lists. Nothing proves that a new action is
reachable. Some actions are palette-only by accident.

### Goal 5: diary

Nothing. No tags, topics or labels. Sessions group only by `parent_id` and
`profile`. `session_events` is an append-only log and is the raw material.
Whether it is ever trimmed is unknown **(verify)**; a diary needs it kept or
summarised.

### Goal 6: cloud live status

- Hook: `crates/neil-core/src/cloud_hook.rs:33-59` pushes empty commits to
  `refs/neil/<id>/busy|idle|done`. Reader: `Shape::GitLsRemoteStatus`
  (`neil-runner/src/shape.rs:484-499`), consumed in
  `apps/neil-desktop/src/source.rs:162-216`.
- Tested from inside a cloud session: push to `refs/neil/*` → 403; commit
  status API write → 403. Only the session's own branch is writable.
  `docs/CLOUD_FOLLOW.md:119-123` listed this as unverified. It is now
  verified as **not working**. The feature is dead code that also asks users
  to commit a hook or paste a setup script for no result.
- What works: `in_cloud` on create, PR discovery by session id
  (`source.rs:218-292`, `gh pr list --search`), then PR snapshots.

## 2. Principles

- Local only. Nothing in this plan adds a secret, a token or a network call
  to a cloud or web session. All new reads use the user's own `gh`/`git`
  login through a compiled `Shape`.
- `docs/design/secret-exposure-audit.md` and `docs/SECURITY.md` stay valid:
  config only narrows, repo `./neil.toml` stays display-only, the web surface
  never writes config (onboarding D7), every stored or shown string passes
  `Redactor`.
- Derived over stored. Diary, PR list and feed are queries over existing
  tables. New tables only where no data exists (usage, topics, learnings).
- Honest numbers. An estimate is labelled an estimate. Unknown is shown as
  unknown.

## 3. Information architecture and layout

### 3.1 Views

Top bar (existing 40px) gets view tabs at the left; light pills stay at the
right. Each view uses the same skeleton: **list | detail | inspector**, same
responsive rules (`view::fit`, `view.rs:2393`), same footer hints.

| # | View | List (left) | Detail (centre) | Inspector (right) |
|---|---|---|---|---|
| 1 | Sessions | fleet rail (today) | terminal + prompt bar (today) | PR cards, why, info (today) + cost line |
| 2 | PRs | all tracked PRs, grouped by stage; needs-me first | PR summary: stage stepper, checks, last comment, linked sessions | problems, age, cost of linked sessions |
| 3 | Feed | subscription events, newest first, grouped by subscription | event text (redacted), source link | subscription state: paused, runs today, last error, spend |
| 4 | Ledger | periods (today, week, month) or sessions sorted by cost | table: session, model, tokens, USD est., outcome | breakdown by model / profile / repo; efficiency numbers |
| 5 | Diary | topic tree (2 levels) or timeline by week | sessions in the topic: title, dates, PRs, cost, note | learnings attached to the topic |
| 6 | Settings | sections | form for the section | key help from `docs.rs`, origin layer, validation result |

Rules:

- Sessions stays the default and the home of all attention. Red/needs-me
  counts show on the top bar in every view; `g` (next needs-me) works from
  any view and jumps to Sessions.
- The selected session is global state. PRs, Ledger and Diary rows that
  belong to a session open it with `enter` (switch to Sessions, select it).
- The inbox, help, palette, wizard and notices stay modes/overlays. Setup and
  the integrations hub move **into** Settings as sections (their screens
  already exist); `ctrl+,` opens Settings.
- Scope cut: the PRs view lists only PRs Neil already tracks (`pr_trackers`).
  "PRs that request my review" needs a new `gh search` Shape; it is phase 2
  of that view, not phase 1.
- Scope cut: no dashboard/home view with widgets. Each number has one home.

### 3.2 Web surface

Read-only, no script, unchanged trust model. It gets Ledger and Diary pages
late (workstream W8) through the field allowlist. It never gets Settings.

### 3.3 Keymap additions

Digits `1-9` answer prompts and `g` is next-needs-me, so neither is free.

| Keys | Action |
|---|---|
| `ctrl+1` … `ctrl+6` | go to view 1-6 |
| `tab` / `shift+tab` | next / previous view in Normal mode **(verify free in Normal)** |
| `ctrl+,` | Settings (replaces integrations-only) |
| palette: "Go to …" | every view and every Settings section |
| `j/k`, `h/l`, `enter`, `/`, `esc` | same meaning in every view (move, fold, open, filter, back) |
| `shift+t` | assign topic to the selected session (Sessions, Diary) |
| `shift+l` | add a learning for the selected session/topic |
| Settings: `enter` edit, `a` add entry, `d` delete entry, `ctrl+s` save, `ctrl+z` undo last save, `t` test (where a test exists) |

All are rebindable through `[[bind]]`. View-local keys are scoped to the view
so they do not consume global chords.

### 3.4 Action registry (prerequisite)

One static table in `neil-ui`: `ActionSpec { action, name, label, default
chords, scope (global | view | mode), palette: bool, help section }`.
`default_bindings`, `parse`, `action_name`, palette `commands`, help
`sections` and footer hints all derive from it. Tests:

- every `Action` variant has exactly one spec;
- every spec is reachable from the palette or is marked with a reason;
- every spec appears in help;
- no duplicate chord inside one scope.

This mirrors what `neil_core::capabilities::ALL` already does for
capabilities. New views register a capability too (the coverage test in
`docs/design/discoverability.md` enforces it).

### 3.5 Module split (prerequisite)

Before any new view: extract a `View` enum and a per-view module layout
`neil-ui/src/views/<name>/{model,reduce,render}.rs` plus
`gui/views/<name>.rs`. The existing screen becomes `views/sessions` with no
behaviour change. Each later workstream then owns one directory and touches
shared files only to register itself (one line in the registry, one enum
variant).

## 4. Data model

All in `neil.db` through numbered migrations. Reserve numbers now to avoid
collisions between parallel sessions: **0008 usage, 0009 topics,
0010 learnings**.

### 4.1 Ledger (cost)

Sources, verified today:

| Source | Data | Status |
|---|---|---|
| Local claude session transcript `<CLAUDE_CONFIG_DIR>/projects/<cwd, non-alnum → ->/<session id>.jsonl` | per `assistant` line: `message.model`, `message.usage.{input_tokens, output_tokens, cache_read_input_tokens, cache_creation_input_tokens, cache_creation.ephemeral_5m/1h, server_tool_use}`, `timestamp`, `isSidechain` | verified on a real transcript (claude in this container). **No USD field.** |
| Subscription run | `total_cost_usd` in the `--output-format json` envelope | parsed, dropped at `subscribe.rs:70` |
| Workflow `claude` step | starts a normal session | covered by row 1 |
| Cloud session | nothing local | unknown. After teleport the local transcript may contain the earlier turns with usage **(verify)** |
| opencode session | not examined | unknown until examined |

Neil starts local sessions with `--session-id <neil id>`
(`orchestrator.rs:754-759`), so the transcript path is known without
guessing. Resume ids are in `session_resume.claude_session_id`. The profile's
`CLAUDE_CONFIG_DIR` must be used.

Parser rules:

- Read only `type`, `timestamp`, `isSidechain`, `message.id`, `message.model`,
  `message.usage`. Never read or store message content. No new secret surface.
- Deduplicate by `message.id`: one API message can span several lines
  **(verify the exact repetition pattern)**. Take the last usage per id.
- Sub-agent transcripts: find where they are stored (same file with
  `isSidechain`, or a sibling directory) **(verify)** and include them.
- Tail by byte offset. Tolerate unknown and missing fields; a line that does
  not parse is skipped and counted, never fatal. The format is undocumented
  and will change: keep real fixtures per claude version.
- Run on session exit and every 60s for running sessions, off the UI thread.

USD:

- `usd_est = tokens × price`. Built-in price table per model family with a
  date, overridable in user config (`[ledger.prices.<model>]`). Unknown model
  → tokens shown, USD "unknown".
- On a flat-rate plan the USD value is notional. The UI labels it
  "API-equivalent estimate". Tokens are the primary truth.
- `usd_actual` is filled only where claude reported it (subscription runs).

Tables (migration 0008):

```
usage(session_id NULL, source, subscription_id NULL, day, model,
      input, output, cache_read, cache_write_5m, cache_write_1h,
      messages, usd_est NULL, usd_actual NULL,
      PRIMARY KEY(session_id, source, subscription_id, day, model))
usage_cursor(path PRIMARY KEY, offset, last_message_id, skipped)
```

`source` ∈ `transcript | subscription`. Aggregated per day and model: small,
enough for every view in §3, and cheap to rebuild from transcripts.

Efficiency numbers (derived, no storage): cost per merged PR, sessions per
week, time spent in `needs_me` before an answer (from `session_events`),
share of sessions that ended without a PR. These four only; more is noise
until the user asks.

### 4.2 Diary (topics)

A diary entry is a session. The diary is a grouping and a time axis.

```
topics(id, parent_id NULL, title, created_at, archived_at NULL)   -- 0009
session_topic(session_id PRIMARY KEY, topic_id, origin)           -- auto | user
```

- Depth is capped at 2 (area → topic). Deeper trees cost more to maintain
  than they return.
- Assignment, in order: user choice (`shift+t`, with type-ahead and "new
  topic"); inherit from `parent_id`; inherit from a session on the same PR or
  branch; else unassigned. Unassigned sessions show under their repo.
- A user choice is never overwritten by an automatic one.
- Timeline mode: weeks, each listing topics touched with session count, PRs
  merged and cost.
- Optional, phase 3, off by default: a local `claude -p` run (same guarded
  machinery as the subscription connector: no tools, budget cap, runs on the
  user's machine) proposes a topic and a one-line summary when a session
  ends. Input is title, first prompt and PR titles, redacted. Proposals have
  `origin = auto` and one key accepts or changes them.
- Retention: the diary needs session rows and a few events kept forever.
  Decide and document a trim policy for `session_events` that keeps
  lifecycle events.

### 4.3 Learnings

```
learnings(id, session_id NULL, topic_id NULL, kind, text, status,
          target NULL, created_at, decided_at NULL)                -- 0010
```

- `kind` ∈ `learning | rule | todo`. `status` ∈ `proposed | accepted |
  applied | rejected`.
- Capture: `shift+l` free text. Later: proposals from the same end-of-session
  run as §4.2.
- Apply means the human promotes an accepted item to a target, with a diff
  and undo: a profile prompt in `neil.toml` (through `onboard::write`), or a
  new local session whose task is "add this to CLAUDE.md in repo X".
- **Cut:** automatic application, Neil-owned memory injected into sessions,
  mirroring Claude's own memory files. Neil would duplicate a system it does
  not control, and injected text is a prompt-injection path from session
  output into future sessions. Learnings text is untrusted data until a human
  accepts it.

## 5. Config in the app

### 5.1 Fix the trap class in the resolver

Rule: **a default must never name something a user edit can remove.**

- `global.default_environment`, `repos[].environment`,
  `profiles.<p>.default_environment` become "unset" by default (schema
  `Option`, or use `Origins`). Resolution when unset: the entry `default` if
  it exists, else the first defined environment, else the implicit one.
  Adding the first `[[environments]]` entry then changes nothing that the
  user did not write, and the session goes to the environment they just
  added, which is what they meant.
- An *explicit* reference to an unknown id stays a hard error with the
  existing quick fix.
- `global.default_profile` unset with several profiles: resolve to the first
  by name and emit a warning, not an error. **(decision for the user, §9)**
- Add a test that loads the default config, applies each single "add one
  entry" edit for every list section, and asserts that it still validates.
  That test is the guard for the whole class.
- `cloud_env_id`: validate the shape. Spawn with an unknown environment id
  must be an error, not an empty id.
- Update `docs/design/onboarding.md` §9 and `docs/CONFIG.md`.

### 5.2 Writer extensions

Extend `onboard::write::Edits` with typed operations for arrays of tables and
maps: `add / update / remove / rename` keyed by `id` for environments,
subscription, attention, queue, bind, source; and for `profiles.<name>`.
`rename` and `remove` take the reference graph into account: rename rewrites
references in the same write; remove is refused while references exist and
lists them. Everything still goes through `render` → validate → `write`
(atomic, `.bak`, `Undo`).

Add `neil config set <key> <value>`, `unset`, `add <section>`, `rm <section>
<id>` on the same operations. It gives CLI parity, makes the writer testable
without a GUI, and gives "Configure with Claude" a safe tool to call later.

### 5.3 Settings view

- **Generic form** driven by `config/docs.rs` `FIELDS`: type, default, doc
  text, hot-or-restart, origin layer. This covers all scalar sections
  (`global`, `light`, `thresholds`, `overlay`, `notify`, `backup`, `update`,
  `web`) without bespoke code.
- **Bespoke editors**, in value order:
  1. Environments: list with id, cloud environment id, prompt; "set as
     default"; where-used; help text on where to find the cloud id on
     claude.ai (the id is never shown on the web surface, as today).
  2. Profiles: fields, allowed environments, default environment, default
     profile.
  3. Subscriptions: add GitHub / Claude-connector, pause, budget, run now
     (`neil sub check`), last error. Make changes apply without restart, or
     show a clear "restart needed" state.
  4. Notify: channels, quiet hours, per-kind overrides, "send test".
  5. Workflows: list files, trust state, enable, schedule, run, log. Editing
     steps opens `$EDITOR` or "Configure with Claude". **Cut:** a visual step
     editor.
  6. Keys: existing page plus rebind in place.
- Values from `/etc/neil`, `$NEIL_CONFIG` or `--config` are shown read-only
  with their origin. Keys ignored from `./neil.toml` are listed with the
  reason. The Settings view never writes any file except the user config.
- Safe mode (`model.rs:791`): Settings must open and work on an invalid
  config, using `render_repair`. This is the path out of every trap.
- Secret-looking keys stay refused; secrets keep going through the keychain
  flow of the integrations hub.

## 6. Cloud status decision

**Recommendation: drop live busy/idle. Keep `in_cloud → cloud_pr`. Add a
hook-free activity signal.**

Rejected transports:

| Option | Why not |
|---|---|
| `refs/neil/*`, commit statuses | 403 from the proxy (tested) |
| Marker commits on the session's own branch | pollutes history and the PR, triggers CI on every prompt |
| PR comments or PR body edits from the hook | needs a PR first, spams reviewers, write path unverified |
| Hook posts to a relay the user runs | needs a URL or token inside the cloud session = a secret there; also needs a network allowlist entry |
| Private `GET /v1/code/sessions`, claude's OAuth token | off-limits |

Replacement: observe what the session already publishes.

1. One `git ls-remote origin 'refs/heads/claude/*'` per repo per source poll
   (new `Shape`, user's git login, same interval as today).
2. For a head that is new or moved, read the head commit message through
   `gh api repos/<r>/commits/<sha>` (new `ApiPath`). Cloud sessions add a
   `Claude-Session: https://claude.ai/code/session_<id>` trailer
   **(verify it is always present; a user's CLAUDE.md can change
   attribution)**. Match the id with `valid_session_id`.
3. Emit `session.cloud_activity { branch, sha, at }`. State `cloud_active`
   means "pushed in the last N minutes"; otherwise the row shows "last push
   12m ago". The branch is now known before the PR exists, which also makes
   PR discovery exact (`gh pr list --head <branch>`) instead of full-text
   search.
4. Name it **activity**, not status. It cannot say "waiting for you". For
   that the row keeps `shift+o` (open on claude.ai) and teleport.

Removal list: `cloud_hook.rs`, `neil sessions cloud-hook` (+ `--setup-script`),
`Shape::GitLsRemoteStatus`, `source.rs:162-216`, states `cloud_busy / cloud_idle
/ cloud_done` and attention rule `cloud_result` in `examples/neil.toml`, the
hook half of `docs/CLOUD_FOLLOW.md`, the capability entry, CHANGELOG note
(breaking). Users who installed the hook get one notice with the two lines to
delete.

Consequence for goal 1: "get the cloud setup script in the app" disappears,
because the script has no remaining purpose. If the user wants the hook kept
for a future proxy change, the fallback is a copy button in Settings →
Environments; that is not recommended.

## 7. Workstreams

Sized for one implementer session each. "Owns" lists the files a stream may
change freely; everything else is register-only.

| ID | Workstream | Depends | Owns |
|---|---|---|---|
| W0a | Action registry (§3.4) + view shell and module split (§3.5). No new feature. | – | `neil-ui/src/{keymap,palette,help}.rs`, `views/` |
| W0b | Resolver fix (§5.1) + writer extensions + `neil config set…` (§5.2) | – | `neil-core/src/config/`, `onboard/write.rs`, `cli.rs` config part |
| W0c | Cloud: remove hook, add branch activity (§6) | – | `cloud_hook.rs`, `neil-runner/src/shape.rs`, `source.rs`, `CLOUD_FOLLOW.md` |
| W1 | Ledger ingestion: migration 0008, transcript parser, price table, persist subscription cost. Headless + `neil ledger` CLI. | – | new `neil-core`/`neil-storage` modules |
| W2 | Settings view: generic form, Environments, Profiles; absorb setup + hub | W0a, W0b | `views/settings` |
| W3 | Settings: Subscriptions, Notify, Workflows, Keys | W2 | `views/settings` |
| W4 | PRs view + Feed view | W0a | `views/prs`, `views/feed` |
| W5 | Ledger view + cost line in session inspector | W0a, W1 | `views/ledger` |
| W6 | Diary: migration 0009, topic assignment, tree + timeline | W0a (cost column: W1) | `views/diary` |
| W7 | Learnings: migration 0010, capture, accept, apply-with-diff | W6, W0b | `views/diary`, learnings module |
| W8 | Web read-only Ledger/Diary; optional summariser (§4.2); screenshots, docs | W5, W6 | `web.rs`, `scripts/ui-shots.sh` |

Phases: **A** = W0a, W0b, W0c, W1 in parallel (no shared files).
**B** = W2, W4, W5, W6 in parallel. **C** = W3, W7, W8.

Each stream also delivers: capability registry entry, help/palette entries
through the registry, `docs/` page update, demo data for `neil demo`,
screenshots through `scripts/ui-shots.sh`, CHANGELOG line.

## 8. Risks

- **Transcript format is private and unversioned.** Mitigation: tolerant
  parser, fixtures per version, a visible "N lines skipped" counter, tokens
  before USD.
- **Estimated USD is read as a bill.** Mitigation: label, price table date
  shown, `usd_actual` kept separate.
- **Dioxus Native is alpha** (`=0.8.0-alpha.4`; clipboard and selection
  limits are already in the UX backlog). Forms with many text inputs are the
  largest unknown. W2 must start with a spike on the generic form.
- **Merge conflicts** between parallel view streams. Mitigation: W0a lands
  alone first and is the only stream allowed to restructure shared files.
- **Trailer dependence** for branch activity. If it is absent, the signal
  degrades to today's behaviour (PR search); nothing breaks.
- **Scope.** Six views plus three tables is large. If it must shrink: keep
  W0a-c, W1, W2, W5; Feed and Learnings are the first to go.
- **Privacy.** Ledger and diary show prompts and titles that are already in
  `neil.db`; nothing new is stored except token counts, topics and learnings.
  Learnings text passes `Redactor` before storage.

## 9. Open questions for the user

1. Cloud: agree to remove the hook and setup script entirely (§6), with
   "activity" replacing "status"?
2. USD: is an API-equivalent estimate useful on your plan, or should the
   ledger lead with tokens only?
3. `default_profile` with several profiles: silent first-by-name with a
   warning, or keep the hard error and let the editor force a choice?
4. Diary depth 2 (area → topic): enough?
5. Learnings: is "human accepts, then Neil applies with a diff" the right
   level, or do you want the end-of-session summariser (a paid local `claude
   -p` run per session) on by default?
6. PRs view: only PRs from Neil sessions first, or also "review requested
   from me" in the first cut?
7. Should setup and the integrations hub move into Settings (one place), or
   stay as separate overlays with their current keys?
