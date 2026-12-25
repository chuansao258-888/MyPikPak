use rusqlite::{Connection, params};

use mypikpak_core::transfers::ports::{StorageError, UploadRemoteCleanup};
use mypikpak_domain::transfers::TransferId;

use super::rows::affected;
use super::{SqliteTransferStore, now_ms};

/// Opens a cleanup inside the transaction that saves the removed row.
// reuse-ignore: SQL insert of an UploadRemoteCleanup, the type of the store port
pub(super) fn insert_cleanup(
    tx: &Connection,
    cleanup: &UploadRemoteCleanup,
) -> Result<(), StorageError> {
    tx.execute(
        "INSERT OR REPLACE INTO upload_remote_cleanups(upload_id, account_scope, remote_task_id, remote_file_id, task_delete_sent, unanswered_starts, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            cleanup.transfer_id.0,
            cleanup.account,
            cleanup.remote_task_id,
            cleanup.remote_file_id,
            cleanup.task_delete_sent,
            cleanup.unanswered_starts,
            now_ms() as i64
        ],
    )
    .map_err(|_| StorageError::Failed)?;
    Ok(())
}

/// LC-35: open remote cleanups for removed unfinished uploads. Same shape as
/// the TRF-D02 staging cleanup markers: kept until the server has answered for
/// the task and the placeholder, or too many starts got no answer.
impl SqliteTransferStore {
    pub(super) fn write_mark_upload_cleanup_task_sent(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE upload_remote_cleanups SET task_delete_sent = 1 WHERE upload_id = ?1",
                    params![id],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    pub(super) fn write_bump_unanswered_upload_cleanup(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE upload_remote_cleanups SET unanswered_starts = unanswered_starts + 1 WHERE upload_id = ?1",
                    params![id],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    pub(super) fn write_clear_upload_remote_cleanup(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM upload_remote_cleanups WHERE upload_id = ?1",
                params![id],
            )
            .map_err(|_| StorageError::Failed)?;
            Ok(())
        })
    }

    pub(super) fn read_upload_remote_cleanups(
        &self,
        account: &str,
    ) -> Result<Vec<UploadRemoteCleanup>, StorageError> {
        let account = account.to_owned();
        self.call_read(move |conn| {
            let mut stmt = conn
                .prepare(
                    "SELECT upload_id, account_scope, remote_task_id, remote_file_id, task_delete_sent, unanswered_starts
                     FROM upload_remote_cleanups WHERE account_scope = ?1 ORDER BY upload_id",
                )
                .map_err(|_| StorageError::Failed)?;
            stmt.query_map([account], |row| {
                Ok(UploadRemoteCleanup {
                    transfer_id: TransferId(row.get(0)?),
                    account: row.get(1)?,
                    remote_task_id: row.get(2)?,
                    remote_file_id: row.get(3)?,
                    task_delete_sent: row.get(4)?,
                    unanswered_starts: row.get(5)?,
                })
            })
            .and_then(|rows| rows.collect())
            .map_err(|_| StorageError::Failed)
        })
    }
}
