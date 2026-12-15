-- Which coding agent a session runs (claude | opencode); fixed at spawn.
ALTER TABLE sessions ADD COLUMN agent TEXT NOT NULL DEFAULT 'claude';
