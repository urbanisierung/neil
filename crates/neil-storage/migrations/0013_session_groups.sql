-- User groups of sessions in the left rail (an epic or a feature holding several sessions).
-- `source` is `user` (made by hand) or `auto` (made by automatic grouping); a session is in
-- at most one group. Personal, local-only data: never synced, never sent to a bridge.
CREATE TABLE session_group(
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  ord INTEGER NOT NULL,
  collapsed INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL DEFAULT 'user',
  created_at INTEGER NOT NULL
);
CREATE TABLE session_group_member(
  session_id TEXT PRIMARY KEY,
  group_id INTEGER NOT NULL REFERENCES session_group(id) ON DELETE CASCADE,
  ord INTEGER NOT NULL
);
CREATE INDEX session_group_member_group ON session_group_member(group_id, ord);
