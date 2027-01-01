-- SAI-R6: rebuild playback_subtitle_choice so kind may be ai. 0021 has no
-- WITHOUT ROWID, STRICT, extra indexes, or empty-key CHECK.
CREATE TABLE playback_subtitle_choice_new (
    account_scope TEXT NOT NULL,
    entry_id TEXT NOT NULL,
    kind TEXT NOT NULL CHECK (kind IN ('embedded', 'cloud', 'server', 'off', 'ai')),
    choice_key TEXT NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (account_scope, entry_id)
);
INSERT INTO playback_subtitle_choice_new (
    account_scope, entry_id, kind, choice_key, updated_at
)
SELECT account_scope, entry_id, kind, choice_key, updated_at
FROM playback_subtitle_choice;
DROP TABLE playback_subtitle_choice;
ALTER TABLE playback_subtitle_choice_new RENAME TO playback_subtitle_choice;
