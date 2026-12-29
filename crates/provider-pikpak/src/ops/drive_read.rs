use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicUsize},
};

use mypikpak_core::{
    drive::DriveRemote,
    search::{AllPage, ChildPage, IndexedChild, ListedEntry, SearchFuture, SearchIndexSource},
    sync::lock,
    thumbnails::{StoredThumbnailLink, ThumbnailLinkStore, ThumbnailSize},
};
use mypikpak_domain::{
    drive::{
        DriveEntryDetail, DriveEntryHead, DriveFacet, DriveFacetQuery, DriveListQuery, DrivePage,
        EntryCategory, EntryId, FolderCreateOutcome, RenameOutcome,
    },
    drive_sort::sort_entries,
    error::DomainError,
    session::AccountScope,
    time::format_rfc3339_ms_with_offset,
};

use crate::auth::{ClockSec, SystemClock};
use crate::ops::client::{Client, ROOT_LABEL, filters, filters_with_created, matches_category};
use crate::ops::drive_thumbs::DeadLinkProbeWindow;
use crate::ops::link_cache::{CachedThumbnailLink, LinkCache};
use crate::ops::row_skip::{RowSkips, entries_and_reasons};
use crate::ops::share::{LocalOffset, UtcOffset};
use crate::thumb_diag;
use crate::transport::{ApiTransport, ContentTransport, SecretText, Sleeper, TokioSleeper};
use crate::wire::file::category;
use crate::wire::{FileWire, decode_detail_wire, decode_entry};

/// THC-B12: store TTL for negative records (empty link), ruling TL-R3.
/// TL-R3 (amended 2026-12-10): an empty `thumbnail_link` is often transient —
/// the same entry fetched 200 on 12-09 and harvested empty on 12-10 — so a
/// negative record must not lock the tile out for an hour.
pub(crate) const NEGATIVE_LINK_TTL_SECS: u64 = crate::transport::tuning::NEGATIVE_LINK_TTL_SECS;
/// THC-B12: store TTL for a link without a parseable `expire=` (TL-R3, TL-PR-8).
pub(crate) const DEFAULT_LINK_TTL_SECS: u64 = crate::transport::tuning::DEFAULT_LINK_TTL_SECS;
/// THL-A: the background purge runs at most once per 10 min per account.
const LINK_PURGE_INTERVAL_SECS: u64 = crate::transport::tuning::LINK_PURGE_INTERVAL_SECS;

const DIRECTORY_FIRST_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_DEFAULT_ITEMS;
const DIRECTORY_CONTINUATION_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS;
const FULL_SCAN_PAGE_SIZE: u32 = mypikpak_domain::limits::API_PAGE_SCAN_ITEMS;
const ANCESTOR_DEPTH_CAP: usize = mypikpak_domain::limits::FOLDER_MAX_DEPTH;
const RECENT_WINDOW_SECS: u64 = crate::transport::tuning::RECENT_WINDOW_SECS;
const RECENT_CURSOR_TAG: &str = "r1";
const PIKPAK_SERVER_OFFSET_SECS: i32 = crate::transport::tuning::PIKPAK_SERVER_OFFSET_SECS;

/// Operation names for the redacted `mypikpak-diag` row-skip lines (R59-B-F2).
pub(crate) const OP_LIST: &str = "drive.list.children";
pub(crate) const OP_FACET: &str = "drive.list.facet";
pub(crate) const OP_BATCH_GET: &str = "drive.entry.batch_get";
const OP_INDEX_CHILDREN: &str = "search.index.children";
const OP_INDEX_ALL: &str = "search.index.all";
const OP_INDEX_CHANGES: &str = "search.index.changes";

