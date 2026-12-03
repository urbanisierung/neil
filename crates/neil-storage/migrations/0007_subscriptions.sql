-- Per subscription (`[[subscription]] id`): paused from the UI, the poll cursor (JSON: ETag,
-- last ids / timestamps), today's run count (cost guard) and the last outcome.
CREATE TABLE subscriptions(
  id TEXT PRIMARY KEY,
  paused INTEGER NOT NULL DEFAULT 0,
  cursor TEXT NOT NULL DEFAULT '{}',
  day TEXT NOT NULL DEFAULT '',
  runs_today INTEGER NOT NULL DEFAULT 0,
  last_run INTEGER NULL,
  last_error TEXT NOT NULL DEFAULT '',
  events_total INTEGER NOT NULL DEFAULT 0);
