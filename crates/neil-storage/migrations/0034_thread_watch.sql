-- Slack thread watch (docs/research/round-3-plan.md §2.3): one row per watched thread, with
-- the read cursor, the next look time (backoff 5, 15, 60 min) and the looks of the day (cap).
CREATE TABLE thread_watch (
  channel TEXT NOT NULL,
  ts TEXT NOT NULL,
  -- JSON: read cursor and other poll state
  cursor TEXT NOT NULL DEFAULT '{}',
  next_look INTEGER NOT NULL DEFAULT 0,
  looks_today INTEGER NOT NULL DEFAULT 0,
  -- day number of looks_today
  day INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL,
  last_error TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (channel, ts)
);
