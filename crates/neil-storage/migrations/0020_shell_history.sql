-- Shell command history of a session's embedded terminals (docs/design/session-terminals-eval.md):
-- one row per finished command, pruned per session and globally by `shell.rs`.
CREATE TABLE shell_commands (
  id INTEGER PRIMARY KEY,
  session_id TEXT NOT NULL,
  term INTEGER NOT NULL,
  ts_start INTEGER NOT NULL,
  ts_end INTEGER NOT NULL,
  cwd TEXT,
  cmd TEXT NOT NULL,
  exit INTEGER,
  redacted INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX shell_commands_by_session ON shell_commands(session_id, id);