pub struct PikPakDrive<T: ApiTransport, S: Sleeper = TokioSleeper> {
    pub(crate) client: Client<T, S>,
    pub(crate) clock: Arc<dyn ClockSec>,
    pub(crate) local_offset: Arc<dyn LocalOffset>,
    pub(crate) content: Option<Arc<dyn ContentTransport>>,
    /// THC-S8 (D8a): bounded FIFO link cache — eviction never takes the newest.
    /// THC-S18 (b): `Arc` so the detached dead-link decision can drop a memory
    /// link after the handles IPC has already returned.
    pub(crate) thumbnail_links: Arc<Mutex<LinkCache>>,
    pub(crate) row_skips: RowSkips,
    /// THC-B12: persisted signed links; `None` keeps the memory-only behaviour.
    pub(crate) link_store: Option<Arc<dyn ThumbnailLinkStore>>,
    /// THL-A: last background purge per account (≤ once per 10 min).
    pub(crate) last_purge: Mutex<HashMap<AccountScope, u64>>,
    /// THC-S15: per-account dead-link probe rate window (≤ 20/min, ruling
    /// carries the skipped count into the next recorded line).
    pub(crate) dead_link_probes: Mutex<HashMap<AccountScope, DeadLinkProbeWindow>>,
    /// THC-S15: probes still detached in the runtime; the test hook waits on
    /// this instead of racing the global diag ring.
    pub(crate) dead_link_probes_in_flight: Arc<AtomicUsize>,
    /// LC-116: in-memory external share handles shared with playback/media.
    pub(crate) shared_files: Arc<crate::ops::shared_files::SharedFiles>,
}

impl<T: ApiTransport> PikPakDrive<T, TokioSleeper> {
    pub fn new(transport: T) -> Self {
        Self {
            client: Client::new(transport),
            clock: Arc::new(SystemClock),
            local_offset: Arc::new(UtcOffset),
            content: None,
            thumbnail_links: Arc::new(Mutex::new(LinkCache::new())),
            row_skips: RowSkips::default(),
            link_store: None,
            last_purge: Mutex::new(HashMap::new()),
            dead_link_probes: Mutex::new(HashMap::new()),
            dead_link_probes_in_flight: Arc::new(AtomicUsize::new(0)),
            shared_files: Arc::new(crate::ops::shared_files::SharedFiles::new()),
        }
    }
}

/// Where harvested thumbnail links came from (THC-S10): only a DRV-05
/// response may record an empty link as a negative.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum HarvestSource {
    /// A folder, facet, crawl or change-feed page.
    List,
    /// `files:batchGet` (DRV-05).
    BatchGet,
}

impl<T: ApiTransport, S: Sleeper> PikPakDrive<T, S> {
    pub fn with_sleeper(transport: T, sleeper: S) -> Self {
        Self::with_sleeper_and_clock(transport, sleeper, Arc::new(SystemClock))
    }

    pub fn with_sleeper_and_clock(transport: T, sleeper: S, clock: Arc<dyn ClockSec>) -> Self {
        Self {
            client: Client::with_sleeper(transport, sleeper),
            clock,
            local_offset: Arc::new(UtcOffset),
            content: None,
            thumbnail_links: Arc::new(Mutex::new(LinkCache::new())),
            row_skips: RowSkips::default(),
            link_store: None,
            last_purge: Mutex::new(HashMap::new()),
            dead_link_probes: Mutex::new(HashMap::new()),
            dead_link_probes_in_flight: Arc::new(AtomicUsize::new(0)),
            shared_files: Arc::new(crate::ops::shared_files::SharedFiles::new()),
        }
    }

    /// THC-B12: attach the persisted-link store (wiring only).
    pub fn with_link_store(mut self, store: Option<Arc<dyn ThumbnailLinkStore>>) -> Self {
        self.link_store = store;
        self
    }

    pub fn with_shared_files(mut self, shares: Arc<crate::ops::shared_files::SharedFiles>) -> Self {
        self.shared_files = shares;
        self
    }

    pub fn with_local_offset(mut self, local_offset: Arc<dyn LocalOffset>) -> Self {
        self.local_offset = local_offset;
        self
    }

    pub fn with_content(mut self, content: Arc<dyn ContentTransport>) -> Self {
        self.content = Some(content);
        self
    }

