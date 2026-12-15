# Discoverability, "Configure with Claude", user-level config

Status: design + implementation slices 1-5 (see "Delivery"; slice 5, Configure with Claude, is built: snapshot/diff/undo in `neil_core::onboard::snapshot`, session start in `neil_ui::configure`; real `claude` spawn not exercised in CI). Extends
[setup-status.md](setup-status.md) and [onboarding.md](onboarding.md); does not change the
narrowing rules in [../CONFIG.md](../CONFIG.md) or [../SECURITY.md](../SECURITY.md).
Source/subscription semantics are owned by the sources work; this doc only *lists* sources.

## Goals

1. **What can I do.** One in-app overview of every capability with a one-line explanation,
   its current status, where its settings come from, and one action (set up, create, edit,
   docs). Built from a single registry; a test fails when a config section or CLI command has
   no entry.
2. **Configure with Claude.** From the overview (globally or per item) start a local Claude
   session in the config folder with a generated prompt (schema, docs, target file, rules).
   The user says what they want in plain words; Claude edits the TOML; Neil validates,
   hot-reloads, shows the diff and offers undo.
3. **User-level config for everything.** Every kind of config (settings, rules, sources,
   notifications, workflows, tools, plugins) can live at user level. The layer order is
   documented, tested, and the UI shows the origin of each item.

## 1. Capability registry (`neil_core::capabilities`, pure)

```rust
pub struct Capability {
    pub id: &'static str,              // "sessions.local", "rules.attention", ...
    pub title: &'static str,           // "Local sessions"
    pub summary: &'static str,         // ≤ 90 chars, plain English (same rule as FieldDoc)
    pub category: Category,            // Sessions | Workflows | Rules | Sources | Notify |
                                       // Integrations | Profiles | Keyboard | Web | Cli | Data
    pub sections: &'static [&'static str], // top-level config keys it owns ("attention", "queue")
    pub files: &'static [ConfigFile],  // NeilToml | Workflows | Tools | Plugins | Onboarding
    pub commands: &'static [&'static str], // CLI subcommands ("wf", "config explain")
    pub docs: &'static str,            // "docs/WORKFLOWS.md"
    pub setup: Option<Page>,           // onboarding page that configures it, if any
    pub primary: Act,                  // OpenSetup(Page) | OpenIntegrations | Create(kind) |
                                       // EditFile(ConfigFile) | Docs | Palette(&str)
}
pub enum Status { Ready, Default, NeedsSetup(String), Off, Unavailable(String) }
pub fn status(c: &Capability, ctx: &Ctx) -> Status   // Ctx = cfg + Checklist + counts
pub static ALL: &[Capability];
```

* **Status** reuses `onboard::status::Checklist::page_state` where a `setup` page exists;
  otherwise: "items defined" (`Ready`, with a count, e.g. "3 workflows, 1 untrusted"),
  "built-ins only" (`Default`), "disabled" (`Off`, e.g. web surface), or missing program
  (`Unavailable`, e.g. `gh`, `narro`). Never shows a secret value; only "set"/"not set".
* **Coverage tests** (`crates/neil-core/tests/capabilities.rs`,
  `apps/neil-desktop/tests/capabilities_cli.rs`):
  - every top-level key of `Config` (walked from the serialized default plus
    `docs::FIELDS`, the same walk `config_docs.rs` uses) is in some `sections`;
  - every clap subcommand path (`CommandFactory`) is in some `commands`;
  - ids unique, summaries ≤ 90 chars, every `docs` path exists, every `setup` page is used.
  A new section or command without an entry fails CI.
* **Surfaces**: `neil capabilities [--json]` (CLI), the GUI view, and the docs table
  (`docs/CAPABILITIES.md`, generated, kept current by a test like `config-docs`).

### GUI view ("What can I do")

* Reached from: palette "What can I do", the setup summary's last page ("See everything Neil
  can do"), the help overlay (`?`) footer link, and **`Ctrl+Shift+H`** (free today; bindable
  as `open_capabilities`).
* Layout: grouped by category; each row = title, summary, status chip (colour + word, never
  colour alone), origin chip (`user` / `project` / `system` / `default`, see §3), primary action
  button, and "Configure with Claude". Filter box; `Enter` runs the primary action.
* Rows are data from `capabilities::ALL`; the view has no per-feature code.

## 2. Configure with Claude

### Exports Claude can read

* `neil config schema [--format md|json]`: every key from `docs::FIELDS` (path, summary,
  default, tier) plus the layer rules, the `CWD_ALLOWED` list, the secret-key ban and the
  workflow file format pointer. JSON is stable for tools.
* `neil config prompt [--item ID] [--file PATH]`: prints the generated prompt (below). Useful
  outside the GUI: `claude "$(neil config prompt --item rules.attention)"`.

### Prompt (generated, `neil_core::capabilities::claude_prompt`)

