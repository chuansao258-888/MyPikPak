-- BRW-B17 / STU-B03: bounded local Recent/Starred facet pages.
-- Recent completeness check: an empty partial index proves no missing
-- created_at without scanning a generation.
CREATE INDEX IF NOT EXISTS idx_search_entries_missing_created_at
  ON search_index_entries(account_scope, generation)
  WHERE created_at IS NULL;

-- Recent window scan.
CREATE INDEX IF NOT EXISTS idx_search_entries_facet_recent
  ON search_index_entries(account_scope, generation, created_at)
  WHERE created_at IS NOT NULL;

-- Starred set scan.
CREATE INDEX IF NOT EXISTS idx_search_entries_facet_starred
  ON search_index_entries(account_scope, generation)
  WHERE starred = 1;