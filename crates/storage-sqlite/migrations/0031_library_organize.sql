-- LIB-B39/B40 (phase P2): organize runs and their journal. Append-only.
CREATE TABLE library_organize_runs(
  account_scope TEXT NOT NULL,
  run_id TEXT NOT NULL,
  plan_id TEXT NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('planned','running','stopped','done','failed','undoing','undone')),
  destination_id TEXT NOT NULL,
  all_together INTEGER NOT NULL CHECK (all_together IN (0,1)),
  created_at INTEGER NOT NULL,
  started_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  finished_at INTEGER,
  error_code TEXT,
  resume_at INTEGER,
  PRIMARY KEY(account_scope, run_id)
) WITHOUT ROWID;
CREATE INDEX idx_library_organize_runs_updated ON library_organize_runs(account_scope, updated_at DESC, run_id);
CREATE UNIQUE INDEX idx_library_organize_runs_plan ON library_organize_runs(account_scope, plan_id);

CREATE TABLE library_organize_entries(
  account_scope TEXT NOT NULL,
  run_id TEXT NOT NULL,
  seq INTEGER NOT NULL CHECK (seq >= 0),
  group_key TEXT NOT NULL,
  entry_id TEXT NOT NULL,
  name TEXT NOT NULL,
  parent_before TEXT NOT NULL,
  intended_parent TEXT NOT NULL,
  request_id TEXT,
  outcome TEXT NOT NULL CHECK (outcome IN ('planned','pending','moved','failed','skipped_changed','skipped_unfinished','left','undone','unknown')),
  made_folder TEXT,
  is_folder_create INTEGER NOT NULL CHECK (is_folder_create IN (0,1)),
  updated_at INTEGER NOT NULL,
  left_reason TEXT,
  undo_request INTEGER NOT NULL DEFAULT 0 CHECK (undo_request IN (0,1)),
  undo_left_reason TEXT,
  PRIMARY KEY(account_scope, run_id, entry_id)
) WITHOUT ROWID;
CREATE INDEX idx_library_organize_entries_seq ON library_organize_entries(account_scope, run_id, seq);
