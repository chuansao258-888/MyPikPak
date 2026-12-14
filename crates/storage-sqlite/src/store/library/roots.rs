use crate::store::SqliteTransferStore;
use mypikpak_domain::{
    error::DomainError,
    library::{ContentKind, LibraryRoot},
};
use rusqlite::{OptionalExtension, Row};

const ROOTS_SQL: &str = "SELECT root_id,content_kind,added_at FROM library_roots WHERE account_scope=?1 ORDER BY added_at,root_id";

const ROOT_IS_ACTIVE_FOLDER_SQL: &str = "SELECT EXISTS(SELECT 1 FROM search_index_generations g JOIN search_index_entries e ON e.account_scope=g.account_scope AND e.generation=g.generation WHERE g.account_scope=?1 AND g.state='active' AND e.entry_id=?2 AND e.entry_kind='folder')";

const ACTIVE_GENERATION_SQL: &str =
    "SELECT generation FROM search_index_generations WHERE account_scope=?1 AND state='active'";

/// Descendant already-imported roots of candidate `?2` (merge direction:
/// the candidate becomes the root, children are absorbed).
pub(super) const MERGE_CHILDREN_SQL: &str = "WITH RECURSIVE tree(id,depth) AS (SELECT ?2,0 UNION ALL SELECT e.entry_id,t.depth+1 FROM tree t CROSS JOIN search_index_entries e ON e.parent_id=t.id WHERE e.account_scope=?1 AND e.generation=?3 AND e.entry_kind='folder' AND t.depth<64) SELECT r.root_id FROM library_roots r JOIN tree t ON t.id=r.root_id WHERE r.account_scope=?1";

const MERGE_ACTIVE_GENERATION_SQL: &str = ACTIVE_GENERATION_SQL;

const ADD_ROOT_SQL: &str =
    "INSERT INTO library_roots(account_scope,root_id,content_kind,added_at) VALUES(?1,?2,'jav',?3)";

const RETARGET_WORKS_SQL: &str =
    "UPDATE library_works SET root_id=?3,updated_at=?4 WHERE account_scope=?1 AND root_id=?2";

const DROP_ROOT_SQL: &str = "DELETE FROM library_roots WHERE account_scope=?1 AND root_id=?2";

const HIDE_OUTSIDE_SQL: &str =
    "UPDATE library_works SET state='outside',visible=0 WHERE account_scope=?1 AND root_id=?2";

const IS_ROOT_SQL: &str =
    "SELECT EXISTS(SELECT 1 FROM library_roots WHERE account_scope=?1 AND root_id=?2)";

fn root_row(row: &Row<'_>) -> rusqlite::Result<(String, String, i64)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

pub(super) fn roots(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<LibraryRoot>, DomainError> {
    let account = account.to_owned();
    store.call_search_read(move |conn| {
        let mut stmt = conn
            .prepare(ROOTS_SQL)
            .map_err(|_| DomainError::StorageFailed)?;
        let rows = stmt
            .query_map([account.as_str()], root_row)
            .map_err(|_| DomainError::StorageFailed)?;
        rows.collect::<Result<Vec<_>, _>>()
            .map_err(|_| DomainError::StorageFailed)?
            .into_iter()
            .map(|(root_id, kind, added_at_ms)| {
                if kind != "jav" {
                    return Err(DomainError::StorageFailed);
                }
                Ok(LibraryRoot {
                    root_id,
                    content_kind: ContentKind::Jav,
                    added_at_ms,
                })
            })
            .collect()
    })
}

pub(super) fn import_roots(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
    now: i64,
) -> Result<(usize, usize, usize), DomainError> {
    if ids.is_empty() || ids.len() > 100 {
        return Err(DomainError::InvalidInput);
    }
    let account = account.to_owned();
    let ids = ids.to_vec();
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(|_| DomainError::StorageFailed)?;
        let mut added = 0_usize;
        let mut already = 0_usize;
        let mut merged = 0_usize;
        for id in &ids {
            if !is_active_folder(&tx, &account, id)? {
                return Err(DomainError::DriveNotFound);
            }
            if is_existing_root(&tx, &account, id)? {
                already += 1;
                continue;
            }
            let Some(generation) = active_generation(&tx, &account)? else {
                return Err(DomainError::InvalidInput);
            };
            let children = descendant_roots(&tx, &account, generation, id)?;
            tx.execute(ADD_ROOT_SQL, rusqlite::params![account, id, now])
                .map_err(|_| DomainError::StorageFailed)?;
            added += 1;
            for child in children {
                tx.execute(
                    RETARGET_WORKS_SQL,
                    rusqlite::params![account, child, id, now],
                )
                .map_err(|_| DomainError::StorageFailed)?;
                tx.execute(DROP_ROOT_SQL, rusqlite::params![account, child])
                    .map_err(|_| DomainError::StorageFailed)?;
                merged += 1;
            }
        }
        tx.commit().map_err(|_| DomainError::StorageFailed)?;
        Ok((added, merged, already))
    })
}

