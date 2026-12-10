use std::{collections::HashSet, sync::Arc};

use futures_util::StreamExt as _;
use mypikpak_core::{
    drive::{DriveFuture, LinkProgress, ThumbnailContentRemote},
    search::SearchIndexSource,
    thumbnails::{ThumbnailCancelToken, ThumbnailSize},
};
use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};

use crate::ops::download::expired_status;
use crate::ops::drive_read::{OP_BATCH_GET, PikPakDrive};
use crate::thumb_diag;
use crate::transport::{ApiTransport, ContentBody, SecretText, Sleeper};

/// THC-B14 (amended 2026-12-10, live log evidence): batchGet requests carrying
/// ≥33 ids were reset at the network level 12/12 times (3 attempts, 4-10 s)
/// while every ≤28-id batch succeeded the same day. Chunks stay under both
/// limits so one cold visible batch resolves in a single parallel wave.
const BATCH_GET_MAX_IDS: usize = 24;
const BATCH_GET_MAX_QUERY_BYTES: usize = 850;
/// THC-B14: batchGet chunks of one refresh run up to 4 at a time.
const REFRESH_CHUNK_CONCURRENCY: usize = 4;
const THUMBNAIL_MAX_BYTES: u64 = 2 * 1024 * 1024;
/// THC-S7: a folder link warm lists at most this many continuation pages
/// (≈10 k rows at the 500-row page size) before self-terminating.
const MAX_WARM_PAGES: usize = 20;
/// COL-3g-4: the SIZE_LARGE wire rendition is a larger JPEG/PNG frame.
const LARGE_THUMBNAIL_MAX_BYTES: u64 = 8 * 1024 * 1024;
pub(crate) const EXPIRY_SKEW_SECS: u64 = 5;

// diag/thumb-fetch: a transient content-plane fetch (connection reset / read
// timeout under a load burst) surfaces as `NetworkFailed`. Unlike an expired
// link, the same signed URL usually succeeds on a short delay, so retry it a
// bounded number of times before giving up and showing a placeholder.
const THUMB_TRANSIENT_RETRY_MAX: u32 = 2;
const THUMB_TRANSIENT_BACKOFF_MS: [u64; 2] = [200, 600];

fn batch_get_chunks(missing: &[EntryId]) -> Vec<Vec<EntryId>> {
    let mut chunks: Vec<Vec<EntryId>> = Vec::new();
    let mut current: Vec<EntryId> = Vec::new();
    let mut bytes = 0usize;
    for id in missing {
        // repeated `ids=` query param: "ids=" + '&' + the id itself
        let cost = 5 + id.0.len();
        if !current.is_empty()
            && (current.len() >= BATCH_GET_MAX_IDS || bytes + cost > BATCH_GET_MAX_QUERY_BYTES)
        {
            chunks.push(std::mem::take(&mut current));
            bytes = 0;
        }
        bytes += cost;
        current.push(id.clone());
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    chunks
}

fn wire_thumbnail_size(size: ThumbnailSize) -> &'static str {
    match size {
        ThumbnailSize::Grid => "SIZE_MEDIUM",
        ThumbnailSize::Large => "SIZE_LARGE",
    }
}

