-- H0 lane H-C (L09/L10/L27/L28), append-only.
-- L09: state-filtered page/count queries stop scanning the visible partition.
CREATE INDEX idx_library_works_state ON library_works(account_scope, visible, state);
-- L10: patch syncs load only works whose recorded parent (or id) is in scope.
CREATE INDEX idx_library_works_parent ON library_works(account_scope, last_parent_id);

-- L28: entity pages page on a maintained count instead of aggregating the kind.
ALTER TABLE library_entities ADD COLUMN work_count INTEGER NOT NULL DEFAULT 0;
UPDATE library_entities SET work_count=(
  SELECT count(*) FROM library_work_entities we
  WHERE we.account_scope=library_entities.account_scope AND we.entity_id=library_entities.entity_id);
CREATE INDEX idx_library_entities_count ON library_entities(account_scope, kind, work_count DESC, entity_id);
CREATE TRIGGER library_we_count_insert AFTER INSERT ON library_work_entities BEGIN
  UPDATE library_entities SET work_count=work_count+1
  WHERE account_scope=NEW.account_scope AND entity_id=NEW.entity_id;
END;
CREATE TRIGGER library_we_count_delete AFTER DELETE ON library_work_entities BEGIN
  UPDATE library_entities SET work_count=work_count-1
  WHERE account_scope=OLD.account_scope AND entity_id=OLD.entity_id;
END;
