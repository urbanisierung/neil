CREATE TABLE sessions(
  id TEXT PRIMARY KEY, parent_id TEXT NULL REFERENCES sessions(id), env_id TEXT NOT NULL, repo TEXT NULL,
  title TEXT NOT NULL, status TEXT NOT NULL, state TEXT NOT NULL DEFAULT 'unknown', light TEXT NOT NULL DEFAULT 'unknown',
  pid INTEGER NULL, cloud_session_id TEXT NULL, prompt_sha TEXT NOT NULL,
  created_at INTEGER NOT NULL, updated_at INTEGER NOT NULL, archived_at INTEGER NULL);
CREATE TABLE session_events(
  id INTEGER PRIMARY KEY AUTOINCREMENT, session_id TEXT NOT NULL REFERENCES sessions(id),
  ts INTEGER NOT NULL, kind TEXT NOT NULL, data TEXT NOT NULL);
CREATE INDEX session_events_sid ON session_events(session_id, id);
CREATE TABLE pr_trackers(
  id INTEGER PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id), repo TEXT NOT NULL, number INTEGER NOT NULL,
  stage TEXT NOT NULL, problems TEXT NOT NULL DEFAULT '[]', snapshot TEXT NOT NULL DEFAULT '{}',
  updated_at INTEGER NOT NULL, UNIQUE(repo, number));
CREATE TABLE comm_threads(
  id INTEGER PRIMARY KEY, session_id TEXT NOT NULL REFERENCES sessions(id), bridge TEXT NOT NULL,
  external_id TEXT NOT NULL, unread INTEGER NOT NULL DEFAULT 0, updated_at INTEGER NOT NULL, UNIQUE(bridge, external_id));
CREATE TABLE user_overlay(
  session_id TEXT PRIMARY KEY REFERENCES sessions(id), pinned INTEGER NOT NULL DEFAULT 0,
  muted INTEGER NOT NULL DEFAULT 0, note TEXT NULL, snooze_until INTEGER NULL);
