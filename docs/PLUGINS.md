# Plugins

Plugins add behaviour to neil without a fork: react to session events, add palette
commands, read the fleet, post notices and inbox items, contribute attention rules and
workflow step kinds. They run as sandboxed WebAssembly components, off the UI and
orchestrator paths, and they never write to a session.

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
- **AOT cache.** The first start compiles the component and writes `plugin.cwasm` next to
  it. Later starts load the cache only if its key matches: component sha256, the engine's
  compatibility hash and the cache file's own sha256. Loading compiled code runs it
  natively, so the cache is also used only when it is private to the user (Unix): the
  plugin directory is owned by the user and not group/world-writable (`install` creates it
  0700; a looser directory owned by the user is tightened to 0700), and `plugin.cwasm` /
  `plugin.cwasm.key` are regular files (symlinks are not followed) owned by the user and
  not group/world-writable (they are written 0600). Anything else recompiles from the
  sha256-verified `plugin.wasm`.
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
binary (re-install, or tampering) is not loaded until it is enabled again.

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

There is no capability for direct writes, secrets, files, network or the terminal.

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
neil plugin install DIR                       # copies plugin.toml + component; installed disabled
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
| Start with the cached `.cwasm` (one plugin) | ~1.5 ms (first start compiles: ~80 ms) | 250 ms |

`cargo bench -p neil-plugin --bench plugin` has the criterion versions. The orchestrator
only pays the caller-side cost; the rest runs on the plugin's thread.

## Building without plugins

The runtime is the `plugins` cargo feature of `neil-desktop` (on by default, in `full`).
`cargo build -p neil-desktop --no-default-features --features web` leaves wasmtime out;
`neil plugin …` still manages the registry, and nothing is loaded.

## Status and follow-ups

- Shipped: host, WIT API v1, manifest, registry with sha256-bound grants, CLI, palette
  commands, event delivery, fleet reads, notices, plugin rules as attention rules,
  `run-step` on the host (`PluginHost::run_step`), example plugin, budgets bench.
- Inbox items show as local notices; a dedicated plugin inbox panel is a follow-up.
- `request-write` is logged and dropped; routing it to an approval card on the guarded
  write path is a follow-up.
- Workflow step kinds: `plugin::register_steps` adds them to a `neil_workflow::Registry`
  (built-in kinds win on a name clash; input `{"params":…,"ctx":…}`, a JSON object answer
  becomes the step outputs). The app registers them for its workflow engine, palette and
  scheduler. `neil wf …` on the command line runs no plugin host, so a workflow that uses a
  plugin step kind is invalid there ("unknown kind", fail closed) and runs only in the app.
- Changes need a restart (no hot reload).
