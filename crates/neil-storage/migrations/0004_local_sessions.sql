-- Where a session runs (cloud | local) and, for a local one, its canonical working directory.
ALTER TABLE sessions ADD COLUMN location TEXT NOT NULL DEFAULT 'cloud';
ALTER TABLE sessions ADD COLUMN work_dir TEXT;
