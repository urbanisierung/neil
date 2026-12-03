CREATE TABLE topics(
  id INTEGER PRIMARY KEY,
  parent_id INTEGER,
  title TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  archived_at INTEGER
);
CREATE TABLE session_topic(
  session_id TEXT PRIMARY KEY,
  topic_id INTEGER NOT NULL,
  origin TEXT NOT NULL
);
CREATE TABLE session_summary(
  session_id TEXT PRIMARY KEY,
  text TEXT NOT NULL,
  origin TEXT NOT NULL,
  model TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE learnings(
  id INTEGER PRIMARY KEY,
  session_id TEXT,
  topic_id INTEGER,
  kind TEXT NOT NULL,
  text TEXT NOT NULL,
  status TEXT NOT NULL,
  origin TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  decided_at INTEGER
);