fn thumbnail_budget(size: ThumbnailSize) -> u64 {
    match size {
        ThumbnailSize::Grid => THUMBNAIL_MAX_BYTES,
        ThumbnailSize::Large => LARGE_THUMBNAIL_MAX_BYTES,
    }
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    fn valid_thumbnail_url(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) -> Option<SecretText> {
        let now = self.clock.now_secs();
        let cache = self.thumbnail_links.lock().unwrap();
        let link = cache.get(&(account.clone(), entry_id.to_owned(), size))?;
        if let Some(exp) = link.expires_at.as_deref()
            && let Ok(exp_sec) = exp.parse::<u64>()
            && exp_sec <= now.saturating_add(EXPIRY_SKEW_SECS)
        {
            return None;
        }
        Some(link.url.clone())
    }

    fn invalidate_thumbnail_url(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) {
        self.thumbnail_links
            .lock()
            .unwrap()
            .remove(&(account.clone(), entry_id.to_owned(), size));
    }

    async fn refresh_missing_links(
        &self,
        account: &AccountScope,
        entry_ids: &[EntryId],
        size: ThumbnailSize,
        caller: &'static str,
        progress: Option<&LinkProgress>,
    ) -> Result<(), DomainError> {
        let mut missing: Vec<EntryId> = entry_ids
            .iter()
            .filter(|id| {
                !id.0.trim().is_empty() && self.valid_thumbnail_url(account, &id.0, size).is_none()
            })
            .cloned()
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        // S1 attribution: snapshot the PRE-store memory state of every missing
        // id. Only ids still missing after the store load are counted below,
        // so a memory miss the store satisfies never inflates the counters.
        let now = self.clock.now_secs();
        let memory_expired_ids: HashSet<String> = {
            let cache = self.thumbnail_links.lock().unwrap();
            missing
                .iter()
                .filter(|id| {
                    cache
                        .get(&(account.clone(), id.0.clone(), size))
                        .is_some_and(|link| {
                            link.expires_at
                                .as_deref()
                                .and_then(|exp| exp.parse::<u64>().ok())
                                .is_some_and(|exp| exp <= now.saturating_add(EXPIRY_SKEW_SECS))
                        })
                })
                .map(|id| id.0.clone())
                .collect()
        };
        // THC-B12: consult the persisted links before DRV-05. One blocking
        // load (read pool); a load error is treated as all-missing.
        // TL-PR-8: rows must be fresher than now + skew; memory is seeded
        // with the stored expiry. COL-3g: persisted rows are grid links only.
        let mut store_loaded = 0usize;
        if size == ThumbnailSize::Grid
            && let Some(store) = self.link_store.as_ref().map(Arc::clone)
        {
            let ids: Vec<String> = missing.iter().map(|id| id.0.clone()).collect();
            let account_id = account.clone();
            let now = self.clock.now_secs().saturating_add(EXPIRY_SKEW_SECS);
            if let Ok(Ok(rows)) =
                tokio::task::spawn_blocking(move || store.load(&account_id, &ids, now)).await
            {
                store_loaded = rows.len();
                let mut cache = self.thumbnail_links.lock().unwrap();
                for row in rows {
                    self.remember_link(
                        &mut cache,
                        account,
                        &row.entry_id,
                        &row.url,
                        Some(row.expires_at.to_string()),
                        ThumbnailSize::Grid,
                    );
                }
            }
            let before: Vec<EntryId> = missing.clone();
            missing.retain(|id| self.valid_thumbnail_url(account, &id.0, size).is_none());
            // THC-B17: ids the persisted store satisfied are resolved now;
            // release their tiles without waiting for the DRV-05 chunks.
            if let Some(progress) = progress {
                let satisfied: Vec<EntryId> = before
                    .into_iter()
                    .filter(|id| !missing.contains(id))
                    .collect();
                if !satisfied.is_empty() {
                    progress(&satisfied);
                }
            }
            if missing.is_empty() {
                return Ok(());
            }
        }
        let still_missing = missing.len();
        let memory_expired = missing
            .iter()
            .filter(|id| memory_expired_ids.contains(&id.0))
            .count();
        let memory_absent = still_missing - memory_expired;
        // THC-B14: the 50-id chunks run up to 4 at a time, each harvested as
        // it lands. (Owned chunks: a slice-borrowing map closure is not
        // general enough for `buffer_unordered`'s HRTB.)
        // DRV-05: the rendition size is a batchGet query parameter, never a
        // per-file DRV-04 call (COL-3g-4).
        let chunks = batch_get_chunks(&missing);
        let chunk_total = chunks.len();
        let results: Vec<Result<(), DomainError>> =
            futures_util::stream::iter(chunks.into_iter().enumerate().map(|(index, chunk)| async move {
                // S1 attribution: one counters-only line per DRV-05 chunk
                // (THC-B08: never an id, URL or host).
                thumb_diag::record(format!(
                    "batchget caller={caller} ids={} chunk={}/{chunk_total} store_loaded={store_loaded} still_missing={still_missing} memory_absent={memory_absent} memory_expired={memory_expired}",
                    chunk.len(),
                    index + 1
                ));
                let progress = progress.cloned();
                match self
                    .client
                    .batch_get_rows(&chunk, wire_thumbnail_size(size))
                    .await
                {
                    Ok((files, rejected)) => {
                        self.row_skips.record(OP_BATCH_GET, &rejected);
                        self.harvest_thumbnail_links(account, &files, true, size);
                        // THC-B17: report the chunk as soon as it lands so the
                        // waiting tiles of this chunk leave before the last
                        // chunk of the batch resolves. A failed chunk reports
                        // nothing (THC-B13 fallback).
                        if let Some(progress) = progress {
                            progress(&chunk);
                        }
                        Ok(())
                    }
                    Err(error) => Err(error),
                }
            }))
            .buffer_unordered(REFRESH_CHUNK_CONCURRENCY)
            .collect()
            .await;
        // Error precedence: a session or auth break wins over any chunk error.
        let mut first_other: Option<DomainError> = None;
        for result in results {
            if let Err(error) = result {
                if matches!(error, DomainError::SessionChanged | DomainError::AuthDenied) {
                    return Err(error);
                }
                if first_other.is_none() {
                    first_other = Some(error);
                }
            }
        }
        first_other.map_or(Ok(()), Err)
    }

    async fn fetch_thumbnail_bytes_once(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        let budget = thumbnail_budget(size);
        let content = self
            .content
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let url = match self.valid_thumbnail_url(account, &entry_id.0, size) {
            Some(url) => url,
            None => {
                self.refresh_missing_links(
                    account,
                    std::slice::from_ref(entry_id),
                    size,
                    "per-tile",
                    // THC-B17: a per-tile refresh has no batch to release early.
                    None,
                )
                .await?;
                self.valid_thumbnail_url(account, &entry_id.0, size)
                    .ok_or(DomainError::DriveNotFound)?
            }
        };
        // The API returns an empty thumbnail_link for files with no generated
        // thumbnail. Such a link can never be fetched, so classify it as
        // unreadable rather than a transient NetworkFailed: retrying it would
        // blank the tile and hold a fetch permit through the back-off for nothing.
        if reqwest::Url::parse(url.expose()).is_err() {
            return Err(DomainError::SourceUnreadable);
        }
        let response = content
            .get_range(&url, 0, budget)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        if expired_status(response.status) {
            return Err(DomainError::TransferSourceExpired);
        }
        if !(200..300).contains(&response.status) {
            return Err(DomainError::SourceUnreadable);
        }
        collect_thumbnail_body(response.body, budget).await
    }

    /// One logical thumbnail fetch: try once, and on an expired link re-resolve
    /// a single time (PV-39). A link that still reports expiry after a fresh
    /// resolution is genuinely unreadable, so it degrades to `SourceUnreadable`
    /// instead of looping retries forever.
    async fn fetch_with_expiry_fallback(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        match self
            .fetch_thumbnail_bytes_once(account, entry_id, size)
            .await
        {
            Err(DomainError::TransferSourceExpired) => {
                self.invalidate_thumbnail_url(account, &entry_id.0, size);
                match self
                    .fetch_thumbnail_bytes_once(account, entry_id, size)
                    .await
                {
                    Err(DomainError::TransferSourceExpired) => Err(DomainError::SourceUnreadable),
                    other => other,
                }
            }
            other => other,
        }
    }
}

