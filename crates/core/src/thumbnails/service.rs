use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, settings::SecretText,
    time::parse_rfc3339_utc_ms,
};
use tokio::sync::{Notify, Semaphore, oneshot, watch};

use crate::{
    capability::CapabilityService,
    drive::{LIST_OPERATION, ThumbnailContentRemote},
    session::SessionService,
    thumbnails::{
        THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES, ThumbnailOriginalFallback, ThumbnailSize,
        link_store::ThumbnailLinkStore,
    },
};

/// R59-F C1: cache keys store the modified time as UTC epoch milliseconds so
/// the Zulu and `+08:00` spellings of the same instant share one key;
/// unparseable values keep their raw string (idempotent for normalised input).
pub fn normalize_modified_at(value: Option<&str>) -> Option<String> {
    let raw = value?;
    Some(match parse_rfc3339_utc_ms(Some(raw)) {
        Some(epoch_ms) => epoch_ms.to_string(),
        None => raw.to_owned(),
    })
}

pub use crate::limits::DEFAULT_THUMBNAIL_DISK_CAP_BYTES;
pub use crate::limits::DEFAULT_THUMBNAIL_MEM_CAP_BYTES;
pub use crate::limits::DEFAULT_THUMBNAIL_MEM_CAP_ITEMS;
pub use crate::limits::THUMBNAIL_CONCURRENCY;

/// THC-B13 (TL-PR-7): the longest a fetch waits on a background link prepare
/// before falling back to the provider's own single-id self-refresh.
const PREPARE_WAIT_MAX: Duration = Duration::from_millis(crate::limits::PREPARE_WAIT_MAX_MS);

/// THC-S14 (PR-1): total budget for the bounded local reads of
/// `classify_direct_sized`; ids not classified within it are served by the
/// normal handle path (Remote).
use crate::limits::DIRECT_CLASSIFY_BUDGET_MS;
/// THC-S14 (PR-3b): ≥ 8 retry entries per account within 30 s pause direct
/// load for that account for 5 min.
const DIRECT_BREAKER_THRESHOLD: usize = 8;
const DIRECT_BREAKER_WINDOW: Duration =
    Duration::from_millis(crate::limits::DIRECT_BREAKER_WINDOW_MS);
const DIRECT_BREAKER_PAUSE: Duration =
    Duration::from_millis(crate::limits::DIRECT_BREAKER_PAUSE_MS);

/// THC-S14 (PR-5): a signed grid CDN link travelling core→desktop. `Debug` and
/// `Display` print `<redacted>`; only the handles-DTO edge may call
/// [`Self::expose`] (amended THC-B08: the URL never enters a log, error or
/// export).
pub struct DirectThumbnailUrl(SecretText);

impl DirectThumbnailUrl {
    pub fn new(url: SecretText) -> Self {
        Self(url)
    }

    /// The raw signed URL. Call sites: the handles DTO edge only.
    pub fn expose(&self) -> &str {
        self.0.expose()
    }
}

impl Clone for DirectThumbnailUrl {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl PartialEq for DirectThumbnailUrl {
    fn eq(&self, other: &Self) -> bool {
        self.0.expose() == other.0.expose()
    }
}

impl Eq for DirectThumbnailUrl {}

impl fmt::Debug for DirectThumbnailUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

impl fmt::Display for DirectThumbnailUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<redacted>")
    }
}

/// THC-S14: what `classify_direct_sized` decided for one grid entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DirectChoice {
    /// Bytes already in the memory/disk thumbnail cache → handle (local).
    Cached,
    /// A known CDN link valid ≥ 60 s → the `<img>` loads it directly.
    Direct(DirectThumbnailUrl),
    /// Today's path: handle + background prepare.
    Remote,
}

/// THC-S14: one entry of a grid handles request.
#[derive(Clone, Debug)]
pub struct DirectItem {
    pub entry_id: EntryId,
    pub modified_at: Option<String>,
    /// The UI's single retry after `img.onerror` (PR-3/PR-4): always Remote,
    /// and it feeds the retry breaker.
    pub retry: bool,
    /// THC-S16: a late second ask for a tile already served by a handle that
    /// has not loaded. Classified like a normal entry (never a retry), but
    /// never answered `Cached` — a locally cached upgrade answers Remote so
    /// the UI keeps its handle; it never feeds the breaker and never reports
    /// a dead link.
    pub upgrade: bool,
}

/// One live background prepare: `(ticket, misses)`. The receiver carries
/// `None` until phase 1 (mem+disk probe) published the miss set, and yields
/// `Err(_)` (sender dropped) once the whole prepare settled.
///
/// THC-B17: the published set is shared and *shrinkable* — phase 2 removes each
/// chunk's ids as its links land, so a tile is released by its own id leaving
/// the set instead of by the whole batch settling.
type PrepareMisses = Arc<Mutex<HashSet<String>>>;
type PrepareTicket = (u64, watch::Receiver<Option<PrepareMisses>>);
type PrepareRegistry = Mutex<HashMap<(AccountScope, String, ThumbnailSize), PrepareTicket>>;

/// THC-S14 (PR-3b): per-account retry breaker. `events` holds the retry
/// arrival instants inside the window; `paused_until` blocks Direct while set.
#[derive(Default)]
struct DirectBreaker {
    events: VecDeque<tokio::time::Instant>,
    paused_until: Option<tokio::time::Instant>,
}

