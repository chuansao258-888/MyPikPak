use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

use futures_util::StreamExt as _;
use mypikpak_core::{
    drive::{DriveFuture, LinkProgress, ThumbnailContentRemote},
    retry::run_retry,
    sync::lock,
    thumbnails::{ThumbnailLinkStore, ThumbnailSize},
};
use mypikpak_domain::{
    drive::EntryId, error::DomainError, http::HttpClass, session::AccountScope,
    settings::SecretText as DomainSecret,
};

use crate::auth::ClockSec;
use crate::ops::download::expired_status;
use crate::ops::drive_read::{HarvestSource, OP_BATCH_GET, PikPakDrive};
use crate::ops::link_cache::LinkCache;
use crate::thumb_diag;
use crate::transport::classify;
use crate::transport::{ApiTransport, ContentBody, SecretText, Sleeper, sleeper::CoreRetrySleeper};

/// THC-B14 (amended 2026-12-10, live log evidence): batchGet requests carrying
/// ≥33 ids were reset at the network level 12/12 times (3 attempts, 4-10 s)
/// while every ≤28-id batch succeeded the same day. Chunks stay under both
/// limits so one cold visible batch resolves in a single parallel wave.
const BATCH_GET_MAX_IDS: usize = crate::transport::tuning::BATCH_GET_MAX_IDS;
const BATCH_GET_MAX_QUERY_BYTES: usize = crate::transport::tuning::BATCH_GET_MAX_QUERY_BYTES;
/// THC-B14: batchGet chunks of one refresh run up to 4 at a time.
const REFRESH_CHUNK_CONCURRENCY: usize = crate::transport::tuning::REFRESH_CHUNK_CONCURRENCY;
const THUMBNAIL_MAX_BYTES: u64 = mypikpak_domain::limits::THUMBNAIL_MAX_BYTES;
/// COL-3g-4: the SIZE_LARGE wire rendition is a larger JPEG/PNG frame.
const LARGE_THUMBNAIL_MAX_BYTES: u64 = crate::transport::tuning::LARGE_THUMBNAIL_MAX_BYTES;
pub(crate) const EXPIRY_SKEW_SECS: u64 = crate::transport::tuning::EXPIRY_SKEW_SECS;

// diag/thumb-fetch: a transient content-plane fetch (connection reset / read
// timeout under a load burst) surfaces as `NetworkFailed`. Unlike an expired
// link, the same signed URL usually succeeds on a short delay, so retry it a
// bounded number of times before giving up and showing a placeholder; the
// policy lives in `transport::tuning::THUMB_TRANSIENT_RETRY_POLICY` (BE-R2).
const THUMB_TRANSIENT_RETRY_POLICY: mypikpak_domain::retry::RetryPolicy =
    crate::transport::tuning::THUMB_TRANSIENT_RETRY_POLICY;

/// THC-S15: one `bytes=0-0` probe of a reported-dead direct link answers in
/// well under 5 s; a hung CDN socket must not hold the detached task.
const DEAD_LINK_PROBE_TIMEOUT: Duration = crate::transport::tuning::DEAD_LINK_PROBE_TIMEOUT;
/// THC-S15: at most 20 probes per account per minute; excess probes are
/// skipped and counted into the next recorded line (`skipped=N`).
const DEAD_LINK_PROBES_PER_WINDOW: usize = crate::transport::tuning::DEAD_LINK_PROBES_PER_WINDOW;
const DEAD_LINK_PROBE_WINDOW_SECS: u64 = crate::transport::tuning::DEAD_LINK_PROBE_WINDOW_SECS;

/// THC-S15: one account's dead-link probe rate window (per-account state in
/// `PikPakDrive::dead_link_probes`).
#[derive(Clone, Copy)]
pub(crate) struct DeadLinkProbeWindow {
    pub(crate) window_start_secs: u64,
    pub(crate) issued: usize,
    pub(crate) skipped_pending: usize,
}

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

/// THC-S14 (PR-4) / THC-S18 (b): drop one memory link. Free function so the
/// detached dead-link task can run it without borrowing `self`.
fn drop_memory_link(
    links: &Mutex<LinkCache>,
    account: &AccountScope,
    entry_id: &str,
    size: ThumbnailSize,
) {
    lock(links).remove(&(account.clone(), entry_id.to_owned(), size));
}

