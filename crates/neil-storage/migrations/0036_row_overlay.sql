-- Snooze and reminders of activity rows (docs/research/round-3-plan.md §2.6). Sessions keep
-- `user_overlay`; this table is for the other rows. Rows go with their activity.
CREATE TABLE row_overlay (
  activity_id INTEGER PRIMARY KEY REFERENCES activity(id) ON DELETE CASCADE,
  snooze_until INTEGER,
  remind_at INTEGER,
  remind_text TEXT NOT NULL DEFAULT ''
);
