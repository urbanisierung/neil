-- Folders a local session was started with besides its working folder (`claude --add-dir`), so
-- `claude --resume` repeats them (docs/design/tui/08-local-repos.md). NULL: none; else a JSON
-- array of absolute paths.
ALTER TABLE session_resume ADD COLUMN add_dirs TEXT NULL;
