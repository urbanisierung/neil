CREATE TABLE usage_day(
  owner_kind TEXT NOT NULL,
  owner_id TEXT NOT NULL,
  day TEXT NOT NULL,
  model TEXT NOT NULL,
  sidechain INTEGER NOT NULL,
  input INTEGER NOT NULL,
  output INTEGER NOT NULL,
  cache_read INTEGER NOT NULL,
  cache_write_5m INTEGER NOT NULL,
  cache_write_1h INTEGER NOT NULL,
  messages INTEGER NOT NULL,
  usd_actual REAL,
  PRIMARY KEY(owner_kind, owner_id, day, model, sidechain)
);
CREATE INDEX usage_day_day ON usage_day(day);
CREATE TABLE usage_file(
  path TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  size INTEGER NOT NULL,
  mtime INTEGER NOT NULL,
  skipped INTEGER NOT NULL,
  cli_version TEXT,
  coverage TEXT NOT NULL,
  parsed_at INTEGER NOT NULL
);
