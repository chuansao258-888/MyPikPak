use rusqlite::params;

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::transfers::{PrivatePath, StagingFile, TransferId};

use super::rows::{affected, identity_from};
use super::{SqliteTransferStore, now_ms};

/// TRF-D02: the staging-ownership writes live in one place. The ownership
/// columns are cleared only where the file is provably gone; a failed deletion
/// keeps them and sets the retry marker instead.
impl SqliteTransferStore {
    /// Ownership dropped: the row no longer names a staging file.
    pub(super) fn write_clear_staging(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_state = 'absent', staging_path = NULL,
                       staging_owner = NULL, staging_volume_serial = NULL, staging_file_index = NULL,
                       commit_candidate = NULL, commit_expected_size = NULL, commit_source_path = NULL,
                       commit_source_volume_serial = NULL, commit_source_file_index = NULL,
                       staging_cleanup_pending = 0, updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    /// Tombstone of a removal whose owned file is gone.
    pub(super) fn write_mark_removed(&self, id: &TransferId) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET state = 'removed', removal_intent = 0,
                       staging_state = 'absent', staging_path = NULL, staging_owner = NULL,
                       staging_volume_serial = NULL, staging_file_index = NULL,
                       commit_candidate = NULL, commit_expected_size = NULL, commit_source_path = NULL,
                       commit_source_volume_serial = NULL, commit_source_file_index = NULL,
                       staging_cleanup_pending = 0, updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    /// Tombstone of a removal whose staging file is still on disk.
    pub(super) fn write_mark_removed_pending_cleanup(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET state = 'removed', removal_intent = 0,
                       staging_cleanup_pending = 1, updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    /// Keep the staging record of a live task whose cleanup is deferred.
    pub(super) fn write_mark_staging_cleanup_pending(
        &self,
        id: &TransferId,
    ) -> Result<(), StorageError> {
        let id = id.0.clone();
        self.call(move |conn| {
            affected(
                conn.execute(
                    "UPDATE transfers SET staging_state = 'owned', staging_cleanup_pending = 1,
                       commit_candidate = NULL, commit_expected_size = NULL,
                       commit_source_path = NULL, commit_source_volume_serial = NULL,
                       commit_source_file_index = NULL, updated_at = ?2
                     WHERE transfer_id = ?1",
                    params![id, now_ms() as i64],
                )
                .map_err(|_| StorageError::Failed)?,
            )
        })
    }

    /// Staging files still awaiting cleanup, addressed by recorded identity.
    pub(super) fn read_staging_cleanups(
        &self,
    ) -> Result<Vec<(TransferId, StagingFile)>, StorageError> {
        self.call_read(move |conn| {
            let mut statement = conn
                .prepare(
                    "SELECT transfer_id, staging_path, staging_owner,
                       staging_volume_serial, staging_file_index
                     FROM transfers
                     WHERE staging_cleanup_pending = 1 AND staging_path IS NOT NULL
                       AND staging_owner IS NOT NULL
                     ORDER BY transfer_id",
                )
                .map_err(|_| StorageError::Failed)?;
            let rows = statement
                .query_map([], |row| {
                    Ok((
                        TransferId(row.get(0)?),
                        StagingFile {
                            path: PrivatePath(row.get(1)?),
                            owner: row.get(2)?,
                            identity: identity_from(row.get(3)?, row.get(4)?),
                        },
                    ))
                })
                .and_then(|rows| rows.collect::<Result<Vec<_>, _>>())
                .map_err(|_| StorageError::Failed)?;
            Ok(rows)
        })
    }
}

impl SqliteTransferStore {
    /// LIB-B09: staging is shared by digest across accounts.
    pub fn library_staging_hashes(
        &self,
    ) -> Result<std::collections::HashSet<String>, mypikpak_domain::error::DomainError> {
        use mypikpak_domain::error::DomainError;
        self.call_search_read(|conn|{
            let failed=|_|DomainError::StorageFailed;
            conn.prepare("SELECT json_extract(f.value, '$.sha1') FROM library_write_ops o, json_each(o.payload_json, '$.files') f WHERE o.step <> 'done'").map_err(failed)?
                .query_map([],|row|row.get(0)).map_err(failed)?.collect::<Result<_,_>>().map_err(failed)
        })
    }
}
