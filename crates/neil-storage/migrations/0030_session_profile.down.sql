-- Reverse of 0030_session_profile.sql (tests and manual downgrades only).
ALTER TABLE session_resume DROP COLUMN permission_mode;
ALTER TABLE session_resume DROP COLUMN append_prompt;
ALTER TABLE session_resume DROP COLUMN profile;
