-- LC-35: a removed unfinished upload whose server task/placeholder still needs cleanup.
CREATE TABLE upload_remote_cleanups(
  upload_id TEXT PRIMARY KEY NOT NULL,
  account_scope TEXT NOT NULL,
  remote_task_id TEXT NOT NULL,
  remote_file_id TEXT NOT NULL,
  -- 1 from just before the server task is deleted
  task_delete_sent INTEGER NOT NULL DEFAULT 0 CHECK (task_delete_sent IN (0, 1)),
  -- starts of the app whose retry got no answer of the server
  unanswered_starts INTEGER NOT NULL DEFAULT 0 CHECK (unanswered_starts >= 0),
  created_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX idx_upload_remote_cleanups_account ON upload_remote_cleanups(account_scope);