/// Persistent account-scoped thumbnail cache port (implemented in desktop/platform).
/// COL-3g-4: the rendition size is part of every cache key.
pub trait ThumbnailCacheStore: Send + Sync {
    fn get(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> Option<Vec<u8>>;
    fn contains(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
    ) -> bool;
    fn put(
        &self,
        account_id: &str,
        entry_id: &str,
        modified_at: Option<&str>,
        size: ThumbnailSize,
        bytes: &[u8],
    );
    fn clear_account(&self, account_id: &str) -> Result<u64, DomainError>;
    fn account_bytes(&self, account_id: &str) -> u64;
}

#[derive(Clone, Debug, Default)]
pub struct ThumbnailCancelToken {
    inner: Arc<(AtomicBool, Notify)>,
}

impl ThumbnailCancelToken {
    pub fn cancel(&self) {
        if !self.inner.0.swap(true, Ordering::SeqCst) {
            self.inner.1.notify_waiters();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.0.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        loop {
            let notified = self.inner.1.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct CacheKey {
    account_id: String,
    entry_id: String,
    modified_at: Option<String>,
    size: ThumbnailSize,
}

struct MemEntry {
    bytes: Arc<[u8]>,
    previous: Option<CacheKey>,
    next: Option<CacheKey>,
}

struct MemLruCache {
    entries: HashMap<CacheKey, MemEntry>,
    oldest: Option<CacheKey>,
    newest: Option<CacheKey>,
    total_bytes: usize,
    cap_bytes: usize,
    cap_items: usize,
}

impl MemLruCache {
    fn new(cap_bytes: usize, cap_items: usize) -> Self {
        Self {
            entries: HashMap::new(),
            oldest: None,
            newest: None,
            total_bytes: 0,
            cap_bytes,
            cap_items,
        }
    }

    fn get(&mut self, key: &CacheKey) -> Option<Arc<[u8]>> {
        let bytes = Arc::clone(&self.entries.get(key)?.bytes);
        if self.newest.as_ref() != Some(key) {
            self.detach(key);
            self.attach_newest(key);
        }
        Some(bytes)
    }

    fn insert(&mut self, key: CacheKey, bytes: Arc<[u8]>) {
        if bytes.is_empty() || bytes.len() > self.cap_bytes || self.cap_items == 0 {
            return;
        }
        if let Some(old) = self.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        while self.entries.len() >= self.cap_items
            || self.total_bytes.saturating_add(bytes.len()) > self.cap_bytes
        {
            let Some(oldest) = self.oldest.clone() else {
                break;
            };
            let Some(evicted) = self.remove(&oldest) else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes.len());
        let previous = self.newest.clone();
        if let Some(previous) = previous.as_ref() {
            if let Some(prev_entry) = self.entries.get_mut(previous) {
                prev_entry.next = Some(key.clone());
            }
        } else {
            self.oldest = Some(key.clone());
        }
        self.newest = Some(key.clone());
        self.entries.insert(
            key.clone(),
            MemEntry {
                bytes,
                previous,
                next: None,
            },
        );
    }

    fn clear_account(&mut self, account_id: &str) {
        let keys: Vec<_> = self
            .entries
            .keys()
            .filter(|key| key.account_id == account_id)
            .cloned()
            .collect();
        for key in keys {
            if let Some(entry) = self.remove(&key) {
                self.total_bytes = self.total_bytes.saturating_sub(entry.bytes.len());
            }
        }
    }

    fn detach(&mut self, key: &CacheKey) {
        let Some((previous, next)) = self
            .entries
            .get_mut(key)
            .map(|entry| (entry.previous.take(), entry.next.take()))
        else {
            return;
        };
        if let Some(previous) = previous.as_ref() {
            if let Some(prev_entry) = self.entries.get_mut(previous) {
                prev_entry.next = next.clone();
            }
        } else {
            self.oldest = next.clone();
        }
        if let Some(next) = next.as_ref() {
            if let Some(next_entry) = self.entries.get_mut(next) {
                next_entry.previous = previous;
            }
        } else {
            self.newest = previous;
        }
    }

    fn attach_newest(&mut self, key: &CacheKey) {
        let previous = self.newest.clone();
        if let Some(prev) = previous.as_ref() {
            if let Some(prev_entry) = self.entries.get_mut(prev) {
                prev_entry.next = Some(key.clone());
            }
        } else {
            self.oldest = Some(key.clone());
        }
        if let Some(entry) = self.entries.get_mut(key) {
            entry.previous = previous;
            entry.next = None;
        }
        self.newest = Some(key.clone());
    }

    fn remove(&mut self, key: &CacheKey) -> Option<MemEntry> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.detach(key);
        self.entries.remove(key)
    }
}

/// One in-flight registration: `(registration id, cancel token)`.
///
/// THC-B10: the table holds only requests that are still running, so an entry
/// is keyed by the registration id that `register_token` returned instead of
/// being filtered by "not cancelled".
type TokenRegistrations = Vec<(u64, ThumbnailCancelToken)>;

pub struct ThumbnailService {
    foreground_gate: Arc<crate::drive::ForegroundActivityGate>,
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn ThumbnailContentRemote>>,
    mem_cache: Arc<Mutex<MemLruCache>>,
    disk_cache: Option<Arc<dyn ThumbnailCacheStore>>,
    semaphore: Arc<Semaphore>,
    active_tokens: Mutex<HashMap<(String, String), TokenRegistrations>>,
    next_token_registration: AtomicU64,
    /// THC-B13: ids a background prepare currently owns (TL-PR-9: shared so
    /// the spawned task's drop guard can retire its own ticket).
    link_prepares: Arc<PrepareRegistry>,
    next_prepare_ticket: AtomicU64,
    /// THC-B12: persisted signed links; used to clear an account's rows
    /// (THC-B07, logout). Harvesting and reads stay on the provider side.
    link_store: Option<Arc<dyn ThumbnailLinkStore>>,
    /// DIAG-2: optional redacted phase-timing sink (the desktop host wires it to
    /// its file logger; core has no logger of its own).
    diag: Option<Arc<dyn Fn(String) + Send + Sync>>,
    /// THC-S14 (PR-3b): per-account direct-load retry breakers (PR-9: keyed
    /// by the committed account scope, never the session id).
    direct_breakers: Mutex<HashMap<AccountScope, DirectBreaker>>,
    /// THC-B19: narrow original-image read for a rendition that came back
    /// `SourceUnreadable`; `None` (the fake/dev assembly) keeps today's error.
    original_fallback: Option<Arc<dyn ThumbnailOriginalFallback>>,
    tasks: crate::shared::tasks::TaskRegistry,
}

impl ThumbnailService {
    pub fn new(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn ThumbnailContentRemote>>,
        disk_cache: Option<Arc<dyn ThumbnailCacheStore>>,
    ) -> Self {
        Self::with_mem_cap(
            capability,
            session,
            remote,
            disk_cache,
            DEFAULT_THUMBNAIL_MEM_CAP_BYTES,
        )
    }

    pub fn with_mem_cap(
        capability: Arc<CapabilityService>,
        session: Arc<SessionService>,
        remote: Option<Arc<dyn ThumbnailContentRemote>>,
        disk_cache: Option<Arc<dyn ThumbnailCacheStore>>,
        mem_cap_bytes: usize,
    ) -> Self {
        Self {
            foreground_gate: Arc::new(crate::drive::ForegroundActivityGate::default()),
            capability,
            session,
            remote,
            mem_cache: Arc::new(Mutex::new(MemLruCache::new(
                mem_cap_bytes,
                DEFAULT_THUMBNAIL_MEM_CAP_ITEMS,
            ))),
            disk_cache,
            semaphore: Arc::new(Semaphore::new(THUMBNAIL_CONCURRENCY)),
            active_tokens: Mutex::new(HashMap::new()),
            next_token_registration: AtomicU64::new(1),
            link_prepares: Arc::new(Mutex::new(HashMap::new())),
            next_prepare_ticket: AtomicU64::new(1),
            link_store: None,
            diag: None,
            direct_breakers: Mutex::new(HashMap::new()),
            original_fallback: None,
            tasks: crate::shared::tasks::TaskRegistry::default(),
        }
    }

    /// DIAG-2: installs the redacted phase-timing sink (one line per background
    /// prepare and per fetch that reaches the remote). Without it the service
    /// measures nothing.
    pub fn with_diag(mut self, sink: Arc<dyn Fn(String) + Send + Sync>) -> Self {
        self.diag = Some(sink);
        self
    }

    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub fn with_link_store(mut self, store: Option<Arc<dyn ThumbnailLinkStore>>) -> Self {
        self.link_store = store;
        self
    }

    /// THC-B19: installs the original-image fallback port. Without it an
    /// unreadable rendition stays an error.
    pub fn with_original_fallback(
        mut self,
        fallback: Option<Arc<dyn ThumbnailOriginalFallback>>,
    ) -> Self {
        self.original_fallback = fallback;
        self
    }

    pub fn with_foreground_gate(mut self, gate: Arc<crate::drive::ForegroundActivityGate>) -> Self {
        self.foreground_gate = gate;
        self
    }

    /// Registers a background link prepare for the entries that miss the
    /// memory LRU and returns without awaiting any I/O (THC-B13): the spawned
    /// task probes the disk, publishes its miss set, then refreshes those
    /// links in batch via DRV-05. Fetches of registered ids wait on the
    /// ticket instead of the caller.
    pub async fn prepare_batch(
        &self,
        expected_session_id: &str,
        items: &[(EntryId, Option<String>)],
    ) -> Result<AccountScope, DomainError> {
        self.prepare_batch_sized(expected_session_id, items, ThumbnailSize::Grid)
            .await
    }

    /// COL-3g-4: `prepare_batch` for one explicit rendition size. Size is part
    /// of the memory/disk/prepare-ticket keys, so a large prepare never
    /// short-circuits a grid prepare or its caches.
    pub async fn prepare_batch_sized(
        &self,
        expected_session_id: &str,
        items: &[(EntryId, Option<String>)],
        size: ThumbnailSize,
    ) -> Result<AccountScope, DomainError> {
        self.capability.require_enabled(LIST_OPERATION)?;
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        let Some(remote) = self.remote.as_ref().map(Arc::clone) else {
            return Ok(account);
        };
        // THC-B09a: memory is probed synchronously; the disk probe for the
        // remaining candidates runs as one batch on a blocking worker inside
        // the prepare task.
        let pairs: Vec<(String, Option<String>)> = items
            .iter()
            .filter(|(entry_id, _)| !entry_id.0.trim().is_empty())
            .map(|(entry_id, modified_at)| (entry_id.0.clone(), modified_at.clone()))
            .collect();
        let candidates = Self::probe_memory_misses(&self.mem_cache, &account, &pairs, size);
        if candidates.is_empty() {
            return Ok(account);
        }
        let ticket = self.next_prepare_ticket.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = watch::channel::<Option<PrepareMisses>>(None);
        let mut own: Vec<(String, Option<String>)> = Vec::with_capacity(candidates.len());
        {
            let mut prepares = crate::shared::sync::lock(&self.link_prepares);
            for (entry_id, modified_at) in candidates {
                let key = (account.clone(), entry_id.clone(), size);
                // R2: an overlapping prepare already owns this id; the fetch
                // waits on the first ticket instead of stacking a second one.
                if prepares.contains_key(&key) {
                    continue;
                }
                prepares.insert(key, (ticket, rx.clone()));
                own.push((entry_id, normalize_modified_at(modified_at.as_deref())));
            }
        }
        if own.is_empty() {
            return Ok(account);
        }
        drop(rx);
        let disk = self.disk_cache.clone();
        let mem_cache = Arc::clone(&self.mem_cache);
        let account_id = account.clone();
        let ids: Vec<String> = own.iter().map(|(id, _)| id.clone()).collect();
        let registry = Arc::clone(&self.link_prepares);
        let diag = self.diag.clone();
        self.tasks.spawn(
            "thumbnails.prepare",
            crate::shared::tasks::TaskScope::Global,
            async move {
            let _guard = PrepareGuard {
                registry,
                account_id: account_id.clone(),
                ticket,
                ids,
                size,
                tx: Arc::new(tx),
            };
            // DIAG-2: phase 1 (re-probe memory, one batched blocking disk probe)
            // and phase 2 (the DRV-05 batch) are timed separately.
            let probed = crate::shared::clock::monotonic_now();
            // Phase 1: re-probe memory (a fetch may have filled entries since
            // registration), then one batched blocking disk probe.
            let live = Self::probe_memory_misses(&mem_cache, &account_id, &own, size);
            let misses: Vec<String> = match disk.as_ref().map(Arc::clone) {
                Some(disk) => Self::probe_disk_misses(disk, account_id.clone(), live, size)
                    .await
                    .into_iter()
                    .map(|(entry_id, _)| entry_id)
                    .collect(),
                None => live.into_iter().map(|(entry_id, _)| entry_id).collect(),
            };
            let probe_ms = probed.elapsed().as_millis();
            let miss_set: PrepareMisses = Arc::new(Mutex::new(misses.iter().cloned().collect()));
            _guard.tx_send(Some(Arc::clone(&miss_set)));
            // Phase 2: batch refresh; errors never propagate — an unresolved
            // id self-refreshes in the provider on fetch (THC-B13).
            let refreshed = crate::shared::clock::monotonic_now();
            let mut refresh = "ok".to_owned();
            // THC-B17: the provider reports every chunk as it lands; dropping
            // those ids from the shared set and re-sending releases exactly the
            // tiles whose own link is resolved. Ids the refresh never reports
            // stay in the set and are released by the sender drop (THC-B13).
            let progress: crate::drive::LinkProgress = {
                let set = Arc::clone(&miss_set);
                let tx = Arc::clone(&_guard.tx);
                Arc::new(move |chunk: &[EntryId]| {
                    {
                        let mut misses = crate::shared::sync::lock(&set);
                        for id in chunk {
                            misses.remove(&id.0);
                        }
                    }
                    // Re-send so every waiter re-checks its own id. The lock is
                    // already released: nothing is held across the send.
                    tx.send_replace(Some(Arc::clone(&set)));
                })
            };
            if !misses.is_empty() {
                let entry_ids: Vec<EntryId> = misses.iter().map(|id| EntryId(id.clone())).collect();
                let mut outcome = remote
                    .refresh_thumbnail_links_sized(
                        &account_id,
                        &entry_ids,
                        size,
                        Some(Arc::clone(&progress)),
                    )
                    .await;
                // THC-B15: one shared retry while the ticket is still live, so
                // a failed refresh does not send every waiting tile into its
                // own single-id batchGet (2026-12-10 request storm).
                if outcome.is_err() {
                    outcome = remote
                        .refresh_thumbnail_links_sized(
                            &account_id,
                            &entry_ids,
                            size,
                            Some(Arc::clone(&progress)),
                        )
                        .await;
                    refresh = match &outcome {
                        Ok(()) => "retry-ok".to_owned(),
                        Err(error) => format!("err:{error:?}"),
                    };
                }
            }
            if let Some(sink) = &diag {
                sink(format!(
                    "thumb prepare ids={} misses={} probe_ms={} refresh_ms={} refresh={refresh}",
                    _guard.ids.len(),
                    misses.len(),
                    probe_ms,
                    refreshed.elapsed().as_millis(),
                ));
            }
            },
        );
        Ok(account)
    }

    /// The memory half of the local-bytes probe (THC-B09a): returns the
    /// candidates whose bytes are NOT in the memory LRU. Shared by
    /// `prepare_batch_sized` and `classify_direct_sized` (THC-S14, PR-1) so
    /// the two paths can never diverge.
    fn probe_memory_misses(
        mem_cache: &Mutex<MemLruCache>,
        account: &AccountScope,
        candidates: &[(String, Option<String>)],
        size: ThumbnailSize,
    ) -> Vec<(String, Option<String>)> {
        let mut mem_cache = crate::shared::sync::lock(mem_cache);
        candidates
            .iter()
            .filter(|(entry_id, modified_at)| {
                mem_cache
                    .get(&CacheKey {
                        account_id: account.clone(),
                        entry_id: entry_id.clone(),
                        modified_at: normalize_modified_at(modified_at.as_deref()),
                        size,
                    })
                    .is_none()
            })
            .cloned()
            .collect()
    }

    /// The disk half of the local-bytes probe: ONE batched blocking `contains`
    /// (THC-B09a). A failed blocking probe proves nothing about the cache, so
    /// every candidate is then treated as a miss.
    async fn probe_disk_misses(
        disk: Arc<dyn ThumbnailCacheStore>,
        account: AccountScope,
        candidates: Vec<(String, Option<String>)>,
        size: ThumbnailSize,
    ) -> Vec<(String, Option<String>)> {
        let all = candidates.clone();
        crate::tasks::spawn_blocking(move || {
            candidates
                .into_iter()
                .filter(|(entry_id, modified_at)| {
                    // The disk cache is keyed by the normalised modified time
                    // (as the memory probe and the fetch path use); callers
                    // may pass raw or already-normalised values (idempotent).
                    let modified_key = normalize_modified_at(modified_at.as_deref());
                    !disk.contains(&account, entry_id, modified_key.as_deref(), size)
                })
                .collect()
        })
        .await
        .unwrap_or(all)
    }

    /// THC-S14 (PR-1/PR-3b/PR-9): classify a grid handles request into
    /// Cached (our bytes) / Direct (a known valid CDN link) / Remote (today's
    /// path). Runs only bounded local reads — the memory probe, one batched
    /// disk probe and ONE provider `known_links` (which itself is memory plus
    /// at most one read-pool store load) — inside a total
    /// `DIRECT_CLASSIFY_BUDGET_MS`; ids not classified in time are Remote.
    /// Never DRV-05, never the writer. `retry` entries are always Remote (the
    /// caller reports their issued link dead) and feed the per-account
    /// breaker; while the breaker is paused nothing is classified Direct.
    /// THC-S16: `upgrade` entries are classified like normal ones but are
    /// never answered `Cached` (a locally cached upgrade answers Remote);
    /// they never feed the breaker.
    pub async fn classify_direct_sized(
        &self,
        expected_session_id: &str,
        items: &[DirectItem],
        size: ThumbnailSize,
    ) -> Result<(AccountScope, Vec<DirectChoice>), DomainError> {
        self.capability.require_enabled(LIST_OPERATION)?;
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        let started = crate::shared::clock::monotonic_now();
        let deadline = started + Duration::from_millis(DIRECT_CLASSIFY_BUDGET_MS);
        // Every id starts on today's path; each stage can only improve it.
        let mut choices = vec![DirectChoice::Remote; items.len()];
        let paused =
            self.note_direct_retries(&account, items.iter().filter(|item| item.retry).count());
        // PR-9: the probe and the link lookup key by the committed account.
        // Retry entries never probe or go Direct (THC-S14: retry → handle).
        let probe: Vec<(usize, String, Option<String>)> = items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.retry && !item.entry_id.0.trim().is_empty())
            .map(|(index, item)| (index, item.entry_id.0.clone(), item.modified_at.clone()))
            .collect();
        let pairs: Vec<(String, Option<String>)> = probe
            .iter()
            .map(|(_, entry_id, modified_at)| (entry_id.clone(), modified_at.clone()))
            .collect();
        let mem_misses = Self::probe_memory_misses(&self.mem_cache, &account, &pairs, size);
        let mem_miss_ids: HashSet<&str> = mem_misses.iter().map(|(id, _)| id.as_str()).collect();
        for (index, entry_id, _) in &probe {
            // THC-S16: an upgrade entry is never answered Cached; it stays
            // Remote so the UI keeps its live handle (bytes are local, the
            // handle will paint).
            if !mem_miss_ids.contains(entry_id.as_str()) && !items[*index].upgrade {
                choices[*index] = DirectChoice::Cached;
            }
        }
        let mut disk_misses = mem_misses.clone();
        if !mem_misses.is_empty()
            && let Some(disk) = self.disk_cache.as_ref().map(Arc::clone)
        {
            let remaining = deadline
                .checked_duration_since(crate::shared::clock::monotonic_now())
                .unwrap_or(Duration::ZERO);
            if remaining.is_zero() {
                return Ok((account, choices));
            }
            disk_misses = match tokio::time::timeout(
                remaining,
                Self::probe_disk_misses(disk, account.clone(), mem_misses.clone(), size),
            )
            .await
            {
                Ok(misses) => misses,
                // Over budget: the unclassified ids stay Remote (PR-1).
                Err(_) => return Ok((account, choices)),
            };
        }
        let disk_miss_ids: HashSet<&str> = disk_misses.iter().map(|(id, _)| id.as_str()).collect();
        for (index, entry_id, _) in &probe {
            if mem_miss_ids.contains(entry_id.as_str())
                && !disk_miss_ids.contains(entry_id.as_str())
                && !items[*index].upgrade
            {
                choices[*index] = DirectChoice::Cached;
            }
        }
        // Direct is a grid-rendition path only; a paused breaker never issues
        // one (PR-3b).
        if size != ThumbnailSize::Grid || paused {
            return Ok((account, choices));
        }
        let Some(remote) = self.remote.as_ref().map(Arc::clone) else {
            return Ok((account, choices));
        };
        let rest: Vec<(usize, EntryId)> = probe
            .iter()
            .filter(|(_, entry_id, _)| disk_miss_ids.contains(entry_id.as_str()))
            .map(|(index, entry_id, _)| (*index, EntryId(entry_id.clone())))
            .collect();
        if rest.is_empty() {
            return Ok((account, choices));
        }
        let remaining = deadline
            .checked_duration_since(crate::shared::clock::monotonic_now())
            .unwrap_or(Duration::ZERO);
        if remaining.is_zero() {
            return Ok((account, choices));
        }
        let ids: Vec<EntryId> = rest.iter().map(|(_, id)| id.clone()).collect();
        let known =
            match tokio::time::timeout(remaining, remote.known_links(&account, &ids, size)).await {
                Ok(Ok(known)) => known,
                // Over budget or a failed lookup: the unclassified ids stay
                // Remote (PR-1) — the handle path self-refreshes them.
                _ => return Ok((account, choices)),
            };
        let mut by_id: HashMap<String, DirectThumbnailUrl> = known
            .into_iter()
            .map(|(id, url)| (id.0, DirectThumbnailUrl::new(url)))
            .collect();
        for (index, entry_id) in &rest {
            if let Some(url) = by_id.remove(&entry_id.0) {
                choices[*index] = DirectChoice::Direct(url);
            }
        }
        Ok((account, choices))
    }

    /// THC-S14 (PR-3b): count this send's retry entries for the account and
    /// report whether direct load is currently paused. Crossing the threshold
    /// logs one counters-only diag line (never an id or URL).
    fn note_direct_retries(&self, account: &AccountScope, retries: usize) -> bool {
        let now = crate::shared::clock::monotonic_now();
        let mut paused = false;
        let mut fired: Option<usize> = None;
        {
            let mut breakers = crate::shared::sync::lock(&self.direct_breakers);
            let breaker = breakers.entry(account.clone()).or_default();
            if let Some(until) = breaker.paused_until {
                if now < until {
                    paused = true;
                } else {
                    breaker.paused_until = None;
                    breaker.events.clear();
                }
            }
            if retries > 0 {
                breaker.events.extend(std::iter::repeat_n(now, retries));
                while breaker
                    .events
                    .front()
                    .is_some_and(|at| now.saturating_duration_since(*at) > DIRECT_BREAKER_WINDOW)
                {
                    breaker.events.pop_front();
                }
                if !paused && breaker.events.len() >= DIRECT_BREAKER_THRESHOLD {
                    breaker.paused_until = Some(now + DIRECT_BREAKER_PAUSE);
                    fired = Some(breaker.events.len());
                    paused = true;
                }
            }
        }
        if let Some(failures) = fired
            && let Some(sink) = &self.diag
        {
            sink(format!("thumb direct_paused failures={failures}"));
        }
        paused
    }

    /// THC-S14 (PR-4): hand the provider a direct link the page reported dead
    /// (the tile's one retry): memory link invalidated, persisted row
    /// conditionally retired. The URL is a match key and never logged.
    pub async fn report_dead_link(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        dead_url: SecretText,
    ) -> Result<(), DomainError> {
        match self.remote.as_ref() {
            Some(remote) => remote.report_dead_link(account, entry_id, &dead_url).await,
            None => Ok(()),
        }
    }

    /// Test hook: whether a background prepare ticket currently owns this id.
    #[doc(hidden)]
    pub fn has_prepare_ticket_for_test(
        &self,
        account: &AccountScope,
        entry_id: &str,
        size: ThumbnailSize,
    ) -> bool {
        crate::shared::sync::lock(&self.link_prepares).contains_key(&(
            account.clone(),
            entry_id.to_owned(),
            size,
        ))
    }

    /// Session-fenced variant of `fetch_thumbnail` for desktop protocol handlers.
    pub async fn fetch_thumbnail_for_session(
        &self,
        expected_session_id: &str,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        self.fetch_thumbnail_sized(&account, entry_id, modified_at, external_cancel, size)
            .await
    }

    /// Fetches thumbnail bytes from memory LRU, disk LRU, or the provider CDN
    /// (bounded to `THUMBNAIL_CONCURRENCY = 32` concurrent fetches).
    pub async fn fetch_thumbnail(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
    ) -> Result<Vec<u8>, DomainError> {
        self.fetch_thumbnail_sized(
            account,
            entry_id,
            modified_at,
            external_cancel,
            ThumbnailSize::Grid,
        )
        .await
    }

    /// COL-3g-4: fetch for one explicit rendition size.
    pub async fn fetch_thumbnail_sized(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
        size: ThumbnailSize,
    ) -> Result<Vec<u8>, DomainError> {
        if entry_id.0.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.capability.require_enabled(LIST_OPERATION)?;
        if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
            return Err(DomainError::Cancelled);
        }
        let modified_key = normalize_modified_at(modified_at);
        let key = CacheKey {
            account_id: account.clone(),
            entry_id: entry_id.0.clone(),
            modified_at: modified_key.clone(),
            size,
        };
        if let Some(hit) = crate::shared::sync::lock(&self.mem_cache).get(&key) {
            return Ok(hit.as_ref().to_vec());
        }
        // THC-B09a: reading the disk cache is blocking file I/O, so it runs on a
        // blocking worker with the caller's cancellation checked on both sides of
        // the hand-off; a failed probe is only a cache miss.
        if let Some(disk) = self.disk_cache.as_ref().map(Arc::clone) {
            if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
                return Err(DomainError::Cancelled);
            }
            let account_id = account.clone();
            let entry = entry_id.0.clone();
            let modified = modified_key.clone();
            let stored: Option<Vec<u8>> = crate::tasks::spawn_blocking(move || {
                disk.get(&account_id, &entry, modified.as_deref(), size)
            })
            .await
            .unwrap_or_default();
            if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
                return Err(DomainError::Cancelled);
            }
            if let Some(bytes) = stored {
                crate::shared::sync::lock(&self.mem_cache).insert(key, Arc::from(bytes.as_slice()));
                return Ok(bytes);
            }
        }
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;

