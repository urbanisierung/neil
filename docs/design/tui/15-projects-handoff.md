# 15 Projects: handoff (lane tui14-projects, part 1, 2026-12-12)

Claude Code Projects (claude.ai/code) have no public API or CLI. Part 1 is links the user
declares; nothing is read from claude.ai, no token, no compliance API.

## Done

| Item | Where |
|---|---|
| `[[project]]` (`ProjectEntry`: `name`, `url`, `repos`, `dirs`), unknown keys refused (`deny_unknown_fields`) | `neil-core` `config/schema.rs` |
| Checks: name, https `claude.ai/code/…` link, repo slugs, folders, unique name | `neil-core` `claude_projects.rs`, `config/validate.rs` (`project[i].field`) |
| User layer only: not in `CWD_ALLOWED` (ignored with the usual note); `merge_narrowing` keeps the first layer's | `config/narrow.rs`, test `cwd_layer.rs` |
| Link check, one place | `claude_ai::check_project_url` / `project_url`; `ClaudeLink::project`; `BrowserLink::Claude` accepts it in `checked_url` (`is_claude_ai_url` stays strict) |
| Match by repo or folder (whole path parts) | `ProjectEntry::matches`, `claude_projects::of_session`; the board sets `TreeNode::project` (name only) |
| Left column grouping and fold | `neil-tui` `views/left.rs` (`Kind::Claude`, `split_projects`) |
| Palette rows and filter | `neil-ui` `stage/menu.rs` (`Target::ProjectOpen`, `Target::ProjectFilter`), `UiState::project_filter` |
| `!` palette `project:<name>` | `views/lanes/commands.rs` (`split_project`) |
| `neil doctor` | `apps/neil-desktop/src/doctor.rs` (`project_checks`) |
| Docs, schema, capability `sessions.claude_projects`, demo (Widgets / acme/widgets) | `docs/PROJECTS.md`, `CONFIG.md`, `neil.schema.json`, `CAPABILITIES.md`, `demo.rs` |

## Decisions for part 2 (project threads)

- A declared project is **config, not a database row**. The existing local `project` table
  (`neil project …`) is a different thing; the names clash, so code says `claude_projects` and
  `Kind::Claude`. Do not merge them.
- Matching is by the first project in file order; only root sessions group (children follow).
- `url` is checked by shape only: 1-3 segments after `/code/`. Real project URLs were not
  seen; if the real shape is known, tighten `check_project_url`, nothing else.
- Recognising a claude.ai/code session URL as belonging to a project is not done.
  `claude_ai::find_session_ids` and `is_claude_ai_url` are unchanged.
- A link kind `project` would need a migration. Next free number: 0033. Part 1 needed none.
- The filter is `UiState::project_filter`, applied in the Left column only (not the Stage
  queue or the lanes). It is not stored across runs.

## Not done

- Filter in the lanes lists and the Stage queue (only the Left column and the `!` palette).
- No key for "open project" outside `Ctrl+K`.
