use super::*;

impl mypikpak_core::collections::CollectionTreeStore for SqliteTransferStore {
    fn list_tree(&self, account: &str) -> Result<Vec<CollectionNode>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "{NODE_SQL} ORDER BY c.parent_id, c.sort_key, c.collection_id"
                ))
                .map_err(fail)?;
            stmt.query_map([account], node)
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail)
        })
    }
    fn create(
        &self,
        account: &str,
        parent_id: Option<&str>,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let name = valid_name(name)?;
        let account = account.to_owned();
        let parent = parent_id.map(str::to_owned);
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            if let Some(ref id) = parent {
                ensure_collection_exists(&tx, &account, id)?;
            }
            let id: String = tx
                .query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))
                .map_err(fail)?;
            tx.execute(
                "INSERT INTO local_collections(account_scope, collection_id, parent_id, name, created_at, updated_at, sort_key)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?5,
                   coalesce((SELECT max(sort_key) + 1024 FROM local_collections WHERE account_scope=?1 AND parent_id IS ?3), 1024))",
                params![account, id, parent, name, now_ms],
            )
            .map_err(fail)?;
            let result = get_node(&tx, &account, &id)?;
            tx.commit().map_err(fail)?;
            Ok(result)
        })
    }
    fn rename(
        &self,
        account: &str,
        collection_id: &str,
        name: &str,
        now_ms: i64,
    ) -> Result<CollectionNode, DomainError> {
        let name = valid_name(name)?;
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            if tx.execute(
                "UPDATE local_collections SET name = ?3, updated_at = ?4 WHERE account_scope = ?1 AND collection_id = ?2",
                params![account, id, name, now_ms],
            ).map_err(fail)? == 0 {
                return Err(DomainError::InvalidInput);
            }
            let result = get_node(&tx, &account, &id)?;
            tx.commit().map_err(fail)?;
            Ok(result)
        })
    }

    fn move_collection(
        &self,
        account: &str,
        collection_id: &str,
        new_parent_id: Option<&str>,
        before_id: Option<&str>,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        let parent = new_parent_id.map(str::to_owned);
        let before = before_id.map(str::to_owned);
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            let old_parent: Option<String> = tx.query_row(
                "SELECT parent_id FROM local_collections WHERE account_scope=?1 AND collection_id=?2",
                params![account, id], |row| row.get(0),
            ).optional().map_err(fail)?.ok_or(DomainError::InvalidInput)?;
            if let Some(parent_id) = parent.as_deref() {
                ensure_collection_exists(&tx, &account, parent_id)?;
                let cycle: bool = tx.query_row(
                    "WITH RECURSIVE subtree(id) AS (
                       SELECT collection_id FROM local_collections WHERE account_scope=?1 AND collection_id=?2
                       UNION SELECT c.collection_id FROM local_collections c JOIN subtree s ON c.parent_id=s.id WHERE c.account_scope=?1
                     ) SELECT EXISTS(SELECT 1 FROM subtree WHERE id=?3)",
                    params![account, id, parent_id], |row| row.get(0),
                ).map_err(fail)?;
                if cycle { return Err(DomainError::InvalidInput); }
            }
            if before.as_deref() == Some(id.as_str()) { return Err(DomainError::InvalidInput); }
            let before_sort: Option<i64> = if let Some(before_id) = before.as_deref() {
                tx.query_row(
                    "SELECT sort_key FROM local_collections WHERE account_scope=?1 AND parent_id IS ?2 AND collection_id=?3",
                    params![account, parent, before_id], |row| row.get(0),
                ).optional().map_err(fail)?.ok_or(DomainError::InvalidInput).map(Some)?
            } else { None };
            let sort_key = if let (Some(before_id), Some(hi)) = (before.as_deref(), before_sort) {
                let previous: Option<i64> = tx.query_row(
                    "SELECT sort_key FROM local_collections WHERE account_scope=?1 AND parent_id IS ?2 AND collection_id<>?3 AND (sort_key,collection_id)<(SELECT sort_key,collection_id FROM local_collections WHERE account_scope=?1 AND collection_id=?4) ORDER BY sort_key DESC, collection_id DESC LIMIT 1",
                    params![account, parent, id, before_id], |row| row.get(0),
                ).optional().map_err(fail)?;
                let mut lo = previous.unwrap_or(hi.saturating_sub(2048));
                if hi.saturating_sub(lo) < 2 {
                    let mut stmt = tx.prepare("SELECT collection_id FROM local_collections WHERE account_scope=?1 AND parent_id IS ?2 AND collection_id<>?3 ORDER BY sort_key,collection_id").map_err(fail)?;
                    let peers = stmt.query_map(params![account,parent,id], |row| row.get::<_,String>(0)).map_err(fail)?.collect::<Result<Vec<_>,_>>().map_err(fail)?;
                    drop(stmt);
                    for (index, peer) in peers.iter().enumerate() {
                        tx.execute("UPDATE local_collections SET sort_key=?3 WHERE account_scope=?1 AND collection_id=?2", params![account,peer,(index as i64+1)*1024]).map_err(fail)?;
                    }
                    lo = if let Some(index) = peers.iter().position(|peer| peer == before_id) { if index == 0 { -1024 } else { index as i64 * 1024 } } else { return Err(DomainError::InvalidInput); };
                    let hi = (peers.iter().position(|peer| peer == before_id).unwrap_or(0) as i64 + 1) * 1024;
                    lo + (hi - lo) / 2
                } else { lo + (hi - lo) / 2 }
            } else {
                let max: Option<i64> = tx.query_row("SELECT max(sort_key) FROM local_collections WHERE account_scope=?1 AND parent_id IS ?2 AND collection_id<>?3", params![account,parent,id], |row| row.get(0)).map_err(fail)?;
                max.unwrap_or(0).saturating_add(1024)
            };
            tx.execute("UPDATE local_collections SET parent_id=?3, sort_key=?4 WHERE account_scope=?1 AND collection_id=?2", params![account,id,parent,sort_key]).map_err(fail)?;
            let _ = old_parent;
            tx.commit().map_err(fail)
        })
    }
}
