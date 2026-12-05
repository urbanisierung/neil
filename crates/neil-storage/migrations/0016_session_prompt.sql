-- A short, already redacted snippet (max 200 chars) of each session's first prompt. Input for
-- cheap-model naming and grouping; Neil keeps nothing else of the prompt text.
CREATE TABLE session_prompt(
  session_id TEXT PRIMARY KEY,
  snippet TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
