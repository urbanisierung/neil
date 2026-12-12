-- When the user last looked at a session (UI redesign round 3, D18: selected for 1.5 s with the
-- window focused). Kept in memory by the GUI and written with the next board sync, never on a
-- key press. NULL: never seen on this machine.
ALTER TABLE sessions ADD COLUMN last_seen INTEGER NULL;
