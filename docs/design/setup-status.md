# Setup status: one checklist for the GUI, `neil init` and `neil doctor`

Status: implemented. User guide: [../ONBOARDING.md](../ONBOARDING.md). Extends [onboarding.md](onboarding.md) (D1–D12 stay valid).

## Goal

`neil.toml` never has to be written by hand. Setup works on an empty, partial or invalid
config: it detects what is present and valid, asks only for what is missing or broken, and
never overwrites an existing value or comment. Each step saves at once and applies without a
restart.

## Inventory (what setup must cover)

Nothing in `neil.toml` is required by the parser. Required to start any session: the Claude
program and a Claude login. Everything else is per feature or optional.

| Area | Keys | Class |
|---|---|---|
| Config file | the whole file parses and validates | Required (else safe mode) |
| Claude | `global.claude_bin`, `profiles.<p>.claude_bin`, login in `claude_config_dir` | Required |
| Profiles | `profiles.<p>.{label,default_location,default_agent,claude_config_dir}`, `global.default_profile` (required when >1 profile) | Optional; `default_profile` conditional |
| Local sessions | `profiles.<p>.work_dirs` (must exist, absolute or `~/`), `permission_mode` | Feature: local |
| opencode | `global.opencode_bin` / `profiles.<p>.opencode_bin`; needs `default_location = "local"` | Feature: opencode |
| Repos | `[[repos]] slug, path` (path = local checkout, `find_checkout`) | Feature: repos / local |
| GitHub | `gh` on PATH and logged in; `[[source]] kind = "github_pr"` | Feature: github |
| Narro | `[integrations.narro]` | Feature: narro (managed in the hub, Ctrl+,) |
| Notifications | `[notify]`, `profiles.<p>.notify` (only `os`) | Optional |
| Keybindings | `[[bind]]` overriding a default chord | Optional (warning) |
| Web, backup, rules, queues | `surface.web`, `backup`, `state`, `flow`, … | Optional / advanced (file only) |

## Model (`neil_core::onboard::status`, pure)

```
evaluate(&Inputs) -> Checklist
Inputs   { file: Option<(path, text)>, problems: &[Located], cfg: Option<&Config>,
           det: &Detected, state: &State, key_conflicts: &[String] }
Checklist{ items: Vec<Item> }        // ordered by Page, then importance
Item     { id: &'static str, page: Page, need: Need, state: ItemState,
           title, detail, fix: Option<Fix> }
Page     = Config | Profiles | Agents | WorkDirs | Repos | Integrations | Notify | Keys | Review
Need     = Required | Feature(Feature) | Optional
ItemState= Done | Missing | Broken | Optional (not set up, fine) | Skipped | Blocked (config broken)
Fix      = Edit{label, edits} | Command(String) | Page(Page) | Hub | OpenFile{path,line}
```

* `cfg` is the parsed config even when validation failed; only a parse failure leaves it
  `None`, and items that need it are `Blocked`.
* Each validation/parse problem is one `Config` item. Known problems carry an `Edit` repair
  (unknown key → remove it; `profiles.<p>.notify = ["slack"]` → drop `slack`; a key of a
  removed section → remove). `default_profile` missing → `Page(Profiles)`. Others →
  `OpenFile` at the line.
* `workdirs.set` is `Required` once a local profile has no work folder (local sessions cannot start without one).
* `Checklist::first_attention()` = first page with such an item; the automatic opening lands there.
* `Checklist::needs_attention()` = any `Required` item `Missing|Broken` or any `Broken` item.
  The GUI opens setup automatically on first run and whenever this is true.

## Writing

`write::render` gains `Edits::remove` (dotted paths, `repos[i]` allowed) and a repair mode:
the result may stay invalid if it has no problem the input did not have. Every step writes
through `render` (toml_edit, comments and unknown keys kept) and `write` (`.bak`, tmp+rename).
Existing values are prefilled, never replaced unless the user changed them on that step.

## Applying without restart

A pure `config::hot::classify(old, new)` says whether a change only touches keys the running
app can swap in place (profiles, repos, environments, default profile/env, agent programs,
notify). The orchestrator and the GUI handle swap the config (and the gate and rules built
from it) for those; anything else keeps the existing "restart needed" note.

## Surfaces

* GUI: setup overlay with a rail of pages (state per page), one page per `Page`, Back/Next,
  `s` skip for optional pages, keyboard first. Opens on first run, when attention is needed
  (also from safe mode), from the palette "Setup", and from a "Setup incomplete" badge.
* `neil doctor`: prints the same checklist (plus its existing machine checks), exit code 1
  when attention is needed.
* `neil init`: walks the same pages in the terminal, saving per page.

### CLI behaviour (implemented)

* `neil doctor` prints the checklist grouped by page (marker, id, title, detail, `fix:`),
  then a `Machine` block (data dir, build features, layers, integrations). `--json` keeps
  the legacy check rows and adds one `kind = "setup"` row per item (`page`, `need`,
  `state`, `fix`, `fix_text`). Exit 1 when `needs_attention()` or a machine check failed.
* `neil init` (interactive) asks only pages with something missing or broken, in page
  order, saving each page at once; every page on a first run (no file) or with `--all`;
  `--step` takes a step or a page name. With nothing open it prints "nothing to ask" and
  exits 0 without needing a terminal.
* `neil init --yes` first applies safe `Fix::Edit` repairs to an existing file (comments
  kept, `.bak` written) and exits 0 if it repaired; otherwise the old rules hold (exit 3 for
  a valid existing file without `--merge`/`--force`). A file that does not parse and has no
  repair still exits 2.
