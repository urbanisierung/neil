-- Projects and activities (docs/design/tui/03-plan.md, 6.1). Personal, local-only metadata:
-- never synced, never sent to a bridge. An activity with no project is Unsorted.
CREATE TABLE project(
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  account TEXT,
  ord INTEGER NOT NULL,
  archived_at INTEGER,
  created_at INTEGER NOT NULL
);
CREATE TABLE project_repo(
  project_id INTEGER NOT NULL REFERENCES project(id) ON DELETE CASCADE,
  pattern TEXT NOT NULL,
  PRIMARY KEY(project_id, pattern)
);
CREATE TABLE activity(
  id INTEGER PRIMARY KEY,
  kind TEXT NOT NULL,
  key TEXT NOT NULL,
  project_id INTEGER REFERENCES project(id) ON DELETE SET NULL,
  parent_id INTEGER REFERENCES activity(id) ON DELETE SET NULL,
  title TEXT NOT NULL DEFAULT '',
  repo TEXT,
  account TEXT,
  ord INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  UNIQUE(kind, key)
);
CREATE INDEX activity_by_project ON activity(project_id, ord);
CREATE INDEX activity_by_parent ON activity(parent_id);
CREATE TABLE activity_event(
  id INTEGER PRIMARY KEY,
  activity_id INTEGER NOT NULL REFERENCES activity(id) ON DELETE CASCADE,
  ts INTEGER NOT NULL,
  kind TEXT NOT NULL,
  text TEXT NOT NULL DEFAULT ''
);
CREATE INDEX activity_event_by_activity ON activity_event(activity_id, id);
-- The account (profile) new activities on a repository default to.
CREATE TABLE repo_account(
  repo TEXT PRIMARY KEY,
  account TEXT NOT NULL
);
