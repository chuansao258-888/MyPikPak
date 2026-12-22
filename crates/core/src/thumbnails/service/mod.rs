use std::{
    collections::{HashMap, HashSet, VecDeque},
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, settings::SecretText,
    time::parse_rfc3339_utc_ms,
};
use tokio::sync::{Notify, Semaphore, watch};

use crate::{
    capability::CapabilityService,
    drive::ThumbnailContentRemote,
    session::SessionService,
    thumbnails::{
        ThumbnailOriginalFallback, ThumbnailSize, link_store::ThumbnailLinkStore,
        mem_cache::MemLruCache,
    },
};

mod clear;
mod direct;
mod fetch;
mod prepare;
mod tokens;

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

    // reuse-ignore: moved unchanged; constructor of this service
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
}
