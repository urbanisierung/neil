-- Cloud poll looks a session up by cloud_session_id (per cloud row) and by discovery key in
-- prompt_sha (per branch); without an index each lookup scans every session (O(n^2) per poll).
CREATE INDEX IF NOT EXISTS sessions_cloud_sid ON sessions(cloud_session_id);
CREATE INDEX IF NOT EXISTS sessions_prompt_sha ON sessions(prompt_sha);
