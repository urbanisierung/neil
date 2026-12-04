# tsuga-metrics - neil plugin example for charts

Polls a log-level count API every 5 minutes and emits one `tsuga-metrics.metric` event per
level. neil draws them as the line chart "log levels (tsuga-metrics)" at the top of the Feed
and in the Charts overlay (palette: Charts). See `docs/CHARTS.md` and `docs/PLUGINS.md`.

The plugin never sees your token: it names the secret `tsuga`; neil adds
`Authorization: Bearer <value>` from the OS keychain (`neil plugin secret set tsuga-metrics tsuga`).
`api.tsuga.example` is a placeholder host: edit `[http].hosts`, the URL in `src/lib.rs` and the
response shape (`{"counts": {"error": N, "warn": N}}`) for your service.

## Metric event contract

```json
{"chart": "log levels", "series": "errors", "value": 12, "unit": "logs", "ts": 1760000000}
```

`ts` and `unit` are optional (`ts` defaults to the event time). Install, enable and subscribe
as in `examples/plugins/linear/README.md`, with `plugin = "tsuga-metrics"`. The first poll
only primes the cursor; points appear from the second poll.

## Develop

```sh
cargo test
rustup target add wasm32-wasip2 && cargo build --release --target wasm32-wasip2
```
