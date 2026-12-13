use super::{SqliteTransferStore, db};
use mypikpak_core::library::write::resume::{decode_payload, encode_payload};
use mypikpak_domain::{
    error::DomainError,
    library::{WriteOp, WriteOpStep},
};
use rusqlite::{Connection, OptionalExtension, Row, params};

const SAVE_SQL:&str="INSERT INTO library_write_ops(account_scope,op_id,folder_id,step,attempt,payload_json,error_code,updated_at)
VALUES(?1,?2,?3,?4,?5,?6,?7,?8)
ON CONFLICT(account_scope,op_id) DO UPDATE SET folder_id=excluded.folder_id,step=excluded.step,attempt=excluded.attempt,payload_json=excluded.payload_json,error_code=excluded.error_code,updated_at=excluded.updated_at";
const GET_SQL: &str = "SELECT op_id,folder_id,step,attempt,payload_json,error_code,updated_at FROM library_write_ops WHERE account_scope=?1 AND op_id=?2";
const LIST_SQL: &str = "SELECT op_id,folder_id,step,attempt,payload_json,error_code,updated_at FROM library_write_ops WHERE account_scope=?1 AND step<>'done' ORDER BY updated_at,op_id";
const DELETE_SQL: &str =
    "DELETE FROM library_write_ops WHERE account_scope=?1 AND op_id=?2 AND step<>'done'";
const STEPS: [(&str, WriteOpStep); 7] = [
    ("organize", WriteOpStep::Organize),
    ("upload", WriteOpStep::Upload),
    ("replace", WriteOpStep::Replace),
    ("rename", WriteOpStep::Rename),
    ("commit", WriteOpStep::Commit),
    ("failed", WriteOpStep::Failed),
    ("done", WriteOpStep::Done),
];

pub(super) fn save(conn: &Connection, account: &str, op: &WriteOp) -> Result<(), DomainError> {
    let step = STEPS
        .iter()
        .find(|(_, s)| *s == op.step)
        .ok_or(DomainError::InvalidInput)?
        .0;
    conn.execute(
        SAVE_SQL,
        params![
            account,
            op.op_id,
            op.folder_id,
            step,
            op.attempt,
            encode_payload(&op.payload)?,
            op.error_code,
            op.updated_at
        ],
    )
    .map_err(db)?;
    Ok(())
}
fn read(row: &Row<'_>) -> rusqlite::Result<WriteOp> {
    let step: String = row.get(2)?;
    Ok(WriteOp {
        op_id: row.get(0)?,
        folder_id: row.get(1)?,
        step: STEPS
            .iter()
            .find(|(s, _)| *s == step)
            .ok_or(rusqlite::Error::InvalidQuery)?
            .1,
        attempt: row.get(3)?,
        payload: decode_payload(&row.get::<_, String>(4)?)
            .map_err(|_| rusqlite::Error::InvalidQuery)?,
        error_code: row.get(5)?,
        updated_at: row.get(6)?,
    })
}
pub(super) fn upsert_write_op(
    store: &SqliteTransferStore,
    account: &str,
    op: &WriteOp,
) -> Result<(), DomainError> {
    let (a, op) = (account.to_owned(), op.clone());
    store.call_search(move |c| save(c, &a, &op))
}
pub(super) fn get_write_op(
    store: &SqliteTransferStore,
    account: &str,
    id: &str,
) -> Result<Option<WriteOp>, DomainError> {
    let keys = [account.to_owned(), id.to_owned()];
    store.call_search_read(move |c| c.query_row(GET_SQL, keys, read).optional().map_err(db))
}
pub(super) fn list_incomplete(
    store: &SqliteTransferStore,
    account: &str,
) -> Result<Vec<WriteOp>, DomainError> {
    let a = account.to_owned();
    store.call_search_read(move |c| {
        c.prepare(LIST_SQL)
            .map_err(db)?
            .query_map([a], read)
            .map_err(db)?
            .collect::<Result<_, _>>()
            .map_err(db)
    })
}
pub(super) fn delete_write_op(
    store: &SqliteTransferStore,
    account: &str,
    id: &str,
) -> Result<(), DomainError> {
    let keys = [account.to_owned(), id.to_owned()];
    store.call_search(move |c| c.execute(DELETE_SQL, keys).map(|_| ()).map_err(db))
}
