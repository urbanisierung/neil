-- Reverse of 0027_resume_add_dirs.sql (tests and manual downgrades only).
ALTER TABLE session_resume DROP COLUMN add_dirs;