    pub(crate) fn remember_link(
        &self,
        cache: &mut LinkCache,
        account: &AccountScope,
        entry_id: &str,
        url: &str,
        expires_at: Option<String>,
        size: ThumbnailSize,
    ) {
        // THC-S14 (PR-2): every non-empty memory link carries a computable
        // expiry — a URL without a parseable `expire=` is stamped
        // now + DEFAULT_LINK_TTL_SECS, the same TTL the store writes. Only a
        // negative (empty) record keeps an absent expiry.
        let expires_at = match expires_at
            .as_deref()
            .and_then(|raw| raw.parse::<u64>().ok())
        {
            Some(_) => expires_at,
            None if url.is_empty() => expires_at,
            None => Some((self.clock.now_secs() + DEFAULT_LINK_TTL_SECS).to_string()),
        };
        cache.insert(
            (account.clone(), entry_id.to_owned(), size),
            CachedThumbnailLink {
                url: SecretText::new(url),
                expires_at,
            },
        );
    }

    /// THC-B12 (amended 2026-12-10): when `persist` (user-facing list sites,
    /// the DRV-05 refresh and index crawls), write the Image/Video rows —
    /// negatives included — to the store behind: one fire-and-forget
    /// `spawn_blocking`, never awaited on the list path (STU-B05).
    /// THC-S8 (D8b, bool `memory`): only user-facing sites (folder/facet
    /// pages, the open-folder reconcile per PR-1, the DRV-05 refresh) also
    /// write the memory cache; background list sites (index crawl, S7 warm)
    /// persist only, so their link volume can no longer evict browsed links.
    pub(crate) fn harvest_thumbnail_links(
        &self,
        account: &AccountScope,
        files: &[FileWire],
        persist: bool,
        memory: bool,
        size: ThumbnailSize,
        source: HarvestSource,
    ) {
        // COL-3g: persisted rows have no size column (grid links only).
        let persist = persist && size == ThumbnailSize::Grid;
        let now = self.clock.now_secs();
        // DIAG-2 (TL-R4): per harvest site, how many rows are media and how many
        // of those carry no usable link. Counted off the link-cache lock.
        // S1: has_expire counts URLs carrying a parseable `expire=` on EVERY
        // harvest (persist=false included), so it is emitted above the gate.
        let mut media = 0usize;
        let mut empty_media = 0usize;
        let mut has_expire = 0usize;
        for file in files {
            if matches!(category(file), EntryCategory::Image | EntryCategory::Video) {
                media += 1;
                if file.thumbnail_link.as_deref().unwrap_or("").is_empty() {
                    empty_media += 1;
                }
            }
            if file.thumbnail_link.as_deref().is_some_and(|url| {
                url.split(['?', '&']).any(|part| {
                    part.strip_prefix("expire=")
                        .is_some_and(|value| value.parse::<u64>().is_ok())
                })
            }) {
                has_expire += 1;
            }
        }
        thumb_diag::record(format!(
            "harvest persist={persist} memory={memory} rows={} media={media} empty_media={empty_media} has_expire={has_expire}",
            files.len()
        ));
        let mut rows: Vec<StoredThumbnailLink> = Vec::new();
        let mut ttls: Vec<u64> = Vec::new();
        {
            // D8b: the lock is taken only by the memory-writing sites.
            let mut cache = memory.then(|| lock(&self.thumbnail_links));
            for file in files {
                let (Some(id), Some(url)) = (
                    file.id.as_ref().filter(|id| !id.trim().is_empty()),
                    file.thumbnail_link.as_ref(),
                ) else {
                    continue;
                };
                // THC-S10 (2026-12-10): a list response often carries an empty
                // thumbnail_link for an image DRV-05 resolves seconds later
                // (live: 324 of 400 empty on the open folder's page). From a
                // list an empty link is "unknown": it writes neither memory
                // nor store, so it never clobbers a good link. Only DRV-05
                // records a negative.
                if url.is_empty() && source == HarvestSource::List {
                    continue;
                }
                let expires_raw = url
                    .split(['?', '&'])
                    .find_map(|part| part.strip_prefix("expire="))
                    .map(str::to_owned);
                if let Some(cache) = cache.as_mut() {
                    // THC-S14 (PR-2, supersedes TL-PR-8): a link without a
                    // parseable expiry is stamped now + DEFAULT_LINK_TTL_SECS
                    // in `remember_link`, so memory expiry is always
                    // computable.
                    self.remember_link(cache, account, id, url, expires_raw.clone(), size);
                }
                if !persist || self.link_store.is_none() {
                    continue;
                }
                // TL-PR-4: only Image/Video rows are persisted.
                if !matches!(category(file), EntryCategory::Image | EntryCategory::Video) {
                    continue;
                }
                let expires_at = if url.is_empty() {
                    // Negative record (TL-R3, amended 2026-12-10): TTL 5 min.
                    now.saturating_add(NEGATIVE_LINK_TTL_SECS)
                } else {
                    match expires_raw
                        .as_deref()
                        .and_then(|raw| raw.parse::<u64>().ok())
                    {
                        Some(expiry) => {
                            if expiry > now {
                                ttls.push(expiry - now);
                            }
                            expiry
                        }
                        None => now.saturating_add(DEFAULT_LINK_TTL_SECS),
                    }
                };
                rows.push(StoredThumbnailLink {
                    entry_id: id.clone(),
                    url: url.clone(),
                    expires_at,
                });
            }
        }
        if !persist {
            return;
        }
        if !ttls.is_empty() {
            // R1: measure the real link lifetime — seconds until expiry only,
            // never a URL, host or query (THC-B08).
            ttls.sort_unstable();
            thumb_diag::record(format!(
                "link_ttl_s min={} p50={} n={}",
                ttls[0],
                ttls[ttls.len() / 2],
                ttls.len()
            ));
        }
        let Some(store) = self.link_store.as_ref().map(Arc::clone) else {
            return;
        };
        if !rows.is_empty() {
            // TL-PR-1: capture the epoch before spawn_blocking; the writer
            // job drops the batch if a clear happened meanwhile.
            let epoch = store.write_epoch(account);
            let account = account.clone();
            let put_store = Arc::clone(&store);
            drop(mypikpak_core::tasks::spawn_blocking(move || {
                let _ = put_store.put_many(&account, &rows, epoch);
            }));
        }
        let purge_now = {
            let mut last = lock(&self.last_purge);
            if now.saturating_sub(last.get(account).copied().unwrap_or(0))
                >= LINK_PURGE_INTERVAL_SECS
            {
                last.insert(account.clone(), now);
                true
            } else {
                false
            }
        };
        if purge_now {
            let account = account.clone();
            drop(mypikpak_core::tasks::spawn_blocking(move || {
                let _ = store.purge(&account, now);
            }));
        }
    }

