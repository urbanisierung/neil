CREATE TABLE ext_prs(
  repo TEXT NOT NULL,
  number INTEGER NOT NULL,
  role TEXT NOT NULL,
  title TEXT NOT NULL,
  url TEXT NOT NULL,
  author TEXT NOT NULL,
  state TEXT NOT NULL,
  draft INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  fetched_at INTEGER NOT NULL,
  PRIMARY KEY(repo, number, role)
);
CREATE TABLE ui_kv(
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
