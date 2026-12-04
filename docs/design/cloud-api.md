# Cloud API: list and follow claude.ai cloud sessions the way the desktop app does

Status: implemented 2026-12-04 (`neil-core::cloud_api`, `neil-backend::cloud_host`,
`apps/neil-desktop/src/cloud_api_source.rs`); see "What was built". Investigation: Static reading of public packages only. Nothing here was
called with a real login. Each fact is marked [read] (seen in the bundle) or (unverified) (must be
confirmed by `scripts/probe-cloud-api.sh` on the user's machine).

Related: `docs/design/cloud-discovery.md` (GitHub discovery, today's source). That document
rejected "private `/v1/code/sessions` + claude OAuth token" as off-limits. This document keeps
that rule for Neil's default and finds a route where **Neil never reads the token**.

## Probe result (2026-12-04, user's machine)

Route A **works**. `bash scripts/probe-cloud-api.sh`, CLI 2.1.336, claude.ai login, subscription
`enterprise` (a restricted organization), default config dir:

* [checked] A plain local `claude -p --input-format stream-json --output-format stream-json
  --verbose` answers `list_cloud_sessions`, `get_cloud_session` and
  `get_cloud_session_transcript` with `status: ok`. The envelope is as assumed.
* [checked] The enterprise login is not refused (no `policy`, no `forbidden`).
* [checked] One page holds 200 sessions, `truncated: true`, `next_cursor` present. 43 `active`,
  157 `archived`.
* [checked] Origins seen: `web_claude_ai` 33, `claude_code_mcp_seed` 158, `claude_code_cli` 6,
  `ios` 2, `desktop_app` 1. So phone sessions are in the list.
* [checked] `parent_session_id` is filled on 158 rows (the count equals the
  `claude_code_mcp_seed` rows: child sessions made by a session). Real parent links exist.
* [checked] `worker_status` words: `idle`, `running`, `WORKER_STATUS_UNSPECIFIED`.
  `connection_status`: `connected`, `disconnected`. `summary` is on 184 of 200 rows.
* [checked] A list row already carries `repository`, `branch`, `current_branch`,
  `other_repositories`, `title`, `model`, `effort_level`, `permission_mode`, `pinned`, `unread`,
  `environment_id`, `environment_kind`, `created_at`, `last_event_at`, `updated_at`. No
  `get_cloud_session` call is needed for repo and branch.
* [checked] Transcript entry types: `user`, `assistant`, `system`, `attachment`.
* Not measured: model usage of a helper call (no user message was sent), start time, memory,
  a second organization, the minimum CLI version. Route B was not tried and is not needed.

Changes to the design below that follow from this: read repo and branch from the list row;
map `running` → `cloud_busy` and `WORKER_STATUS_UNSPECIFIED` → `unknown`; request
`only_archived` never, and stop paging at the first page whose rows are all archived or older
than `adopt_max_age_days` (157 of 200 rows were archived); treat `origin =
claude_code_mcp_seed` rows as children, shown under their parent.

## Answer

Yes. The `claude` CLI already holds a full client for the cloud session service, and it exposes
that client to a host program over its `stream-json` control channel:
`list_cloud_sessions`, `get_cloud_session`, `get_cloud_session_transcript`,
`update_cloud_session`. The schema text names a `docs/desktop-host-contract.md`, so the channel
is made for a desktop host (unverified that the shipped desktop app sends these requests: see
"Desktop bundle"). Neil already spawns `claude`; it can be such a host.

Recommendation: new source `kind = "cloud_api"` that asks the local CLI (Route A). The CLI does
the login, token renewal, organization choice, trusted-device proof and policy checks. Neil holds
no secret. GitHub discovery stays as the fallback and as the source of commit/PR facts.

## Evidence

Package: `@anthropic-ai/claude-code-linux-x64@2.1.336` (npm, public), file `package/claude`,
sha256 `5d3404165dbce2799e52375361a3704151c927cdb1c7d2b42ec7847aa21f26da`, 425 918 952 bytes.
The package is one compiled binary that embeds the minified JavaScript, so there are no line
numbers. Positions are **byte offsets** in that file. To see one:
`dd if=claude bs=1 skip=<offset> count=1500 | tr -d '\0'`. Minified names (`mYa`, `Qj`) change
with each release; search for the quoted strings instead.

### HTTP API (what the CLI calls)

Base: `https://api.anthropic.com` (`BASE_API_URL`, offset 345790054).

| Call | Evidence (offset) |
|---|---|
| `GET /v1/code/sessions` list. Older API: `GET /v1/sessions` + `anthropic-beta: ccr-byoc-2025-07-29` | 350971955 (`pYa`), 350974528 (`mYa`, "teleport_sessions_list") |
| List query: `limit`, `cursor`, `include_pinned_beyond_page=true`, `only_trigger_sessions=true`, `statuses=archived`, `trigger_id` | 416382661, 396035496 |
| `GET /v1/code/sessions/{id}` (body under `response_shape` or `session`) | 350975383 (`zwi`), 350970738 (`yVt`) |
| `GET /v1/code/sessions/{id}/events?sort_order=asc&cursor=` → `{data:[{sequence_num,payload}], next_cursor}` | 350987219 (`Xmt`) |
| `GET /v1/code/sessions/{id}/events/stream` SSE, `from_sequence_num`, `Last-Event-ID` | 399630076 (`SessionsV2Client`) |
| `GET /v1/code/sessions/watch?include_trigger_sessions=true&exclude_tags=-` SSE over all sessions, or `?session_ids=`; resume token from `GET /v1/code/sessions?limit=1` (`resume_token`) | 370371625 |
| `POST /v1/code/sessions/{id}/events` body `{events:[{uuid,session_id,type:"user",parent_tool_use_id:null,message:{role:"user",content}}]}` = send a message | 350978846 (`re`), 350981454 (`hOt`) |
| `PUT /v1/code/sessions/{id}` `{title}`; `POST /v1/code/sessions/{id}/archive` | 350984361 (`gfn`), 350989085 (`GK`) |
| `GET /v1/environment_providers` (+ `x-organization-uuid`) | 354540222 |

Headers (offset 350975383, `lWn`/`Qj`): `Authorization: Bearer <oauth access token>`,
`Content-Type: application/json`, `anthropic-version: 2023-06-01`, `anthropic-client-platform`,
`User-Agent`. Writes and streams also add `X-Trusted-Device-Token` when the machine is enrolled
(`hfn`, `R4`); a 403 can ask for device enrolment (`mOt`). `x-organization-uuid` is sent on
environment and organization-scoped calls, not on the plain list.

### Data (fields the list returns)

[read] offset 416388828 and the schema near 183169353:
`id`, `title`, `tags` (pinned, `color:*`), `status` (lifecycle: e.g. `archived`, `paused`),
`worker_status` (`idle`, `working`/`running`, `requires_action`, …: "the service's own words"),
`connection_status` (`connected`/`disconnected`), `created_at`, `last_event_at`, `updated_at`,
`environment_id`, `environment_kind`, `self_hosted_runner_pool_id`, `trigger_id`, `agent_id`,
**`parent_session_id`**, `suggested_from_session_id`, `detached_from_parent_at`, `unread`,
`config.{origin,model,effort_level,permission_mode,sources[],outcomes[]}`,
`external_metadata.{post_turn_summary{status_category,status_detail,needs_action},recap,pending_action(s),last_served_model}`.
Repository: `config.sources[type=git_repository].url/revision`. Branch:
`config.outcomes[type=git_repository].git_info.branches[0]` (`Kwi`, offset 350976376).
`status_category` is `blocked`, `waiting`, `completed`, `review_ready` or `failed`.

So the API gives what GitHub cannot: sessions with no commit, sessions on any organization
repository, real busy/idle, real parent/child links, "needs action", and archived state.

### Control channel (Route A)

[read] Control request schemas, all marked `@internal`:

* `{"subtype":"list_cloud_sessions", user_initiated?, only_runs?, only_archived?, cursor?}` →
  `{status:"ok", sessions:[…], truncated, next_cursor?}` or `{status:"unavailable", reason}`.
  Reasons: `started_by_session`, `provider`, `evaluation_run`, `nonessential_traffic`, `policy`,
  `policy_unverified`, `not_signed_in`, `sign_in_expired`, `not_found`, `forbidden`,
  `temporarily_unavailable`, `failed`.
* `get_cloud_session {session_id}` → `title?`, `branch?`, `environment_kind?`, session fields.
* `get_cloud_session_transcript {session_id, cursor?, limit? (1–1000, default 200), agent_id?}` →
  `{entries:[…], next_cursor?}`. `agent_id` reads one subagent's entries.
* `update_cloud_session {session_id, action}`; actions `rename`, `archive`, `unarchive`,
  `delete`, `mark_read`, `pin`, `unpin`, `detach`, `mark_completed`, `mark_opened`, `ping`.
* Handler: offset 416382661 (`answer`), dispatch near "is not available on this connection".
* Gate (offset 356503174, `Jct`): served only when the host owns the process stdin
  (`hostOwnedLocalStdin = !sdkUrl && readsProcessStdin`), the transport does not persist frames,
  the run is not diskless, not a hosted worker and not an ssh-remote relay. A plain local
  `claude -p --input-format stream-json --output-format stream-json` should match. (unverified)
* (unverified) The envelope is the Agent SDK one:
  `{"type":"control_request","request_id":"…","request":{…}}` →
  `{"type":"control_response","response":{"subtype":"success","request_id":"…","response":{…}}}`.
* (unverified) With no user message, no model turn runs and no usage is spent.

### Auth

* [read] Store: `<config dir>/.credentials.json` (plain text, mode 600) on Linux/Windows; macOS
  Keychain generic password, service `Claude Code-credentials` (plus `-<sha256(config dir)[0:8]>`
  when `CLAUDE_CONFIG_DIR` is set), account `$USER` (offsets 347971663, 347978639). JSON:
  `claudeAiOauth.{accessToken, refreshToken, expiresAt, scopes, subscriptionType, rateLimitTier}`.
* [read] Renewal: `POST https://platform.claude.com/v1/oauth/token` JSON
  `{grant_type:"refresh_token", refresh_token, client_id, scope}` (offset 349084780). The answer
  can carry a **new refresh token**. A second program that renews breaks the CLI login unless it
  writes the store back under the CLI's lock. Reason enough not to do it.
* [read] Scope needed: `user:sessions:claude_code` (offset 345789551). A normal `/login` asks for
  it. `claude setup-token` and `CLAUDE_CODE_OAUTH_TOKEN` tokens are inference-only (unverified
  that they lack it; the CLI text says such a token "wouldn't reach a background session").
* [read] Organization: the token belongs to one organization, chosen at login. The id comes from
  `CLAUDE_CODE_ORGANIZATION_UUID`, else `oauthAccount.organizationUuid` in `.claude.json`, else
  `GET /api/oauth/profile` (offset 349092401). Managed settings can force it
  (`forceLoginOrgUUID`, `forceLoginMethod`). Organization policy `allow_remote_sessions` can
  refuse cloud sessions; the CLI then answers `policy`.
* [read] `claude auth status --json` is a documented, stable command: `loggedIn`, `authMethod`,
  `apiProvider`, `orgId`, `email`, `loginExpiresAt` (offset 375290323).
* Restricted (SSO/enterprise) accounts: SSO happens in the browser at login; afterwards the CLI
  holds a normal token for that organization. Nothing in the bundle treats them differently,
  except the policy and trusted-device refusals above. (unverified with a real account)

### Desktop app

See "Desktop bundle" at the end.

## Options, ranked

| # | Route | Stability | Terms / secret risk | Gives |
|---|---|---|---|---|
| 1 | **A. CLI control requests** (`list_cloud_sessions` …) | Medium. `@internal`, but it is the desktop host contract and its text plans for old/new CLI versions. Can change without notice. | Low. Neil runs the user's own official CLI as shipped. Neil reads no token. | List, status, parent links, transcript pages, rename/archive. No live stream, no send. |
| 2 | `claude --cloud <id>` attach in a PTY (exists: `CloudCliBackend`) | High. Documented flag. | None. | Follow one session live and send messages. No list. |
| 3 | `claude auth status --json` | High. Documented. | None. | Login state and organization only. |
| 4 | GitHub discovery (today) | High. Public GitHub API. | None. | Sessions with commits on repos the `gh` login sees. Coarse status. |
| 5 | **B. Direct HTTP** with the CLI's token | Low–medium. Private API, no version promise; must copy headers, renewal, device proof. | High. Neil reads a subscription OAuth token and acts as a first-party client; token renewal can break the CLI login; Anthropic's terms limit that token to its own apps. | Everything, with SSE (`watch`, `events/stream`) and send. |
| 6 | Managed Agents API (`/v1/sessions?beta=true`, API key) | High, documented. | None. | A different product: not the user's claude.ai sessions. Not usable. |
| 7 | Remote MCP tools (`list_sessions`, `list_events`) | n/a | n/a | Exist only inside a cloud session. Not reachable from the desktop. |

No documented command prints the cloud session list (the subcommand list of 2.1.336 has none;
`claude agents` manages local background agents). Route A is the closest thing to official.

## Recommendation

1 + 2 + 3 + 4. Route B only as an explicit, off-by-default expert option, or never.

## Design: `[[source]] kind = "cloud_api"`

```toml
[[source]]
id = "cloud-api"
kind = "cloud_api"
every_secs = 60          # list poll; back-off doubles to 30 min on failure
profiles = ["default"]   # default: every profile that has a claude login
include_runs = false     # also list sessions started by scheduled tasks (only_runs)
adopt_max_age_days = 3   # same meaning as cloud_discovery
```

* **Reader.** Per profile, one helper: spawn `claude -p --input-format stream-json
  --output-format stream-json --verbose` with that profile's `CLAUDE_CONFIG_DIR`
  (`profiles.<p>.claude_config_dir` exists) in an empty scratch directory, send
  `list_cloud_sessions` (follow `next_cursor`, cap 5 pages), read the answer, close stdin.
  Never send a `user` message. Timeout 40 s. Pure parsing lives in `neil-core::cloud_api`
  (serde structs with every field optional; unknown status words map to `unknown`).
* **Primary / fallback.** When a profile's `cloud_api` answers `ok`, it owns adoption and state
  for that profile: `cloud_session_id` is the key (same id as the `Claude-Session:` trailer, so
  rows from `cloud_discovery` merge, never double). `cloud_discovery` then only adds
  commit/PR facts (`cloud_activity`, `cloud_pr`) to known rows and stops adopting for that
  profile. When `cloud_api` is `unavailable`, `cloud_discovery` works as today.
* **State map.** `status=archived` → archived (and stale rows are never adopted: fixes "adopts
  stale ones"). `worker_status` working/running → `cloud_busy`; idle → `cloud_idle`;
  `requires_action` or `summary.needs_action` → `cloud_waiting` (new, attention);
  `summary.status_category` completed/review_ready → `cloud_done`/`cloud_pr`; failed →
  `cloud_failed` (new). `parent_session_id` → real `parent_id` (replaces "same branch,
  inferred"); `detached_from_parent_at` clears it. Title from `title`; branch/repo from
  `get_cloud_session` only for new or changed rows.
* **Profiles / organizations.** One login = one organization. A second organization is a second
  profile with its own `claude_config_dir`; rows carry the profile. `cloud_scope` is not needed
  for API rows (the login decides), and stays for the GitHub fallback.
* **Cost.** One process start per profile per poll (unverified: about 1 s CPU, no model usage).
  Idle rule: poll every 60 s while a Neil window is visible or a cloud row is busy, else every
  5 min. Alternative if start cost is high: keep one helper alive per profile and write a
  request per tick. `get_cloud_session` only on change of `last_event_at`. Transcript pages only
  when the user opens the session. No SSE in Route A; live follow of one session is
  `claude --cloud <id>` in the existing PTY backend.
* **Degrade.** Each failure is a named state shown once in Setup status, never a popup loop:
  `claude` missing or too old (no answer / error envelope) → "cloud list needs claude ≥ X";
  `not_signed_in` / `sign_in_expired` → "run `claude` and /login" (Neil never starts a login);
  `policy` / `forbidden` → "your organization turned cloud sessions off"; `provider` (Bedrock,
  Vertex, API key) → not offered; `temporarily_unavailable` / `failed` → back-off. In all cases
  the GitHub fallback keeps running. A CLI update that removes the request gives "no answer":
  same path, so a break is quiet.
* **Side effects.** Read only by default. Neil sends `update_cloud_session` only on a user action
  (archive, rename), never `delete`. `mark_read` / `mark_opened` change what the user's other
  clients show, so Neil does not send them. Nothing is written to any repository, so
  multi-contributor repos see nothing. The helper runs in a scratch directory so it adds no
  project state to real checkouts.
* **Security.** Neil never opens `.credentials.json` or the Keychain item. Titles, recaps and
  summaries are untrusted text from the service ("secrets not masked"): show as plain text, never
  as markup, never pass to a shell or to git without the existing `valid_session_id` / branch
  checks.

## Implementation plan (after the probe confirms Route A)

1. `neil-core::cloud_api`: request/answer types, state map, merge rules with
   `cloud_discovery`; unit tests from recorded, redacted fixtures.
2. `neil-backend::cloud_host`: the helper process (spawn, write request, read answer, timeout,
   kill); stub-CLI tests like `tests/cloud_cli.rs`.
3. `apps/neil-desktop/src/source.rs`: source kind `cloud_api`, poll schedule, back-off,
   per-profile fan-out; config docs and validation.
4. Storage: columns for `worker_status`, `needs_action`, real `parent_id` source
   (`api` vs `inferred`); migration.
5. UI: new states `cloud_waiting`, `cloud_failed`; Setup status row "Cloud sessions (claude
   login)"; guide step that replaces "Try cloud discovery" when the API works.
6. Fallback wiring: `cloud_discovery` stops adopting for profiles served by `cloud_api`.
7. Docs: `CONFIG.md`, `CLOUD_FOLLOW.md`, changelog. Minimum CLI version from the probe.

Steps 1–2 do not touch the files session S15 edits; 3 and 6 do, so they wait for S15.

## What was built (differs from the plan)

* No new storage columns: the state and the event data (`session.cloud_status` with
  `source: "cloud_api"`, `worker`, `connected`, `needs_action`, `category`) hold the facts.
* No `profiles` / `include_runs` keys: every distinct claude login of the profiles is asked.
  Profiles that share a login are routed by `cloud_scope` (same rule as `cloud_discovery`).
* `neil doctor cloud` has a `cloud.api` check per login (a live list request).
* One process start per poll (no keep-alive, no slower idle poll). Not measured yet.
* `cloud_discovery` hand-over is live, per profile, through a shared set of served profiles.
* Not built: Setup status row and guide step, title follow-up after a rename,
  `update_cloud_session` (archive / rename from Neil), transcript reading.

## Open questions (1, 3 and 4 are answered: see "Probe result")

1. Does a plain local `claude -p … stream-json` serve `list_cloud_sessions` (the `Jct` gate), and
   is the envelope as assumed?
2. Does it run with no user message and no usage?
3. Does a restricted-organization login answer `ok`, `policy` or `forbidden`?
4. Are phone-started sessions and sessions on organization repositories in the list?
   Is `parent_session_id` filled for child sessions?
5. Start time and memory of one helper call (decides spawn-per-poll or keep-alive).
6. Since which CLI version do the requests exist? (Minimum version for Neil.)
7. Is use of this `@internal` channel by a third-party host acceptable to Anthropic? It is not
   documented. Ask, or accept that it may break.

## Probe

`scripts/probe-cloud-api.sh` runs locally and prints only structure (status codes, field names,
counts, status words): no token, title, repository or content.

```sh
bash scripts/probe-cloud-api.sh                 # Route A only: reads no token
bash scripts/probe-cloud-api.sh --http          # also Route B, GET only (reads the CLI token locally)
bash scripts/probe-cloud-api.sh --profile-dir ~/.claude-work   # another login / organization
```

Tested here only against a stub CLI (the real CLI was not run and no login was used).

## Desktop bundle

Package: `claude-desktop_18.19841.1_amd64.deb` from the official apt repository
`https://downloads.claude.ai/claude-desktop/apt/stable` (linked from
`code.claude.com/docs/en/desktop-linux`), sha256
`e286a4897154b8703ff3ff82cba09a40cf9ec8a8097064b06a15cea9f4e24959`. Read by a helper agent,
static only, nothing run. `F` = `.vite/build/index.chunk-FTNmtlUY.js` inside
`usr/lib/claude-desktop/resources/app.asar`; `F@n` is a character offset in that one-line file.

* [read] Same API family: path constants `/v1/code/sessions`, `/v1/code/sessions/watch`
  (F@1343961), `/v1/code/triggers`, `/v1/code/sessions/{id}/files`.
* [read] Two auth ways. (1) Cookie: calls to the `https://claude.ai` origin
  (`/v1/code/sessions/{id}/events`, `/v1/code/sessions/watch` with `X-Ccr-Device-Stream: true`)
  carry no `Authorization` header and use the web login of the app's browser session.
  (2) OAuth bearer on `https://api.anthropic.com`: the app turns the `sessionKey` cookie into an
  OAuth token (`POST /v1/oauth/{org}/authorize`, PKCE, then `/v1/oauth/token`, F@3267326,
  F@3262543) with the **same client id as the CLI** (`9d1c250a-…`, F@3236213) and scope
  `user:sessions:claude_code` added (F@3240804). Stored encrypted with Electron `safeStorage`
  under `oauth:tokenCacheV2` (F@3279898). Neil cannot and must not read that store.
* [read] Organization: header `x-organization-uuid`, value from the `lastActiveOrg` cookie
  (F@3256740); the OAuth authorize call names the organization in path and body. So the desktop
  app can change organization by cookie; the CLI is fixed to its login's organization.
* [read] The session list itself is drawn by the page loaded from claude.ai, not by code in the
  package. The only list call in the package is a cookie `fetch("/v1/code/sessions?tags=…
  &statuses=active&statuses=paused&limit=50")` in `resources/frame/shell/chunk-DDXjswbz.js@3449`.
  This also shows list filters `tags` and `statuses` (repeatable).
* [read] The app does not embed the CLI: it downloads it from
  `https://downloads.claude.ai/claude-code-releases` (manifest at F@288594, SDK wrapper 0.3.334)
  and registers itself as a Remote Control bridge host (`/v1/environments/bridge`, F@6599707).
* (unverified) Whether the desktop app sends `list_cloud_sessions` to that CLI. The helper did
  not search for it. It does not change the recommendation: the request is in the public CLI.

What this means for Neil: the desktop app's own way (web cookie, or a token made from it) is not
open to a third-party program. The CLI way (Route A) is.
