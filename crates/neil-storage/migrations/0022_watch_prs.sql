-- Open PRs of watched repositories carrying the configured label (`[[source]] kind = "pr_watch"`).
-- `reasons`: why the PR is not ready, fixed wording joined by "; " (empty ⇒ ready).
CREATE TABLE IF NOT EXISTS watch_prs (
    repo       TEXT    NOT NULL,
    number     INTEGER NOT NULL,
    source     TEXT    NOT NULL,
    title      TEXT    NOT NULL,
    url        TEXT    NOT NULL,
    author     TEXT    NOT NULL,
    mine       INTEGER NOT NULL,
    draft      INTEGER NOT NULL,
    head_sha   TEXT    NOT NULL,
    ready      INTEGER NOT NULL,
    reasons    TEXT    NOT NULL,
    updated_at INTEGER NOT NULL,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY (repo, number)
);
