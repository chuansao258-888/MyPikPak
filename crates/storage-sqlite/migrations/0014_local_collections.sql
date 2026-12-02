CREATE TABLE local_collections (
  account_scope TEXT NOT NULL,
  collection_id TEXT NOT NULL,
  parent_id TEXT,
  name TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, collection_id)
);

CREATE TABLE local_collection_items (
  account_scope TEXT NOT NULL,
  collection_id TEXT NOT NULL,
  entry_id TEXT NOT NULL,
  added_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, collection_id, entry_id)
);
