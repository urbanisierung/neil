# Enterprise without Remote Control — Round 2 evaluate

Status: evaluation only, nothing built. Input: `round1.md`. Setting: enterprise login, no
Remote Control, org policy may refuse extras; tools are `claude` (logged in), claude.ai/code, `gh`.

## Round 1 claims re-checked (cheap)
- Confirmed: Terminal scope reserves only `Ctrl+Shift+T` plus the ‡ rows (`crates/neil-ui/src/stage/keys.rs:818`, `:777-816`); routing asks the registry before encoding (`crates/neil-ui/src/termkeys.rs:27-36`). F1 goes to the PTY as `ESC O P` (`termkeys.rs:110`).
- Confirmed: help has two tabs, Keys and What can I do (`crates/neil-ui/src/help.rs:23-50`); Stage help is generated from `menu_map()` + `Scope::bindings()` (`help.rs:132`, `stage/layers.rs:94-125`).
- Confirmed: `policy|policy_unverified|forbidden` → `Unavailable::Policy` (`crates/neil-core/src/cloud_api.rs:104`), worded "your organization turned cloud sessions off" (`crates/neil-core/src/cloud_routines.rs:187`).
- Confirmed: `claude agents --json` is used nowhere in Rust (grep). Lens `Alt+Enter` = `GO_TYPE` (`keys.rs:945`); watched session `Alt+Enter` = `OPEN_CLAUDE`, verb `GoType` (`keys.rs:539,882`).
- Confirmed: helper is blocking, wrap in `spawn_blocking`, per-ask timeout (`crates/neil-backend/src/cloud_host.rs:6,154-173`).

## Hard rules (H) used below
H1 no secrets to web · H2 Neil reads no token · H3 multi-contributor, no side effects; link records under Neil's data dir only · H4 nothing blocks (async, timeouts) · H5 demo data only in shots · H6 Stage rules (group titles, ≤2 columns, counts in words) · H7 size <300 KB per feature, no heavy crate · H8 no bench regression >10%.

## Q) Quick sheet ("how do I change views…")
- Q-a **PICK: "Do" tab in the help overlay, opened by F1.** Third `HelpTab::Do` beside Keys / What can I do (`help.rs:23`). Rows are tasks; keys are looked up, never typed.
  - + 0 new surfaces, reuses paging/search/2 columns (`help.rs:20 COLS=2`). − one more tab to learn (Tab cycles).
- Q-b Line hint strip for the first N starts. − not task-oriented; no lookup; too little room.
- Q-c `neil keys --md` printable sheet. + 0 GUI cost. − not one key away; do as a free by-product of Q-a (same table).
- Data (new `crates/neil-ui/src/stage/howto.rs`, ~60 rows):
  `pub struct HowTo { group: &'static str, task: &'static str, scope: Scope, action: &'static str }`
  `const HOWTO: &[HowTo] = &[ HowTo{group:"Views", task:"see who needs me", scope:Scope::Normal, action:"lens_queue"}, … ]`
  - `action` is a `StageAction::name` (e.g. `lens_sessions`, `open_claude`, `resume_session`). Render: `scope.bindings()` → first chord with `a.name == action` → `key_words(chord)`; else if in `BY_NAME` (`keys.rs:721`) → "`,` then <label>"; else the row is dropped and logged.
  - Groups (as titles, R1-style): Views · Sessions · Work locally · Pull requests · Routines & workflows · Terminal · Text fields. Labels from `StageAction::label`, never a second string for the key.
- Tests (in `howto.rs`):
  - `every_howto_resolves`: for each row, `resolve_key(row).is_some()`, else fail with `"<task>: action <id> has no binding in <scope> and is not in BY_NAME"`.
  - `every_howto_action_exists`: the id is a known `StageAction` name (catches renames).
  - `sheet_is_generated`: snapshot of the rendered tab built from `HOWTO` + keymap only (no literal key text in `howto.rs`; grep test rejects `"Alt+`/`"Ctrl+` in the file).
- Key: **F1, everywhere.** Normal and fields already (`keys.rs:801 m("f1",&HELP,FIELD)`). Terminal: add `F1` to the `TERM` mark → `stage_route` returns `Neil`, so the PTY never sees it (`termkeys.rs:27`). Spec §12.2 grows from seven to eight chords (`stage-spec.md:1221`); F1 is layout-independent (unlike `?`/`Ctrl+Shift+/`).
  - Cost: TUIs that use F1 (htop, mc) lose it in Neil. Escape: by-name "send F1 to the terminal" (`BY_NAME`), listed in the Do tab's Terminal group. Claude CLI does not bind F1.
  - `?` keeps opening Keys; F1 opens Do. Rules: H1–H8 pass (pure view; ~15–25 KB).

