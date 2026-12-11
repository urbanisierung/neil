-- Session profiles (docs/design/tui/05-lanes.md L14): the profile a local session started
-- from, its instructions (`claude --append-system-prompt`) and permission mode, so
-- `claude --resume` repeats them. NULL: no profile (a session with a profile name, even
-- '', is listed under "Loose sessions" while it is in no project).
ALTER TABLE session_resume ADD COLUMN profile TEXT NULL;
ALTER TABLE session_resume ADD COLUMN append_prompt TEXT NULL;
ALTER TABLE session_resume ADD COLUMN permission_mode TEXT NULL;
