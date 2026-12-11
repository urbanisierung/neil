-- Activity kinds (docs/design/tui/12-activities-r2.md §3.2, lane tui10-kind). Two own tables,
-- nothing else changes. Rows go with their activity (ON DELETE CASCADE); an archived activity
-- keeps them.
-- activity_state: the last known state of a polled row, written on a job by the leader
-- instance and read with the snapshot; survives a restart and is what other instances show.
-- Never a secret: text and facts are capped, a URL is kept only when it is https.
CREATE TABLE activity_state (
  activity_id INTEGER PRIMARY KEY REFERENCES activity(id) ON DELETE CASCADE,
  state TEXT NOT NULL,
  needs INTEGER NOT NULL DEFAULT 0,
  text TEXT NOT NULL DEFAULT '',
  url TEXT,
  -- JSON array of [label, value]
  facts TEXT NOT NULL DEFAULT '[]',
  read_at INTEGER NOT NULL
);
-- activity_spec: the JSON a kind needs to do its work (a workflow and branch, a note's text).
-- No secret, no environment.
CREATE TABLE activity_spec (
  activity_id INTEGER PRIMARY KEY REFERENCES activity(id) ON DELETE CASCADE,
  spec TEXT NOT NULL
);
