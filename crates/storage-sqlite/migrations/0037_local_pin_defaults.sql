CREATE TABLE local_pin_defaults (
    account_scope TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (account_scope, name)
) WITHOUT ROWID;
