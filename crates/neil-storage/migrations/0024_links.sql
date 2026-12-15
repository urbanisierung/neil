-- Neil's own links between a local session and another session or a PR (enterprise PLAN C1).
-- Local only: never sent anywhere. `kind`: teleport | from_pr | manual.
CREATE TABLE IF NOT EXISTS links (
    local_session_id TEXT    NOT NULL,
    other_id         TEXT    NOT NULL,
    kind             TEXT    NOT NULL,
    created_at       INTEGER NOT NULL,
    PRIMARY KEY (local_session_id, other_id)
);
CREATE INDEX IF NOT EXISTS links_other ON links(other_id);
