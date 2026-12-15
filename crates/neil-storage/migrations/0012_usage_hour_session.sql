-- Local-transcript tokens per hour of one session; a re-read replaces the session's rows and
-- `usage_hour` (profile sums, no `spend:` rows) is rebuilt from here.
CREATE TABLE usage_hour_session(
  session_id TEXT NOT NULL,
  profile TEXT NOT NULL,
  hour INTEGER NOT NULL,
  model TEXT NOT NULL,
  input INTEGER NOT NULL,
  output INTEGER NOT NULL,
  cache_read INTEGER NOT NULL,
  cache_write_5m INTEGER NOT NULL,
  cache_write_1h INTEGER NOT NULL,
  messages INTEGER NOT NULL,
  PRIMARY KEY(session_id, hour, model)
);
CREATE INDEX usage_hour_session_profile ON usage_hour_session(profile, hour);
