# 10 Lane tui8-look: handoff (2026-12-11)

Branch `stage/tui8-look`. Scope: [`10-eval-r3-plan.md`](10-eval-r3-plan.md) section 2.1
(E2, E4, V5, V6, V7). Demo data only.

## Shipped

| Item | Where | Notes |
|---|---|---|
| E2 Settings never empty | `views/lens/settings.rs` | `Open` builds the model from `Data::default()`; values read `…` until `Loaded`; a failed or missing load sets `State::fail` (danger line, `r` retries, header "could not read"). Tests: no loader, failing loader (and `r` recovers), reading. |
| Cause of "Settings opens empty" | same | Not reproduced in a live run (no real hub in this container). Reproduced in tests: with no `AppHandle` job runner or a loader that answers `None`, `load()` only set a message, `Loaded` never came, and the model stayed `Model::default()` (no sections), so the pane showed only the three action rows. The model is now never empty; the failure is visible. |
| "Bridges" | `config/docs.rs`, `DEFS` | `bridges.slack`, `bridges.slack_threads`: opaque, read-only view of the removed keys (kept so an old file shows them). |
| "This device" | `neil-ui/src/prefs.rs` (`DEVICE`, `Prefs::device_get/device_set`), `settings.rs` (`DEVICE_DOCS`, `set_device`) | Five rows of `ui-prefs.toml`: theme, auto_advance, send_delay_s, group_by, intro. Read and written on jobs (`prefs::load` / `prefs::save`), through the prefs writer, never the config writer; title says "not synced". Existing prefs not shown here are kept on write. |
| Schema guard | `tests/settings.rs` | Every top-level key and each key one level down of `docs/neil.schema.json` has a row, a `FIELDS` entry or an `EXEMPT` reason. |
| E4 colours | `ui/theme.rs` (`Tone`, `merged()`), `views/status.rs`, `ui/tree.rs` | Purple `#a371f7` / `#8250df`, 256: 141 / 98, 16: magenta, `NO_COLOR`: none. `Cell` is now `(&str, Tone)`; `Tone::Role(Role)` or `Tone::Merged`, so no kit patch. Idle is `Muted`. `‼` needs-me (red), `?` waiting (yellow), `▲` stuck, `◆` ready, `●` flowing. Marks, subscription states and the grant glyph (`status::mark/subscription/grant`) are in the one table; Stage heads and triage call `status::mark`. Triage's flowing mark was `▶`, it is `●` now (as the table in E4). Unit test: no two states of one column share a glyph. |
| PRs lens state column | `views/lens/prs.rs` | Rows draw state, CI, review, merge from the lanes' cache (`status_cache.pr`, by row key); unknown rows show `…···`. |
| V5 | `lanes/mod.rs` (`State::fail`, `status_err`), `lanes/view.rs` | Errors in `danger`, results `muted`. Only the sites in `lanes/mod.rs` call `fail`; `local.rs`, `picker.rs`, `profiles.rs` still assign `status` (muted) and may call `app.lanes.fail(..)` for errors. |
| V7 | `views/status.rs::headline`, `lanes/view.rs` | First Details line: "Blocked by: CI failing, changes requested, conflicts" or "Ready to merge". |
| V6 | `lanes/mod.rs` (`Msg::Zoom`, `State::zoom`), `lanes/view.rs`, `keys::lanes` | `z` (not in terminal focus) gives the focused lane the full width; `z` or `Esc` returns. Hint rows added to Projects and Activities. |

## Cut

- V7 `O` (open the failing check): `PrLink` (`neil-ui/src/model.rs`) has no checks address and `PrCheck` has no URL; a builder in `neil_ui` is outside this lane. `o` opens the PR as before.
- Size gate (`scripts/size-gate.sh`) and `scripts/tui-probe.sh` were not run here (release build too heavy for the disk allowance); no new dependency, about 600 lines.

## Facts for the other lanes

- keys: the Settings hint line (`hints()`) and the lanes footers are unchanged apart from the new `z` rows.
- grants: use `views::status::grant(utf8)`.
- Snapshots regenerated: all with a status column or Settings sections (`lanes_status`, `settings`, `stage`, `lens`).

## Kit gaps

None new. (A kit role for "merged" would remove `Tone`.)
