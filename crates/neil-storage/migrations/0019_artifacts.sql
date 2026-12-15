-- Artifacts (claude.ai pages) that Neil's sessions published or linked: metadata only
-- (docs/design/artifacts.md). `artifact_scan` holds the watermarks of the transcript scans.
CREATE TABLE artifacts (
  profile TEXT NOT NULL,
  id TEXT NOT NULL,
  url TEXT NOT NULL,
  title TEXT,
  rel TEXT NOT NULL,
  session_id TEXT,
  source TEXT NOT NULL,
  local_file TEXT,
  first_seen INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  seen_at INTEGER NOT NULL,
  PRIMARY KEY (profile, id)
);
CREATE INDEX artifacts_by_updated ON artifacts(profile, updated_at DESC);
CREATE INDEX artifacts_by_session ON artifacts(session_id);
CREATE TABLE artifact_scan (
  key TEXT PRIMARY KEY,
  mark TEXT NOT NULL
);