## 1) All active sessions, which need me, jump to web
- 1-a **PICK: Route A cloud list (as today) + `claude agents --json` for local + `Alt+Enter` on a cloud lens row = open on claude.ai.**
  - Cloud rows: `list_cloud_sessions` (`cloud_host.rs:204`), `needs_action` → Needs-you group first (R3). Local rows: `claude agents --json` (`pid,cwd,kind,sessionId,name,status`) merged by `sessionId` with Neil's ledger, so sessions started outside Neil show up.
  - Jump: lens `Alt+Enter` is `GO_TYPE` ("go type in it", `keys.rs:945`); for a cloud row the place to type is claude.ai, so it resolves to `OPEN_CLAUDE` (same verb, `keys.rs:539`). No new chord. URL from `claude_ai::session_url`, gated by `is_claude_ai_url` (`crates/neil-core/src/claude_ai.rs:26,44`).
  - + no token, no RC, read-only (no `mark_read`). − `@internal` channel may change per CLI release; process start per poll.
- 1-b Browser only (claude.ai/code list). + zero cost. − no local sessions, no merge, no queue.
- 1-c Route B `/v1/code/sessions` HTTP + SSE. − needs bearer + trusted-device token: **fails H2**.
- Rules for 1-a: H1 pass (URL holds only a session id). H2 pass (CLI uses its own login; never read `~/.claude/sessions/*.json`, `.key`). H3 pass (read-only). H4 pass: `tokio::process::Command` with 3 s timeout for `agents`, helper in `spawn_blocking`; poll `agents` 15 s while Sessions/Queue visible, 60 s otherwise. H5: demo fixture rows in `apps/neil-desktop/src/demo.rs`. H6: rows grouped by title, counts "2 need you · 5 working". H7 ~40 KB. H8: lens bench with +50 local rows.

### Decision: `claude agents --json` — **yes**, as a read-only local source
- 0.13 s measured, no secret in output, no side effect. Parse tolerantly (`#[serde(default)]`, unknown `kind`/`status` → "other"). If the subcommand is missing/errs: hide the source, one `neil doctor` line ("CLI too old for local session list"), no UI error. Never fall back to reading `~/.claude/sessions/`.

### Decision: degradation when the control channel is refused by policy
- Reasons `policy|policy_unverified|forbidden` (or helper exits before `initialize`):
  - Sessions lens head, one line: "Your organization does not let Neil list cloud sessions. Local sessions and pull requests still work." + key chip `open claude.ai` (`CLAUDE_HOME`, `keys.rs:702`).
  - No red queue items for it; it is a state, not an event. Cloud rows from the last good poll stay greyed with "as of 10:42", then drop after 1 day.
  - Poll backs off to 30 min; `r` (refresh, `keys.rs:957`) retries now. Routines section shows the same line.
  - `Unsupported` (unknown reason / old CLI): same layout, words "This CLI version cannot list cloud sessions; update claude."
  - `neil doctor cloud`: names the reason and the minimum CLI version. No retry storm, no token fallback (Route B stays off).

## 2) Local Claude Code linked to other sessions
- 2-a **PICK: "work on it here" route on cloud row / PR row → `claude --teleport <csid>` (cloud) or `claude --from-pr <n>` (PR) in a Neil PTY tab, plus a local link record.**
  - Stage route: add `TELEPORT` to the watched-session row and lens `.` list, and to `BY_NAME` (today classic only, `crates/neil-ui/src/palette.rs:194-200`). Runs via `cloud_follow.rs:101-113` off-thread.
  - Dirty checkout: confirm offers `git worktree add` under `<neil data dir>/worktrees/<repo>/<csid>`; never stash/reset the user's tree.
  - Link: new table `links(local_session_id, other_id, kind{teleport,from_pr,manual}, created_at)` in `crates/neil-storage` (Neil DB). Shown as "linked to <cloud title>" on the local row; `Shift+O` related (`keys.rs:825`) jumps both ways.
  - + real local work on the same branch. − teleport needs a matching checkout; `--from-pr` needs the PR to carry a session link.
