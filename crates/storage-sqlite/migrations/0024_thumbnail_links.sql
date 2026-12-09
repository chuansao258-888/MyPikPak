-- THC-B12 (plan thumb-link A): account-scoped signed thumbnail links,
-- written behind on the background lane and read on the read pool so a
-- local-first paint resolves links from SQLite instead of DRV-05.
CREATE TABLE thumbnail_links(
  account_scope TEXT NOT NULL,
  entry_id      TEXT NOT NULL,
  url           TEXT NOT NULL,      -- '' = API returned no thumbnail (negative record)
  expires_at    INTEGER NOT NULL,   -- epoch seconds
  PRIMARY KEY(account_scope, entry_id)
) WITHOUT ROWID;
CREATE INDEX idx_thumbnail_links_expiry ON thumbnail_links(account_scope, expires_at);
