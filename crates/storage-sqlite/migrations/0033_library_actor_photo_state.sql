CREATE INDEX idx_library_actor_photos_state
ON library_actor_photos(account_scope, folded_name, state, checked_at, work_count);
