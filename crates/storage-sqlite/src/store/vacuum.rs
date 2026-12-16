use std::sync::atomic::Ordering;

use mypikpak_core::transfers::ports::StorageError;
use mypikpak_domain::error::DomainError;
use rusqlite::Connection;

use super::{SqliteTransferStore, StoreLane};

const IDLE_VACUUM_FREELIST_THRESHOLD: i64 = 4096;
const IDLE_VACUUM_PAGES: i64 = 2048;

impl SqliteTransferStore {
    pub(in crate::store) fn enable_incremental_auto_vacuum(
        conn: &Connection,
    ) -> Result<(), StorageError> {
        conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")
            .map_err(|_| StorageError::Failed)
    }

    /// Runs a single bounded `PRAGMA incremental_vacuum(2048)` step when the
    /// database uses incremental auto_vacuum, has > 4096 free pages, and is not
    /// actively building a search generation. Returns `Ok(true)` when more
    /// idle vacuum/checkpoint work remains for the next idle tick.
    pub(in crate::store) fn idle_incremental_vacuum(
        conn: &Connection,
    ) -> Result<bool, StorageError> {
        let auto_vacuum: i64 = conn
            .pragma_query_value(None, "auto_vacuum", |row| row.get(0))
            .map_err(|_| StorageError::Failed)?;
        if auto_vacuum != 2 {
            return Ok(false);
        }
        let freelist: i64 = conn
            .pragma_query_value(None, "freelist_count", |row| row.get(0))
            .map_err(|_| StorageError::Failed)?;
        if freelist <= IDLE_VACUUM_FREELIST_THRESHOLD {
            return Ok(false);
        }
        let building: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM search_index_generations WHERE state = 'building')",
                [],
                |row| row.get(0),
            )
            .map_err(|_| StorageError::Failed)?;
        if building != 0 {
            return Ok(false);
        }

        conn.execute_batch(&format!("PRAGMA incremental_vacuum({IDLE_VACUUM_PAGES});"))
            .map_err(|_| StorageError::Failed)?;

        match Self::wal_checkpoint_truncate(conn) {
            Ok((0, _, _)) => {
                let remaining: i64 = conn
                    .pragma_query_value(None, "freelist_count", |row| row.get(0))
                    .map_err(|_| StorageError::Failed)?;
                Ok(remaining > IDLE_VACUUM_FREELIST_THRESHOLD)
            }
            Ok(_) | Err(_) => Ok(true),
        }
    }

    /// Reclaims free pages and upgrades legacy `auto_vacuum = NONE` databases
    /// to `INCREMENTAL` after an explicit cache clear (PERF-R4-S1-b).
    pub fn compact_after_clear(&self) -> Result<(), DomainError> {
        self.call(|conn| {
            // Drain any retiring search index rows queued by `clear_account`
            // so `VACUUM` rewrites only live data.
            while Self::purge_one_retired_chunk(conn)? {}
            conn.execute_batch("PRAGMA auto_vacuum = INCREMENTAL; VACUUM;")
                .map_err(|_| StorageError::Failed)?;
            Self::wal_checkpoint_truncate(conn)?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)?;
        self.compact_after_clear_count
            .fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    #[doc(hidden)]
    pub fn auto_vacuum_mode_for_test(&self) -> Result<i64, StorageError> {
        self.call(|conn| {
            conn.pragma_query_value(None, "auto_vacuum", |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        })
    }

    #[doc(hidden)]
    pub fn page_count_for_test(&self) -> Result<i64, StorageError> {
        self.dispatch(StoreLane::Read, |conn| {
            conn.pragma_query_value(None, "page_count", |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        })
    }

    #[doc(hidden)]
    pub fn freelist_count_for_test(&self) -> Result<i64, StorageError> {
        self.dispatch(StoreLane::Read, |conn| {
            conn.pragma_query_value(None, "freelist_count", |row| row.get::<_, i64>(0))
                .map_err(|_| StorageError::Failed)
        })
    }

    #[doc(hidden)]
    pub fn compact_after_clear_count_for_test(&self) -> u64 {
        self.compact_after_clear_count.load(Ordering::Relaxed)
    }
}
