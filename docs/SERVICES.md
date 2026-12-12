# Services

A service is a local process that Neil runs for an activity row: a dev server, a watcher or a one-shot test run. Its mark is `⇄`. Neil shows its state in the lanes and its live output in Details. Everything below uses demo names (`acme/widgets`).

A service is not a shell. See [Session shells](SHELLS.md) for those.

## Add a service

In the Activities lane press `a` then `d`. A command field opens. It suggests commands from earlier services and command watches. The text is:

```
[once:] command [@ folder]
```

Examples:

```
npm run dev @ ~/src/widgets
once: cargo test
python3 -m http.server 8000
```

- Words are split like a shell would split them (quotes, backslash). Nothing is expanded and no shell runs. The result is an argv.
- `once:` makes a one-shot run (mode `once`). Without it the mode is `keep`.
- The folder is the one you typed (`~/` is allowed). Without one, Neil uses the local checkout of the project's first repository (`acme/widgets`). With neither, the add is refused.
- A `keep` service restarts when it fails (non-zero exit), at most 3 times, 0.5 s apart. A stop by hand is not a failure.
- "Start with Neil" is off by default. With it on, the service starts 3 s after Neil starts, unless another Neil instance already runs it. Neil never starts a service by itself otherwise.

## Status

| Glyph | Meaning |
|---|---|
| `◦` | Stopped, or not started here |
| `◔` | Starting: no output yet (up to 2 s) |
| `▶` | Up |
| `✓` | Exited 0 |
| `✗` | Exited non-zero, or could not start (`!` in front: needs you) |
| `↻` | Running after a restart (Details says how often) |
| `⧉` | Runs in another Neil instance |

For `⧉`, Details says `runs in instance <name>`. `s` there is refused.

## Details

Details lists, in this order:

- `$ command`
- State, in words
- Folder
- `Port 5173`, once the output named a local address: `localhost`, `127.0.0.1`, `0.0.0.0`, `[::1]` or `[::]`, followed by `:port`. A port in a stack trace without a host is ignored.
- Up for
- Mode (`keep` or `once`)
- The live output

The output is the newest 5,000 lines. Escape sequences are removed. Known token patterns are masked before a line is kept. The lines stay in memory only: they are never written to disk or to the database.

`j` `k` `PgUp` `PgDn` scroll. `End` follows the output again.

## Keys

On a service row, in the Activities and Details lanes:

| Key | Action |
|---|---|
| `s` | Start / stop |
| `r` | Restart |
| `b` | Open `http://localhost:<port>/` in the browser (the profile's browser) |
| `t` | Start with Neil on / off |
| `Enter` / `o` | Show the output in Details |
| `x` | Archive (stops the service first) |

`t` is stored in the row's spec as `autostart`. Neil refreshes the lanes from the bus events `service.state` (every change) and `service.out` (at most every 250 ms). It does not poll.

## Safety

- The process runs on a PTY of its own, from its argv, with no shell, in its own process group.
- It gets the same scrubbed environment as every Neil child: an allow-list, no tokens. The environment is never stored.
- The stored spec (`activity_spec`) holds argv, folder, repository, mode, restart and autostart. It never holds an environment. A spec with a key that names a secret, or a value that looks like a token, is refused before the row exists.
- Neil writes no file in the service folder: no logs, no history.
- Services stop with their Neil instance. On quit, and on SIGTERM, SIGHUP or SIGQUIT, the whole process tree (children and grandchildren) gets SIGTERM, then SIGKILL after 2 s. Neil waits up to 2.5 s for this.
- A SIGKILL of Neil cannot be caught. The PTY then hangs up, which ends most programs. A program that ignores hangups may survive.

A service whose output Neil can read is a watch: see [Quick commands and watches](WATCHES.md).

See also the [security model](SECURITY.md).

## Not in this version

- Port leases
- Keeping services alive in `neil wf serve`
- Start per project (auto-start works per row)
- Re-using one service across instances
