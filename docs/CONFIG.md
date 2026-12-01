# Config reference (`neil.toml`)

Unknown keys are rejected. Keys named like `token|secret|password|api_key` are rejected anywhere (secrets come from stdin/keychain only). `neil config check` reports every error as `path: message`.

| Section | Keys |
|---|---|
| `[global]` | `data_dir` (sqlite lives here), `max_concurrent_sessions` (FIFO beyond), `claude_bin`, `default_environment` |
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
| `[group.<id>]` | `by` (`repo\|environment\|state\|light\|parent`), `title`, `order` |
| `[surface.web]` / `[surface.remote]` | `enabled`, `port` (web; always 127.0.0.1), `fields`, `verbs` ⊆ compiled ceiling |
| `[[web.view]]` | `id`, `title`, `queue` |
| `[[bind]]` | `key` (e.g. `ctrl+shift+c`), `action` (`next_needs_me toggle_unread answer_yes answer_no answer_enter line_input compact toggle_archived select_up select_down cancel open_wizard:<id>`) |
| `[[wizard]]` | `id`, `key`, `steps` (`ask`, `kind` = `choice\|text`, `from` = `repos\|environments\|queues`), `run = "spawn"` |
| `[write.<name>]` | `shape` (compiled shape name), `verify` |
| `[bridges.slack]` | `enabled`, `mode` (`webhook\|socket`), `channel` |

Compiled ceiling (config may only narrow): verbs `view answer send_line compact archive spawn terminate`; fields `id title light state repo unread pinned`; write shapes = `neil_runner::Shape::NAMES`.