        let cancel = external_cancel.cloned().unwrap_or_default();
        let registration = self.register_token(account, &entry_id.0, cancel.clone());
        let _guard = TokenCleanup {
            service: self,
            account_id: account.clone(),
            entry_id: entry_id.0.clone(),
            registration,
        };

        // THC-B13 (TL-PR-7): if a background prepare owns this id's link
        // resolution, wait on its ticket — outside the foreground gate and
        // without a concurrency permit. Ids outside the published misses go
        // at once (they self-refresh in the provider if evicted meanwhile);
        // a settled, dropped or 10 s-timed-out prepare also continues.
        let ticket = crate::shared::sync::lock(&self.link_prepares)
            .get(&(account.clone(), entry_id.0.clone(), size))
            .map(|(_, rx)| rx.clone());
        let prepared = crate::shared::clock::monotonic_now();
        if let Some(rx) = ticket
            && wait_for_prepare(rx, entry_id.0.clone(), &cancel).await
        {
            return Err(DomainError::Cancelled);
        }
        let wait_prepare_ms = prepared.elapsed().as_millis();

        // TL-PR-3: the foreground gate is entered only once real fetch work
        // starts, after the prepare wait.
        let _fg = self.foreground_gate.enter();

        // Bounded queue: a request cancelled before it obtains a permit never
        // reaches the CDN (perf_l08), so tiles scrolled past off-screen do not
        // start network work.
        let sem = Arc::clone(&self.semaphore);
        let permitted = crate::shared::clock::monotonic_now();
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::Cancelled),
            acquired = sem.acquire_owned() => {
                acquired.map_err(|_| DomainError::Cancelled)?
            }
        };
        let permit_wait_ms = permitted.elapsed().as_millis();

        if let Some(hit) = crate::shared::sync::lock(&self.mem_cache).get(&key) {
            return Ok(hit.as_ref().to_vec());
        }

        // THC-B09c (browser-like completion): once the fetch holds a permit it is
        // handed to a detached task that runs to completion and fills both
        // caches even if the requesting caller scrolls away and cancels, so a
        // half-viewed thumbnail is not re-downloaded on return. The caller still
        // returns `Cancelled` at once — only the network work outlives it. This
        // deliberately reverses the old abort-in-flight behaviour while keeping
        // the perf_l08 queued-before-permit skip above.
        let worker_key = key.clone();
        let mem_cache = Arc::clone(&self.mem_cache);
        let disk = self.disk_cache.clone();
        let account = account.clone();
        let entry = entry_id.clone();
        let modified = modified_key.clone();
        let remote_owned = Arc::clone(remote);
        let fallback = self.original_fallback.clone();
        let diag = self.diag.clone();
        let (tx, rx) = oneshot::channel();
        self.tasks.spawn(
            "thumbnails.fetch",
            crate::shared::tasks::TaskScope::Global,
            async move {
            // DIAG-2: the waits are the caller's, the remote leg and its
            // outcome are measured here, so the line appears even when the
            // caller scrolled away and cancelled while the fetch ran.
            let remote_started = crate::shared::clock::monotonic_now();
            let mut result = remote_owned
                .thumbnail_bytes_sized(&account, &entry, size)
                .await;
            // THC-B19: an unreadable rendition (no link, or a non-2xx after the
            // provider's one re-resolve) falls back to the original for the
            // small indexed images the port accepts. Both current renditions
            // (Grid, Large) qualify; the read runs once per key inside this
            // permit, and a refused or failed fallback keeps the original
            // `SourceUnreadable` so no retry loop can form.
            if matches!(result, Err(DomainError::SourceUnreadable))
                && let Some(fallback) = fallback.as_ref()
                && let Ok(bytes) = fallback
                    .original_image(&account, &entry, THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES)
                    .await
                && !bytes.is_empty()
            {
                result = Ok(bytes);
            }
            if let Ok(bytes) = &result
                && !bytes.is_empty()
            {
                let shared: Arc<[u8]> = Arc::from(bytes.as_slice());
                crate::shared::sync::lock(&mem_cache)
                    .insert(worker_key, Arc::clone(&shared));
                if let Some(disk) = disk {
                    // THC-B09: disk write is blocking I/O on a worker; the
                    // response never waits for it.
                    let account_id = account.clone();
                    let disk_entry = entry.0.clone();
                    let disk_modified = modified.clone();
                    drop(crate::tasks::spawn_blocking(move || {
                        disk.put(
                            &account_id,
                            &disk_entry,
                            disk_modified.as_deref(),
                            size,
                            &shared,
                        );
                    }));
                }
            }
            if let Some(sink) = &diag {
                sink(format!(
                    "thumb fetch wait_prepare_ms={wait_prepare_ms} permit_wait_ms={permit_wait_ms} remote_ms={} outcome={}",
                    remote_started.elapsed().as_millis(),
                    match &result {
                        Ok(_) => "ok".to_owned(),
                        Err(error) => format!("err:{error:?}"),
                    },
                ));
            }
            drop(permit);
            let _ = tx.send(result);
            },
        );

        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DomainError::Cancelled),
            settled = rx => settled.map_err(|_| DomainError::Cancelled)?,
        }
    }

    pub fn cancel_entries(
        &self,
        expected_session_id: &str,
        entry_ids: &[EntryId],
    ) -> Result<(), DomainError> {
        let account_id =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(account.to_owned())
                })?;
        let mut active = crate::shared::sync::lock(&self.active_tokens);
        for entry_id in entry_ids {
            if let Some(tokens) = active.remove(&(account_id.clone(), entry_id.0.clone())) {
                for (_registration, token) in tokens {
                    token.cancel();
                }
            }
        }
        Ok(())
    }

    /// In-memory half of a cache clear: drop the LRU rows and retire the
    /// account's in-flight requests and background prepares.
    fn clear_account_memory(&self, account_id: &str) {
        crate::shared::sync::lock(&self.mem_cache).clear_account(account_id);
        {
            let mut active = crate::shared::sync::lock(&self.active_tokens);
            let keys: Vec<(String, String)> = active
                .keys()
                .filter(|(acct, _)| acct == account_id)
                .cloned()
                .collect();
            for key in keys {
                if let Some(tokens) = active.remove(&key) {
                    for (_registration, token) in tokens {
                        token.cancel();
                    }
                }
            }
        }
        // THC-B13: forget the account's tickets; their tasks finish on their
        // own, bounded by the fetch-side wait.
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
    }

    /// THC-B12 (TL-PR-10): logout half of the clear — drop the account's
    /// prepare tickets, the provider's harvested links and the persisted
    /// rows. The store delete runs on the foreground writer (user action).
    pub fn clear_links(&self, account_id: &str) {
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
        if let Some(remote) = &self.remote {
            remote.clear_links(&account_id.to_owned());
        }
        if let Some(store) = &self.link_store {
            let _ = store.clear_account(account_id);
        }
    }

    /// THC-B09a: async variant of [`Self::clear_links`] for async callers
    /// (logout, cache clear): the provider and store deletes are SQLite
    /// writes, so they run on a blocking worker.
    pub async fn clear_links_async(&self, account_id: &str) {
        crate::shared::sync::lock(&self.link_prepares).retain(|(acct, _, _), _| acct != account_id);
        let remote = self.remote.clone();
        let store = self.link_store.clone();
        let account = account_id.to_owned();
        let _ = crate::tasks::spawn_blocking(move || {
            if let Some(remote) = remote {
                remote.clear_links(&account);
            }
            if let Some(store) = store {
                let _ = store.clear_account(&account);
            }
        })
        .await;
    }

    pub fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        self.clear_account_memory(account_id);
        self.clear_links(account_id);
        match &self.disk_cache {
            Some(disk) => disk.clear_account(account_id),
            None => Ok(0),
        }
    }

    pub fn clear_account_for_session(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        self.clear_account(&account)
    }

    /// THC-B09a: same clear, but the disk traversal runs on a blocking worker so
    /// async callers never hold a tokio worker thread.
    pub async fn clear_account_for_session_async(
        &self,
        expected_session_id: &str,
    ) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        self.clear_account_memory(&account);
        self.clear_links_async(&account).await;
        match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                crate::tasks::spawn_blocking(move || disk.clear_account(&account_id))
                    .await
                    .map_err(|_| DomainError::StorageFailed)?
            }
            None => Ok(0),
        }
    }

    pub fn cache_bytes_for_session(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        Ok(self.cache_bytes(&account))
    }

    /// THC-B09a: same size query, measured on a blocking worker.
    pub async fn cache_bytes_for_session_async(
        &self,
        expected_session_id: &str,
    ) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                let bytes = crate::tasks::spawn_blocking(move || disk.account_bytes(&account_id))
                    .await
                    .map_err(|_| DomainError::StorageFailed)?;
                Ok(bytes)
            }
            None => Ok(0),
        }
    }

    pub fn cache_bytes(&self, account_id: &str) -> u64 {
        self.disk_cache
            .as_ref()
            .map_or(0, |disk| disk.account_bytes(account_id))
    }

    /// Test hook (TL-PR-6): wait until every live prepare ticket has settled
    /// (its task finished and dropped the sender). Returns a timeout error
    /// after 10 s so a test can never hang (PK-008).
    #[doc(hidden)]
    pub async fn wait_prepares_idle_for_test(&self) -> Result<(), DomainError> {
        let deadline = crate::shared::clock::monotonic_now() + PREPARE_WAIT_MAX;
        loop {
            let pending: Vec<watch::Receiver<Option<PrepareMisses>>> =
                crate::shared::sync::lock(&self.link_prepares)
                    .values()
                    .map(|(_, rx)| rx.clone())
                    .collect();
            if pending.is_empty() {
                return Ok(());
            }
            for mut rx in pending {
                loop {
                    match tokio::time::timeout_at(deadline, rx.changed()).await {
                        Err(_) => return Err(DomainError::DriveTimeout),
                        Ok(Err(_)) => break,
                        Ok(Ok(())) => {}
                    }
                }
            }
        }
    }

    /// THC-B10: registers one in-flight request and returns its unique
    /// registration id, so a finished request removes exactly itself.
    fn register_token(&self, account_id: &str, entry_id: &str, token: ThumbnailCancelToken) -> u64 {
        let registration = self.next_token_registration.fetch_add(1, Ordering::SeqCst);
        crate::shared::sync::lock(&self.active_tokens)
            .entry((account_id.to_owned(), entry_id.to_owned()))
            .or_default()
            .push((registration, token));
        registration
    }

    /// Number of still-registered (in-flight) requests for one cache key.
    #[doc(hidden)]
    pub fn active_token_registrations(&self, account_id: &str, entry_id: &str) -> usize {
        crate::shared::sync::lock(&self.active_tokens)
            .get(&(account_id.to_owned(), entry_id.to_owned()))
            .map_or(0, Vec::len)
    }
}

