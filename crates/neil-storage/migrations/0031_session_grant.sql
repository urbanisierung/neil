-- Session grants (TUI round 3, E9; docs/GRANTS.md): a scoped, expiring auto-allow for one
-- MCP tool of one local claude session. Kept so a restart of Neil still shows live grants
-- and can revoke them; rows of ended sessions are deleted on load. Holds the tool name, the
-- pinned pointers and values (identifiers that passed the redactor), times and counts.
-- Never an unpinned argument. Own table: nothing else changes.
CREATE TABLE session_grant (
  id TEXT PRIMARY KEY,
  session_id TEXT NOT NULL,
  tool TEXT NOT NULL,
  -- JSON array of {"pointer": "/channel", "value": "C123"}
  pins TEXT NOT NULL,
  created_ms INTEGER NOT NULL,
  expires_ms INTEGER NOT NULL,
  max_uses INTEGER,
  uses INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX session_grant_session ON session_grant(session_id);
