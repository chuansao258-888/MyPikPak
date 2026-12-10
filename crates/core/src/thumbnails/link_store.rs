use mypikpak_domain::error::DomainError;

/// THC-B12: one persisted signed thumbnail link. `url == ""` is a negative
/// record (the API returned no thumbnail for this entry).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredThumbnailLink {
    pub entry_id: String,
    pub url: String,
    /// Epoch seconds; a row is only usable while `expires_at > now`.
    pub expires_at: u64,
}

/// Persistent account-scoped signed-link store (implemented in
/// storage-sqlite). Signed URLs never leave this port: they do not enter an
/// IPC DTO, a log line or a page snapshot (THC-B08, TL-R2).
pub trait ThumbnailLinkStore: Send + Sync {
    /// Rows for `entry_ids` with `expires_at > now_secs`, read pool (STU-B04).
    fn load(
        &self,
        account: &str,
        entry_ids: &[String],
        now_secs: u64,
    ) -> Result<Vec<StoredThumbnailLink>, DomainError>;

    /// TL-PR-1: current per-account write epoch. Capture it BEFORE handing a
    /// batch to `put_many`; a `clear_account` bumps it, dropping stale batches.
    fn write_epoch(&self, account: &str) -> u64;

    /// Upsert on the background writer lane in ≤ 500-row chunks, each its own
    /// writer job so foreground writes interleave (STU-B05). A chunk is dropped
    /// (without error) when `epoch` no longer matches the account's current
    /// epoch; the epoch is re-checked inside every chunk job.
    fn put_many(
        &self,
        account: &str,
        links: &[StoredThumbnailLink],
        epoch: u64,
    ) -> Result<(), DomainError>;

    /// S8b (PR-6/PR-8): race-free conditional retire of a dead signed link.
    /// Expires exactly the row still holding `dead_url` for `entry_id`
    /// (`UPDATE ... SET expires_at=?now WHERE account_scope=? AND entry_id=?
    /// AND url=?`) as one background writer job with the TL-PR-1 epoch
    /// re-check. A retire that lands after a fresh row written with a
    /// different URL matches nothing, so write order no longer matters. The
    /// dead URL never enters a log line or error (THC-B08).
    fn retire(
        &self,
        account: &str,
        entry_id: &str,
        dead_url: &str,
        now_secs: u64,
    ) -> Result<(), DomainError>;

    /// TL-PR-2 / THC-B12 (amended 2026-12-10): delete expired rows
    /// (`expires_at < now_secs`), then trim oldest `expires_at` first down to
    /// 3/4 of the per-account cap = search-index media count × 1.2, computed
    /// once per call. Chunked at ≤ 1 000 rows per background writer job; the
    /// row count is taken once, never per chunk.
    fn purge(&self, account: &str, now_secs: u64) -> Result<(), DomainError>;

    /// Remove every row for the account (THC-B07, logout).
    fn clear_account(&self, account: &str) -> Result<(), DomainError>;
}
