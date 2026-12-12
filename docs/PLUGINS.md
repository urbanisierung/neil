# Plugins

Plugins add behaviour to neil without a fork: react to session events, add palette
commands, read the fleet, post notices and inbox items, contribute attention rules and
workflow step kinds. With API v2 they also **connect outside systems** (Linear, Jira, CI,
PagerDuty, …): poll an HTTPS API, keep a cursor, and add their own events to the Feed. They
run as sandboxed WebAssembly components, off the UI and orchestrator paths, and they never
write to a session.

## Choice of technology

| | WASM components (wasmtime + WIT) | Native dylibs | Out-of-process (IPC) |
|---|---|---|---|
| Speed | Cranelift native code, AOT compiled and cached; ~0.6 µs per event end to end | Fastest (plain call) | ~10–100 µs per event (serialize + context switch) |
| Isolation | Memory-safe sandbox, no ambient authority, fuel + wall-clock limits | None: a bug crashes neil, can read any memory (keys, tokens) | Process boundary, but full OS access unless sandboxed per OS |
| ABI | Stable, typed (WIT); one API version field | Unstable Rust ABI or hand-written C ABI, `unsafe` | Own protocol to version |
| Builds | One `.wasm` runs on Linux, macOS and Windows | One build per OS × arch × neil version | One build per OS × arch |
| Languages | Rust, C/C++, Go, JS, Python, … (anything with a component toolchain) | C ABI languages | Any |
| Cost | wasmtime adds build time and ~10 MB to the binary | None | Process management |

**Decision: WASM components via wasmtime** are the default. They are the only option that
keeps plugins away from secrets and the write path *and* adds no measurable cost to the
hot path. Native dylibs would let any plugin bypass the safety invariants (see
[SECURITY.md](SECURITY.md)), and out-of-process plugins cost one to two orders of
magnitude more per event and need per-OS sandboxing to be as safe.

## How it works

```
orchestrator ──bus──▶ forward task ──try_send──▶ [bounded queue] ──▶ plugin thread ──▶ wasm (fuel + epoch deadline)
                         (never blocks)                                     │
GUI palette ─────────────try_send────────────────────────────────────────────┘
                                                                            ▼
app ◀── effects (redacted, cut, rate limited): notice · inbox item · write request · log
```

- **One engine, one thread per plugin.** A slow plugin cannot delay another plugin or the
  app. The app only does a non-blocking `try_send`; a full queue drops the job and counts
  it (`Stats::dropped`).
- **Budgets per call.** `on-event`: 20 ms wall clock (epoch deadline, 1 ms ticks) and
  50 M fuel. `on-command` / `run-step`: 2 s and 2 G fuel. Each plugin instance gets one
  linear memory of at most 64 MiB (the total), at most 4 tables of at most 10 000 slots
  each and at most 4 core instances; a `memory.grow` / `table.grow` past a limit traps
  (the guest never gets -1 back to retry in smaller steps). A trap or overrun discards the
  instance (a fresh one is built for the next call); 3 failures in a row suspend the
  plugin until neil restarts (a desktop notice says so).
- **Instantiation runs on the plugin's thread**, after the epoch ticker has started, under
  the same fuel and wall-clock budget as `on-command`; starting neil never runs plugin
  code on the caller's thread.
- **Precompiled `.cwasm` only.** The runtime has no compiler: it loads `plugin.cwasm`
  (written by `neil-plugin-compile`, see "Building without the compiler" below) and never
  compiles a `.wasm` itself. The `.cwasm` is loaded only if its `plugin.cwasm.key` matches:
  component sha256, the engine's compatibility hash and the cache file's own sha256.
  Loading compiled code runs it natively, so it is also used only when it is private to
  the user (Unix): the plugin directory is owned by the user and not group/world-writable
  (`install` creates it 0700; a looser directory owned by the user is tightened to 0700),
  and `plugin.cwasm` / `plugin.cwasm.key` are regular files (symlinks are not followed)
  owned by the user and not group/world-writable (they are written 0600). A missing,
  stale or untrusted `.cwasm` makes the plugin fail to load with the error described
  below. (Only a build with the `compile` feature, such as this crate's tests, compiles
  and refreshes the cache itself.)
- **Empty WASI context.** No preopened directories, no environment, no arguments, no
  sockets; stdout/stderr go nowhere. The only way out is the `host` interface below.
