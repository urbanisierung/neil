-- Review loop of own PRs (docs/research/round-3-plan.md §2.1, rules H23-H29). Own tables,
-- nothing else changes. Written by the leader instance only.
-- review_loop: one row per PR under a loop. state is a `LoopState` name (snake_case).
CREATE TABLE review_loop (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  repo TEXT NOT NULL,
  pr INTEGER NOT NULL,
  session_id TEXT,
  head_sha TEXT NOT NULL DEFAULT '',
  state TEXT NOT NULL,
  round INTEGER NOT NULL DEFAULT 0,
  slack_channel TEXT,
  slack_ts TEXT,
  -- JSON array of findings (capped, redacted)
  findings TEXT NOT NULL DEFAULT '[]',
  last_error TEXT NOT NULL DEFAULT '',
  updated_at INTEGER NOT NULL,
  UNIQUE (repo, pr)
);
-- loop_step: every outward write is recorded here with compare-and-set before it runs (H24).
-- An INSERT that hits the primary key means the step was already taken.
CREATE TABLE loop_step (
  repo TEXT NOT NULL,
  pr INTEGER NOT NULL,
  head_sha TEXT NOT NULL,
  step TEXT NOT NULL,
  at INTEGER NOT NULL,
  PRIMARY KEY (repo, pr, head_sha, step)
);