async fn collect_thumbnail_body(
    mut body: Box<dyn ContentBody>,
    budget: u64,
) -> Result<Vec<u8>, DomainError> {
    let mut bytes = Vec::new();
    while (bytes.len() as u64) <= budget {
        let want = usize::try_from(budget - bytes.len() as u64 + 1).unwrap_or(usize::MAX);
        match body.next(want).await {
            Err(_) => return Err(DomainError::NetworkFailed),
            Ok(None) => return Ok(bytes),
            Ok(Some(chunk)) => {
                bytes.extend_from_slice(&chunk);
                if (bytes.len() as u64) > budget {
                    return Err(DomainError::SourceUnreadable);
                }
            }
        }
    }
    Err(DomainError::SourceUnreadable)
}

impl<T: ApiTransport + 'static, S: Sleeper + 'static> ThumbnailContentRemote for PikPakDrive<T, S> {
    fn thumbnail_bytes<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        self.thumbnail_bytes_sized(account, entry_id, ThumbnailSize::Grid)
    }

    fn thumbnail_bytes_sized<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
        size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            // The signed thumbnail link is kept across transient failures (only
            // an expired link is invalidated), so a retry re-GETs the same URL
            // and costs no extra batchGet — it just rides out a load-burst reset.
            let mut attempt = 0u32;
            loop {
                match self
                    .fetch_with_expiry_fallback(account, entry_id, size)
                    .await
                {
                    Err(DomainError::NetworkFailed) if attempt < THUMB_TRANSIENT_RETRY_MAX => {
                        let backoff = THUMB_TRANSIENT_BACKOFF_MS[attempt as usize];
                        attempt += 1;
                        self.client.sleeper().sleep(backoff).await;
                    }
                    other => return other,
                }
            }
        })
    }

    fn refresh_thumbnail_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        self.refresh_thumbnail_links_sized(account, entry_ids, ThumbnailSize::Grid, None)
    }

    fn refresh_thumbnail_links_sized<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: ThumbnailSize,
        progress: Option<LinkProgress>,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            self.refresh_missing_links(account, entry_ids, size, "prepare", progress.as_ref())
                .await
        })
    }

    /// THC-B12 (TL-PR-10): logout / cache clear drops the account's harvested
    /// links in memory and on disk (the store bumps its write epoch first).
    fn clear_links(&self, account: &AccountScope) {
        self.thumbnail_links
            .lock()
            .unwrap()
            .retain(|(acct, _, _), _| acct != account);
        if let Some(store) = &self.link_store {
            let _ = store.clear_account(account);
        }
    }

    /// THC-S7: sequential deep-page crawl of one folder via `list_children`
    /// (which already harvests and persists links, THC-B12 amended). Bounded
    /// at MAX_WARM_PAGES continuation pages; the cancel token is honoured
    /// between pages. A page error ends the warm (it is not fatal — the tile
    /// path self-refreshes).
    fn warm_folder_links<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: &'a EntryId,
        cancel: &'a ThumbnailCancelToken,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            if parent.0.trim().is_empty() {
                return Ok(());
            }
            let mut cursor: Option<String> = None;
            for _page in 0..MAX_WARM_PAGES {
                if cancel.is_cancelled() {
                    return Ok(());
                }
                // `cancelled()` re-arms on every poll, so a cancel landing
                // mid-page still ends the warm; a cancel set before the
                // future is first polled also resolves.
                let page = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Ok(()),
                    result = self.list_children(account, Some(parent), cursor.as_deref()) => {
                        match result {
                            Ok(page) => page,
                            Err(_) => return Ok(()),
                        }
                    }
                };
                match page.next_cursor {
                    Some(next) => cursor = Some(next),
                    None => return Ok(()),
                }
            }
            Ok(())
        })
    }
}
