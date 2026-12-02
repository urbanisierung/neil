# Config reference (`neil.toml`)

Unknown keys are rejected. Keys named like `token|secret|password|api_key` are rejected anywhere (secrets come from stdin/keychain only). `neil config check` reports every error as `path: message`.

| Section | Keys |
|---|---|
| `[global]` | `data_dir` (sqlite lives here), `max_concurrent_sessions` (FIFO beyond), `claude_bin`, `default_environment`, `default_profile` (required with > 1 profile) |
| `[backup]` | `dir` (absolute or `~/…`; default `<data_dir>/backups`), `keep` (rotation, default 7, ≥1), `interval_secs` (0 = off). Layers can only narrow: a later layer cannot introduce or move it. See [BACKUP.md](BACKUP.md) |
| `[light]` | `rank` — permutation of `red blue yellow unknown pending green grey`, worst → best |
| `[thresholds]` | `watchdog_secs` (no VT change ⇒ `vt.stall`), `context_warn_pct`, `poll_secs`, `auto_archive_after_secs` |
| `[overlay]` | `allow` ⊆ `pin mute note snooze` |
| `[prompts]` | `base`, `layers` (`base < environment < repo < task`) |
| `[[environments]]` | `id`, `cloud_env_id`, `prompt` |
| `[[repos]]` | `slug`, `environment`, `match` (globs), `prompt`, `policy` (`keelstack\|bosun\|none`), `[repos.review_flow]` `steps`, `reviewers`, `auto_merge` |
| `[[source]]` | `id`, `kind` (`github_pr` active; others v0.4), `every_secs` |
| `[[state]]` | `name`, `light`, `enter`, `exit` (CEL; first matching `enter` wins, top-down) |
| `[flow.<name>]` | `stages`, `stage.<s>.when`, `[[flow.<name>.problems]]` `name`, `when`, `light` |
| `[[attention]]` | `name`, `when`, `priority`, `notify` |
| `[[queue]]` | `name`, `filter`, `order` (`oldest\|newest\|priority`) |
| `[group.<id>]` | `by` (`repo\|environment\|state\|light\|parent\|profile`), `title`, `order` |
| `[surface.web]` / `[surface.remote]` | `enabled`, `port` (web; always 127.0.0.1), `fields`, `verbs` ⊆ compiled ceiling |
| `[[web.view]]` | `id`, `title`, `queue` |
| `[[bind]]` | `key` (e.g. `ctrl+shift+c`), `action` (`next_needs_me toggle_unread answer_yes answer_no answer_enter line_input compact toggle_archived select_up select_down cancel open_wizard:<id>`) |
| `[[wizard]]` | `id`, `key`, `steps` (`ask`, `kind` = `choice\|text`, `from` = `repos\|environments\|queues\|locations`; `ask = "where"` (`local\|cloud`) and `ask = "dir"` (a local working directory), see [LOCAL.md](LOCAL.md)), `run = "spawn"` |
| `[write.<name>]` | `shape` (compiled shape name), `verify` |
| `[profiles.<name>]` | `label`, `claude_bin`, `claude_config_dir`, `home`, `data_dir`, `default_environment`, `environments`, `repos`, `work_dirs`, `notify` (`os\|slack`), `default_location` (`cloud\|local`), `permission_mode`, `local_env` — see [PROFILES.md](PROFILES.md) and [LOCAL.md](LOCAL.md). Names: `[a-z0-9][a-z0-9_-]{0,31}`, no consecutive `-`/`_`, unique after `-` → `_` (env overrides are `<VAR>__<PROFILE>`). A session inherits only an allowlist of Neil's environment (PROFILES.md, "What a session inherits") |
| `[integrations.narro]` | `enabled` (default off), `bin` (the `narro` CLI; fixed by the first layer), `allowed_hosts` (exact or `*.domain.tld`; empty ⇒ none), `viewport` (`WxH`), `timeout_secs` (5–900, per command). Later layers can only disable, intersect hosts, shorten the timeout; they cannot introduce it. See [NARRO.md](NARRO.md) |
| `[bridges.slack]` | `enabled`, `mode` (`webhook\|socket`), `channel`, `allowed_user_ids` (Slack user ids whose replies are accepted; empty ⇒ all inbound denied) |
| `[bridges.slack_threads]` | `enabled`, `claude_user_id`, `channels`, `credential` (`keychain:<name>` / `env:<VAR>`; `<VAR>__<PROFILE>` outside `default`), `poll_secs` (≥15), `lookback_hours`, `workspace_host` — see [Slack threads](SLACK_THREADS.md); narrows like `[bridges.slack]` (channels intersect, slower poll wins) |
| `[notify]` | `enabled`, `only_when_unfocused`, `dedupe_secs`, `max_per_minute`, `urgency`, `sound`, `sound_name`, `sound_file`, `[notify.quiet]` `start end utc_offset_minutes allow_critical`, `[notify.kinds.<kind>]` `enabled sound sound_name sound_file urgency`, `[notify.rules]` rule → kind; see NOTIFICATIONS.md |

Layering (`/etc` → `~/.config` → `./neil.toml` → `--config`; later layers may only narrow): surfaces stay enabled only if every layer enables them; `[write.*]` entries survive only if identical in the earlier layer; `[[repos]]` merge per slug — `policy` may only stay or drop to `none`, `auto_merge` = earlier ∧ later, slugs new in a later layer get `none`/no auto-merge; `claude_bin` is fixed by the first layer that sets it; `[bridges.slack]` can only be narrowed — a later layer cannot introduce it (put it in your user config), `enabled` = earlier ∧ later, `mode` may drop socket → webhook but never upgrade (omitted ⇒ kept), `channel` is fixed by the first layer that sets it, `allowed_user_ids` intersect; omitting the section keeps the earlier one.

Web surface: requests must carry `Host: 127.0.0.1:<port>` or `localhost:<port>`; a POST with an `Origin` must be same-origin. Every request also needs this launch's random token (new on each start, never written to disk or the log); without it the answer is `401`. At start Neil prints `neil: open the web surface at http://127.0.0.1:<port>/auth/<token>` once on stderr: opening it sets an `HttpOnly; SameSite=Strict` cookie `neil_token_<port>` and redirects to `/`, a list of the `[[web.view]]` pages. Scripts send the token as the `X-Neil-Token` header instead. `POST /api/answer` needs `{id, answer, guard}` where `guard` is the single-use nonce from `GET /api/guard/{id}` (response `{guard, session_id, state, expires_in_secs}`); the server keeps the guard itself, so a nonce is refused (`409`) once used, after 30 s, or if unknown. Responses carry `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and a `default-src 'none'; style-src 'self'` content security policy (the one stylesheet, `/assets/web.css`, is same-origin and needs the token like every route).

Compiled ceiling (config may only narrow): verbs `view answer send_line compact archive spawn terminate`; fields `id title light state repo unread pinned`; write shapes = `neil_runner::Shape::NAMES`.

Registered CLI tools live in a separate file, `tools.toml` (`neil tools …`): see [TOOLS.md](TOOLS.md).
