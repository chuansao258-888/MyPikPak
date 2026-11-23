CREATE TABLE cloud_operation_ledger (
  account_scope TEXT NOT NULL,
  operation_id TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('upload','cloud','extract')),
  request_id TEXT NOT NULL,
  operation_key TEXT NOT NULL,
  request_digest TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('pending','confirmed','outcome_unknown','failed')),
  attempts INTEGER NOT NULL DEFAULT 0,
  remote_ids TEXT,
  extract_id TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, operation_id),
  UNIQUE (account_scope, kind, request_id, operation_key)
);
CREATE INDEX cloud_operation_ledger_by_status
  ON cloud_operation_ledger(account_scope, status, updated_at);

CREATE TABLE upload_tasks (
  upload_id TEXT PRIMARY KEY NOT NULL,
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  item_key TEXT NOT NULL,
  source_grant_id TEXT NOT NULL,
  source_path TEXT NOT NULL,
  target_label TEXT NOT NULL,
  source_identity TEXT,
  source_size INTEGER NOT NULL,
  source_modified_at INTEGER NOT NULL,
  source_hash TEXT,
  target_folder_id TEXT,
  relative_dir TEXT NOT NULL DEFAULT '',
  display_name TEXT NOT NULL,
  total_bytes INTEGER NOT NULL,
  transferred_bytes INTEGER NOT NULL DEFAULT 0,
  next_offset INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL,
  upload_session_id TEXT,
  attempt_id INTEGER NOT NULL DEFAULT 0 CHECK (attempt_id >= 0),
  needs_reprobe INTEGER NOT NULL DEFAULT 0 CHECK (needs_reprobe IN (0,1)),
  remote_entry_id TEXT,
  final_name TEXT,
  operation_id TEXT NOT NULL,
  error_code TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  completed_at INTEGER,
  CHECK (total_bytes >= 0),
  CHECK (transferred_bytes >= 0 AND transferred_bytes <= total_bytes),
  CHECK (next_offset >= 0 AND next_offset <= total_bytes),
  CHECK (state IN ('queued','running','pausing','paused','completed','failed','removed')),
  CHECK (state <> 'completed' OR remote_entry_id IS NOT NULL),
  FOREIGN KEY (account_scope, request_id)
    REFERENCES transfer_requests(account_scope, request_id),
  FOREIGN KEY (account_scope, operation_id)
    REFERENCES cloud_operation_ledger(account_scope, operation_id)
);
CREATE UNIQUE INDEX upload_tasks_account_id ON upload_tasks(account_scope, upload_id);
CREATE UNIQUE INDEX upload_tasks_by_request_item
  ON upload_tasks(account_scope, request_id, item_key);
CREATE UNIQUE INDEX upload_tasks_by_operation
  ON upload_tasks(account_scope, operation_id);
CREATE INDEX upload_tasks_by_account_state
  ON upload_tasks(account_scope, state, created_at);

CREATE TABLE upload_request_items (
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  item_key TEXT NOT NULL,
  source_grant_id TEXT NOT NULL,
  outcome TEXT NOT NULL CHECK (outcome IN ('accepted','rejected','empty_directory')),
  upload_id TEXT,
  error_code TEXT,
  display_name TEXT NOT NULL,
  relative_dir TEXT NOT NULL,
  candidate_kind TEXT NOT NULL CHECK (candidate_kind IN ('file','directory')),
  file_count INTEGER NOT NULL CHECK (file_count >= 0),
  total_bytes INTEGER NOT NULL CHECK (total_bytes >= 0),
  expanded_file_count INTEGER NOT NULL CHECK (expanded_file_count >= 0),
  empty_directory_count INTEGER NOT NULL CHECK (empty_directory_count >= 0),
  PRIMARY KEY (account_scope, request_id, item_key),
  FOREIGN KEY (account_scope, request_id)
    REFERENCES transfer_requests(account_scope, request_id) ON DELETE CASCADE,
  FOREIGN KEY (account_scope, upload_id)
    REFERENCES upload_tasks(account_scope, upload_id),
  CHECK ((outcome = 'accepted') = (upload_id IS NOT NULL)),
  CHECK (outcome <> 'rejected' OR error_code IS NOT NULL)
);