- **Plugin output is untrusted.** Every string a plugin hands back has its control
  characters removed (except newline and tab; before redaction, so they cannot split a
  secret), is passed through the redactor, cut (titles 140, bodies 1000, log lines and
  errors 512, `run-step` answers 65 536 chars) and rate limited per minute (notices 10,
  inbox 30, write requests 5, log 60).
- **Nothing on the hot path calls a plugin.** Palette entries come from the manifest; the
  fleet snapshot a plugin reads is refreshed every 2 s off the hot path (pointer swap);
  event filtering (`wants`) is a string compare.

## Capabilities

A plugin asks; the user grants. The grant is bound to the component's sha256: a changed
binary (re-install, or tampering) is not loaded until it is enabled again. The grant also
covers the manifest's `events`, `[[step]]` kinds and `[[rule]]`s: a re-install that changes
them is disabled until enabled again.

| Capability | Allows |
|---|---|
| `events` | receive bus events (already redacted) matching the manifest's `events` |
| `read-fleet` | `host.fleet()`: id, title, repo, status, state, light of each session |
| `palette` | the manifest's `[[command]]`s appear in the command palette |
| `notify` | `host.notify()`: a local desktop notice |
| `inbox` | `host.add-inbox-item()`: an item for the user (shown as a local notice today) |
| `rules` | the manifest's `[[rule]]`s become attention rules (`plugin.<name>.<rule>`, notify no bridge) |
| `workflow-steps` | the manifest's `[[step]]` kinds, run with `run-step` |
| `request-write` | `host.request-write()`: *ask* for a guarded write (see below) |

