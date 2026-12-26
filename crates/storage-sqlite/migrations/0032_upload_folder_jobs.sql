-- LUP L1: one job per top folder of a large drop (LUP-B10..B1A).
-- 0031 belongs to the organizing lane and is inserted before this row at the
-- merge; `migrations::apply` matches applied versions by number, not position.
ALTER TABLE upload_tasks ADD COLUMN folder_job_id TEXT;
CREATE TABLE upload_folder_jobs (
  job_id TEXT PRIMARY KEY NOT NULL,
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  position INTEGER NOT NULL CHECK (position >= 0),
  source_root TEXT NOT NULL,
  display_name TEXT NOT NULL,
  target_folder_id TEXT,
  target_parent_id TEXT,
  target_label TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('counting','running','paused','stopped','done')),
  reason TEXT,
  cursor TEXT,
  files_total INTEGER CHECK (files_total >= 0),
  bytes_total INTEGER CHECK (bytes_total >= 0),
  files_done INTEGER NOT NULL DEFAULT 0 CHECK (files_done >= 0),
  bytes_done INTEGER NOT NULL DEFAULT 0 CHECK (bytes_done >= 0),
  files_skipped INTEGER NOT NULL DEFAULT 0 CHECK (files_skipped >= 0),
  resent INTEGER NOT NULL DEFAULT 0 CHECK (resent IN (0, 1)),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  completed_at INTEGER,
  FOREIGN KEY (account_scope, request_id)
    REFERENCES transfer_requests(account_scope, request_id)
);
CREATE INDEX idx_upload_folder_jobs_account_position
  ON upload_folder_jobs(account_scope, position);
-- One file of a job. Before the next index: of two equal plans SQLite takes the
-- later index, and the reads of a whole job want the one with the state.
CREATE INDEX idx_upload_tasks_job_item
  ON upload_tasks(folder_job_id, item_key) WHERE folder_job_id IS NOT NULL;
CREATE INDEX idx_upload_tasks_folder_job
  ON upload_tasks(folder_job_id, state, item_key) WHERE folder_job_id IS NOT NULL;
CREATE TABLE upload_folder_paths (
  job_id TEXT NOT NULL REFERENCES upload_folder_jobs(job_id) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  reason TEXT,
  PRIMARY KEY (job_id, relative_path)
) WITHOUT ROWID;
CREATE INDEX idx_upload_folder_pending ON upload_folder_paths(job_id, relative_path)
  WHERE reason IS NULL;
CREATE INDEX idx_upload_folder_failed_paths ON upload_folder_paths(job_id, relative_path)
  WHERE reason IS NOT NULL;
CREATE TABLE upload_folder_request_jobs (
  account_scope TEXT NOT NULL,
  request_id TEXT NOT NULL,
  ordinal INTEGER NOT NULL,
  source_grant_id TEXT,
  display_name TEXT NOT NULL,
  duplicate INTEGER NOT NULL,
  file_count INTEGER NOT NULL,
  total_bytes INTEGER NOT NULL,
  expanded_file_count INTEGER NOT NULL,
  job_id TEXT NOT NULL REFERENCES upload_folder_jobs(job_id) ON DELETE CASCADE,
  PRIMARY KEY (account_scope, request_id, ordinal),
  FOREIGN KEY (account_scope, request_id) REFERENCES transfer_requests(account_scope, request_id)
) WITHOUT ROWID;
CREATE INDEX idx_upload_folder_request_job ON upload_folder_request_jobs(job_id);
