mod items;
mod snapshot;
mod tree;
mod works;
pub(super) use works::save_manual_cover;

const ENTRY_MEMBERSHIPS_SQL: &str = "SELECT entry_id, collection_id FROM local_collection_items INDEXED BY idx_local_collection_items_entry WHERE account_scope = ?1 AND entry_id IN ({}) ORDER BY entry_id, collection_id";

use super::{SqliteTransferStore, category_from};
use mypikpak_domain::{collections::CollectionNode, error::DomainError};
use rusqlite::{Connection, OptionalExtension, params};

fn fail(_: rusqlite::Error) -> DomainError {
    DomainError::StorageFailed
}
fn node(row: &rusqlite::Row<'_>) -> rusqlite::Result<CollectionNode> {
    Ok(CollectionNode {
        collection_id: row.get(0)?,
        parent_id: row.get(1)?,
        name: row.get(2)?,
        created_at_ms: row.get(3)?,
        updated_at_ms: row.get(4)?,
        item_count: row.get::<_, i64>(5)? as u64,
        direct_item_count: row.get::<_, i64>(6)? as u64,
    })
}
const NODE_SQL: &str = r#"
WITH RECURSIVE descendants(root_id, child_id) AS (
    SELECT collection_id, collection_id FROM local_collections WHERE account_scope = ?1
    UNION
    SELECT d.root_id, c.collection_id FROM descendants d
    JOIN local_collections c ON c.account_scope = ?1 AND c.parent_id = d.child_id
), totals AS (
    SELECT d.root_id, count(DISTINCT i.entry_id) AS item_count
    FROM descendants d LEFT JOIN local_collection_items i
      ON i.account_scope = ?1 AND i.collection_id = d.child_id
    GROUP BY d.root_id
)
SELECT c.collection_id, c.parent_id, c.name, c.created_at, c.updated_at,
       coalesce(t.item_count, 0),
       (SELECT count(*) FROM local_collection_items i
        WHERE i.account_scope = c.account_scope AND i.collection_id = c.collection_id)
FROM local_collections c JOIN totals t ON t.root_id = c.collection_id
WHERE c.account_scope = ?1
"#;
fn collection_exists(conn: &Connection, account: &str, id: &str) -> Result<bool, DomainError> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM local_collections WHERE account_scope = ?1 AND collection_id = ?2)",
        params![account, id],
        |row| row.get(0),
    )
    .map_err(fail)
}
fn ensure_collection_exists(conn: &Connection, account: &str, id: &str) -> Result<(), DomainError> {
    if collection_exists(conn, account, id)? {
        Ok(())
    } else {
        Err(DomainError::InvalidInput)
    }
}

fn get_node(conn: &Connection, account: &str, id: &str) -> Result<CollectionNode, DomainError> {
    conn.query_row(
        &format!("{NODE_SQL} AND c.collection_id=?2"),
        params![account, id],
        node,
    )
    .optional()
    .map_err(fail)?
    .ok_or(DomainError::InvalidInput)
}
fn valid_name(name: &str) -> Result<String, DomainError> {
    let name = name.trim();
    if name.is_empty() {
        Err(DomainError::InvalidInput)
    } else {
        Ok(name.to_owned())
    }
}
