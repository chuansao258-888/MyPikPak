-- APH actor photos (phase 1): one photo row per (account, folded actor name).
CREATE TABLE library_actor_photos(
  account_scope TEXT NOT NULL,
  folded_name TEXT NOT NULL,
  state TEXT NOT NULL,
  checked_at INTEGER NOT NULL,
  work_count INTEGER NOT NULL,
  image BLOB,
  PRIMARY KEY(account_scope,folded_name),
  CHECK((state='ok' AND image IS NOT NULL AND length(image) BETWEEN 1 AND 49152)
     OR (state='none' AND image IS NULL))
) WITHOUT ROWID;