API v2 adds five capabilities (`api = 2` in the manifest; see [API v2](#api-v2-connectors)):

| Capability | Allows |
|---|---|
| `http` | `host.http-request()` to the hosts in `[http]`, through the broker; secrets from `[[secret]]` |
| `poll` | the `[poll]` schedule: a `kind = "plugin"` subscription calls `poll(cursor)` |
| `emit-events` | `host.emit-event()` for the kinds in `[[emits]]`, inside `poll` only (they appear in the Feed) |
| `kv` | `host.kv-get/-set/-delete`: a private store (keys 128 B, values 64 KiB, 256 keys, 1 MiB) |
| `activities` | the `[[activity]]` kinds become activity rows: `list-items` for `a e`, item events in `poll` (see [Items as activities](#items-as-activities)) |

There is no capability for direct writes, files or the terminal, and none that hands a
plugin a secret or a socket.

**Writes.** `request-write(shape, session, args)` only queues a request. In this release
the app logs it and drops it (fail closed). It will be routed through the same guarded
path a person uses (compiled write shape, gate, fresh guard, user approval) — never
around it.

## API (WIT)

The full API is [`crates/neil-plugin/wit/neil-plugin.wit`](../crates/neil-plugin/wit/neil-plugin.wit):

```wit
world plugin {
    import host;   // fleet, notify, add-inbox-item, request-write, log
    export on-event: func(ev: event) -> result<_, string>;
    export on-command: func(ctx: command-context) -> result<_, string>;
    export run-step: func(kind: string, input-json: string) -> result<string, string>;
}
```

An ungranted call returns `host-error::denied`; a limit returns `rate-limited`; a bad
argument returns `invalid`. Instance state survives between calls but may be rebuilt
at any time (after a trap, at restart), so treat it as a cache.

## API v2: connectors

A connector is a plugin that reads an external system. The app runs it on a schedule
(`kind = "plugin"` subscription), passes the cursor of the last good poll and turns the
events it returns into Feed rows. WIT: [`wit-v2/neil-plugin.wit`](../crates/neil-plugin/wit-v2/neil-plugin.wit)
(package `neil:plugin@0.2.0`; v1 plugins keep using `wit/` and load unchanged).

```wit
world plugin {
    import host;   // v1 imports + http-request, kv-get, kv-set, kv-delete, emit-event
    export on-event; export on-command; export run-step;           // as in v1
    export poll: func(cursor: option<string>) -> result<option<string>, string>;
    export on-action: func(ctx: action-context) -> result<string, string>;
}
```

```toml
name = "linear"
version = "0.1.0"
api = 2
capabilities = ["http", "poll", "emit-events", "kv", "palette"]

[http]
hosts = ["api.linear.app"]            # exact DNS names; https, port 443
post = true                           # optional: allow POST (GraphQL); shown in the grant

[[secret]]
name = "linear"                       # what the plugin passes as `secret`
header = "Authorization"              # added by neil, never by the plugin
keychain = "linear-api-key"           # OS keychain item (stored as neil-plugin/<id>/linear-api-key)
prefix = ""                           # text before the value, e.g. "Bearer "
hosts = ["api.linear.app"]            # optional subset of [http].hosts

[poll]
every_secs = 120                      # 60..=86400

[[emits]]
kind = "linear.issue_assigned"        # must start with "<plugin name>."
label = "Issue assigned"
url_field = "url"                     # JSON field with the link to open

[[action]]
id = "start-session"
title = "Start a session on this issue"
```

### Safety model

* **Deny by default, user approves.** `neil plugin enable` shows the hosts, `POST` and every
  secret (`PluginManifest::network_summary`). The grant is bound to the component sha256
  *and* to the network surface (hosts, `post`, secrets). A new host, secret, header or
  keychain item, or a changed event, step or rule declaration, resets the grant on install; a hand-edited installed manifest does not load
  (`RegistryError::SurfaceChanged`).
* **The plugin never sees a secret.** There is no `get-secret`. The plugin names a declared
  secret in `http-req.secret`; the broker reads the keychain item (always `neil-plugin/<plugin id>/<item>`: a plugin can reach only its own entries, never another plugin's or Neil's; ids and items with `/`, `..` or empty are refused), adds `header: prefix+value`
  only for hosts the secret is allowed for, and drops it on a redirect to another host. The
  value is removed from the response (body, text or binary, and headers) and the app's
  redactor runs over the text. Not covered: a server that returns the secret in a *transformed*
  form (base64, hashed); the redactor's patterns are the only help there.
* **The broker is the only network.** WASI sockets and DNS stay off. Per request: `https`
  only, port 443, no user info or fragment, no IP literal, host must equal one of
  `[http].hosts` (also after every redirect, which the broker follows itself, at most 3);
  methods `GET`/`HEAD` (`POST` only if declared); the plugin cannot set `Host`, `Cookie`,
  hop-by-hop or secret headers; request body 64 KiB; response body 1 MiB (4 MiB per call);
  10 s per request and never past the call's wall clock; 10 requests per call; 30 per
  minute. The real transport resolves names itself and refuses *any* answer that holds a
  loopback, private, link-local (cloud metadata), CGNAT, ULA, multicast or reserved address
  (also IPv4-mapped, NAT64 and 6to4 forms), at connect time, so DNS rebinding does not help.
  The system proxy is **off** unless `HostConfig::use_system_proxy` is set, because a proxy
  resolves names itself (then the proxy is responsible for the address check). Only
  response headers `content-type`, `link`, `etag`, `last-modified`, `retry-after`,
  `location`, `x-ratelimit-*` are returned (no cookies).
* **Reads only.** A change in the external system goes through `request-write` and the
  approval card, as in v1. `POST` is for query APIs and is declared and shown.
* **Output is untrusted.** Emitted events must be of a declared kind, valid JSON, at most
  16 KiB, redacted; they are delivered only if the call succeeds (a failed poll emits
  nothing and the cursor does not move). 100 events per call, 600 per minute.
* **Never blocks Neil.** Every call has fuel and an epoch deadline (`poll` / `on-action`:
  30 s, `on-event` 20 ms, so do HTTP in poll, command and action, not in events). The
  app side only does `try_send` (`poll`, `run_action`, `dispatch` return at once; a busy
  plugin drops the job). A request runs on a helper thread with a deadline: a hung server
  or a transport that ignores its timeout costs one capped helper thread, not the plugin
  or the app. A plugin thread stuck in a call does not delay other plugins. `Drop` aborts
  pending HTTP waits and waits at most 3 s per plugin thread before it lets go of it (the
  thread ends at its fuel or epoch limit). The host also refuses polls closer than
  `min_poll_interval` (60 s).
* **kv** is one 0600 JSON file per plugin (`<plugin dir>/kv.json`, written atomically,
  removed with the plugin). It survives restarts and plugin upgrades; the host never reads it.

### What the app wires (wave 2 J)

`PluginHost` gives the app: `pollers()` (name, `every_secs`), `poll(plugin, cursor)` →
`PollOut { cursor, events }` on a oneshot (the only way events leave a plugin), `emit_kinds()`
(Feed kind list with label and `url_field`) and `actions()` / `run_action(plugin, action,
args_json)`. The app supplies `HostConfig::secrets` (a `SecretStore`
over the keychain) and, optionally, a custom `transport`.

### Charts: `<plugin>.metric` events

A plugin with `poll` and `emit-events` that declares `[[emits]] kind = "<plugin>.metric"` gets
a line chart in the Feed (and the Charts overlay) with no WIT change. Emit data
`{"chart": "...", "series": "...", "value": <number>, "ts": <unix secs, optional>, "unit": "..."}`.
Metric events are not listed as Feed rows. See `docs/CHARTS.md` and `examples/plugins/tsuga-metrics/`.

## Items as activities

A plugin with capability `activities` (API v2) offers items (tickets, incidents) as rows in
the lanes: kind `external item`, mark `⊞`, letter `a e`.

```toml
capabilities = ["poll", "activities"]

[[activity]]
kind = "acme-tracker.ticket"   # <plugin name>.<name>
label = "Ticket"               # 1..=40 bytes
hosts = ["tracker.example"]    # hosts an item link may point to (besides [http].hosts)
```

The component is built for the WIT world `plugin-activities` (`wit-v2/`): the `plugin` world
plus one export.

```wit
record item { id: string, title: string, state: string, needs: bool, text: string, url: option<string> }
export list-items: func(kind: string, query: string) -> result<list<item>, string>;
```

- **Add.** `a e` lists the item kinds of the running plugins (skipped when there is one),
  then a search field; `Enter` calls `list-items(kind, query)` on the plugin's thread. The
  lane shows `…` until the answer arrives; after 10 s it says "plugin did not answer"
  (`Enter` asks again). At most 50 items are kept; an item whose id would change on the way
  (over 128 characters, control characters, redacted) is dropped. `Enter` on an item adds
  the row (plan step `add_item`, kind `ext`, key `<kind>#<id>`, spec: plugin, kind, id,
  URL). With no plugin, the flow names this page.
- **State.** In `poll`, the plugin calls `emit-event(<activity kind>, <item as JSON>)` for
  each item it knows. These item events need `activities` (not `emit-events`), are not Feed
  events and count from the first (baseline) poll. Neil stores the last one per row in
  `activity_state`; the lane shows it on its next reload. The state is one of `open running
  ok failed waiting done closed` (anything else: unknown, `…`); `needs` marks the row
  "needs you"; `text` is one line, cut at 200 characters; a URL that is not `https://` on a
  host of `[http].hosts` or the activity's `hosts` is dropped. An item event of another
  plugin's kind, without an id or with bad JSON is dropped. Item and Feed events share the
  limit of 100 emitted events per poll.
- **A plugin that cannot answer.** Suspended, changed since its grant, disabled or not
  granted `activities`: its rows stay, show `…`, and Details say why. The stored state is
  kept for when it is back.
- **Keys.** `o` opens the item's link, `s` opens the new-session flow with a brief (key,
  title, state, text, link; at most 600 characters, control characters dropped) shown and
  editable first. Nothing starts and no token is spent before you confirm there.
- **Refused.** Without the grant, `list-items` is refused before the plugin runs and every
  item event is refused; the plugin's other events still flow.

The demo plugin [`examples/plugins/acme-tracker`](../examples/plugins/acme-tracker) lists four
fixture tickets (open, waiting, done) and reports their states on every poll. `neil demo`
shows three of them in the project "Widgets tickets".

### Actions on an item row

A plugin can offer actions on its items: close a ticket, assign it to you. They are listed
in the `.` menu of the item row, under Neil's own rows.

```toml
capabilities = ["poll", "activities", "request-write"]

[[action]]
id = "close"                   # [a-z0-9][a-z0-9-_.]*
label = "Close ticket"         # what the menu shows (`title` also works)
kind = "acme-tracker.ticket"   # an [[activity]] kind: rows of this kind list it
key = "C"                      # optional: one capital letter or digit, unique per kind
write = true                   # it changes something outside Neil: needs `request-write`
```

- **How it runs.** Neil calls the plugin's `on-action` export with the action id and the
  args `{"kind": "<kind>", "id": "<item id>"}`. Neil never runs a shell or a command line
  for an action. The call runs on the plugin's own thread, never on the screen's loop.
- **Deadline.** The call has the poll budget (30 s): a plugin that hangs is stopped there.
  The menu waits at most 15 s for the answer, then says "plugin did not answer".
- **Result.** If the answer is the item as JSON (the same shape as an item event, the same
  id), Neil stores it as the row's state and shows it at once. Any other answer: the row
  changes with the next poll. The status line says `<label>: done`.
- **Failure.** The status line says `<label> failed: <why>`, in the error colour, and
  Details show it as an `Action` line.
- **Writes need the grant.** An action with `write = true` needs the capability
  `request-write` in the manifest, and you must grant it (`neil plugin install`, or
  `neil plugin enable`). Without the grant the menu shows the action as
  `<label> (not granted)`, and running it only says so: the plugin is not called.
- **Refused in the manifest.** A `kind` that is not an `[[activity]]` kind, a lower-case or
  long `key`, two actions with one key or one id, `key` or `write` without `kind`, a write
  without `request-write`, and any unknown field (such as `argv`).

The demo plugin has two write actions: `C` "Close ticket" and `A` "Assign to me". It keeps
the change in its own kv store and answers with the ticket's new state.

Not in this release: filing a session from `s` under its item row.

## Manifest (`plugin.toml`)

```toml
name = "fleet-digest"          # [a-z0-9][a-z0-9-_.]*, ≤ 64
version = "0.1.0"
description = "…"
api = 1                        # WIT API version
component = "plugin.wasm"      # relative, inside the plugin dir
capabilities = ["events", "read-fleet", "notify", "inbox", "palette", "workflow-steps"]
events = ["session.*"]         # exact kind, `prefix*`, or `*`

[[command]]
id = "digest"
title = "Fleet digest (sessions by light)"

[[step]]
kind = "fleet-count"

[[rule]]                       # needs "rules"
name = "stale"
when = "session.age_secs > 7200 && session.status == 'running'"
```

Unknown keys, unknown capabilities, declarations without their capability, paths that
leave the plugin directory and secret-like names are rejected.

## CLI

```sh
neil plugin install DIR [--yes]               # copies plugin.toml + component, shows sha256 and what it asks for, asks once
                                              # (y: grant all, enable, compile; no terminal: pass --yes)
neil plugin show NAME [--json]                # sha256, grants, hosts, secrets (set or not, never a value), poll budgets
neil plugin secret set NAME SECRET            # value from stdin or a no-echo prompt; `forget` removes it
neil plugin list [--json]                     # name, version, enabled, granted / requested
neil plugin enable NAME --grant events,notify # grant a subset of what it asks for
neil plugin enable NAME --grant-all           # grant everything it asks for
neil plugin disable NAME                      # keep grants, stop loading
neil plugin remove NAME                       # delete files and grants
```

`enable` without `--grant` / `--grant-all` lists what the plugin asks for and exits 2.
Plugins live in `<data_dir>/plugins/<name>/`; grants in `<data_dir>/plugins/state.toml`.
Changes take effect at the next start of neil.

## Writing a plugin (Rust)

The example is [`examples/plugins/fleet-digest`](../examples/plugins/fleet-digest):

```sh
rustup target add wasm32-wasip2
cd examples/plugins/fleet-digest
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/fleet_digest.wasm plugin.wasm
neil plugin install . && neil plugin enable fleet-digest --grant-all
```

```rust
wit_bindgen::generate!({ path: "wit", world: "plugin" });  // copy crates/neil-plugin/wit
struct P;
impl Guest for P {
    fn on_event(ev: Event) -> Result<(), String> { /* … */ Ok(()) }
    fn on_command(ctx: CommandContext) -> Result<(), String> { /* … */ Ok(()) }
    fn run_step(kind: String, input: String) -> Result<String, String> { Ok("{}".into()) }
}
export!(P);
```

Other languages: any toolchain that produces a component for the WIT world `plugin`
(e.g. `componentize-py`, `jco componentize`, TinyGo with `wit-bindgen-go`) works the same
way; only WASI imports neil provides (an empty p2 context) may be used.

## Performance

`cargo bench -p neil-plugin --bench budgets` (release, one plugin, x86-64 Linux):

| Operation | Measured | Budget |
|---|---|---|
| `dispatch`, no plugin wants the kind (caller side) | ~17 ns | 2 µs |
| `dispatch`, one plugin wants it (caller side, `try_send`) | ~60 ns | 20 µs |
| `on-event` end to end per event (queue hop + wasm call) | ~0.6 µs | 200 µs |
| Start with the cached `.cwasm` (one plugin) | ~1.5 ms (`neil-plugin-compile` takes ~80 ms, once) | 250 ms |

`cargo bench -p neil-plugin --bench plugin` has the criterion versions. The orchestrator
only pays the caller-side cost; the rest runs on the plugin's thread.

## Building without the compiler (D4)

wasmtime's compiler (cranelift) is the bulk of the plugin cost. It is behind the cargo
feature `compile` of `neil-plugin`; `runtime` alone can only run *precompiled* components.

| Feature | Contains | Use |
|---|---|---|
| `runtime` | wasmtime runtime, broker transport (reqwest) | neil itself (`default-features = false`) |
| `compile` | + cranelift | the `neil-plugin-compile` helper binary, this crate's host tests (`--features compile`) |
| `http` | reqwest transport (part of `runtime`) | |

`neil-plugin-compile <plugins dir> [name…]` compiles installed plugins into
`plugin.cwasm` + `plugin.cwasm.key` (same sha256-bound, user-private cache as before). A
runtime-only neil loads that cache and nothing else. For example:

```sh
neil-plugin-compile ~/.config/neil/plugins fleet-digest
```

A plugin that has only a raw `plugin.wasm` (or a stale `.cwasm` after a neil upgrade)
fails to load with:

```
plugin.wasm in <dir> is a raw WebAssembly component; this neil loads only precompiled
`plugin.cwasm` (no compiler at run time). Run `neil-plugin-compile <plugins dir> <name>`
to produce plugin.cwasm, then restart neil
```

It means exactly that: run the printed command (the plugin must already be installed and
enabled; the helper refuses a component whose sha256 differs from the grant), then restart
neil. `neil plugin install` should run the helper (shipped next to `neil`) after copying.
The cache is tied to the wasmtime version and settings: after a neil upgrade, run the
helper again. The crate's default features are `runtime` only; build the helper and the
host tests with `--features compile`.

## Building without plugins

Fixture plugins for the tests: `scripts/build-plugin-fixtures.sh` rebuilds `tests/fixture-src`
(API v1); `crates/neil-plugin/tests/build-fixture-v2.sh` rebuilds `tests/fixture-src-v2` (a small
connector that also misbehaves).

The runtime is the `plugins` cargo feature of `neil-desktop` (on by default, in `full`).
`cargo build -p neil-desktop --no-default-features --features web` leaves wasmtime out;
`neil plugin …` still manages the registry, and nothing is loaded.

## Status and follow-ups

- Shipped: API v2 (WIT v2, manifest, capabilities, HTTP broker, kv, poll/actions/emit),
  compile/runtime split with `neil-plugin-compile`, fixture and tests; host, WIT API v1, manifest, registry with sha256-bound grants, CLI, palette
  commands, event delivery, fleet reads, notices, plugin rules as attention rules,
  `run-step` on the host (`PluginHost::run_step`), example plugin, budgets bench.
- App side of connectors, shipped: `kind = "plugin"` subscriptions (the pure mapping is
  `neil-subscribe::plugin`; first poll is a baseline), `neil plugin install` with the
  sha256 and capability question and the compile step, `neil plugin show`, keychain
  secrets (`neil plugin secret set`), a suspended plugin shown in the Feed, and the demo
  `examples/plugins/acme-tracker` (no network; also the test fixture).
- Settings has a "Plugins" group: each installed plugin with its version, whether it is on,
  the capabilities you granted and a link to this guide (press `Enter` on `docs`). It is
  read-only: install, enable and remove stay on `neil plugin`.
- Not yet: `last errors` in `neil plugin show` (errors
  are logged, not stored), install from anything but a local path (no index), and a
  pulley (interpreter) fallback for machines without the helper.
- Inbox items show as local notices; a dedicated plugin inbox panel is a follow-up.
- `request-write` is logged and dropped; routing it to an approval card on the guarded
  write path is a follow-up.
- Workflow step kinds: `plugin::register_steps` adds them to a `neil_workflow::Registry`
  (built-in kinds win on a name clash; input `{"params":…,"ctx":…}`, a JSON object answer
  becomes the step outputs). The app registers them for its workflow engine, palette and
  scheduler. `neil wf …` on the command line runs no plugin host, so a workflow that uses a
  plugin step kind is invalid there ("unknown kind", fail closed) and runs only in the app.
- Changes need a restart (no hot reload).