fn is_active_folder(
    conn: &rusqlite::Connection,
    account: &str,
    id: &str,
) -> Result<bool, DomainError> {
    conn.query_row(
        ROOT_IS_ACTIVE_FOLDER_SQL,
        rusqlite::params![account, id],
        |row| row.get(0),
    )
    .map_err(|_| DomainError::StorageFailed)
}

fn is_existing_root(
    conn: &rusqlite::Connection,
    account: &str,
    id: &str,
) -> Result<bool, DomainError> {
    conn.query_row(IS_ROOT_SQL, rusqlite::params![account, id], |row| {
        row.get(0)
    })
    .map_err(|_| DomainError::StorageFailed)
}

fn active_generation(
    conn: &rusqlite::Connection,
    account: &str,
) -> Result<Option<i64>, DomainError> {
    conn.query_row(ACTIVE_GENERATION_SQL, [account], |row| row.get(0))
        .optional()
        .map_err(|_| DomainError::StorageFailed)
}

fn descendant_roots(
    conn: &rusqlite::Connection,
    account: &str,
    generation: i64,
    candidate: &str,
) -> Result<Vec<String>, DomainError> {
    let mut stmt = conn
        .prepare(MERGE_CHILDREN_SQL)
        .map_err(|_| DomainError::StorageFailed)?;
    let rows = stmt
        .query_map(rusqlite::params![account, candidate, generation], |row| {
            row.get::<_, String>(0)
        })
        .map_err(|_| DomainError::StorageFailed)?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(|_| DomainError::StorageFailed)
}

pub(super) fn remove_root(
    store: &SqliteTransferStore,
    account: &str,
    id: &str,
) -> Result<(), DomainError> {
    let account = account.to_owned();
    let id = id.to_owned();
    store.call_search(move |conn| {
        let tx = conn.transaction().map_err(|_| DomainError::StorageFailed)?;
        tx.execute(DROP_ROOT_SQL, rusqlite::params![account, id])
            .map_err(|_| DomainError::StorageFailed)?;
        tx.execute(HIDE_OUTSIDE_SQL, rusqlite::params![account, id])
            .map_err(|_| DomainError::StorageFailed)?;
        tx.commit().map_err(|_| DomainError::StorageFailed)?;
        Ok(())
    })
}

pub(super) fn roots_contains(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
) -> Result<Vec<String>, DomainError> {
    let account = account.to_owned();
    let ids = ids.to_vec();
    store.call_search_read(move |conn| {
        let mut stmt = conn
            .prepare(IS_ROOT_SQL)
            .map_err(|_| DomainError::StorageFailed)?;
        let mut found = Vec::new();
        for id in ids {
            let yes: bool = stmt
                .query_row(rusqlite::params![account, id], |row| row.get(0))
                .map_err(|_| DomainError::StorageFailed)?;
            if yes {
                found.push(id);
            }
        }
        Ok(found)
    })
}

pub(super) fn merge_count(
    store: &SqliteTransferStore,
    account: &str,
    ids: &[String],
) -> Result<u32, DomainError> {
    if ids.len() > 100 {
        return Err(DomainError::InvalidInput);
    }
    let account = account.to_owned();
    let ids = ids.to_vec();
    store.call_search_read(move |conn| {
        let Some(generation) = conn
            .query_row(MERGE_ACTIVE_GENERATION_SQL, [&account], |row| {
                row.get::<_, i64>(0)
            })
            .optional()
            .map_err(|_| DomainError::StorageFailed)?
        else {
            return Ok(0);
        };
        let mut merged = std::collections::HashSet::new();
        let mut stmt = conn
            .prepare(MERGE_CHILDREN_SQL)
            .map_err(|_| DomainError::StorageFailed)?;
        for id in ids {
            let rows = stmt
                .query_map(rusqlite::params![account, id, generation], |row| {
                    row.get::<_, String>(0)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            for row in rows {
                merged.insert(row.map_err(|_| DomainError::StorageFailed)?);
            }
        }
        u32::try_from(merged.len()).map_err(|_| DomainError::StorageFailed)
    })
}