    #[doc(hidden)]
    pub fn harvested_thumbnail_for_test(&self, entry_id: &str) -> Option<Option<String>> {
        lock(&self.thumbnail_links)
            .iter()
            .find(|((_, id, size), _)| id == entry_id && *size == ThumbnailSize::Grid)
            .map(|(_, link)| link.expires_at.clone())
    }

    /// Redacted row-skip diagnostics for `operation`: total skipped rows and
    /// the union of their field-level reasons.
    #[doc(hidden)]
    pub fn rows_skipped_for_test(&self, operation: &str) -> Option<(u64, String)> {
        self.row_skips.peek(operation)
    }

    async fn one_directory_page(
        &self,
        account: &AccountScope,
        query: &DriveListQuery,
        strict: bool,
    ) -> Result<DrivePage, DomainError> {
        let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
        let rows = self
            .client
            .list_files_rows(
                parent,
                if !strict && query.cursor.is_none() {
                    DIRECTORY_FIRST_PAGE_SIZE
                } else {
                    DIRECTORY_CONTINUATION_PAGE_SIZE
                },
                filters(Some(false), None, None)?,
                query.cursor.as_deref(),
            )
            .await?;
        // THC-B12: user-facing folder page → persist links (write-behind)
        // and keep memory (THC-S8 D8b).
        self.harvest_thumbnail_links(
            account,
            &rows.files,
            true,
            true,
            ThumbnailSize::Grid,
            HarvestSource::List,
        );
        let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
        self.row_skips.record(OP_LIST, &rejected);
        if strict && !rejected.is_empty() {
            return Err(DomainError::DriveInvalidResponse);
        }
        let items = files
            .into_iter()
            .filter(|entry| matches_category(entry.category, query.filter_category))
            .collect();
        Ok(DrivePage {
            items,
            next_cursor: rows.next,
        })
    }

