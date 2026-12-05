use super::*;

impl mypikpak_core::collections::CollectionTreeStore for SqliteTransferStore {
    fn list_tree(&self, account: &str) -> Result<Vec<CollectionNode>, DomainError> {
        let account = account.to_owned();
        self.call_search_read(move |conn| {
            let mut stmt = conn
                .prepare(&format!(
                    "{NODE_SQL} ORDER BY c.created_at, c.collection_id"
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
                get_node(&tx, &account, id)?;
            }
            let id: String = tx
                .query_row("SELECT lower(hex(randomblob(16)))", [], |r| r.get(0))
                .map_err(fail)?;
            tx.execute(
                "INSERT INTO local_collections VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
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
}
