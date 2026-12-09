# Enterprise without Remote Control — Round 1 study

Status: study only, nothing built. Branch `stage/ent-plan`. Setting: enterprise login, no
Remote Control, org policy may refuse extras. The user has `claude` (logged in),
claude.ai/code in a browser, and `gh`. Checked against CLI 2.1.340 here. Probe result for an
enterprise login: `docs/design/cloud-api.md:13-37`.

## A) What exists today, per goal

**1. All active sessions, which need me, jump to web**
- Cloud list = Route A: `claude -p --input-format stream-json --output-format stream-json --verbose`, then control request `list_cloud_sessions` (`crates/neil-backend/src/cloud_host.rs:23,204`). The CLI uses its own login. Neil reads no token and starts no model turn (`cloud_host.rs:1-6`).
- Works on enterprise: `ok` with no `policy` or `forbidden`; 200 rows a page; repo, branch, parent, `needs_action` and `status_category` are on each row (`cloud-api.md:17-31`). This does not depend on Remote Control.
- Lights: `cloud_waiting`/`cloud_failed` → Red, so the row goes to the queue (`apps/neil-desktop/src/cloud_api_source.rs:98-103`). It stores `needs_action` and `category` (`:331`) and the parent (`:300`).
- Web jump: `claude_ai::session_url` builds `https://claude.ai/code/<session_|cse_ id>` (`crates/neil-core/src/claude_ai.rs:26`), with `home_url` (`:31`) and `routine_url` (`:37`). Stage keys: watched ask `Enter` = open on claude.ai (`crates/neil-ui/src/stage/keys.rs:879`). Watched session `Alt+Enter` (`:881`). By name: "open claude.ai" (`:702`).
- Lenses: `Alt+G` queue, `Alt+S` sessions (`keys.rs:777-787`). Titles group and needs-you comes first (backlog R1–R3).
- Transcript of one waiting row: `cloud_host::transcript` (`cloud_host.rs:262`), read once and never polled.

**2. Local Claude Code linked to other sessions**
- `Ctrl+K` starts a new local session (`keys.rs:804`). "resume session…" is by name (`:645`) and runs `claude --resume <id>` (`crates/neil-orchestrator/src/resume.rs:210`).
- Teleport: `CloudFollow::Teleport` = `claude --teleport <csid>`, which needs the checkout (`crates/neil-orchestrator/src/cloud_follow.rs:30-35,101-113`). It is in the classic palette only (`crates/neil-ui/src/palette.rs:194-200`). **No Stage route** (not in `BY_NAME`, `keys.rs:721`).
- Attach (`claude --cloud <id>`) is `Shift+D` on a watched session (`keys.rs:881`). It can fail with "not enabled for your account" (`cloud_follow.rs:47`) and is then hidden per profile.
- Run-locally hand-off: routes RC / Attach / Copy (`crates/neil-orchestrator/src/handoff.rs:248-305`). The UI forces `remote_control: false, attach: false`, so only **Copy + open claude.ai** is offered (`crates/neil-ui/src/view.rs:2314-2327`). That is already the right default for this track.
- Link model: `sessions.parent` (`crates/neil-storage/src/sessions.rs:60,267`). Cloud parents come from the service. A local session has no "linked to cloud X" field besides teleport's own row.

**3. PRs linked to sessions**
- Local: `gh pr list -R <repo> --head <checkout branch>` (`apps/neil-desktop/src/source.rs:194`, shape `crates/neil-runner/src/shape.rs:628`).
- Cloud: `gh pr list -R <repo> --state all --search <session id>`, because the PR body links back to claude.ai/code (`source.rs:183`, `shape.rs:610`). Also exact PR links in session events (`source.rs:160-178`).
- Back-off is 60 s doubling to 30 min (`source.rs:61-63`). PRs lens `Alt+R`: `gh search prs` authored / review-requested (`crates/neil-github/src/ext_prs.rs`). PR pane: `gh pr view/checks/diff` (`crates/neil-github/src/pr_detail.rs`).
- All of it is through `gh`, so there is no Remote Control or token dependency.
- Not used: the cloud row's own `branch`/`current_branch` (`cloud_api_source.rs:212,295`) as a `--head` lookup.

