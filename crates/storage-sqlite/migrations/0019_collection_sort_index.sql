ALTER TABLE local_collections ADD COLUMN sort_key INTEGER NOT NULL DEFAULT 0;

WITH ordered AS (
  SELECT account_scope, collection_id,
         row_number() OVER (
           PARTITION BY account_scope, parent_id
           ORDER BY created_at, collection_id
         ) * 1024 AS next_sort_key
  FROM local_collections
)
UPDATE local_collections
SET sort_key = (
  SELECT next_sort_key FROM ordered
  WHERE ordered.account_scope = local_collections.account_scope
    AND ordered.collection_id = local_collections.collection_id
);

CREATE INDEX idx_local_collections_parent_sort
  ON local_collections(account_scope, parent_id, sort_key, collection_id);
CREATE INDEX idx_local_collection_items_entry
  ON local_collection_items(account_scope, entry_id);
