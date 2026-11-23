CREATE TABLE transfer_requests (
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  request_digest TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, request_id)
);
CREATE TABLE transfers (
  transfer_id TEXT PRIMARY KEY NOT NULL,
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  source_entry_id TEXT NOT NULL,
  source_identity TEXT NOT NULL,
  display_name TEXT NOT NULL,
  category TEXT NOT NULL,
  relative_dir TEXT NOT NULL DEFAULT '',
  total_bytes INTEGER,
  transferred_bytes INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL,
  staging_path TEXT,
  staging_owner TEXT,
  staging_state TEXT NOT NULL DEFAULT 'none',
  destination_path TEXT NOT NULL,
  destination_label TEXT NOT NULL,
  commit_candidate TEXT,
  commit_expected_size INTEGER,
  commit_source_path TEXT,
  commit_source_volume_serial TEXT,
  commit_source_file_index TEXT,
  staging_volume_serial TEXT,
  staging_file_index TEXT,
  final_path TEXT,
  final_volume_serial TEXT,
  final_file_index TEXT,
  removal_intent INTEGER NOT NULL DEFAULT 0 CHECK (removal_intent IN (0, 1)),
  error_code TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  completed_at INTEGER,
  CHECK (total_bytes IS NULL OR total_bytes >= 0),
  CHECK (transferred_bytes >= 0),
  CHECK (total_bytes IS NULL OR transferred_bytes <= total_bytes),
  CHECK (state IN ('queued','running','pausing','paused','completed','failed','removed')),
  CHECK (staging_state IN ('none','owned','committing','absent')),
  CHECK ((staging_path IS NULL) = (staging_owner IS NULL)),
  CHECK ((staging_state IN ('owned','committing')) = (staging_path IS NOT NULL)),
  CHECK (staging_state <> 'committing' OR (commit_candidate IS NOT NULL AND commit_source_path IS NOT NULL)),
  FOREIGN KEY (account_scope, request_id)
    REFERENCES transfer_requests(account_scope, request_id)
);
CREATE INDEX transfers_by_account_state ON transfers(account_scope, state, created_at);
CREATE UNIQUE INDEX transfers_account_id ON transfers(account_scope, transfer_id);
CREATE UNIQUE INDEX transfers_by_request_item ON transfers(account_scope, request_id, source_entry_id, relative_dir);
CREATE UNIQUE INDEX transfers_staging_owner ON transfers(staging_owner) WHERE staging_owner IS NOT NULL;

CREATE TABLE transfer_request_items (
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  item_key TEXT NOT NULL,
  source_entry_id TEXT NOT NULL,
  outcome TEXT NOT NULL,
  transfer_id TEXT,
  error_code TEXT,
  PRIMARY KEY (account_scope, request_id, item_key),
  FOREIGN KEY (account_scope, request_id)
    REFERENCES transfer_requests(account_scope, request_id) ON DELETE CASCADE,
  FOREIGN KEY (account_scope, transfer_id)
    REFERENCES transfers(account_scope, transfer_id),
  CHECK (outcome IN ('accepted','rejected')),
  CHECK ((outcome = 'accepted') = (transfer_id IS NOT NULL)),
  CHECK (outcome = 'accepted' OR error_code IS NOT NULL)
);