**4. Widgets from workflows / schedules**
- Neil workflows (local, cron; `crates/neil-workflow`) are in the Workflows lens `Alt+O` (`crates/neil-ui/src/views/workflows/mod.rs`) and their failed runs go to the queue (`stage/other_items.rs:315`).
- Cloud routines: runs come with the same poll (`list_cloud_sessions {only_runs:true}`, `cloud_host.rs:246-252`) and are cached (`apps/neil-desktop/src/routines.rs`, `docs/design/cloud-routines.md`). Name, cron and next run need the OAuth-only `GET /v1/code/triggers`, so they show as "on claude.ai" with a link.
- **Routines are probably not visible in Stage.** They are drawn only in the classic Updates drawer (`crates/neil-ui/src/updates.rs:243-309`). `Shift+U` in Stage says "`,` then updates" (`stage/old_keys.rs:75`), but no `updates` command is in `BY_NAME` (`stage/menu.rs:291`). The Feed lens holds `routines` data and does not draw it (`views/feed/mod.rs:155`). Verify with a screenshot.
- Charts exist ("charts" by name, `keys.rs:684`; `crates/neil-ui/src/chart_src.rs`: PR flow and CI). By design there is no dashboard of widgets (`docs/design/hub-plan-1.md:185`).

**Depends on Remote Control or on token-only APIs (out of reach)**
- R1 "serve folder" route (`handoff.rs:250`; `crates/neil-backend/src/shell.rs:86`). It is already off.
- Routine metadata, enable/run-now: `/v1/code/triggers` needs OAuth (`cloud-routines.md:15-22`).
- Live SSE `/v1/code/sessions/watch` and sending a message (`cloud-api.md:66-70`) need a bearer and `X-Trusted-Device-Token`. Neil uses neither.
- `update_cloud_session` (archive, mark_read) is in the control channel but not built (`cloud-api.md:258`).

## B) Data sources reachable without Remote Control

| Source | How | Latency | Blocking risk | Multi-contributor effect |
|---|---|---|---|---|
| `list_cloud_sessions` (+`get_usage`, `only_runs`) | stream-json control channel, one helper per poll (`cloud_host.rs:204`) | process start not measured (`cloud-api.md:257`); ≤5 pages (`cloud_api.rs:16`) | `@internal` and may break (`cloud-api.md:270`); `policy`/`forbidden` reasons exist; `spawn_blocking` only | read-only; no `mark_read`, so web unread state is untouched |
| `get_cloud_session_transcript` | same channel (`cloud_host.rs:262`) | one page, on open | same | read-only |
| `claude agents --json` | local interactive and background sessions: `pid,cwd,kind,sessionId,name,status` (busy/idle) | **0.13 s** measured | none seen; **Neil does not use it yet** | local only |
| `claude --resume/--teleport/--from-pr/--cloud` | spawn in PTY (`cloud_cli.rs:13`, `cloud_follow.rs`) | interactive | `--cloud` attach may be refused on enterprise; teleport needs a clean checkout | teleport makes a local branch; `--from-pr` resumes the session that is linked to the PR |
| `~/.claude/projects/<mangled cwd>/*.jsonl` | `crates/neil-core/src/ledger/paths.rs` (`config_dir`, `mangle`); artifacts loader reads from an offset (`apps/neil-desktop/src/hub/artifacts.rs`) | file I/O, off the UI thread | big files; bounded reads | local only |
| `~/.claude.json` | `apps/neil-desktop/src/connect.rs:550-566` `SlimFile`: only `mcpServers` name/url/command/args, `disabled*McpServers`, `projects.<dir>` (the same). `env`/`headers` are skipped | ≤4 MiB read (`:515`) | none | read-only |
| `~/.claude/sessions/*.json` | **do not read**: it holds `peerToken` and `.key` files (seen here) | — | secret | — |
| `gh pr list --head/--search`, `gh search prs`, `gh pr view/checks/diff` | compiled shapes (`neil-runner/src/shape.rs`) | ~1 s per call; ETag 304 on compare (`neil-github/src/detail.rs:1-4`) | rate limit shared with the user's other `gh` use; SSO-gated orgs need `gh auth refresh` | read-only; approve and merge are behind confirms |
| `claude/*` branches | `git ls-remote --heads origin 'claude/*'` or `gh api repos/:r/branches`; branch rule at `neil-runner/src/shape.rs:94` | 0.3–1 s | none | `git fetch` writes local refs only |
| claude.ai/code URLs | from `session_`/`cse_` ids (list row, `--cloud` output via `csid.rs:46`, PR body), `trigger_id` → routine URL | instant | none; the browser uses its own cookie | opening it in the web marks the session read (service side) |

