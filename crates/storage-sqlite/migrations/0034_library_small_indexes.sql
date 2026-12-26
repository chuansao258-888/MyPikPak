CREATE INDEX idx_search_entries_folder
ON search_index_entries(account_scope, generation, parent_id)
WHERE entry_kind='folder';

CREATE INDEX idx_search_entries_video
ON search_index_entries(account_scope, generation, parent_id)
WHERE entry_kind='file' AND category='video';

CREATE INDEX idx_search_entries_sidecar
ON search_index_entries(account_scope, generation, parent_id)
WHERE entry_kind='file' AND substr(lower(display_name),-4) IN ('.srt','.ass','.ssa','.vtt','.nfo');
