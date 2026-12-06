CREATE TABLE local_work_covers (
  account_scope TEXT NOT NULL,
  folder_id TEXT NOT NULL,
  image_entry_id TEXT NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, folder_id)
);