    async fn facet_page(
        &self,
        account: &AccountScope,
        query: &DriveFacetQuery,
    ) -> Result<DrivePage, DomainError> {
        // DRV-R3: the Recent cutoff is picked once when the cursor chain opens and
        // travels inside the outgoing cursor, so a continuation re-sends the exact
        // created_time filter the server page_token was issued against.
        let (cutoff_ms, server_token) = match (query.facet == DriveFacet::Recent, &query.cursor) {
            (false, cursor) => (None, cursor.as_deref()),
            (true, None) => (Some(self.recent_cutoff_ms()), None),
            (true, Some(cursor)) => {
                let (cutoff_ms, token) = decode_recent_cursor(cursor)?;
                (Some(cutoff_ms), Some(token))
            }
        };
        let filter_json = filters_with_created(
            Some(false),
            Some(query.facet),
            None,
            cutoff_ms.map(recent_cutoff_filter).as_deref(),
        )?;
        let rows = self
            .client
            .list_files_rows(
                "*",
                if query.cursor.is_none() {
                    DIRECTORY_FIRST_PAGE_SIZE
                } else {
                    DIRECTORY_CONTINUATION_PAGE_SIZE
                },
                filter_json,
                server_token,
            )
            .await?;
        // THC-B12: user-facing facet page → persist links (write-behind)
        // and keep memory (THC-S8 D8b).
        self.harvest_thumbnail_links(
            account,
            &rows.files,
            true,
            true,
            ThumbnailSize::Grid,
            HarvestSource::List,
        );
        let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
        self.row_skips.record(OP_FACET, &rejected);
        let mut items = files;
        items.retain(|entry| matches_category(entry.category, query.filter_category));
        sort_entries(&mut items, query.sort_field, query.sort_direction, true);
        Ok(DrivePage {
            items,
            next_cursor: match (cutoff_ms, rows.next) {
                (Some(cutoff_ms), Some(token)) => Some(encode_recent_cursor(cutoff_ms, &token)),
                (_, token) => token,
            },
        })
    }

    fn recent_cutoff_ms(&self) -> i64 {
        let cutoff_secs = self.clock.now_secs().saturating_sub(RECENT_WINDOW_SECS);
        (cutoff_secs as i64).saturating_mul(1_000)
    }

    async fn detail_with_ancestors(&self, id: &EntryId) -> Result<DriveEntryDetail, DomainError> {
        let file = self.client.fetch_file(&id.0).await?;
        let mut current = file.parent_id.clone().filter(|parent| !parent.is_empty());
        let mut detail = decode_detail_wire(file).map_err(|_| DomainError::DriveInvalidResponse)?;
        let mut visited = std::collections::BTreeSet::from([id.0.clone()]);
        let mut ancestors = Vec::new();
        for _ in 0..ANCESTOR_DEPTH_CAP {
            let Some(parent_id) = current.take() else {
                break;
            };
            if !visited.insert(parent_id.clone()) {
                break;
            }
            let parent = match self.client.fetch_file(&parent_id).await {
                Ok(parent) => parent,
                Err(DomainError::DriveNotFound | DomainError::PermissionDenied) => break,
                Err(error) => return Err(error),
            };
            ancestors.push(mypikpak_domain::drive::DriveAncestor {
                id: Some(EntryId(parent_id)),
                name: parent.name.unwrap_or_default(),
            });
            current = parent.parent_id.clone().filter(|value| !value.is_empty());
        }
        ancestors.reverse();
        ancestors.insert(
            0,
            mypikpak_domain::drive::DriveAncestor {
                id: None,
                name: ROOT_LABEL.into(),
            },
        );
        detail.location_path = ancestors;
        Ok(detail)
    }
}

fn recent_cutoff_filter(cutoff_ms: i64) -> String {
    format_rfc3339_ms_with_offset(cutoff_ms, PIKPAK_SERVER_OFFSET_SECS)
}

