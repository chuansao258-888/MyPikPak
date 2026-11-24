-- M7a generation-based local search index, search history and typed
-- preferences (M7-D01/D07, M7-R3). Append-only: 0001/0002/0003 are never rewritten.
CREATE TABLE search_index_generations (
  account_scope TEXT NOT NULL,
  generation INTEGER NOT NULL CHECK (generation >= 1),
  state TEXT NOT NULL CHECK (state IN ('building','active','failed')),
  coverage TEXT NOT NULL DEFAULT 'partial' CHECK (coverage IN ('complete','partial')),
  coverage_reason TEXT,
  scanned_directories INTEGER NOT NULL DEFAULT 0 CHECK (scanned_directories >= 0),
  indexed_entries INTEGER NOT NULL DEFAULT 0 CHECK (indexed_entries >= 0),
  started_at INTEGER NOT NULL,
  finished_at INTEGER,
  error_code TEXT,
  sync_time TEXT,
  last_full_build_at INTEGER,
  PRIMARY KEY (account_scope, generation)
);
CREATE UNIQUE INDEX search_index_one_active ON search_index_generations(account_scope)
  WHERE state = 'active';

CREATE TABLE search_index_entries (
  account_scope TEXT NOT NULL,
  generation INTEGER NOT NULL,
  entry_id TEXT NOT NULL,
  parent_id TEXT,
  display_name TEXT NOT NULL,
  folded_name TEXT NOT NULL,
  entry_kind TEXT NOT NULL,
  category TEXT NOT NULL,
  size_bytes INTEGER,
  modified_at INTEGER,
  starred INTEGER NOT NULL DEFAULT 0 CHECK (starred IN (0,1)),
  shared INTEGER NOT NULL DEFAULT 0 CHECK (shared IN (0,1)),
  uploaded INTEGER NOT NULL DEFAULT 0 CHECK (uploaded IN (0,1)),
  PRIMARY KEY (account_scope, generation, entry_id),
  FOREIGN KEY (account_scope, generation)
    REFERENCES search_index_generations(account_scope, generation) ON DELETE CASCADE,
  CHECK (size_bytes IS NULL OR size_bytes >= 0)
);
CREATE INDEX search_index_entries_name
  ON search_index_entries(account_scope, generation, folded_name);
CREATE INDEX idx_search_entries_sort
  ON search_index_entries(account_scope, generation, COALESCE(modified_at, -1) DESC, entry_id, folded_name);
CREATE INDEX search_index_entries_filter
  ON search_index_entries(account_scope, generation, entry_kind, category, starred);
CREATE INDEX idx_search_entries_parent
  ON search_index_entries(account_scope, generation, parent_id);

CREATE VIRTUAL TABLE search_index_fts USING fts5(
  folded_name,
  content='search_index_entries',
  content_rowid='rowid',
  tokenize='trigram'
);

CREATE TRIGGER search_index_entries_ai AFTER INSERT ON search_index_entries BEGIN
  INSERT INTO search_index_fts(rowid, folded_name) VALUES (new.rowid, new.folded_name);
END;

CREATE TRIGGER search_index_entries_ad AFTER DELETE ON search_index_entries BEGIN
  INSERT INTO search_index_fts(search_index_fts, rowid, folded_name)
    VALUES ('delete', old.rowid, old.folded_name);
END;

CREATE TRIGGER search_index_entries_au AFTER UPDATE OF folded_name ON search_index_entries
WHEN old.folded_name IS NOT new.folded_name
BEGIN
  INSERT INTO search_index_fts(search_index_fts, rowid, folded_name)
    VALUES ('delete', old.rowid, old.folded_name);
  INSERT INTO search_index_fts(rowid, folded_name) VALUES (new.rowid, new.folded_name);
END;

CREATE TABLE search_history (
  account_scope TEXT NOT NULL,
  folded_keyword TEXT NOT NULL,
  keyword TEXT NOT NULL,
  last_used_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, folded_keyword)
);

CREATE TABLE user_preferences (
  scope_key TEXT NOT NULL,
  preference_key TEXT NOT NULL,
  value_json TEXT NOT NULL,
  value_version INTEGER NOT NULL DEFAULT 1 CHECK (value_version >= 1),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (scope_key, preference_key),
  CHECK (scope_key = 'device' OR scope_key LIKE 'account:%'),
  CHECK (length(value_json) <= 16384)
);
