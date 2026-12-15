-- Runs of the claude login's scheduled tasks (docs/design/cloud-routines.md): one row per run
-- session, read from `list_cloud_sessions {only_runs}`. A local cache only; retention in code.
CREATE TABLE cloud_routine_runs(
  profile TEXT NOT NULL,
  session_id TEXT NOT NULL,
  trigger_id TEXT NOT NULL,
  title TEXT NOT NULL DEFAULT '',
  verdict TEXT NOT NULL DEFAULT 'unknown',
  started INTEGER NOT NULL,
  ended INTEGER,
  PRIMARY KEY(profile, session_id)
);
CREATE INDEX cloud_routine_runs_trigger ON cloud_routine_runs(profile, trigger_id, started);
-- Per profile: when the runs were last read and whether the CLI could list them.
CREATE TABLE cloud_routine_fetch(
  profile TEXT PRIMARY KEY,
  fetched_at INTEGER NOT NULL,
  status TEXT NOT NULL
);
