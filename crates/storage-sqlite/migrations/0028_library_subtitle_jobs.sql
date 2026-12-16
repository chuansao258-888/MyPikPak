-- SCRX R1: subtitles are a background queue, independent of the write-op
-- state machine. One row per work folder; `state` drives the worker.
CREATE TABLE library_subtitle_jobs(
  account_scope TEXT NOT NULL, folder_id TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('pending','running','done','none','failed')),
  source TEXT, lang TEXT,
  attempts INTEGER NOT NULL DEFAULT 0, error_code TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(account_scope, folder_id)) WITHOUT ROWID;
CREATE INDEX idx_library_subtitle_pending ON library_subtitle_jobs(account_scope, state, updated_at);