```
You are editing Neil's configuration. Target file: <abs path> (<layer>).
Goal: <capability title> — <summary>   (omitted for the global action)
Rules: edit only <target file> (and files under <config dir>/workflows for workflows);
keep comments; never write tokens/passwords/API keys (use `neil secret set`);
after editing run `neil config check <file>` and fix every error.
Schema: <output of `neil config schema --format md`, filtered to the item's sections>
Current effective values and their origin: <`neil config explain` for those sections, values
of secret-like keys replaced by "set">
```

The prompt contains no secret values: it is built from docs + effective config, passed
through the process-wide redactor (`neil_runner` redact) before it leaves Neil.

### Flow

1. Action → snapshot the target file (`<file>.bak`, same helper the setup writer uses) and
   remember its sha256.
2. Spawn a **local** session (existing spawn path, `where = local`, `dir = config dir`,
   agent `claude`, active profile, `permission_mode` = profile's, default `default` so Claude
   asks before each edit), titled "Configure: <item>", with the prompt as the task.
3. The config watcher already reloads on change. When the target hash differs from the
   snapshot: validate; on success show a toast "Config changed by Claude — View diff · Undo";
   on failure the existing safe-mode banner appears with the same Undo.
4. Diff = unified line diff of snapshot vs. current (secret-like values masked). Undo restores
   the snapshot atomically (write temp + rename) and reloads.
5. Keys that need a restart (CONFIG.md "Changes while Neil runs") are named in the toast.

Repository files: the action targets the **user** file by default; a project `./neil.toml`
is offered only for items in `CWD_ALLOWED` (display settings only; no `notify`, `attention`, subscriptions); repository workflows are not loaded.

## 3. User-level config and origin

### Current state (audit)

| Kind | User level | Project level | Notes |
|---|---|---|---|
| `neil.toml` (all settings, rules, sources, notify, profiles, …) | `~/.config/neil/neil.toml` (XDG / `%APPDATA%`), full trust | `./neil.toml`, only `CWD_ALLOWED` | already complete |
| Workflows | `~/.neil/workflows/*.toml` | — (`<repo>/.neil/workflows` is not loaded; named in a warning) | done: `<config dir>/workflows` |
| Tools | `~/.config/neil/tools.toml` | — | ok |
| Plugins | `<data_dir>/plugins` | — | user data dir; ok |
| Onboarding state | `<config dir>/onboarding.toml` | — | ok |

### Decisions

* **Merge order** (unchanged, now tested end to end and shown in the UI):
  `default < /etc (system) < user < ./neil.toml (project, restricted) < $NEIL_CONFIG <
  --config`. Later layers narrow (surfaces AND, writes identical, repos merge per slug,
  `claude_bin` first wins). List items merge by key (`repos.slug`, `source.id`, `profiles.<p>`,
  `environments.id`, `wizard.id`, `bind.key`); `state` / `attention` / `queue` lists are
  replaced as a whole by the last layer that defines any (current behaviour, documented).
* **Workflows**: add `<config dir>/workflows` (`~/.config/neil/workflows`, `%APPDATA%\neil\
  workflows`) as a user dir; `~/.neil/workflows` keeps working. Both are `Origin::User`; on a
  name clash the config-dir file wins, and `neil wf list` names the shadowed file.
* **Repositories change display settings only** (decided): `CWD_ALLOWED` drops `notify.*` and
  `attention.*`; `<repo>/.neil/workflows` and `<repo>/.neil/subscriptions.toml` are not loaded.
  Each is named in `neil doctor` (`warn local`) and the window banner with where to move it.
* **Origin** (`neil_core::config::origin`): from the raw layer tables compute, for each item
  key above and each scalar key, the last layer that set it → `Layer { System, User, Project,
  Env, Explicit, Default }` + path. Exposed on `Loaded::origins`; used by `neil config
  explain`, the capabilities view, the setup pages and the repos/profiles lists. A project key
  that was ignored shows "ignored (project)".

## Delivery (TDD slices, each green on fmt/clippy/tests before push)

1. Core registry + coverage tests + `neil capabilities` + generated `docs/CAPABILITIES.md`.
2. Config origin + merge tests; workflows config-dir user path.
3. `neil config schema` / `neil config prompt` (redacted) + tests.
4. GUI: capabilities view, palette/shortcut/help/setup-end entries.
5. GUI: Configure-with-Claude spawn, snapshot, diff toast, undo.

## Open decisions

* Decided: both. `Ctrl+Shift+H` stays; the `?` overlay has a "What can I do" tab (Tab key).
* Decided: Configure-with-Claude keeps the profile's permission mode (ask before edits); no override (tested). Earlier open question: ask vs. `acceptEdits` limited to
  the config dir.
* Decided: a project `./neil.toml` is never allowed more than display keys.
