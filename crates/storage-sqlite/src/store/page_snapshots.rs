use mypikpak_core::page_snapshot::{PAGE_SNAPSHOT_MAX_BYTES, PageSnapshotStore};
use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::error::DomainError;
use rusqlite::params;

use crate::store::SqliteTransferStore;

impl SqliteTransferStore {
    pub(super) fn store_page_snapshot_load(
        &self,
        account: &str,
        key: &str,
    ) -> Result<Option<String>, DomainError> {
        let account = account.to_owned();
        let key = key.to_owned();
        self.call_read(move |conn| {
            conn.query_row(
                "SELECT payload_json FROM page_snapshots
                 WHERE account_scope = ?1 AND page_key = ?2",
                params![account, key],
                |row| row.get::<_, String>(0),
            )
            .map(Some)
            .or_else(|error| match error {
                rusqlite::Error::QueryReturnedNoRows => Ok(None),
                _ => Err(StorageError::Failed),
            })
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    pub(super) fn store_page_snapshot_save(
        &self,
        account: &str,
        key: &str,
        payload: &str,
    ) -> Result<(), DomainError> {
        if payload.len() > PAGE_SNAPSHOT_MAX_BYTES {
            return Err(DomainError::InvalidInput);
        }
        let account = account.to_owned();
        let key = key.to_owned();
        let payload = payload.to_owned();
        let updated_at = crate::store::now_ms() as i64;
        self.call(move |conn| {
            conn.execute(
                "INSERT INTO page_snapshots (account_scope, page_key, payload_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(account_scope, page_key) DO UPDATE SET
                   payload_json = excluded.payload_json,
                   updated_at = excluded.updated_at",
                params![account, key, payload, updated_at],
            )
            .map(|_| ())
            .map_err(|_| StorageError::Failed)
        })
        .map_err(|_| DomainError::StorageFailed)
    }

    pub(super) fn store_page_snapshot_clear(&self, account: &str) -> Result<(), DomainError> {
        let account = account.to_owned();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM page_snapshots WHERE account_scope = ?1",
                params![account],
            )
            .map(|_| ())
            .map_err(|_| StorageError::Failed)
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}

impl PageSnapshotStore for SqliteTransferStore {
    fn load(&self, account: &str, key: &str) -> Result<Option<String>, DomainError> {
        self.store_page_snapshot_load(account, key)
    }

    fn save(&self, account: &str, key: &str, payload: &str) -> Result<(), DomainError> {
        self.store_page_snapshot_save(account, key, payload)
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        self.store_page_snapshot_clear(account)
    }
}