/// S8b (PR-6): the conditional retire behind one background writer job, so a
/// fresh row holding another URL is never clobbered and the caller never waits
/// on the writer. Free for the same reason as [`drop_memory_link`].
fn retire_link_row(
    store: &Option<Arc<dyn ThumbnailLinkStore>>,
    clock: &Arc<dyn ClockSec>,
    account: &AccountScope,
    entry_id: &str,
    dead_url: &str,
) {
    let Some(store) = store.as_ref().map(Arc::clone) else {
        return;
    };
    let account = account.clone();
    let entry = entry_id.to_owned();
    let url = dead_url.to_owned();
    let now = clock.now_secs();
    // retire() captures and re-checks the TL-PR-1 epoch inside its single
    // background writer job.
    drop(mypikpak_core::tasks::spawn_blocking(move || {
        let _ = store.retire(&account, &entry, &url, now);
    }));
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
    /// THC-S14: `known_links` answers only links still valid for this many
    /// seconds (direct `<img>` loads must not race the CDN's own expiry).
    const DIRECT_LINK_MARGIN_SECS: u64 = 60;

    /// Validity check for one id against an already-locked cache (PR-4:
    /// multi-key reads run under one caller-held guard). A link is valid
    /// while its expiry is past `now + margin_secs`; a missing or
    /// unparseable expiry counts as valid (the fetch path self-refreshes).
    fn cached_valid_url(
        cache: &LinkCache,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
        now: u64,
        margin_secs: u64,
    ) -> Option<SecretText> {
        let link = cache.get(&(account.clone(), entry_id.to_owned(), size))?;
        if let Some(exp) = link.expires_at.as_deref()
            && let Ok(exp_sec) = exp.parse::<u64>()
            && exp_sec <= now.saturating_add(margin_secs)
        {
            return None;
        }
        Some(link.url.clone())
    }

    fn valid_thumbnail_url(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) -> Option<SecretText> {
        let now = self.clock.now_secs();
        let cache = lock(&self.thumbnail_links);
        Self::cached_valid_url(&cache, account, entry_id, size, now, EXPIRY_SKEW_SECS)
    }

    fn invalidate_thumbnail_url(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) {
        drop_memory_link(&self.thumbnail_links, account, entry_id, size);
    }

    /// THC-S8 (D8c): resolve links for `entry_ids` and return the ones
    /// resolved for them — memory-valid ids, fresh store rows (negatives
    /// `""` included, PR-2) and DRV-05 harvested rows. Store-satisfied ids
    /// are decided from the loaded rows themselves, never from a memory
    /// re-read, so a full memory cache can no longer throw resolved links
    /// away and re-ask DRV-05. `skip_store` (PR-3) bypasses the persisted
    /// rows so a link the CDN just rejected is always re-resolved from the
    /// API. Prepare callers ignore the map; only the rows the store answered
    /// are seeded back into memory (for later tiles), with no decision
    /// depending on their survival.
    async fn refresh_missing_links(
        &self,
        account: &AccountScope,
        entry_ids: &[EntryId],
        size: ThumbnailSize,
        caller: &'static str,
        progress: Option<&LinkProgress>,
        skip_store: bool,
    ) -> Result<HashMap<String, SecretText>, DomainError> {
        // S1 attribution + D8c: classify every requested id under ONE lock
        // (PR-4). Already-valid links resolve at once; the rest are missing,
        // with their PRE-store state remembered for the diag counters only.
        let now = self.clock.now_secs();
        let mut resolved: HashMap<String, SecretText> = HashMap::new();
        let mut missing: Vec<EntryId> = Vec::new();
        let mut memory_expired_ids: HashSet<String> = HashSet::new();
        {
            let cache = lock(&self.thumbnail_links);
            for id in entry_ids {
                if id.0.trim().is_empty() {
                    continue;
                }
                let Some(link) = cache.get(&(account.clone(), id.0.clone(), size)) else {
                    missing.push(id.clone());
                    continue;
                };
                let expired = link
                    .expires_at
                    .as_deref()
                    .and_then(|exp| exp.parse::<u64>().ok())
                    .is_some_and(|exp| exp <= now.saturating_add(EXPIRY_SKEW_SECS));
                if expired {
                    memory_expired_ids.insert(id.0.clone());
                    missing.push(id.clone());
                } else {
                    resolved.insert(id.0.clone(), link.url.clone());
                }
            }
        }
        if missing.is_empty() {
            return Ok(resolved);
        }
        // THC-B12: consult the persisted links before DRV-05. One blocking
        // load (read pool); a load error is treated as all-missing.
        // TL-PR-8: rows must be fresher than now + skew; memory is seeded
        // with the stored expiry. COL-3g: persisted rows are grid links only.
        // LC-116: SharedRef ids are transient and never enter the drive table.
        let mut store_loaded = 0usize;
        if !skip_store
            && size == ThumbnailSize::Grid
            && let Some(store) = self.link_store.as_ref().map(Arc::clone)
        {
            let ids: Vec<String> = missing
                .iter()
                .filter(|id| !id.is_shared())
                .map(|id| id.0.clone())
                .collect();
            if !ids.is_empty() {
                let account_id = account.clone();
                let load_now = now.saturating_add(EXPIRY_SKEW_SECS);
                if let Ok(Ok(rows)) = mypikpak_core::tasks::spawn_blocking(move || {
                    store.load(&account_id, &ids, load_now)
                })
                .await
                {
                    store_loaded = rows.len();
                    let satisfied: HashSet<String> =
                        rows.iter().map(|row| row.entry_id.clone()).collect();
                    {
                        let mut cache = lock(&self.thumbnail_links);
                        for row in &rows {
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
                    for row in rows {
                        resolved.insert(row.entry_id, SecretText::new(row.url));
                    }
                    // THC-B17: the ids the persisted store satisfied are resolved
                    // now (exactly the loaded rows, D8c); release their tiles
                    // without waiting for the DRV-05 chunks.
                    if let Some(progress) = progress
                        && !satisfied.is_empty()
                    {
                        let released: Vec<EntryId> = missing
                            .iter()
                            .filter(|id| satisfied.contains(&id.0))
                            .cloned()
                            .collect();
                        if !released.is_empty() {
                            progress(&released);
                        }
                    }
                    missing.retain(|id| !satisfied.contains(&id.0));
                    if missing.is_empty() {
                        return Ok(resolved);
                    }
                }
            }
        }
        let (shared_missing, drive_missing): (Vec<EntryId>, Vec<EntryId>) =
            missing.iter().cloned().partition(|id| id.is_shared());
        let mut first_other: Option<DomainError> = None;
        for id in &shared_missing {
            let query = vec![(
                "thumbnail_size".to_owned(),
                wire_thumbnail_size(size).to_owned(),
            )];
            match crate::ops::file_source::file_detail(&self.client, &self.shared_files, id, query)
                .await
            {
                Ok(value) => {
                    let url = value
                        .get("thumbnail_link")
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or("");
                    {
                        let mut cache = lock(&self.thumbnail_links);
                        self.remember_link(&mut cache, account, &id.0, url, None, size);
                    }
                    resolved.insert(id.0.clone(), SecretText::new(url));
                    if let Some(progress) = progress {
                        progress(std::slice::from_ref(id));
                    }
                }
                Err(error) => {
                    if matches!(error, DomainError::SessionChanged | DomainError::AuthDenied) {
                        return Err(error);
                    }
                    if first_other.is_none() {
                        first_other = Some(error);
                    }
                }
            }
        }
        let missing = drive_missing;
        if missing.is_empty() {
            if let Some(error) = first_other {
                return Err(error);
            }
            return Ok(resolved);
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
                // (THC-B08: never an id, URL or host). After THC-S8 a prepare
                // chunk shows still_missing = misses − store_loaded.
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
                        // The DRV-05 refresh is a user-facing site (D8b):
                        // persist and write memory.
                        self.harvest_thumbnail_links(
                            account,
                            &files,
                            true,
                            true,
                            size,
                            HarvestSource::BatchGet,
                        );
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
        if let Some(error) = first_other {
            return Err(error);
        }
        // D8c: the DRV-05 rows landed in memory (it is written by this fetch);
        // read them back for the requested ids under ONE lock (PR-4).
        let now = self.clock.now_secs();
        {
            let cache = lock(&self.thumbnail_links);
            for id in &missing {
                if let Some(url) =
                    Self::cached_valid_url(&cache, account, &id.0, size, now, EXPIRY_SKEW_SECS)
                {
                    resolved.insert(id.0.clone(), url);
                }
            }
        }
        Ok(resolved)
    }

    /// PR-3 / S8b (PR-6): retire a persisted row the CDN just rejected —
    /// conditional on the URL that failed, so a fresh DRV-05 row written with a
    /// different URL is never clobbered regardless of job order. The store is
    /// grid-only (COL-3g), so a large-rendition expiry never touches it. The
    /// dead URL is only a match key; it never enters a log line (THC-B08).
    fn retire_stored_link(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        size: ThumbnailSize,
        dead_url: &str,
    ) {
        if size != ThumbnailSize::Grid || entry_id.is_shared() {
            return;
        }
        retire_link_row(
            &self.link_store,
            &self.clock,
            account,
            &entry_id.0,
            dead_url,
        );
    }

    /// THC-S15 + THC-S18 (b): one detached `bytes=0-0` probe of a reported-dead
    /// direct link DECIDES the report. A live link is kept (only its status is
    /// logged, `kept=1`); a non-2xx answer, an error or a timeout drops the
    /// memory link and runs the S8b conditional retire. The whole decision runs
    /// in the detached task, never in the handles IPC, because one probe costs
    /// up to [`DEAD_LINK_PROBE_TIMEOUT`]. Only the HTTP status is recorded —
    /// never the URL, host or entry id (THC-B08). At most
    /// [`DEAD_LINK_PROBES_PER_WINDOW`] probes per account per minute. Returns
    /// false when no probe was issued (no content transport, PR-8, or the rate
    /// window is spent): the caller retires as before.
    fn spawn_dead_link_check(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        dead_url: &DomainSecret,
    ) -> bool {
        let Some(content) = self.content.as_ref().map(Arc::clone) else {
            return false;
        };
        let Some(skipped) = self.take_probe_slot(account) else {
            return false;
        };
        let url = SecretText::new(dead_url.expose().to_owned());
        let dead = dead_url.expose().to_owned();
        let links = Arc::clone(&self.thumbnail_links);
        let store = self.link_store.as_ref().map(Arc::clone);
        let clock = Arc::clone(&self.clock);
        let in_flight = Arc::clone(&self.dead_link_probes_in_flight);
        let account = account.clone();
        let entry = entry_id.0.clone();
        in_flight.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let registry = mypikpak_core::tasks::TaskRegistry::new();
        registry.spawn(
            "provider.drive_thumbs.dead_link_check",
            mypikpak_core::tasks::TaskScope::Global,
            async move {
                let (status, live) = match tokio::time::timeout(
                    DEAD_LINK_PROBE_TIMEOUT,
                    content.get_range(&url, 0, 0),
                )
                .await
                {
                    Ok(Ok(response)) => {
                        let code = response.status;
                        (code.to_string(), !classify::is_rejection_status(code))
                    }
                    Ok(Err(_)) => ("error".to_owned(), false),
                    Err(_) => ("timeout".to_owned(), false),
                };
                if live {
                    thumb_diag::record(format!(
                        "direct_dead status={status} skipped={skipped} kept=1"
                    ));
                } else {
                    thumb_diag::record(format!("direct_dead status={status} skipped={skipped}"));
                    drop_memory_link(&links, &account, &entry, ThumbnailSize::Grid);
                    retire_link_row(&store, &clock, &account, &entry, &dead);
                }
                in_flight.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            },
        );
        true
    }

    /// THC-S15: consume one probe slot of the account's minute window,
    /// returning the count of reports skipped since the last recorded line.
    /// `None` = the window is spent.
    fn take_probe_slot(&self, account: &AccountScope) -> Option<usize> {
        let now = self.clock.now_secs();
        let mut windows = lock(&self.dead_link_probes);
        let window = windows
            .entry(account.clone())
            .or_insert(DeadLinkProbeWindow {
                window_start_secs: now,
                issued: 0,
                skipped_pending: 0,
            });
        if now.saturating_sub(window.window_start_secs) >= DEAD_LINK_PROBE_WINDOW_SECS {
            window.window_start_secs = now;
            window.issued = 0;
        }
        if window.issued >= DEAD_LINK_PROBES_PER_WINDOW {
            window.skipped_pending += 1;
            None
        } else {
            window.issued += 1;
            Some(std::mem::take(&mut window.skipped_pending))
        }
    }

    /// Test hook (THC-S15, PR-8): true while a detached dead-link probe is
    /// still running, so a test can await it instead of racing the global
    /// diag ring.
    #[doc(hidden)]
    pub fn has_dead_link_probe_in_flight_for_test(&self) -> bool {
        self.dead_link_probes_in_flight
            .load(std::sync::atomic::Ordering::SeqCst)
            > 0
    }

    async fn fetch_thumbnail_bytes_once(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        size: ThumbnailSize,
        skip_store: bool,
    ) -> Result<Vec<u8>, ThumbnailFetchFailure> {
        let budget = thumbnail_budget(size);
        let content = self
            .content
            .as_deref()
            .ok_or(DomainError::UnsupportedCapability)?;
        let url = match self.valid_thumbnail_url(account, &entry_id.0, size) {
            Some(url) => url,
            None => {
                let resolved = self
                    .refresh_missing_links(
                        account,
                        std::slice::from_ref(entry_id),
                        size,
                        "per-tile",
                        // THC-B17: a per-tile refresh has no batch to release early.
                        None,
                        skip_store,
                    )
                    .await?;
                // D8c: the tile takes the link the refresh resolved (store row
                // or DRV-05), not a second memory lookup; a negative row
                // resolves to `""` and fails the URL-parse check below.
                resolved
                    .get(&entry_id.0)
                    .cloned()
                    .ok_or(DomainError::DriveNotFound)?
            }
        };
        // The API returns an empty thumbnail_link for files with no generated
        // thumbnail. Such a link can never be fetched, so classify it as
        // unreadable rather than a transient NetworkFailed: retrying it would
        // blank the tile and hold a fetch permit through the back-off for nothing.
        if reqwest::Url::parse(url.expose()).is_err() {
            return Err(DomainError::SourceUnreadable.into());
        }
        let response = content
            .get_range(&url, 0, budget)
            .await
            .map_err(|_| DomainError::NetworkFailed)?;
        if expired_status(response.status) {
            // S8b: carry the exact URL that the CDN rejected so the caller can
            // conditionally retire only that stored row.
            return Err(ThumbnailFetchFailure {
                error: DomainError::TransferSourceExpired,
                dead_url: Some(url.expose().to_owned()),
            });
        }
        if classify::is_rejection_status(response.status) {
            return Err(DomainError::SourceUnreadable.into());
        }
        Ok(collect_thumbnail_body(response.body, budget).await?)
    }

    /// One logical thumbnail fetch: try once, and on an expired link re-resolve
    /// a single time (PV-39). A link that still reports expiry after a fresh
    /// resolution is genuinely unreadable, so it degrades to `SourceUnreadable`
    /// instead of looping retries forever.
    ///
    /// THC-S8 (PR-3) / S8b (PR-6): the re-resolve bypasses the persisted store
    /// (an expired link may well have come from a fresh row) and conditionally
    /// retires the stale row by the URL that failed, so the dead URL is never
    /// replayed by a later prepare and a concurrently refreshed row survives.
    async fn fetch_with_expiry_fallback(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        match self
            .fetch_thumbnail_bytes_once(account, entry_id, size, false)
            .await
        {
            Err(ThumbnailFetchFailure {
                error: DomainError::TransferSourceExpired,
                dead_url,
            }) => {
                self.invalidate_thumbnail_url(account, &entry_id.0, size);
                if let Some(dead_url) = dead_url {
                    self.retire_stored_link(account, entry_id, size, &dead_url);
                }
                match self
                    .fetch_thumbnail_bytes_once(account, entry_id, size, true)
                    .await
                {
                    Err(ThumbnailFetchFailure {
                        error: DomainError::TransferSourceExpired,
                        ..
                    }) => Err(DomainError::SourceUnreadable),
                    other => other.map_err(|failure| failure.error),
                }
            }
            Err(failure) => Err(failure.error),
            Ok(bytes) => Ok(bytes),
        }
    }
}

/// Private result of one thumbnail-bytes fetch. Carries the signed URL the CDN
/// rejected so an expired link can be conditionally retired (S8b); the URL is
/// never logged (THC-B08).
pub(super) struct ThumbnailFetchFailure {
    error: DomainError,
    dead_url: Option<String>,
}

impl From<DomainError> for ThumbnailFetchFailure {
    fn from(error: DomainError) -> Self {
        Self {
            error,
            dead_url: None,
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
            struct ThumbRetry<'a, T: ApiTransport, S: Sleeper> {
                drive: &'a PikPakDrive<T, S>,
                account: &'a AccountScope,
                entry_id: &'a EntryId,
                size: ThumbnailSize,
            }
            let mut retry = ThumbRetry {
                drive: self,
                account,
                entry_id,
                size,
            };
            let sleeper = CoreRetrySleeper::new(self.client.sleeper());
            run_retry(
                &THUMB_TRANSIENT_RETRY_POLICY,
                false,
                &sleeper,
                &mut retry,
                |state: &mut ThumbRetry<'_, T, S>| {
                    let drive = state.drive;
                    let account = state.account;
                    let entry_id = state.entry_id;
                    let size = state.size;
                    Box::pin(async move {
                        drive
                            .fetch_with_expiry_fallback(account, entry_id, size)
                            .await
                    })
                },
                |error| match error {
                    DomainError::NetworkFailed => HttpClass::Retryable {
                        retry_after_ms: None,
                    },
                    _ => HttpClass::InvalidInput,
                },
            )
            .await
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
            // Prepare ignores the resolved map (D8c): the tiles resolve via
            // memory (which the refresh still seeds) or their own per-tile
            // refresh.
            self.refresh_missing_links(
                account,
                entry_ids,
                size,
                "prepare",
                progress.as_ref(),
                false,
            )
            .await
            .map(|_| ())
        })
    }

    /// THC-S14 (PR-2/PR-9): the links this provider already knows for the
    /// requested grid ids — memory under one lock (PR-4), then ONE persisted
    /// store load on the read pool for the rest. Never DRV-05, never the
    /// writer. Only non-empty links still valid for ≥ 60 s come back; store
    /// hits are seeded into memory like the refresh does. Large renditions
    /// have no direct path (empty answer).
    fn known_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, DomainSecret)>> {
        Box::pin(async move {
            if size != ThumbnailSize::Grid {
                return Ok(Vec::new());
            }
            let now = self.clock.now_secs();
            let margin = Self::DIRECT_LINK_MARGIN_SECS;
            let mut known: Vec<(EntryId, DomainSecret)> = Vec::new();
            let mut rest: Vec<EntryId> = Vec::new();
            {
                let cache = lock(&self.thumbnail_links);
                for id in entry_ids {
                    if id.0.trim().is_empty() {
                        continue;
                    }
                    match Self::cached_valid_url(&cache, account, &id.0, size, now, margin) {
                        // A known NEGATIVE (empty link) is never direct, and
                        // the store row is the same negative: skip the id.
                        Some(url) if url.expose().is_empty() => {}
                        Some(url) => {
                            known.push((id.clone(), DomainSecret::new(url.expose().to_owned())))
                        }
                        None if id.is_shared() => {}
                        None => rest.push(id.clone()),
                    }
                }
            }
            if !rest.is_empty()
                && let Some(store) = self.link_store.as_ref().map(Arc::clone)
            {
                let ids: Vec<String> = rest.iter().map(|id| id.0.clone()).collect();
                let account_id = account.clone();
                let load_now = now.saturating_add(margin);
                if let Ok(Ok(rows)) = mypikpak_core::tasks::spawn_blocking(move || {
                    store.load(&account_id, &ids, load_now)
                })
                .await
                {
                    {
                        let mut cache = lock(&self.thumbnail_links);
                        for row in &rows {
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
                    for row in rows {
                        if row.url.is_empty() {
                            continue;
                        }
                        known.push((EntryId(row.entry_id), DomainSecret::new(row.url)));
                    }
                }
            }
            Ok(known)
        })
    }

    /// THC-S14 (PR-4) as amended by THC-S18 (b): the host reports an issued
    /// direct link as dead (the tile's retry). The S15 probe decides the report
    /// and the memory invalidation + S8b conditional retire run behind it, so a
    /// link that still answers 2xx keeps its direct path and the handles IPC
    /// never waits on the probe. Only a probe that was skipped (no content
    /// transport, or the rate window is spent) retires on the spot. The dead
    /// URL is a match key; it never enters a log (THC-B08).
    fn report_dead_link<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
        dead_url: &'a DomainSecret,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async move {
            if !self.spawn_dead_link_check(account, entry_id, dead_url) {
                self.invalidate_thumbnail_url(account, &entry_id.0, ThumbnailSize::Grid);
                self.retire_stored_link(account, entry_id, ThumbnailSize::Grid, dead_url.expose());
            }
            Ok(())
        })
    }

    /// THC-B12 (TL-PR-10): logout / cache clear drops the account's harvested
    /// links in memory and on disk (the store bumps its write epoch first).
    fn clear_links(&self, account: &AccountScope) {
        lock(&self.thumbnail_links).retain_account(|scope| scope != account);
        if let Some(store) = &self.link_store {
            let _ = store.clear_account(account);
        }
    }
}
