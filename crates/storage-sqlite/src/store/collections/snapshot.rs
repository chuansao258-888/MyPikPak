use super::*;
use mypikpak_domain::collections::{
    CollectionDeletePreview, DeletedCollectionItem, DeletedCollectionNode,
    DeletedCollectionSnapshot,
};

fn deleted_node(row: &rusqlite::Row<'_>) -> rusqlite::Result<DeletedCollectionNode> {
    Ok(DeletedCollectionNode {
        id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        created_at: row.get(3)?,
        updated_at: row.get(4)?,
        sort_key: row.get(5)?,
    })
}

impl mypikpak_core::collections::CollectionSnapshotStore for SqliteTransferStore {
    fn delete(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<DeletedCollectionSnapshot, DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            let sql = r#"
WITH RECURSIVE subtree(id) AS (
    SELECT collection_id FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2
    UNION
    SELECT c.collection_id FROM local_collections c
    JOIN subtree s ON c.parent_id = s.id
    WHERE c.account_scope = ?1
)
SELECT c.collection_id, c.parent_id, c.name, c.created_at, c.updated_at, c.sort_key
FROM local_collections c JOIN subtree s ON s.id = c.collection_id
WHERE c.account_scope = ?1
ORDER BY c.created_at, c.collection_id
"#;
            let mut stmt = tx.prepare_cached(sql).map_err(fail)?;
            let nodes = stmt
                .query_map(params![account, id], deleted_node)
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail)?;
            drop(stmt);
            let root_index = nodes
                .iter()
                .position(|node| node.id == id)
                .ok_or(DomainError::InvalidInput)?;
            let root = nodes[root_index].clone();
            let descendants = nodes
                .into_iter()
                .enumerate()
                .filter_map(|(index, node)| (index != root_index).then_some(node))
                .collect();
            let mut stmt = tx
                .prepare_cached(
                    r#"
SELECT i.collection_id, i.entry_id, i.added_at
FROM local_collection_items i
JOIN (
    WITH RECURSIVE subtree(id) AS (
        SELECT collection_id FROM local_collections
        WHERE account_scope = ?1 AND collection_id = ?2
        UNION
        SELECT c.collection_id FROM local_collections c
        JOIN subtree s ON c.parent_id = s.id
        WHERE c.account_scope = ?1
    )
    SELECT id FROM subtree
) s ON s.id = i.collection_id
WHERE i.account_scope = ?1
ORDER BY i.collection_id, i.entry_id
"#,
                )
                .map_err(fail)?;
            let items = stmt
                .query_map(params![account, id], |r| {
                    Ok(DeletedCollectionItem {
                        collection_id: r.get(0)?,
                        entry_id: r.get(1)?,
                        added_at: r.get(2)?,
                    })
                })
                .map_err(fail)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(fail)?;
            drop(stmt);
            tx.execute(
                r#"
WITH RECURSIVE subtree(id) AS (
    SELECT collection_id FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2
    UNION
    SELECT c.collection_id FROM local_collections c
    JOIN subtree s ON c.parent_id = s.id
    WHERE c.account_scope = ?1
)
DELETE FROM local_collection_items
WHERE account_scope = ?1 AND collection_id IN (SELECT id FROM subtree)
"#,
                params![account, id],
            )
            .map_err(fail)?;
            tx.execute(
                r#"
WITH RECURSIVE subtree(id) AS (
    SELECT collection_id FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2
    UNION
    SELECT c.collection_id FROM local_collections c
    JOIN subtree s ON c.parent_id = s.id
    WHERE c.account_scope = ?1
)
DELETE FROM local_collections
WHERE account_scope = ?1 AND collection_id IN (SELECT id FROM subtree)
"#,
                params![account, id],
            )
            .map_err(fail)?;
            tx.commit().map_err(fail)?;
            Ok(DeletedCollectionSnapshot {
                root,
                descendants,
                items,
            })
        })
    }
    fn restore(
        &self,
        account: &str,
        snapshot: DeletedCollectionSnapshot,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            let all = std::iter::once(&snapshot.root).chain(snapshot.descendants.iter()).collect::<Vec<_>>();
            if snapshot.descendants.iter().any(|node| node.id == snapshot.root.id) {
                return Err(DomainError::InvalidInput);
            }
            let mut snapshot_ids = std::collections::HashSet::with_capacity(all.len());
            for node in &all {
                if !snapshot_ids.insert(node.id.as_str()) || valid_name(&node.name).is_err() {
                    return Err(DomainError::InvalidInput);
                }
            }
            for node in &snapshot.descendants {
                if !node.parent_id.as_deref().is_some_and(|parent| snapshot_ids.contains(parent)) {
                    return Err(DomainError::InvalidInput);
                }
            }
            if snapshot.root.parent_id.as_deref().is_some_and(|parent| snapshot_ids.contains(parent)) {
                return Err(DomainError::InvalidInput);
            }
            let mut reachable = std::collections::HashSet::from([snapshot.root.id.as_str()]);
            loop {
                let previous_len = reachable.len();
                for node in &snapshot.descendants {
                    if node.parent_id.as_deref().is_some_and(|parent| reachable.contains(parent)) {
                        reachable.insert(node.id.as_str());
                    }
                }
                if reachable.len() == previous_len {
                    break;
                }
            }
            if reachable.len() != all.len() {
                return Err(DomainError::InvalidInput);
            }
            let mut item_ids = std::collections::HashSet::with_capacity(snapshot.items.len());
            for item in &snapshot.items {
                if !snapshot_ids.contains(item.collection_id.as_str())
                    || !item_ids.insert((item.collection_id.as_str(), item.entry_id.as_str()))
                {
                    return Err(DomainError::InvalidInput);
                }
            }
            for item in &all {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2)",
                    params![account, item.id],
                    |r| r.get(0),
                ).map_err(fail)?;
                if exists { return Err(DomainError::InvalidInput); }
            }
            if let Some(parent) = snapshot.root.parent_id.as_deref() {
                let exists: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2)",
                    params![account, parent],
                    |r| r.get(0),
                ).map_err(fail)?;
                if !exists { return Err(DomainError::InvalidInput); }
            }
            for item in &all {
                tx.execute(
                    "INSERT INTO local_collections(account_scope, collection_id, parent_id, name, created_at, updated_at, sort_key) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![account, item.id, item.parent_id, item.name, item.created_at, item.updated_at, item.sort_key],
                ).map_err(fail)?;
            }
            for item in &snapshot.items {
                tx.execute(
                    "INSERT INTO local_collection_items(account_scope, collection_id, entry_id, added_at) VALUES (?1, ?2, ?3, ?4)",
                    params![account, item.collection_id, item.entry_id, item.added_at],
                ).map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }
    fn delete_preview(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<CollectionDeletePreview, DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search_read(move |conn| {
            let sql = r#"
WITH RECURSIVE subtree(id) AS (
    SELECT collection_id FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2
    UNION
    SELECT c.collection_id FROM local_collections c
    JOIN subtree s ON c.parent_id = s.id
    WHERE c.account_scope = ?1
)
SELECT (SELECT count(*) FROM subtree WHERE id <> ?2),
       (SELECT count(DISTINCT i.entry_id)
        FROM local_collection_items i
        JOIN subtree s ON s.id = i.collection_id
        WHERE i.account_scope = ?1)
"#;
            conn.query_row(sql, params![account, id], |r| {
                Ok(CollectionDeletePreview {
                    descendants: r.get::<_, i64>(0)? as u64,
                    distinct_items: r.get::<_, i64>(1)? as u64,
                })
            })
            .map_err(fail)
        })
    }
}
