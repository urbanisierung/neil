-- Mention inbox (docs/research/round-3-plan.md §2.4): one row per Slack message that may
-- mention the owner. `verified` = 1 only when the local literal check found `<@id>` or the
-- handle in the text; an unverified row never notifies. excerpt is capped and redacted.
CREATE TABLE mention (
  channel TEXT NOT NULL,
  ts TEXT NOT NULL,
  thread_ts TEXT,
  author TEXT NOT NULL DEFAULT '',
  excerpt TEXT NOT NULL DEFAULT '',
  -- new | seen | done
  state TEXT NOT NULL DEFAULT 'new',
  verified INTEGER NOT NULL DEFAULT 0,
  seen_at INTEGER NOT NULL,
  PRIMARY KEY (channel, ts)
);
