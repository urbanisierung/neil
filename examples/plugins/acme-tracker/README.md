# acme-tracker - demo connector

Demo data only (acme/widgets). No network, no secret: each poll emits the next two issues
from `fixture.json` as `acme-tracker.issue` Feed events, and the state of every ticket
(open, waiting, done) as `acme-tracker.ticket` item events. With capability `activities`
its tickets are activity rows: `a e` in the lanes searches them (`list-items`). On a ticket
row, `.` lists two demo actions, "Close ticket" (`C`) and "Assign to me" (`A`). They write,
so they need the `request-write` grant; the plugin keeps the change in its kv store. Use it to
try the install flow and as a template; see `docs/PLUGINS.md`.

```sh
rustup target add wasm32-wasip2
cargo build --release --target wasm32-wasip2
cp target/wasm32-wasip2/release/acme_tracker.wasm plugin.wasm
neil plugin install . --yes     # shows sha256 + capabilities, grants, compiles
```

Then add a subscription `kind = "plugin"`, `plugin = "acme-tracker"` and watch the Feed.
The first poll is a baseline: it records the cursor and shows nothing in the Feed (ticket
states count from the first poll). Without the `activities` grant the tickets are refused
and the issues still flow.