/// DRV-R3: `r1:<cutoff_ms>:<server page_token>`. The token may itself contain
/// separators, so it is decoded as the remainder after the two fixed fields.
fn encode_recent_cursor(cutoff_ms: i64, token: &str) -> String {
    format!("{RECENT_CURSOR_TAG}:{cutoff_ms}:{token}")
}

fn decode_recent_cursor(cursor: &str) -> Result<(i64, &str), DomainError> {
    let mut fields = cursor.splitn(3, ':');
    let (Some(tag), Some(cutoff), Some(token)) = (fields.next(), fields.next(), fields.next())
    else {
        return Err(DomainError::InvalidInput);
    };
    if tag != RECENT_CURSOR_TAG || token.is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let cutoff_ms = cutoff
        .parse::<i64>()
        .map_err(|_| DomainError::InvalidInput)?;
    if cutoff_ms <= 0 {
        return Err(DomainError::InvalidInput);
    }
    Ok((cutoff_ms, token))
}

fn listed_entry(file: &FileWire) -> Result<ListedEntry, &'static str> {
    Ok(ListedEntry {
        entry: decode_entry(file).map_err(|error| error.reason())?,
        parent_id: file
            .parent_id
            .clone()
            .filter(|id| !id.is_empty())
            .map(EntryId),
        created_at: file.created_time.clone(),
        shared: false,
        uploaded: false,
        trashed: file.trashed.unwrap_or(false),
    })
}

impl<T: ApiTransport, S: Sleeper> DriveRemote for PikPakDrive<T, S> {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.one_directory_page(account, query, false).await })
    }
    fn list_directory_live<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.one_directory_page(account, query, true).await })
    }
    fn list_directory_reconcile<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move {
            let parent = query.parent_id.as_ref().map_or("", |id| id.0.as_str());
            let rows = self
                .client
                .list_files_rows(
                    parent,
                    DIRECTORY_CONTINUATION_PAGE_SIZE,
                    filters(Some(false), None, None)?,
                    query.cursor.as_deref(),
                )
                .await?;
            // THC-B12 (amended 2026-12-10): the index folder-reconcile crawl
            // persists links like the user-facing list sites. THC-S8 PR-1:
            // the reconcile IS the open folder — it also keeps memory.
            self.harvest_thumbnail_links(
                account,
                &rows.files,
                true,
                true,
                ThumbnailSize::Grid,
                HarvestSource::List,
            );
            let (files, rejected) = entries_and_reasons(&rows.files, rows.rejected);
            self.row_skips.record(OP_LIST, &rejected);
            let mut items = files;
            items.retain(|entry| matches_category(entry.category, query.filter_category));
            sort_entries(
                &mut items,
                query.sort_field,
                query.sort_direction,
                query.folders_first,
            );
            Ok(DrivePage {
                items,
                next_cursor: rows.next,
            })
        })
    }
    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> mypikpak_core::drive::DriveFuture<'a, DrivePage> {
        Box::pin(async move { self.facet_page(account, query).await })
    }
    fn get_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> mypikpak_core::drive::DriveFuture<'a, DriveEntryDetail> {
        Box::pin(async move { self.detail_with_ancestors(id).await })
    }
    fn entry_head<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
    ) -> mypikpak_core::drive::DriveFuture<'a, DriveEntryHead> {
        Box::pin(async move {
            let file = self.client.fetch_file(&id.0).await?;
            if file.trashed == Some(true) {
                return Err(DomainError::DriveNotFound);
            }
            let entry = decode_entry(&file).map_err(|_| DomainError::DriveInvalidResponse)?;
            Ok(DriveEntryHead {
                id: entry.id,
                parent_id: file
                    .parent_id
                    .clone()
                    .filter(|parent| !parent.is_empty())
                    .map(EntryId),
                name: entry.name,
                kind: entry.kind,
            })
        })
    }
    fn create_folder<'a>(
        &'a self,
        _account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> mypikpak_core::drive::DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async move { self.write_create_folder(parent, name).await })
    }
    fn rename_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> mypikpak_core::drive::DriveFuture<'a, RenameOutcome> {
        Box::pin(async move { self.write_rename_entry(id, new_name).await })
    }
    fn set_starred<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_set_starred(ids, starred).await })
    }
    fn move_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_move_entries(ids, target).await })
    }
    fn copy_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<mypikpak_domain::drive::BatchItemResult>> {
        Box::pin(async move { self.write_copy_entries(ids, target).await })
    }
}

