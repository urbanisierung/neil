-- Per-spawn launch args that `claude --resume` must repeat (a resumed session otherwise runs on
-- Claude's default model and without its pre-allowed tools). NULL: none stored (older rows, plain
-- spawns); `allowed_tools` is a JSON array of rules.
ALTER TABLE session_resume ADD COLUMN model TEXT NULL;
ALTER TABLE session_resume ADD COLUMN allowed_tools TEXT NULL;
