-- BRW-B17 slice 2 / STU-B01 / STU-B06: persisted first page of the
-- Recent and Starred facets, keyed by account and facet query. Row data only
-- (no URLs, grants or other secrets); cleared with the account's local index.
CREATE TABLE drive_facet_page_snapshots (
  account_scope TEXT NOT NULL,
  facet TEXT NOT NULL CHECK (facet IN ('recent','starred')),
  filter_category TEXT NOT NULL,
  sort_field TEXT NOT NULL,
  sort_direction TEXT NOT NULL,
  position INTEGER NOT NULL CHECK (position >= 0),
  entry_id TEXT NOT NULL,
  entry_kind TEXT NOT NULL,
  category TEXT NOT NULL,
  display_name TEXT NOT NULL,
  size_bytes INTEGER,
  modified_at INTEGER,
  created_at INTEGER,
  starred INTEGER NOT NULL DEFAULT 0 CHECK (starred IN (0,1)),
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (account_scope, facet, filter_category, sort_field, sort_direction, position),
  CHECK (size_bytes IS NULL OR size_bytes >= 0)
);