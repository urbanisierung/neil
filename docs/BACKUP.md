# Backup and restore

## What to back up

- The data dir (`[global] data_dir`, default `~/.local/share/neil`): `neil.db` (sqlite, WAL mode: live data may sit in `neil.db-wal`) and the UI prefs files.
- Your `neil.toml` layers (`/etc/neil`, `~/.config/neil`, `./neil.toml`).
- **Not secrets.** They live in the OS keychain and are never written to config or the db. After a restore on a new machine, re-enter them with `neil secret set <name>`.

## Consistency: do not `cp neil.db` while Neil runs

A plain copy can miss the `-wal` file and yield a torn or stale database. Use `neil backup`: it uses SQLite's online backup API through a read-only connection, so it is consistent while the app runs (no lock needed), writes a single self-contained file with mode 0600 (temp file, fsync, atomic rename) and never overwrites.

```
neil backup                 # <backup dir>/neil-<UTC timestamp>.db, path printed
neil backup --out ~/x.db    # explicit file (must not exist)
```

The default directory is `[backup].dir`, else `<data_dir>/backups`.

## Built-in rotation

```toml
[backup]
dir = "~/Backups/neil"   # absolute or ~/...
keep = 7                 # newest kept, at least 1
interval_secs = 21600    # every 6 h while Neil runs; 0 = off
```

While the app runs it writes `neil-YYYYMMDDTHHMMSSZ.db` into `dir` every interval and deletes the oldest beyond `keep`. Rotation touches only regular files with exactly that name; anything else in the directory is left alone. Failures are logged, never fatal. Config layers can only narrow: a later layer cannot introduce `[backup]`, move `dir` (an unset `dir` is pinned to the first layer's `<data_dir>/backups`), lower `keep` or shorten the interval; a `neil.toml` in the working directory never configures backups. Backup directories are created `0700`, files `0600`; a backup never overwrites an existing file. `neil restore` checks the copied bytes (integrity, schema version, a `sessions` table, no triggers, views, virtual tables, generated columns, expression or partial indexes) before anything is moved.

The data dir is created `0700` (an existing looser one is tightened when Neil starts), and `neil.db`, its `-wal`/`-shm` and the lock files are `0600`; an existing looser `neil.db` or sidecar is tightened on open. Neil refuses to open `neil.db` (or a `-wal`/`-shm`/`-journal` beside it) that is a symbolic link. Every connection runs with `trusted_schema` off and SQLite's defensive mode on.

## Off-machine copies (back up the backup dir, never the live db)

- **Time Machine**: include the backup dir. If it backs up the data dir, exclude `neil.db-wal` and `neil.db-shm`, or exclude the data dir and rely on the backup dir.
- **restic**: `restic -r /srv/restic backup ~/Backups/neil`
- **borg**: `borg create /srv/borg::neil-{now} ~/Backups/neil`
- **rclone**: `rclone copy ~/Backups/neil remote:neil-backups` (or `sync`; rotation deletions then propagate).
- **Dropbox / iCloud / Drive**: sync only the backup dir (set `[backup].dir` inside the synced folder). Never put the live data dir there: the sync client can upload a half-written WAL and conflicts corrupt sqlite.

## Scheduling `neil backup`

cron (`crontab -e`):

```
17 */6 * * * /usr/local/bin/neil backup >/dev/null
```

launchd (`~/Library/LaunchAgents/dev.neil.backup.plist`, then `launchctl load` it):

```xml
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>Label</key><string>dev.neil.backup</string>
  <key>ProgramArguments</key><array><string>/usr/local/bin/neil</string><string>backup</string></array>
  <key>StartInterval</key><integer>21600</integer>
</dict></plist>
```

systemd user units (`~/.config/systemd/user/`; `systemctl --user enable --now neil-backup.timer`):

```ini
# neil-backup.service
[Unit]
Description=Neil database backup
[Service]
Type=oneshot
ExecStart=/usr/local/bin/neil backup

# neil-backup.timer
[Unit]
Description=Neil database backup
[Timer]
OnCalendar=*:0/30
Persistent=true
[Install]
WantedBy=timers.target
```

`neil backup` does not rotate; for scheduled use either enable `[backup]` rotation in the app or prune with your backup tool.

## Restore

1. Quit Neil. `neil restore` refuses with "Neil is running — quit it first" while the app holds `<data_dir>/neil.lock`. It also takes `<data_dir>/neil.db.use-lock` exclusively: it refuses while any `neil` command that opens the database (`spawn`, `explain`, `wf`, `slack`) is running, and while the swap is in progress those commands fail closed ("the database is being restored") instead of opening the file.
2. `neil restore ~/Backups/neil/neil-20260101T120000Z.db`
3. The backup is verified first (`PRAGMA integrity_check` must be `ok`, schema version must not be newer than this binary); a bad file is rejected and the current db is left untouched.
4. The current db (and its `-wal`/`-shm`) is moved aside to `neil.db.pre-restore-<UTC timestamp>` next to it, and its path is printed. Neil never deletes it; remove it yourself once satisfied.
5. Start Neil. Re-enter secrets with `neil secret set` if this is a new machine.

## A damaged database

If `neil.db` is damaged or not a database when the app starts, Neil moves it (and its `-wal`/`-shm`) to `neil.db.corrupt-<UTC timestamp>` next to it, opens an empty one and runs in safe mode for that run: the window and stderr name the moved file, and new sessions are off. Neil never deletes the moved file. Quit and `neil restore <backup>` to get your sessions back, or restart to go on with the empty database. CLI commands never move the file; they fail with the SQLite error.

While it runs, a write the disk refuses (locked by another process, read-only, disk full, I/O error) is counted and raised once per reason as a `storage.degraded` event (bus and log; it cannot be stored).
