-- PR subscriptions (lanes "Subscriptions"): open PRs of one repository that pass the filters,
-- filed as watched-PR activities in a project; a notification once per PR when it becomes
-- ready. Read-only towards GitHub. Own table: nothing else changes.
CREATE TABLE pr_subs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  project_id INTEGER NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  repo TEXT NOT NULL,
  label TEXT NOT NULL DEFAULT '',
  author TEXT NOT NULL DEFAULT '',
  -- any | exclude | only
  draft TEXT NOT NULL DEFAULT 'exclude',
  base TEXT NOT NULL DEFAULT '',
  -- ready (approved, checks green, mergeable, not a draft) | open (every match)
  condition TEXT NOT NULL DEFAULT 'ready',
  every_secs INTEGER NOT NULL DEFAULT 300,
  notify INTEGER NOT NULL DEFAULT 1,
  paused INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  -- Poll state (cache): last run, last error, the matching PRs (JSON), PRs notified (JSON).
  last_run INTEGER,
  last_error TEXT NOT NULL DEFAULT '',
  matches TEXT NOT NULL DEFAULT '[]',
  notified TEXT NOT NULL DEFAULT '[]'
);
