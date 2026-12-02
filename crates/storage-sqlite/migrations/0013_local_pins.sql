CREATE TABLE local_pins (
    account_scope TEXT NOT NULL,
    entry_id TEXT NOT NULL,
    parent_id TEXT,
    name TEXT NOT NULL,
    entry_kind TEXT NOT NULL,
    category TEXT NOT NULL,
    pinned_at INTEGER NOT NULL,
    PRIMARY KEY (account_scope, entry_id)
);
