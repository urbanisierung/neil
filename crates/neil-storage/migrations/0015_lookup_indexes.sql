-- Per-session lookups (board facts, session detail) read these tables by session_id;
-- without an index each read scans the whole table.
CREATE INDEX IF NOT EXISTS comm_threads_sid ON comm_threads(session_id);
CREATE INDEX IF NOT EXISTS pr_trackers_sid ON pr_trackers(session_id);