- 2-b Copy + open claude.ai (today's only hand-off, `crates/neil-ui/src/view.rs:2314-2327`). + safest. − no local session at all. Kept as fallback when teleport fails.
- 2-c `claude --cloud <id>` attach (`Shift+D`). − "not enabled for your account" on enterprise (`cloud_follow.rs:47`); hidden per profile.
- Rules 2-a: H1 pass (nothing sent to web; Copy text stays redacted, `view.rs:2303`). H2 pass. H3 pass: teleport makes a **local** branch only; Neil never pushes, labels or edits shared files; worktree metadata is in the user's local `.git`, link rows in Neil's DB. H4 pass (PTY spawn async). H5/H6 pass. H7 ~45 KB.

## 3) PRs linked to sessions
- 3-a **PICK: extend today's `gh` lookups: cloud row `current_branch` → `gh pr list --head` first, then `--search <id>` fallback; show on the session row and as related.**
  - Today: `apps/neil-desktop/src/source.rs:183,194` (shapes `crates/neil-runner/src/shape.rs:610,628`), back-off 60 s→30 min (`source.rs:61-63`). New: use `branch/current_branch` (`apps/neil-desktop/src/cloud_api_source.rs:212,295`).
  - Row line 2: "PR 1234 · checks failing · 2 reviews". `Shift+O` → PR pane (`gh pr view/checks`, `crates/neil-github/src/pr_detail.rs`).
  - Unconfigured org repos: look up only repos seen on cloud rows, one call per repo per back-off window.
- 3-b PR URLs from transcripts/events only (`source.rs:160-178`). + zero extra calls. − misses PRs opened later or by hand.
- 3-c GraphQL with a token. − Neil would read `gh`'s token: **fails H2**.
- Rules 3-a: H1/H2 pass (`gh` owns auth). H3 pass (read-only; approve/merge stay behind confirms). H4 pass (existing async source; 20 s timeout per `gh` call). H7 ~15 KB. Risk: rate limit shared with the user's `gh`; SSO orgs → doctor says `gh auth refresh`.

## 4) Widgets from workflows / schedules
- 4-a **PICK: one "Scheduled" group in the Workflows lens (`Alt+O`): one row per Neil workflow and per cloud routine, Stage list rows (no cards).**
  - Row: "<name> — 4 runs this week · last failed 2 hours ago"; same-name routines group (R1); ≤2 columns (R2); counts in words (F1). `Enter` opens the last run; `Alt+Enter` on a routine = open on claude.ai (`routine_url`, `claude_ai.rs:37`).
  - Data: Neil workflows (`crates/neil-workflow`); routines from the same `only_runs` poll (`cloud_host.rs:246-252`) and cache (`apps/neil-desktop/src/routines.rs`). Failed runs already go to the queue (`stage/other_items.rs:315`).
  - Cron/next-run need OAuth `/v1/code/triggers`: show "schedule on claude.ai". Routines with no run yet: footer row "Other routines are on claude.ai" → `home_url`.
  - Mini chart per row only if `chart_src.rs` already has the series (run outcomes as words first, spark second).
- 4-b Draw `routines` in the Feed lens (data already there, `views/feed/mod.rs:155`). − mixes schedules into news; no workflows.
- 4-c Dashboard grid of widgets. − >2 columns, cards not lists: **fails H6**; against `hub-plan-1.md:185`.
- Rules 4-a: H1–H5 pass (read-only, cached, no token). H6 pass. H7 ~50 KB. Also fix `Shift+U` notice pointing at a missing `updates` command (`stage/old_keys.rs:75`): retarget to this group.

## Cross-cutting checks
- Public repo / shots: every new source gets a demo fixture (`demo.rs`); screenshots only from the demo profile; no real org, repo or session ids in docs.
- Size: measure each PR with the `docs/design/size-2026-12.md` method (stripped GUI build, `cargo bloat --crates`); no new crate (serde_json, tokio, rusqlite already in tree).
- Benches: re-run Stage lens render + reducer benches with demo fleet + 50 `agents` rows + 20 routines; gate at +10%.
- Version pin: `neil doctor cloud` checks the CLI version for `list_cloud_sessions`, `agents --json`, `--teleport`, `--from-pr`.

## Picks
| Goal | Pick | Est. size | Risk |
|---|---|---|---|
| Quick sheet | Help "Do" tab from `HOWTO` action ids; F1 everywhere (8th terminal chord) + resolve test | ~20 KB | Low; F1 taken from TUIs (escape by name) |
| 1 Sessions / needs me / web | Route A + `claude agents --json` + lens `Alt+Enter` → claude.ai | ~40 KB | Med; `@internal` channel and `agents` output may change |
| 2 Local, linked | Stage teleport / `--from-pr` route + Neil-DB link table; Copy fallback | ~45 KB | Med; teleport needs a clean matching checkout |
| 3 PRs of sessions | `gh pr list --head <current_branch>` then `--search <id>` | ~15 KB | Low; shared `gh` rate limit, SSO |
| 4 Workflow/schedule widgets | "Scheduled" group in Workflows lens, list rows | ~50 KB | Low–med; no cron without OAuth |
| Policy refusal | Lens-head line + claude.ai chip, 30 min back-off, no queue noise | ~5 KB | Low |
| **Total** | | **~175 KB** | inside 300 KB / 650 KB headroom |
