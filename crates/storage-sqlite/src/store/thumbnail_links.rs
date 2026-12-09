use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use mypikpak_core::thumbnails::{StoredThumbnailLink, ThumbnailLinkStore};
use mypikpak_domain::error::DomainError;
use rusqlite::{params, params_from_iter, types::Value};

use super::SqliteTransferStore;

/// THL-A: `load` reads at most this many ids per read-pool query (PK `IN`).
const LOAD_ID_CHUNK: usize = 200;
/// TL-PR-2: one background writer job deletes at most this many rows, so a
/// purge never starves the foreground writer lane (STU-B05).
const PURGE_CHUNK_ROWS: usize = 1_000;
/// Signed URLs above this length are not plausible rows; skip them.
const MAX_URL_LEN: usize = 4_096;

/// Cap trim keeps the freshest `cap - cap / 4` rows (200k → 150k).
fn cap_trim_target(cap: usize) -> usize {
    cap.saturating_sub(cap / 4)
}

fn current_epoch(epochs: &Mutex<HashMap<String, u64>>, account: &str) -> u64 {
    epochs
        .lock()
        .map(|map| map.get(account).copied().unwrap_or(0))
        .unwrap_or(0)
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
        for chunk in ids.chunks(LOAD_ID_CHUNK) {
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
            .filter(|link| !link.entry_id.trim().is_empty() && link.url.len() <= MAX_URL_LEN)
            .map(|link| (link.entry_id.clone(), link.url.clone(), link.expires_at))
            .collect();
        if kept.is_empty() {
            return Ok(());
        }
        let account_scope = account.to_owned();
        let epochs = Arc::clone(&self.thumbnail_link_epochs);
        self.call_background(move |conn| {
            // TL-PR-1: the epoch is checked inside the writer job, so a
            // clear that happened after harvest time still leaves zero rows.
            let current = current_epoch(&epochs, &account_scope);
            if current != epoch {
                return Ok(());
            }
            let tx = conn
                .transaction()
                .map_err(|_| crate::transfers_storage_failed())?;
            for (entry_id, url, expires_at) in &kept {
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
        .map_err(|_| DomainError::StorageFailed)
    }

    fn purge(&self, account: &str, now_secs: u64, cap: usize) -> Result<(), DomainError> {
        if account.trim().is_empty() {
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
                            params![account_scope, now_secs as i64, PURGE_CHUNK_ROWS as i64],
                        )
                        .map_err(|_| crate::transfers_storage_failed())?;
                    Ok(removed)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            if deleted == 0 || deleted < PURGE_CHUNK_ROWS {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        // Per-account cap, oldest expiry first, same chunk shape.
        let target = cap_trim_target(cap);
        loop {
            let account_scope = account.to_owned();
            let deleted = self
                .call_background(move |conn| {
                    let count = conn
                        .query_row(
                            "SELECT count(*) FROM thumbnail_links WHERE account_scope=?1",
                            params![account_scope.clone()],
                            |row| row.get::<_, i64>(0),
                        )
                        .map_err(|_| crate::transfers_storage_failed())?
                        as usize;
                    if count <= target {
                        return Ok(0usize);
                    }
                    let limit = PURGE_CHUNK_ROWS.min(count - target);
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
                    Ok(removed)
                })
                .map_err(|_| DomainError::StorageFailed)?;
            if deleted == 0 {
                break;
            }
            thread::sleep(Duration::from_millis(1));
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
