ALTER TABLE search_index_entries ADD COLUMN content_hash TEXT NULL;
CREATE INDEX idx_search_entries_files
  ON search_index_entries(account_scope, generation)
  WHERE entry_kind = 'file';
CREATE INDEX idx_search_entries_content_hash
  ON search_index_entries(
    account_scope, generation, content_hash, size_bytes
  )
  WHERE content_hash IS NOT NULL
    AND entry_kind = 'file';
CREATE INDEX idx_search_entries_content_hash_rows
  ON search_index_entries(
    account_scope, generation, content_hash, size_bytes,
    entry_id, category, parent_id, display_name, modified_at, created_at, starred
  )
  WHERE content_hash IS NOT NULL
    AND entry_kind = 'file';
