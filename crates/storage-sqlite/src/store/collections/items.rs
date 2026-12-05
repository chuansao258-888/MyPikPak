use super::*;
use mypikpak_domain::{
    collections::{CollectionItem, CollectionMembership},
    drive::{DriveEntry, EntryId, EntryKind},
    time::format_rfc3339_utc_ms,
};

impl mypikpak_core::collections::CollectionItemsStore for SqliteTransferStore {
    fn list_items(
        &self,
        account: &str,
        collection_id: &str,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search_read(move |conn| {
            let sql = r#"
SELECT i.entry_id, i.added_at, e.entry_id, e.display_name, e.entry_kind,
       e.category, e.size_bytes, e.modified_at, e.created_at, e.starred
FROM local_collection_items i
LEFT JOIN search_index_entries e
  ON e.account_scope = i.account_scope
 AND e.entry_id = i.entry_id
 AND e.generation = (
     SELECT generation
     FROM search_index_generations
     WHERE account_scope = i.account_scope AND state IN ('active', 'building')
     ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END, generation DESC
     LIMIT 1
 )
WHERE i.account_scope = ?1 AND i.collection_id = ?2
ORDER BY i.added_at, i.entry_id
"#;
            let mut stmt = conn.prepare(sql).map_err(fail)?;
            let mut rows = stmt.query(params![account, id]).map_err(fail)?;
            let mut result = Vec::new();
            while let Some(r) = rows.next().map_err(fail)? {
                let entry_id: String = r.get(0).map_err(fail)?;
                let exists: Option<String> = r.get(2).map_err(fail)?;
                let entry = if let Some(id) = exists {
                    let kind: String = r.get(4).map_err(fail)?;
                    let kind = match kind.as_str() {
                        "file" => EntryKind::File,
                        "folder" => EntryKind::Folder,
                        _ => return Err(DomainError::StorageFailed),
                    };
                    let category: String = r.get(5).map_err(fail)?;
                    Some(DriveEntry {
                        width: None,
                        height: None,
                        id: EntryId(id),
                        name: r.get(3).map_err(fail)?,
                        kind,
                        category: category_from(&category).map_err(fail)?,
                        size_bytes: r
                            .get::<_, Option<i64>>(6)
                            .map_err(fail)?
                            .map(|v| v.max(0) as u64),
                        modified_at: r
                            .get::<_, Option<i64>>(7)
                            .map_err(fail)?
                            .map(format_rfc3339_utc_ms),
                        created_at: r
                            .get::<_, Option<i64>>(8)
                            .map_err(fail)?
                            .map(format_rfc3339_utc_ms),
                        starred: r.get::<_, i64>(9).map_err(fail)? != 0,
                    })
                } else {
                    None
                };
                result.push(CollectionItem {
                    entry_id,
                    added_at_ms: r.get(1).map_err(fail)?,
                    entry,
                });
            }
            Ok(result)
        })
    }
    fn set_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
        add_collection_ids: &[String],
        remove_collection_ids: &[String],
        now_ms: i64,
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        let add = add_collection_ids.to_vec();
        let remove = remove_collection_ids.to_vec();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            for id in add.iter().chain(remove.iter()) {
                get_node(&tx, &account, id)?;
            }
            for id in &add {
                for entry in &entries {
                    tx.execute(
                        "INSERT OR IGNORE INTO local_collection_items VALUES (?1, ?2, ?3, ?4)",
                        params![account, id, entry, now_ms],
                    )
                    .map_err(fail)?;
                }
            }
            for id in &remove {
                for entry in &entries {
                    tx.execute(
                        "DELETE FROM local_collection_items WHERE account_scope = ?1 AND collection_id = ?2 AND entry_id = ?3",
                        params![account, id, entry],
                    )
                    .map_err(fail)?;
                }
            }
            tx.commit().map_err(fail)
        })
    }
    fn remove_items(
        &self,
        account: &str,
        collection_id: &str,
        entry_ids: &[String],
    ) -> Result<(), DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            for entry in entries {
                tx.execute(
                    "DELETE FROM local_collection_items WHERE account_scope = ?1 AND collection_id = ?2 AND entry_id = ?3",
                    params![account, id, entry],
                )
                .map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }
    fn entry_memberships(
        &self,
        account: &str,
        entry_ids: &[String],
    ) -> Result<Vec<CollectionMembership>, DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search_read(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT collection_id FROM local_collection_items WHERE account_scope = ?1 AND entry_id = ?2 ORDER BY collection_id",
                )
                .map_err(fail)?;
            let mut out = Vec::new();
            for entry in entries {
                let ids = stmt
                    .query_map(params![account, entry], |r| r.get(0))
                    .map_err(fail)?
                    .collect::<Result<Vec<_>, _>>()
                    .map_err(fail)?;
                out.push(CollectionMembership {
                    entry_id: entry,
                    collection_ids: ids,
                });
            }
            Ok(out)
        })
    }
    fn purge_entries(&self, account: &str, entry_ids: &[String]) -> Result<(), DomainError> {
        let account = account.to_owned();
        let entries = entry_ids.to_vec();
        self.call_search(move |conn| {
            let tx = conn.transaction().map_err(fail)?;
            for entry in entries {
                tx.execute(
                    "DELETE FROM local_collection_items WHERE account_scope = ?1 AND entry_id = ?2",
                    params![account, entry],
                )
                .map_err(fail)?;
            }
            tx.commit().map_err(fail)
        })
    }
}
