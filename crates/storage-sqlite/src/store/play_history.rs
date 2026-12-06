use rusqlite::{OptionalExtension, TransactionBehavior, params};

use mypikpak_core::{
    playback::ports::{PLAY_HISTORY_PAGE_SIZE, PlayHistoryStore, PlayHistoryStoreError},
    transfers::ports::StorageError,
};
use mypikpak_domain::playback::{
    EntryId, HistoryClearScope, HistoryCursor, HistoryEntry, HistoryFilter, HistoryPage,
    HistoryStatus, HistoryWriteVerdict, MediaCategory,
};

use super::SqliteTransferStore;

fn call_history<T>(
    store: &SqliteTransferStore,
    job: impl FnOnce(&mut rusqlite::Connection) -> Result<T, PlayHistoryStoreError> + Send + 'static,
) -> Result<T, PlayHistoryStoreError>
where
    T: Send + 'static,
{
    store
        .call(move |conn| job(conn).map_err(|_| StorageError::Failed))
        .map_err(|_| PlayHistoryStoreError::Failed)
}

fn call_history_read<T>(
    store: &SqliteTransferStore,
    job: impl FnOnce(&rusqlite::Connection) -> Result<T, PlayHistoryStoreError> + Send + 'static,
) -> Result<T, PlayHistoryStoreError>
where
    T: Send + 'static,
{
    store
        .call_read(move |conn| job(conn).map_err(|_| StorageError::Failed))
        .map_err(|_| PlayHistoryStoreError::Failed)
}

fn category_str(category: MediaCategory) -> &'static str {
    match category {
        MediaCategory::Video => "video",
        MediaCategory::Image => "image",
        MediaCategory::Audio => "audio",
        MediaCategory::Text => "text",
    }
}

fn category_from(value: &str) -> Result<MediaCategory, PlayHistoryStoreError> {
    match value {
        "video" => Ok(MediaCategory::Video),
        "image" => Ok(MediaCategory::Image),
        "audio" => Ok(MediaCategory::Audio),
        "text" => Ok(MediaCategory::Text),
        _ => Err(PlayHistoryStoreError::Failed),
    }
}

fn status_str(status: HistoryStatus) -> &'static str {
    match status {
        HistoryStatus::Resumable => "resumable",
        HistoryStatus::Unavailable => "unavailable",
    }
}

fn status_from(value: &str) -> Result<HistoryStatus, PlayHistoryStoreError> {
    match value {
        "resumable" => Ok(HistoryStatus::Resumable),
        "unavailable" => Ok(HistoryStatus::Unavailable),
        _ => Err(PlayHistoryStoreError::Failed),
    }
}

fn nonnegative(value: i64) -> Result<u64, PlayHistoryStoreError> {
    u64::try_from(value).map_err(|_| PlayHistoryStoreError::Failed)
}

fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    let category: String = row.get(2)?;
    let status: String = row.get(5)?;
    Ok(HistoryEntry {
        entry_id: EntryId(row.get(0)?),
        entry_name: row.get(1)?,
        category: category_from(&category).map_err(|_| rusqlite::Error::InvalidQuery)?,
        position_ms: nonnegative(row.get(3)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
        duration_ms: nonnegative(row.get(4)?).map_err(|_| rusqlite::Error::InvalidQuery)?,
        status: status_from(&status).map_err(|_| rusqlite::Error::InvalidQuery)?,
        updated_at: row.get(6)?,
    })
}

impl PlayHistoryStore for SqliteTransferStore {
    fn epoch(&self, account: &str) -> Result<u64, PlayHistoryStoreError> {
        let account = account.to_owned();
        call_history_read(self, move |conn| {
            conn.query_row(
                "SELECT history_clear_epoch FROM play_history_meta WHERE account_scope = ?1",
                params![account],
                |row| row.get::<_, i64>(0),
            )
            .optional()
            .map_err(|_| PlayHistoryStoreError::Failed)?
            .map_or(Ok(0), nonnegative)
        })
    }

