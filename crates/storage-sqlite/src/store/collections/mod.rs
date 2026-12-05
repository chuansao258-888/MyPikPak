mod items;
mod snapshot;
mod tree;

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
    })
}
const NODE_SQL: &str = r#"
SELECT c.collection_id, c.parent_id, c.name, c.created_at, c.updated_at,
       (SELECT count(*) FROM local_collection_items i
        WHERE i.account_scope = c.account_scope AND i.collection_id = c.collection_id)
FROM local_collections c
WHERE c.account_scope = ?1
"#;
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
