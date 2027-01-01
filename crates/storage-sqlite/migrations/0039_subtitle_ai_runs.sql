CREATE TABLE subtitle_ai_runs (
    account_scope TEXT NOT NULL, entry_id TEXT NOT NULL, target_lang TEXT NOT NULL,
    asked_source_lang TEXT, source_lang TEXT, audio_track TEXT, video_name TEXT NOT NULL,
    parent_id TEXT, duration_ms INTEGER NOT NULL,
    done_ranges TEXT NOT NULL, lines TEXT NOT NULL, state TEXT NOT NULL,
    request_id TEXT NOT NULL, uploaded_entry_id TEXT, updated_at INTEGER NOT NULL,
    PRIMARY KEY(account_scope, entry_id, target_lang)
);
CREATE INDEX idx_subtitle_ai_open_uploads ON subtitle_ai_runs(account_scope, state);
CREATE INDEX idx_subtitle_ai_updated ON subtitle_ai_runs(updated_at);
