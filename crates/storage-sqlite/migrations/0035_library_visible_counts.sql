DROP TRIGGER library_we_count_insert;
DROP TRIGGER library_we_count_delete;

CREATE TRIGGER library_we_count_insert AFTER INSERT ON library_work_entities
WHEN EXISTS (SELECT 1 FROM library_works WHERE account_scope=NEW.account_scope AND folder_id=NEW.folder_id AND visible=1)
BEGIN
  UPDATE library_entities SET work_count=work_count+1 WHERE account_scope=NEW.account_scope AND entity_id=NEW.entity_id;
END;
CREATE TRIGGER library_we_count_delete AFTER DELETE ON library_work_entities
WHEN EXISTS (SELECT 1 FROM library_works WHERE account_scope=OLD.account_scope AND folder_id=OLD.folder_id AND visible=1)
BEGIN
  UPDATE library_entities SET work_count=work_count-1 WHERE account_scope=OLD.account_scope AND entity_id=OLD.entity_id;
END;
CREATE TRIGGER library_work_count_visibility AFTER UPDATE OF visible ON library_works
WHEN OLD.visible<>NEW.visible
BEGIN
  UPDATE library_entities SET work_count=work_count+CASE WHEN NEW.visible=1 THEN 1 ELSE -1 END
  WHERE account_scope=NEW.account_scope AND entity_id IN (SELECT entity_id FROM library_work_entities WHERE account_scope=NEW.account_scope AND folder_id=NEW.folder_id);
END;
CREATE TRIGGER library_work_count_insert AFTER INSERT ON library_works WHEN NEW.visible=1
BEGIN
  UPDATE library_entities SET work_count=work_count+1 WHERE account_scope=NEW.account_scope AND entity_id IN (SELECT entity_id FROM library_work_entities WHERE account_scope=NEW.account_scope AND folder_id=NEW.folder_id);
END;
CREATE TRIGGER library_work_count_delete AFTER DELETE ON library_works WHEN OLD.visible=1
BEGIN
  UPDATE library_entities SET work_count=work_count-1 WHERE account_scope=OLD.account_scope AND entity_id IN (SELECT entity_id FROM library_work_entities WHERE account_scope=OLD.account_scope AND folder_id=OLD.folder_id);
END;
UPDATE library_entities AS e SET work_count=(SELECT count(*) FROM library_work_entities we JOIN library_works w ON w.account_scope=we.account_scope AND w.folder_id=we.folder_id AND w.visible=1 WHERE we.account_scope=e.account_scope AND we.entity_id=e.entity_id);
