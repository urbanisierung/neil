-- What is needed to offer a resume of a local session after Neil restarted. `claude_session_id`
-- is the `--session-id` given to claude at spawn ('' = unknown); `pid`+`pid_start` the process and its start
-- time (liveness check against pid reuse); `state`: '' | resumable | not_resumable.
CREATE TABLE session_resume(
  session_id TEXT PRIMARY KEY REFERENCES sessions(id),
  claude_session_id TEXT NOT NULL DEFAULT '',
  pid INTEGER NULL,
  pid_start INTEGER NULL,
  state TEXT NOT NULL DEFAULT '',
  reason TEXT NOT NULL DEFAULT '');
