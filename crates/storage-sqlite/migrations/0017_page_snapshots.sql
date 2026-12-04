CREATE TABLE page_snapshots (
  account_scope TEXT NOT NULL,
  page_key TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, page_key)
);