/// THC-B13 (TL-PR-7/9): the prepare task's ticket lives exactly as long as
/// the task. On drop — success, error or panic — it removes only the map
/// entries carrying its own ticket, then the sender goes with it and waiters
/// learn the prepare settled.
struct PrepareGuard {
    registry: Arc<PrepareRegistry>,
    account_id: AccountScope,
    ticket: u64,
    ids: Vec<String>,
    size: ThumbnailSize,
    tx: Arc<watch::Sender<Option<PrepareMisses>>>,
}

impl PrepareGuard {
    fn tx_send(&self, value: Option<PrepareMisses>) {
        self.tx.send_replace(value);
    }
}

impl Drop for PrepareGuard {
    fn drop(&mut self) {
        if let Ok(mut prepares) = self.registry.lock() {
            for id in &self.ids {
                let key = (self.account_id.clone(), id.clone(), self.size);
                if prepares
                    .get(&key)
                    .is_some_and(|(ticket, _)| *ticket == self.ticket)
                {
                    prepares.remove(&key);
                }
            }
        }
    }
}

/// THC-B13 (TL-PR-7): returns true only when the caller was cancelled.
/// An id outside the published misses continues at once; a prepare that
/// settled (sender dropped) or timed out (10 s) also continues — the
/// provider fetch then self-refreshes the link.
///
/// THC-B17: the set is shrinkable, so "outside the misses" is re-checked every
/// time a chunk lands; a tile leaves as soon as its OWN id is resolved.
async fn wait_for_prepare(
    rx: watch::Receiver<Option<PrepareMisses>>,
    entry: String,
    cancel: &ThumbnailCancelToken,
) -> bool {
    struct PrepareWait<'a> {
        rx: watch::Receiver<Option<PrepareMisses>>,
        entry: String,
        cancel: &'a ThumbnailCancelToken,
        deadline: tokio::time::Instant,
        outcome: bool,
    }

    let mut wait = PrepareWait {
        rx,
        entry,
        cancel,
        deadline: crate::shared::clock::monotonic_now() + PREPARE_WAIT_MAX,
        outcome: false,
    };
    crate::shared::tasks::run_poller_with_state(
        &mut wait,
        crate::shared::tasks::PollSpec::new(0),
        |state, _poll| {
            Box::pin(async move {
                let mut released = false;
                match &*state.rx.borrow_and_update() {
                    None => {}
                    Some(misses) => {
                        released = !crate::shared::sync::lock(misses).contains(&state.entry)
                    }
                }
                if released {
                    state.outcome = false;
                    return crate::shared::tasks::PollTick::Stop;
                }
                let cancel = state.cancel;
                let deadline = state.deadline;
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        state.outcome = true;
                        return crate::shared::tasks::PollTick::Stop;
                    }
                    changed = state.rx.changed() => {
                        if changed.is_err() {
                            state.outcome = false;
                            return crate::shared::tasks::PollTick::Stop;
                        }
                    }
                    _ = tokio::time::sleep_until(deadline) => {
                        state.outcome = false;
                        return crate::shared::tasks::PollTick::Stop;
                    }
                }
                crate::shared::tasks::PollTick::Idle
            })
        },
    )
    .await;
    wait.outcome
}

