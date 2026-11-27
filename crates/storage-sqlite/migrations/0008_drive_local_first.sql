-- DRV-R2 local-first folder coverage and Recent ordering metadata.
ALTER TABLE search_index_entries ADD COLUMN created_at INTEGER;

CREATE TABLE search_folder_coverage (
  account_scope TEXT NOT NULL,
  generation INTEGER NOT NULL,
  parent_id TEXT NOT NULL,
  complete INTEGER NOT NULL DEFAULT 0 CHECK (complete IN (0,1)),
  last_reconciled_at INTEGER,
  PRIMARY KEY (account_scope, generation, parent_id),
  FOREIGN KEY (account_scope, generation)
    REFERENCES search_index_generations(account_scope, generation) ON DELETE CASCADE
);
