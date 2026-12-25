use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::Ordering},
};

use mypikpak_core::thumbnails::{StoredThumbnailLink, ThumbnailLinkStore};
use mypikpak_domain::{error::DomainError, limits};
use rusqlite::{params, params_from_iter, types::Value};

use super::SqliteTransferStore;

/// Cap trim keeps the freshest `cap - cap / 4` rows (120 → 90).
fn cap_trim_target(cap: usize) -> usize {
    cap.saturating_sub(cap / 4)
}

fn current_epoch(epochs: &Mutex<HashMap<String, u64>>, account: &str) -> u64 {
    epochs
        .lock()
        .map(|map| map.get(account).copied().unwrap_or(0))
        .unwrap_or(0)
}

impl SqliteTransferStore {
    /// THC-B12: index media-count queries issued by link purge so far; one
    /// per purge call proves the count is never re-issued per chunk.
    #[doc(hidden)]
    pub fn thumbnail_cap_count_queries_for_test(&self) -> u64 {
        self.thumbnail_cap_count_queries.load(Ordering::Relaxed)
    }

    /// S8b: the conditional retire body, shared by the port method (which
    /// captures the epoch) and the storage regression test (which supplies a
    /// stale one to prove the TL-PR-1 job drop). One background writer job:
    /// `UPDATE ... WHERE account_scope AND entry_id AND url`, so a fresh row
    /// with a different URL is never clobbered regardless of write order.
    #[doc(hidden)]
    pub fn retire_at_epoch(
        &self,
        account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
        epoch: u64,
    ) -> Result<(), DomainError> {
        if account.trim().is_empty() || entry_id.trim().is_empty() {
            return Ok(());
        }
        let account_scope = account.to_owned();
        let entry = entry_id.to_owned();
        let url = dead_url.to_owned();
        let epochs = Arc::clone(&self.thumbnail_link_epochs);
        self.call_background(move |conn| {
            // TL-PR-1 epoch re-check: a clear between capture and job drops it.
            if current_epoch(&epochs, &account_scope) != epoch {
                return Ok(());
            }
            conn.execute(
                "UPDATE thumbnail_links SET expires_at=?4 \
                 WHERE account_scope=?1 AND entry_id=?2 AND url=?3",
                params![account_scope, entry, url, now_secs as i64],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)?;
        Ok(())
    }

    /// Test-only: bump an account's write epoch without deleting its rows, so a
    /// test can prove a retire captured at the previous epoch is dropped.
    #[doc(hidden)]
    pub fn bump_thumbnail_epoch_for_test(&self, account: &str) {
        if let Ok(mut epochs) = self.thumbnail_link_epochs.lock() {
            *epochs.entry(account.to_owned()).or_insert(0) += 1;
        }
    }
}

impl ThumbnailLinkStore for SqliteTransferStore {
    fn load(
        &self,
        account: &str,
        entry_ids: &[String],
        now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError> {
        if account.trim().is_empty() || entry_ids.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<String> = entry_ids
            .iter()
            .filter(|id| !id.trim().is_empty())
            .cloned()
            .collect();
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(limits::THUMBNAIL_LINK_LOAD_ID_CHUNK_ROWS) {
            let account_scope = account.to_owned();
            // Numbered `?2..?k+1` for the ids; the expiry test is `?k+2`.
            let placeholders: Vec<String> = (0..chunk.len())
                .map(|offset| format!("?{}", offset + 2))
                .collect();
            let expiry_param = chunk.len() + 2;
            // Access path fixed at plan time: the `+` barrier keeps the
            // planner off the expiry index so the id-IN lookup uses the PK
            // and the expiry test filters the fetched rows (the bundled
            // SQLite otherwise scans idx_thumbnail_links_expiry).
            let sql = format!(
                "SELECT entry_id,url,expires_at FROM thumbnail_links \
                 WHERE account_scope=?1 AND entry_id IN ({}) AND +expires_at>?{expiry_param}",
                placeholders.join(",")
            );
            let values: Vec<Value> = std::iter::once(Value::Text(account_scope))
                .chain(chunk.iter().map(|id| Value::Text(id.clone())))
                .chain(std::iter::once(Value::Integer(now_secs as i64)))
                .collect();
            let mut rows = self
                .call_read(move |conn| {
                    let mut statement = conn
                        .prepare(&sql)
                        .map_err(|_| crate::transfers_storage_failed())?;
                    let found = statement
                        .query_map(params_from_iter(&values), |row| {
                            Ok(StoredThumbnailLink {
                                entry_id: row.get(0)?,
                                url: row.get(1)?,
                                expires_at: row.get::<_, i64>(2)? as u64,
                            })
                        })
                        .map_err(|_| crate::transfers_storage_failed())?
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| crate::transfers_storage_failed())?;
                    Ok(found)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            out.append(&mut rows);
        }
        Ok(out)
    }

    fn write_epoch(&self, account: &str) -> u64 {
        current_epoch(&self.thumbnail_link_epochs, account)
    }

    fn put_many(
        &self,
        account: &str,
        links: &[StoredThumbnailLink],
        epoch: u64,
    ) -> Result<(), DomainError> {
        if account.trim().is_empty() {
            return Ok(());
        }
        let kept: Vec<(String, String, u64)> = links
            .iter()
            .filter(|link| {
                !link.entry_id.trim().is_empty()
                    && link.url.len() <= limits::THUMBNAIL_LINK_MAX_URL_LEN
            })
            .map(|link| (link.entry_id.clone(), link.url.clone(), link.expires_at))
            .collect();
        if kept.is_empty() {
            return Ok(());
        }
        // THC-B12 (amended 2026-12-10) / STU-B05: each ≤ 500-row chunk is its
        // own background writer job, so a foreground write queued mid-batch
        // waits at most one chunk, not the whole harvest.
        for chunk in kept.chunks(limits::THUMBNAIL_LINK_PUT_CHUNK_ROWS) {
            let account_scope = account.to_owned();
            let epochs = Arc::clone(&self.thumbnail_link_epochs);
            let rows = chunk.to_vec();
            self.call_background(move |conn| {
                // TL-PR-1: the epoch is re-checked inside every chunk job, so
                // a clear between chunks drops all remaining chunks.
                let current = current_epoch(&epochs, &account_scope);
                if current != epoch {
                    return Ok(());
                }
                let tx = conn
                    .transaction()
                    .map_err(|_| crate::transfers_storage_failed())?;
                for (entry_id, url, expires_at) in &rows {
                    tx.execute(
                        "INSERT INTO thumbnail_links(account_scope, entry_id, url, expires_at) \
                         VALUES (?1, ?2, ?3, ?4) \
                         ON CONFLICT(account_scope, entry_id) \
                         DO UPDATE SET url=excluded.url, expires_at=excluded.expires_at",
                        params![account_scope, entry_id, url, *expires_at as i64],
                    )
                    .map_err(|_| crate::transfers_storage_failed())?;
                }
                tx.commit().map_err(|_| crate::transfers_storage_failed())?;
                Ok(())
            })
            .map_err(|_| DomainError::StorageFailed)?;
        }
        Ok(())
    }

    fn retire(
        &self,
        account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
    ) -> Result<(), DomainError> {
        // TL-PR-1: capture the epoch at call time; the job re-checks it, so a
        // clear_account in between drops the retire (its row is gone anyway).
        let epoch = self.write_epoch(account);
        self.retire_at_epoch(account, entry_id, dead_url, now_secs, epoch)
    }

    fn purge(&self, account: &str, now_secs: u64) -> Result<(), DomainError> {
        if account.trim().is_empty() {
            return Ok(());
        }
        // LC-27 (a): count the links first; when they do not exceed one purge
        // chunk, skip the media count and the cap trim.
        let account_scope = account.to_owned();
        let links = self
            .call_read(move |conn| {
                conn.query_row(
                    "SELECT count(*) FROM thumbnail_links WHERE account_scope=?1",
                    params![account_scope],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|_| crate::transfers_storage_failed())
            })
            .map_err(|_| DomainError::StorageFailed)? as usize;
        if links == 0 {
            return Ok(());
        }
        // Expired rows first, one chunk per background writer job (TL-PR-2);
        // the short sleep between chunks lets foreground jobs interleave.
        loop {
            let account_scope = account.to_owned();
            let deleted = self
                .call_background(move |conn| {
                    let removed = conn
                        .execute(
                            "DELETE FROM thumbnail_links \
                             WHERE account_scope=?1 AND entry_id IN (\
                               SELECT entry_id FROM thumbnail_links \
                               WHERE account_scope=?1 AND expires_at<?2 \
                               ORDER BY expires_at LIMIT ?3)",
                            params![
                                account_scope,
                                now_secs as i64,
                                limits::THUMBNAIL_LINK_PURGE_CHUNK_ROWS as i64
                            ],
                        )
                        .map_err(|_| crate::transfers_storage_failed())?;
                    Ok(removed)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            if deleted == 0 || deleted < limits::THUMBNAIL_LINK_PURGE_CHUNK_ROWS {
                break;
            }
            super::yield_between_purge_chunks();
        }
        if links <= limits::THUMBNAIL_LINK_PURGE_CHUNK_ROWS {
            return Ok(());
        }
        // THC-B12 (amended 2026-12-10): cap = search-index media count × 1.2,
        // recomputed once per purge on the read pool, never per chunk.
        // SC-A5: media rows are files, so the count reads the partial preview
        // index as a covering index; the EXPLAIN QUERY PLAN line is:
        // SEARCH search_index_entries USING COVERING INDEX idx_search_entries_preview (account_scope=?)
        let account_scope = account.to_owned();
        self.thumbnail_cap_count_queries
            .fetch_add(1, Ordering::Relaxed);
        let media = self
            .call_read(move |conn| {
                conn.query_row(
                    "SELECT count(*) FROM search_index_entries \
                     INDEXED BY idx_search_entries_preview \
                     WHERE account_scope=?1 AND entry_kind = 'file' \
                       AND category IN ('image','video')",
                    params![account_scope],
                    |row| row.get::<_, i64>(0),
                )
                .map_err(|_| crate::transfers_storage_failed())
            })
            .map_err(|_| DomainError::StorageFailed)? as usize;
        // × 1.2 in integer arithmetic, saturating.
        let cap = media.saturating_mul(6) / 5;
        // Per-account cap, oldest expiry first, same chunk shape. THC-B12
        // (amended): the row count is taken ONCE in the first job; later jobs
        // delete min(1 000, remaining) without re-counting (STU-B05).
        let target = cap_trim_target(cap);
        let mut remaining: Option<usize> = None;
        loop {
            let account_scope = account.to_owned();
            let known_remaining = remaining;
            let (deleted, left) = self
                .call_background(move |conn| {
                    let remaining = match known_remaining {
                        Some(remaining) => remaining,
                        None => {
                            let count = conn
                                .query_row(
                                    "SELECT count(*) FROM thumbnail_links WHERE account_scope=?1",
                                    params![account_scope.clone()],
                                    |row| row.get::<_, i64>(0),
                                )
                                .map_err(|_| crate::transfers_storage_failed())?
                                as usize;
                            count.saturating_sub(target)
                        }
                    };
                    let limit = limits::THUMBNAIL_LINK_PURGE_CHUNK_ROWS.min(remaining);
                    if limit == 0 {
                        return Ok((0usize, 0usize));
                    }
                    let removed = conn
                        .execute(
                            "DELETE FROM thumbnail_links \
                             WHERE account_scope=?1 AND entry_id IN (\
                               SELECT entry_id FROM thumbnail_links \
                               WHERE account_scope=?1 \
                               ORDER BY expires_at LIMIT ?2)",
                            params![account_scope, limit as i64],
                        )
                        .map_err(|_| crate::transfers_storage_failed())?;
                    Ok((removed, remaining.saturating_sub(removed)))
                })
                .map_err(|_| DomainError::StorageFailed)?;
            remaining = Some(left);
            if deleted == 0 || left == 0 {
                break;
            }
            super::yield_between_purge_chunks();
        }
        Ok(())
    }

    fn clear_account(&self, account: &str) -> Result<(), DomainError> {
        if account.trim().is_empty() {
            return Ok(());
        }
        // TL-PR-1: bump the epoch BEFORE enqueuing the delete so every
        // in-flight or later write-behind batch captured at the old epoch is
        // dropped; logout therefore always leaves zero links on disk.
        if let Ok(mut epochs) = self.thumbnail_link_epochs.lock() {
            *epochs.entry(account.to_owned()).or_insert(0) += 1;
        }
        let account_scope = account.to_owned();
        self.call(move |conn| {
            conn.execute(
                "DELETE FROM thumbnail_links WHERE account_scope=?1",
                params![account_scope],
            )
            .map_err(|_| crate::transfers_storage_failed())?;
            Ok(())
        })
        .map_err(|_| DomainError::StorageFailed)
    }
}