struct TokenCleanup<'a> {
    service: &'a ThumbnailService,
    account_id: String,
    entry_id: String,
    registration: u64,
}

impl Drop for TokenCleanup<'_> {
    fn drop(&mut self) {
        // THC-B10: success, failure or cancel, the guard retires only its own
        // registration, never another request's cancel ability.
        let mut active = crate::shared::sync::lock(&self.service.active_tokens);
        let key = (self.account_id.clone(), self.entry_id.clone());
        if let Some(tokens) = active.get_mut(&key) {
            tokens.retain(|(registration, _)| *registration != self.registration);
            if tokens.is_empty() {
                active.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod mem_lru_tests {
    use super::*;

    fn key(id: &str) -> CacheKey {
        CacheKey {
            account_id: "acct-1".to_owned(),
            entry_id: id.to_owned(),
            modified_at: None,
            size: ThumbnailSize::Grid,
        }
    }

    fn assert_list_invariants(cache: &MemLruCache) {
        if cache.entries.is_empty() {
            assert!(cache.oldest.is_none());
            assert!(cache.newest.is_none());
            assert_eq!(cache.total_bytes, 0);
            return;
        }
        let mut forward = Vec::new();
        let mut cursor = cache.oldest.clone();
        let mut prev: Option<CacheKey> = None;
        while let Some(k) = cursor {
            let entry = cache
                .entries
                .get(&k)
                .expect("oldest->next chain must point to live entry");
            assert_eq!(
                entry.previous, prev,
                "back-pointer mismatch at {}",
                k.entry_id
            );
            forward.push(k.clone());
            prev = Some(k);
            cursor = entry.next.clone();
            assert!(
                forward.len() <= cache.entries.len(),
                "cycle detected in LRU list"
            );
        }
        assert_eq!(forward.len(), cache.entries.len());
        assert_eq!(prev, cache.newest);
    }

    #[test]
    fn mem_lru_get_and_eviction_preserve_doubly_linked_list() {
        let mut cache = MemLruCache::new(40, 4);
        let payload = Arc::<[u8]>::from([1u8; 10].as_slice());

        cache.insert(key("a"), Arc::clone(&payload));
        cache.insert(key("b"), Arc::clone(&payload));
        cache.insert(key("c"), Arc::clone(&payload));
        cache.insert(key("d"), Arc::clone(&payload));
        assert_list_invariants(&cache);

        // Promote oldest ("a") and middle ("c"), then newest ("c") again.
        assert!(cache.get(&key("a")).is_some());
        assert_list_invariants(&cache);
        assert!(cache.get(&key("c")).is_some());
        assert_list_invariants(&cache);
        assert!(cache.get(&key("c")).is_some());
        assert_list_invariants(&cache);

        // Order is now oldest -> newest: b, d, a, c.
        // Inserting e, f, g, h must evict b, d, a, c without panicking or corrupting links.
        for id in ["e", "f", "g", "h", "i", "j"] {
            cache.insert(key(id), Arc::clone(&payload));
            assert_list_invariants(&cache);
        }
        assert!(cache.get(&key("b")).is_none());
        assert!(cache.get(&key("g")).is_some());
        assert_list_invariants(&cache);
    }
}
