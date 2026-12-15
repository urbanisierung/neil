-- Plan limits (docs/design/roadmap-next.md §5.2). One row per profile and window; `raw`
-- keeps the source's own JSON because the answer shapes are experimental.
CREATE TABLE limits(
  profile TEXT NOT NULL,
  window TEXT NOT NULL,
  used_pct REAL,
  status TEXT NOT NULL DEFAULT 'unknown',
  resets_at INTEGER,
  source TEXT NOT NULL,
  seen_at INTEGER NOT NULL,
  raw TEXT NOT NULL DEFAULT '{}',
  PRIMARY KEY(profile, window)
);
-- The whole last answer of one source (for example `get_usage`), unparsed.
CREATE TABLE limits_snapshot(
  profile TEXT NOT NULL,
  source TEXT NOT NULL,
  seen_at INTEGER NOT NULL,
  raw TEXT NOT NULL,
  PRIMARY KEY(profile, source)
);
-- Local-transcript token estimate per hour (`hour` = unix seconds at the hour start, UTC).
CREATE TABLE usage_hour(
  profile TEXT NOT NULL,
  hour INTEGER NOT NULL,
  model TEXT NOT NULL,
  input INTEGER NOT NULL,
  output INTEGER NOT NULL,
  cache_read INTEGER NOT NULL,
  cache_write_5m INTEGER NOT NULL,
  cache_write_1h INTEGER NOT NULL,
  messages INTEGER NOT NULL,
  PRIMARY KEY(profile, hour, model)
);
CREATE INDEX usage_hour_hour ON usage_hour(hour);
-- Newest event of a kind (and recent_events by kind) without a scan.
CREATE INDEX session_events_kind_id ON session_events(kind, id);