    fn upsert(
        &self,
        account: &str,
        entry: &HistoryEntry,
        session_epoch: u64,
    ) -> Result<HistoryWriteVerdict, PlayHistoryStoreError> {
        let account = account.to_owned();
        let entry = entry.clone();
        let session_epoch =
            i64::try_from(session_epoch).map_err(|_| PlayHistoryStoreError::Failed)?;
        let position =
            i64::try_from(entry.position_ms).map_err(|_| PlayHistoryStoreError::Failed)?;
        let duration =
            i64::try_from(entry.duration_ms).map_err(|_| PlayHistoryStoreError::Failed)?;
        call_history(self, move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let current: Option<i64> = tx
                .query_row(
                    "SELECT history_clear_epoch FROM play_history_meta WHERE account_scope = ?1",
                    params![account],
                    |row| row.get(0),
                )
                .optional()
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            if current.is_some_and(|epoch| session_epoch < epoch) {
                return Ok(HistoryWriteVerdict::StaleEpoch);
            }
            if current.is_none() {
                tx.execute(
                    "INSERT INTO play_history_meta(account_scope) VALUES (?1)",
                    params![account],
                )
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            }
            tx.execute(
                "INSERT INTO play_history(account_scope, entry_id, entry_name, category, status, position_ms, duration_ms, session_epoch, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
                 ON CONFLICT(account_scope, entry_id) DO UPDATE SET
                   entry_name=excluded.entry_name, category=excluded.category, status=excluded.status,
                   position_ms=excluded.position_ms, duration_ms=excluded.duration_ms,
                   session_epoch=excluded.session_epoch, updated_at=excluded.updated_at",
                params![account, entry.entry_id.0, entry.entry_name, category_str(entry.category), status_str(entry.status), position, duration, session_epoch, entry.updated_at],
            ).map_err(|_| PlayHistoryStoreError::Failed)?;
            tx.commit().map_err(|_| PlayHistoryStoreError::Failed)?;
            Ok(HistoryWriteVerdict::Recorded)
        })
    }

    fn list(
        &self,
        account: &str,
        filter: HistoryFilter,
    ) -> Result<Vec<HistoryEntry>, PlayHistoryStoreError> {
        let account = account.to_owned();
        call_history_read(self, move |conn| {
            // FB-1c: every history view is video-only, including old rows.
            let mut sql = String::from(
                "SELECT entry_id, entry_name, category, position_ms, duration_ms, status, updated_at FROM play_history WHERE account_scope = ?1",
            );
            match filter {
                HistoryFilter::All => sql.push_str(" AND category = 'video'"),
                HistoryFilter::Resumable => {
                    sql.push_str(
                        " AND category = 'video' AND status = 'resumable' AND position_ms > 0",
                    );
                }
                HistoryFilter::Unavailable => {
                    sql.push_str(" AND category = 'video' AND status = 'unavailable'")
                }
            }
            sql.push_str(" ORDER BY updated_at DESC, entry_id ASC");
            let mut statement = conn
                .prepare(&sql)
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let rows = statement
                .query_map(params![account], read_entry)
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            rows.collect::<Result<Vec<_>, _>>()
                .map_err(|_| PlayHistoryStoreError::Failed)
        })
    }

    fn list_page(
        &self,
        account: &str,
        filter: HistoryFilter,
        after: Option<HistoryCursor>,
    ) -> Result<HistoryPage, PlayHistoryStoreError> {
        let account = account.to_owned();
        call_history_read(self, move |conn| {
            let mut sql = String::from(
                "SELECT entry_id, entry_name, category, position_ms, duration_ms, status, updated_at FROM play_history WHERE account_scope = ?1",
            );
            match filter {
                HistoryFilter::All => sql.push_str(" AND category = 'video'"),
                HistoryFilter::Resumable => sql.push_str(
                    " AND category = 'video' AND status = 'resumable' AND position_ms > 0",
                ),
                HistoryFilter::Unavailable => {
                    sql.push_str(" AND category = 'video' AND status = 'unavailable'")
                }
            }
            if after.is_some() {
                sql.push_str(" AND (updated_at < ?2 OR (updated_at = ?2 AND entry_id > ?3))");
            }
            sql.push_str(" ORDER BY updated_at DESC, entry_id ASC LIMIT ?4");
            let mut statement = conn
                .prepare(&sql)
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let mut entries = statement
                .query_map(
                    params![
                        account,
                        after.as_ref().map(|cursor| cursor.updated_at),
                        after.as_ref().map(|cursor| cursor.entry_id.0.as_str()),
                        (PLAY_HISTORY_PAGE_SIZE + 1) as i64,
                    ],
                    read_entry,
                )
                .map_err(|_| PlayHistoryStoreError::Failed)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let has_more = entries.len() > PLAY_HISTORY_PAGE_SIZE;
            entries.truncate(PLAY_HISTORY_PAGE_SIZE);
            let next_cursor = has_more.then(|| {
                let last = entries.last().expect("page size is nonzero");
                HistoryCursor {
                    updated_at: last.updated_at,
                    entry_id: last.entry_id.clone(),
                }
            });
            Ok(HistoryPage {
                entries,
                next_cursor,
            })
        })
    }

    fn count(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<u64, PlayHistoryStoreError> {
        let account = account.to_owned();
        let entry_id = match scope {
            HistoryClearScope::All => None,
            HistoryClearScope::Entry(id) => Some(id.0.clone()),
        };
        call_history_read(self, move |conn| {
            let count = match entry_id {
                Some(entry_id) => conn.query_row(
                    "SELECT COUNT(*) FROM play_history WHERE account_scope = ?1 AND entry_id = ?2",
                    params![account, entry_id],
                    |row| row.get::<_, i64>(0),
                ),
                None => conn.query_row(
                    "SELECT COUNT(*) FROM play_history WHERE account_scope = ?1",
                    params![account],
                    |row| row.get::<_, i64>(0),
                ),
            }
            .map_err(|_| PlayHistoryStoreError::Failed)?;
            u64::try_from(count).map_err(|_| PlayHistoryStoreError::Failed)
        })
    }

    fn mark_unavailable(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError> {
        let account = account.to_owned();
        let entry_id = entry_id.to_owned();
        call_history(self, move |conn| {
            conn.execute("UPDATE play_history SET status='unavailable' WHERE account_scope=?1 AND entry_id=?2", params![account, entry_id])
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            Ok(())
        })
    }

    fn mark_available(&self, account: &str, entry_id: &str) -> Result<(), PlayHistoryStoreError> {
        let account = account.to_owned();
        let entry_id = entry_id.to_owned();
        call_history(self, move |conn| {
            conn.execute("UPDATE play_history SET status='resumable' WHERE account_scope=?1 AND entry_id=?2 AND duration_ms > 0", params![account, entry_id])
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            Ok(())
        })
    }

    fn clear(
        &self,
        account: &str,
        scope: &HistoryClearScope,
    ) -> Result<(u64, u64), PlayHistoryStoreError> {
        let account = account.to_owned();
        let scope = scope.clone();
        call_history(self, move |conn| {
            let tx = conn
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            tx.execute("INSERT INTO play_history_meta(account_scope) VALUES (?1) ON CONFLICT(account_scope) DO NOTHING", params![account])
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let deleted = match scope {
                HistoryClearScope::Entry(entry_id) => tx.execute(
                    "DELETE FROM play_history WHERE account_scope=?1 AND entry_id=?2",
                    params![account, entry_id.0],
                ),
                HistoryClearScope::All => tx.execute(
                    "DELETE FROM play_history WHERE account_scope=?1",
                    params![account],
                ),
            }
            .map_err(|_| PlayHistoryStoreError::Failed)? as u64;
            tx.execute("UPDATE play_history_meta SET history_clear_epoch=history_clear_epoch+1 WHERE account_scope=?1", params![account])
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            let epoch: i64 = tx
                .query_row(
                    "SELECT history_clear_epoch FROM play_history_meta WHERE account_scope=?1",
                    params![account],
                    |row| row.get(0),
                )
                .map_err(|_| PlayHistoryStoreError::Failed)?;
            tx.commit().map_err(|_| PlayHistoryStoreError::Failed)?;
            Ok((deleted, nonnegative(epoch)?))
        })
    }
}