## C) Gaps per goal

1. Sessions: (a) local sessions not started by Neil are invisible. `claude agents --json` covers them cheaply. (b) There is no one-key "open on claude.ai" on a **lens row**; it is only on watched pane and ask keys. (c) The helper's start-up cost is not measured, and the poll is one process per 60 s.
2. Local: (a) Teleport has no Stage route. (b) A local session cannot be tagged "for cloud X" (parent link to a cloud row). (c) No `--from-pr` route ("work on this PR locally"). (d) Copy route: check that the copied text carries no secrets (it is redacted at `view.rs:2303`).
3. PRs: (a) a cloud row's `current_branch` is not used for `--head` lookup (more exact than `--search <id>`). (b) PR detail checks/reviewers are deferred (backlog B51). (c) Only configured repos get lookups. Org repos outside config get no PR.
4. Routines: (a) not drawn in Stage (see A4). (b) A routine with no run yet is invisible (`cloud-routines.md:23`). (c) No "widget" surface: the nearest are the Workflows lens, the Charts overlay and queue items.
- Quick sheet: `?`/F1 exists (Stage help: GO/PANES/NEIL map plus a HERE section from the live scope; `stage/layers.rs:93-120`, `help.rs:132`). Gaps: it has **no task-oriented "how do I…" page** ("open in web", "teleport", "PR of this session"); `?` is dead in fields (F1 works) and in terminal focus (neither works, `keys.rs:799-800`); the `,` label is ambiguous (B54).

## D) Quick-sheet options

- Keymap source of truth: the **Stage table** `crates/neil-ui/src/stage/keys.rs`: `NORMAL` (`:777`), per-scope rows (`:879-1000`), `MENU_MAP` (`:1024`), `BY_NAME` (`:721`), `Scope::bindings()` (`:1411`). The classic `registry::SPECS` / `default_bindings` (`crates/neil-ui/src/registry.rs:2291`) feeds `Keymap` (`keymap.rs:924`) and old-key notices only. **Two tables.** Generate the sheet from the Stage one only.
- Option 1 (cheapest, ~0 KB): a third help tab "Do" next to Keys / What can I do (`help.rs:21-50`). It holds fixed task rows such as "see who needs me → Alt+G". Each key is looked up from `keys.rs` so it never drifts. A test asserts every row resolves.
- Option 2: a one-line hint strip in the Line ("? keys · , find · Alt+G needs you"), shown only for the first N starts.
- Option 3: `neil keys --md` CLI output of the same table, as a printable sheet. No GUI cost.
- Keys: `?` (Normal) and `F1` (Normal + fields) already open help on every non-terminal screen. Free and safe for a direct "Do" tab: `Alt+P`, `Alt+J`, `Alt+K` (in `ALT_LETTERS`, `keymap.rs:318`; `Alt+J/K` were freed in r4, B49). In terminal focus, `Ctrl+Shift+T` then `?`. Do not take F1 from the terminal.

## E) Hard-rule risks

- **Token**: keep every cloud read on Route A or `gh`. Never read `~/.claude/.credentials*`, `~/.claude/sessions/*.json` (`peerToken`) or the desktop `safeStorage`. Route B (`--http` probe) stays off.
- **No secrets to web**: only URLs that `claude_ai::is_claude_ai_url` (`claude_ai.rs:44`) accepts are opened. Copy-route text is redacted (`view.rs:2303`). Never put prompt or result text in a URL.
- **UI thread**: helper, `gh`, `git ls-remote`, `claude agents --json` and transcript reads all go to `spawn_blocking` or a hub loader. The UI reads `UiState` only.
- **Size**: Option 1 + `agents --json` source + teleport route + lens open-web key are all plain Rust over existing views. Estimate <150 KB total, inside 300 KB per feature and ~650 KB headroom. Measure with the `size-2026-12.md` method.
- **Stage rules**: new rows go in the existing lenses, grouped by title (R1), ≤2 columns (R2), counts as words (F1: "2 need you", not "▬2"). Routines get one row per routine ("4 runs · last failed 2h ago").
- **Policy**: the `unavailable` reasons `policy`, `policy_unverified` and `forbidden` must degrade to "on claude.ai" links. The `@internal` channel may change per CLI release, so pin a minimum version in `neil doctor cloud`.
