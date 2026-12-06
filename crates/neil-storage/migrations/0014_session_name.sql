-- Names of sessions: `manual` (the user) always wins over `ai` (cheap model). `digest` is the
-- hash of the input an `ai` name came from, so unchanged input never calls the model again.
CREATE TABLE session_name(
  session_id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  origin TEXT NOT NULL,
  model TEXT NOT NULL DEFAULT '',
  digest TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);
