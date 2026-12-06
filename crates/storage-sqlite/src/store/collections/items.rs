use super::*;
use mypikpak_domain::{
    collections::{CollectionItem, CollectionMembership},
    drive::{DriveEntry, EntryId, EntryKind},
    time::format_rfc3339_utc_ms,
};
use std::collections::{HashMap, HashSet};

const ENTRY_MEMBERSHIPS_CHUNK_SIZE: usize = 500;

impl mypikpak_core::collections::CollectionItemsStore for SqliteTransferStore {
    fn list_items(
        &self,
        account: &str,
        collection_id: &str,
        include_descendants: bool,
    ) -> Result<Vec<CollectionItem>, DomainError> {
        let account = account.to_owned();
        let id = collection_id.to_owned();
        self.call_search_read(move |conn| {
            let sql = r#"
WITH RECURSIVE subtree(collection_id, depth) AS (
    SELECT collection_id, 0 FROM local_collections WHERE account_scope=?1 AND collection_id=?2
    UNION ALL
    SELECT c.collection_id, s.depth + 1 FROM local_collections c JOIN subtree s ON c.parent_id=s.collection_id
    WHERE c.account_scope=?1 AND ?3=1 AND s.depth < 64
), memberships AS (
    SELECT i.entry_id, min(i.added_at) AS added_at, min(s.depth) AS depth
    FROM subtree s JOIN local_collection_items i
      ON i.account_scope=?1 AND i.collection_id=s.collection_id
    GROUP BY i.entry_id
)
SELECT i.entry_id, i.added_at, e.entry_id, e.display_name, e.entry_kind,
       e.category, e.size_bytes, e.modified_at, e.created_at, e.starred
FROM memberships i
LEFT JOIN search_index_entries e
  ON e.account_scope = ?1
 AND e.entry_id = i.entry_id
 AND e.generation = (
     SELECT generation
     FROM search_index_generations
     WHERE account_scope = ?1 AND state IN ('active', 'building')
     ORDER BY CASE state WHEN 'active' THEN 0 ELSE 1 END, generation DESC
     LIMIT 1
 )
ORDER BY i.depth > 0, i.added_at, i.entry_id
"#;
            let mut stmt = conn.prepare_cached(sql).map_err(fail)?;
            let mut rows = stmt.query(params![account, id, include_descendants]).map_err(fail)?;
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
                        content_hash: None,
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
                ensure_collection_exists(&tx, &account, id)?;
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
        self.call_search_read(move |conn| entry_memberships_for_ids(conn, &account, &entries))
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

fn entry_memberships_for_ids(
    conn: &rusqlite::Connection,
    account: &str,
    entry_ids: &[String],
) -> Result<Vec<CollectionMembership>, DomainError> {
    let mut memberships = HashMap::<String, Vec<String>>::new();

    for chunk in entry_ids.chunks(ENTRY_MEMBERSHIPS_CHUNK_SIZE) {
        let mut seen = HashSet::with_capacity(chunk.len());
        let unique_ids = chunk
            .iter()
            .filter(|entry_id| seen.insert(entry_id.as_str()))
            .collect::<Vec<_>>();
        if unique_ids.is_empty() {
            continue;
        }

        let placeholders = (2..=unique_ids.len() + 1)
            .map(|index| format!("?{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        let sql = super::ENTRY_MEMBERSHIPS_SQL.replace("{}", &placeholders);
        let mut stmt = conn.prepare_cached(&sql).map_err(fail)?;
        let parameters =
            std::iter::once(account).chain(unique_ids.iter().map(|entry_id| entry_id.as_str()));
        let rows = stmt
            .query_map(rusqlite::params_from_iter(parameters), |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(fail)?;
        for row in rows {
            let (entry_id, collection_id) = row.map_err(fail)?;
            memberships.entry(entry_id).or_default().push(collection_id);
        }
    }

    Ok(entry_ids
        .iter()
        .map(|entry_id| CollectionMembership {
            entry_id: entry_id.clone(),
            collection_ids: memberships.get(entry_id).cloned().unwrap_or_default(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::trace::{TraceEvent, TraceEventCodes};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    fn membership_db() -> (tempfile::TempDir, SqliteTransferStore, rusqlite::Connection) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("memberships.sqlite");
        let store = SqliteTransferStore::open(&path).unwrap();
        let conn = rusqlite::Connection::open(path).unwrap();
        (dir, store, conn)
    }

    #[test]
    fn col_2g_memberships_single_query_per_chunk() {
        let (_dir, _store, mut conn) = membership_db();
        let statement_count = Arc::new(AtomicUsize::new(0));
        let parameter_counts = Arc::new(std::sync::Mutex::new(Vec::new()));
        let callback_count = Arc::clone(&statement_count);
        let callback_parameters = Arc::clone(&parameter_counts);
        conn.trace_v2(
            TraceEventCodes::SQLITE_TRACE_STMT,
            Some(move |event: TraceEvent<'_>| {
                if let TraceEvent::Stmt(stmt, sql) = event
                    && sql.starts_with("SELECT entry_id, collection_id FROM local_collection_items")
                {
                    callback_count.fetch_add(1, Ordering::Relaxed);
                    callback_parameters
                        .lock()
                        .unwrap()
                        .push(stmt.sql().matches('?').count());
                }
            }),
        )
        .unwrap();

        let entry_ids = (1..=1200)
            .map(|id| format!("entry-{id}"))
            .collect::<Vec<_>>();
        let mut entry_ids = entry_ids;
        entry_ids[1] = entry_ids[0].clone();
        let result = entry_memberships_for_ids(&conn, "a", &entry_ids).unwrap();

        assert_eq!(result.len(), 1200);
        assert_eq!(statement_count.load(Ordering::Relaxed), 3);
        assert_eq!(*parameter_counts.lock().unwrap(), [500, 501, 201]);
    }

    #[test]
    fn col_2g_memberships_query_plan_uses_entry_index() {
        let (_dir, _store, conn) = membership_db();
        let sql = super::super::ENTRY_MEMBERSHIPS_SQL.replace("{}", "?2");
        let plan = conn
            .prepare_cached(&format!("EXPLAIN QUERY PLAN {sql}"))
            .unwrap()
            .query_map(["a", "entry-2"], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();

        assert!(
            plan.iter()
                .any(|line| line.contains("idx_local_collection_items_entry")),
            "{plan:?}"
        );
    }
}
