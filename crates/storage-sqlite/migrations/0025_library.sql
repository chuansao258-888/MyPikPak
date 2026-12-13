CREATE TABLE library_roots(
  account_scope TEXT NOT NULL, root_id TEXT NOT NULL,
  content_kind TEXT NOT NULL CHECK (content_kind IN ('jav')),
  added_at INTEGER NOT NULL,
  PRIMARY KEY(account_scope, root_id)) WITHOUT ROWID;

CREATE TABLE library_works(
  account_scope TEXT NOT NULL, folder_id TEXT NOT NULL, root_id TEXT NOT NULL,
  state TEXT NOT NULL CHECK (state IN ('unscraped','no_code','scraped','nfo','nfo_invalid','failed','missing','outside')),
  visible INTEGER NOT NULL CHECK (visible IN (0,1)),
  code TEXT, title TEXT, original_title TEXT, release_date TEXT, runtime_min INTEGER,
  rating REAL, plot TEXT, source TEXT, source_url TEXT,
  manual_code TEXT,
  last_parent_id TEXT,                                     -- LIB-B02 missing 判定用（LIB1A-F19 裁定）
  nfo_entry_id TEXT, nfo_modified_at INTEGER,
  discovered_at INTEGER NOT NULL, scraped_at INTEGER, updated_at INTEGER NOT NULL,
  PRIMARY KEY(account_scope, folder_id)) WITHOUT ROWID;
CREATE INDEX idx_library_works_added   ON library_works(account_scope, visible, discovered_at DESC, folder_id);
CREATE INDEX idx_library_works_release ON library_works(account_scope, visible, release_date DESC, folder_id);
CREATE INDEX idx_library_works_root    ON library_works(account_scope, root_id);

CREATE TABLE library_write_ops(
  account_scope TEXT NOT NULL, op_id TEXT NOT NULL, folder_id TEXT NOT NULL,
  step TEXT NOT NULL CHECK (step IN ('organize','upload','replace','rename','commit','done','failed')),
  attempt INTEGER NOT NULL DEFAULT 0, payload_json TEXT NOT NULL,
  error_code TEXT, updated_at INTEGER NOT NULL,
  PRIMARY KEY(account_scope, op_id)) WITHOUT ROWID;
CREATE INDEX idx_library_write_ops_folder ON library_write_ops(account_scope, folder_id);

CREATE TABLE library_dmm_prefixes(
  label_prefix TEXT PRIMARY KEY, dmm_prefix TEXT NOT NULL, learned_at INTEGER NOT NULL) WITHOUT ROWID;

CREATE TABLE library_removed_values(
  account_scope TEXT NOT NULL, folder_id TEXT NOT NULL, kind TEXT NOT NULL, folded_name TEXT NOT NULL, removed_at INTEGER NOT NULL,
  PRIMARY KEY(account_scope, folder_id, kind, folded_name)) WITHOUT ROWID;

CREATE TABLE library_entities(
  entity_id INTEGER PRIMARY KEY, account_scope TEXT NOT NULL,
  kind TEXT NOT NULL CHECK (kind IN ('actor','series','studio','label','director','tag')),
  name TEXT NOT NULL, folded_name TEXT NOT NULL,
  avatar_entry_id TEXT,
  UNIQUE(account_scope, kind, folded_name));

CREATE TABLE library_work_entities(
  account_scope TEXT NOT NULL, folder_id TEXT NOT NULL, entity_id INTEGER NOT NULL,
  kind TEXT NOT NULL, ord INTEGER NOT NULL,
  PRIMARY KEY(account_scope, folder_id, entity_id)) WITHOUT ROWID;
CREATE INDEX idx_library_we_entity ON library_work_entities(account_scope, entity_id, folder_id);
CREATE INDEX idx_library_we_kind   ON library_work_entities(account_scope, kind, entity_id);
