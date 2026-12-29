CREATE TABLE duplicate_keep_rules(
  account_scope TEXT PRIMARY KEY,
  rules_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL
) WITHOUT ROWID;
