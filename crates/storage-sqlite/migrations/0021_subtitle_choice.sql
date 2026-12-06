CREATE TABLE playback_subtitle_choice (
    account_scope TEXT NOT NULL,
    entry_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('embedded', 'cloud', 'server', 'off')),
    choice_key TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (account_scope, entry_id)
);