impl<T: ApiTransport, S: Sleeper> SearchIndexSource for PikPakDrive<T, S> {
    fn list_children<'a>(
        &'a self,
        scope: &'a AccountScope,
        parent: Option<&'a EntryId>,
        cursor: Option<&'a str>,
    ) -> SearchFuture<'a, ChildPage> {
        Box::pin(async move {
            let parent = parent.map_or("", |id| id.0.as_str());
            let rows = self
                .client
                .list_files_rows(
                    parent,
                    DIRECTORY_CONTINUATION_PAGE_SIZE,
                    filters(Some(false), None, None)?,
                    cursor,
                )
                .await?;
            // THC-B12 (amended 2026-12-10, TL-R1 deleted): index crawls
            // persist links. THC-S8 (D8b): they never write the memory cache —
            // the store is the backstop for background volume.
            self.harvest_thumbnail_links(
                scope,
                &rows.files,
                true,
                false,
                ThumbnailSize::Grid,
                HarvestSource::List,
            );
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            for file in &rows.files {
                match decode_entry(file) {
                    Ok(entry) => items.push(IndexedChild {
                        entry,
                        created_at: file.created_time.clone(),
                        shared: false,
                        uploaded: false,
                    }),
                    Err(error) => rejected.push(error.reason()),
                }
            }
            self.row_skips.record(OP_INDEX_CHILDREN, &rejected);
            Ok(ChildPage {
                items,
                next_cursor: rows.next,
            })
        })
    }
    fn list_all<'a>(
        &'a self,
        scope: &'a AccountScope,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let rows = self
                .client
                .list_files_rows(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(Some(false), None, None)?,
                    token,
                )
                .await?;
            // THC-B12 (amended 2026-12-10, TL-R1 deleted): index crawls
            // persist links. THC-S8 (D8b): they never write the memory cache —
            // the store is the backstop for background volume.
            self.harvest_thumbnail_links(
                scope,
                &rows.files,
                true,
                false,
                ThumbnailSize::Grid,
                HarvestSource::List,
            );
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            let mut skipped_entries = 0u64;
            for file in &rows.files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(reason) => {
                        skipped_entries += 1;
                        rejected.push(reason);
                    }
                }
            }
            self.row_skips.record(OP_INDEX_ALL, &rejected);
            Ok(AllPage {
                items,
                next_token: rows.next,
                sync_time: rows.sync_time,
                skipped_entries,
            })
        })
    }
    fn list_changes_since<'a>(
        &'a self,
        scope: &'a AccountScope,
        sync_time: &'a str,
        token: Option<&'a str>,
    ) -> SearchFuture<'a, AllPage> {
        Box::pin(async move {
            let rows = self
                .client
                .list_files_rows(
                    "*",
                    FULL_SCAN_PAGE_SIZE,
                    filters(None, None, Some(sync_time))?,
                    token,
                )
                .await?;
            // THC-B12 (amended 2026-12-10, TL-R1 deleted): index crawls
            // persist links. THC-S8 (D8b): they never write the memory cache —
            // the store is the backstop for background volume.
            self.harvest_thumbnail_links(
                scope,
                &rows.files,
                true,
                false,
                ThumbnailSize::Grid,
                HarvestSource::List,
            );
            let mut items = Vec::with_capacity(rows.files.len());
            let mut rejected = rows.rejected;
            let mut skipped_entries = 0u64;
            for file in &rows.files {
                match listed_entry(file) {
                    Ok(item) => items.push(item),
                    Err(reason) => {
                        skipped_entries += 1;
                        rejected.push(reason);
                    }
                }
            }
            self.row_skips.record(OP_INDEX_CHANGES, &rejected);
            Ok(AllPage {
                items,
                next_token: rows.next,
                sync_time: rows.sync_time,
                skipped_entries,
            })
        })
    }
}
