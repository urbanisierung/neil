# PTY holder: threat check of the attach guard (phase 10 go/no-go)

Design: round4.md §2 K2. Code: `crates/neil-backend/src/holder.rs`. Flag
`global.keep_sessions`, default off. Unix only.

**Result: go.** Every guard below is shown by a test that was red without the
guard and is green with it. Residual risks are listed at the end.

## What the holder is

One process per kept local session. It owns the terminal and the agent
process. Neil attaches over a unix socket `<data_dir>/holders/<id>.sock`.
After a restart the next Neil attaches again with the nonce in
`<data_dir>/holders/<id>.key`.

## Attacker and boundary

| Attacker | In scope | Reason |
|---|---|---|
| Another user on the machine | yes | must get no output and type nothing |
| A process of the same user without access to Neil's data dir (sandboxed app, container with a bind-mounted socket) | yes | nonce needed |
| A same-user process that reads Neil's data dir | no | it can already read the DB, ptrace the agent and write the config. Same boundary as the hook socket (round 4 K1) |
| The agent itself (prompt injection) | yes | must not reach the nonce through its own environment or argv |

## Guards and their tests

Tests are in `crates/neil-backend/tests/`. "Red" is the failing assert with the
guard removed from `holder.rs`.

| # | Hole | Guard | Test | Red without guard |
|---|---|---|---|---|
| 1 | Other uid connects | Dir 0700, socket 0600, peer uid (`SO_PEERCRED` / `getpeereid`) checked before a byte is read; no reply at all | `holder_peer.rs::another_uid_is_dropped_before_a_byte_even_with_the_nonce` | `holder_peer.rs:49` (reply and output sent) |
| 2 | Connect without the nonce | 128-bit nonce, compared in constant time; refusal carries no pid, no size, no output; input frames sent after it are dropped; stop refused too | `holder_peer.rs::a_wrong_nonce_gets_no_output_and_types_nothing` | `holder_peer.rs:66` |
| 3 | Nonce leaks to the agent or `ps` | Sent on the holder's stdin; never argv, never the agent's environment; holder's own environment is empty | `holder_peer.rs::socket_and_dir_are_private_and_the_nonce_is_not_the_programs`; `apps/neil-desktop/tests/holder_process.rs` (10.1) | — (by construction) |
| 4 | Keystroke injection around `Gate` | The only input path is a read-write attach. Info, stop, a refused or read-only attach type nothing. One client: a new attach closes the old one. Neil's backend is the only caller, behind `Orchestrator::send_input` and its gate | `holder_peer.rs::info_is_not_an_input_path`, `::a_new_attach_replaces_the_old_one_and_the_ring_is_bounded`, `holder_skew.rs` | `holder_skew.rs:20` |
| 5 | Protocol skew after an update | Version byte in the hello. Another version: output only, status "read-only" → Neil offers resume. Hello, reply and stop have one fixed layout, so any version can stop any holder | `holder_skew.rs::an_older_neil_…`, `::a_newer_neil_…` | `holder_skew.rs:20` |
| 6 | Orphan after uninstall or a deleted data dir | Holder checks its socket path every 2 s; gone → stops the agent's process tree and exits | `holder_orphan.rs::ends_and_stops_the_program_when_the_socket_path_is_gone`, `::ends_when_the_holders_dir_is_deleted` | `holder_orphan.rs:47`, `:55` |
| 7 | Orphan nobody attaches to | 12 h with no client → same stop. Clock starts at detach | `holder_orphan.rs::ends_after_its_time_with_nobody_attached`, `::stays_while_attached_and_the_clock_starts_at_detach` | `holder_orphan.rs:62`, `:73` |
| 8 | Holder outlives the agent | Exits when the agent exits; removes socket and key | `holder_orphan.rs::ends_when_the_program_exits_and_reports_the_code` | — |
| 9 | Unredacted output kept beyond Neil's life | RAM ring, newest 1 MB, nothing on disk; gone with the holder | `holder_peer.rs::a_new_attach_replaces_the_old_one_and_the_ring_is_bounded` | — |
| 10 | Dead or stopped holder stalls Neil | Connect and hello bounded to 2 s each, off the tick; writes go through the per-session input queue | `holder_never_block.rs` (10.2), `never_block.rs` (10.3) | — |
| 11 | "Sessions die with the app" no longer true | Flag off by default; `neil sessions holders [--stop]`; docs changed (10.4) | `holders_stop_leaves_none` | — |

## Residual risks (accepted, documented in docs/SECURITY.md)

- The key file is a capability in clear text, 0600 in a 0700 dir. It is not a
  credential of any service and dies with the holder. A same-user process
  that reads it can attach; that process is outside the boundary above.
- While no Neil runs, nobody answers the agent's asks and nothing redacts its
  output; the ring holds up to 1 MB of raw output in the holder's RAM.
- An agent may keep working (and spending) for up to 12 h with Neil closed.
  This is the feature; it is why the flag is off by default.
- `cgroup`-wide kills (logout with `KillUserProcesses=yes`, `systemctl stop`)
  end holders too. Then resume works as before.
