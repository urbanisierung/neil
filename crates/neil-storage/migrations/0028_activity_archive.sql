-- Archived activities (lanes): hidden from every list, kept so a derived activity is not
-- re-created by the next refresh. Own table, so no column of `activity` changes.
CREATE TABLE activity_archive (
  activity_id INTEGER PRIMARY KEY REFERENCES activity(id) ON DELETE CASCADE,
  archived_at INTEGER NOT NULL
);

-- Live output of a command watch (newest rows kept): start / out / err / exit lines.
CREATE TABLE activity_log (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  activity_id INTEGER NOT NULL REFERENCES activity(id) ON DELETE CASCADE,
  ts INTEGER NOT NULL,
  kind TEXT NOT NULL,
  text TEXT NOT NULL
);
CREATE INDEX activity_log_by_activity ON activity_log(activity_id, id);
