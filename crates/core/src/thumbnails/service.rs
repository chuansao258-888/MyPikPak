use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, time::parse_rfc3339_utc_ms,
};
use tokio::sync::{Notify, Semaphore, oneshot};

use crate::{
    capability::CapabilityService,
    drive::{LIST_OPERATION, ThumbnailContentRemote},
    session::SessionService,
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

pub const THUMBNAIL_CONCURRENCY: usize = 32;
pub const DEFAULT_THUMBNAIL_MEM_CAP_BYTES: usize = 64 * 1024 * 1024;
pub const DEFAULT_THUMBNAIL_MEM_CAP_ITEMS: usize = 2_048;
pub const DEFAULT_THUMBNAIL_DISK_CAP_BYTES: u64 = 512 * 1024 * 1024;

/// Persistent account-scoped thumbnail cache port (implemented in desktop/platform).
pub trait ThumbnailCacheStore: Send + Sync {
    fn get(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> Option<Vec<u8>>;
    fn contains(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> bool;
    fn put(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>, bytes: &[u8]);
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
        }
    }

    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
    }

    pub fn with_foreground_gate(mut self, gate: Arc<crate::drive::ForegroundActivityGate>) -> Self {
        self.foreground_gate = gate;
        self
    }

    /// Pre-refreshes missing/expired thumbnail links in batch via DRV-05 for
    /// entries that are not already cached in memory or on disk.
    pub async fn prepare_batch(
        &self,
        expected_session_id: &str,
        items: &[(EntryId, Option<String>)],
    ) -> Result<AccountScope, DomainError> {
        self.capability.require_enabled(LIST_OPERATION)?;
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        let Some(remote) = &self.remote else {
            return Ok(account);
        };
        // THC-B09a: memory is probed synchronously; the disk probe for the
        // remaining candidates runs as one batch on a blocking worker.
        let mut candidates: Vec<(EntryId, Option<String>)> = Vec::new();
        {
            // The guard must end its lexical scope before the blocking probe's
            // await (clippy `await_holding_lock` is lexical).
            let mut mem_cache = self.mem_cache.lock().unwrap();
            for (entry_id, modified_at) in items {
                if entry_id.0.trim().is_empty() {
                    continue;
                }
                let modified_key = normalize_modified_at(modified_at.as_deref());
                let key = CacheKey {
                    account_id: account.clone(),
                    entry_id: entry_id.0.clone(),
                    modified_at: modified_key.clone(),
                };
                if mem_cache.get(&key).is_some() {
                    continue;
                }
                candidates.push((entry_id.clone(), modified_key));
            }
        }
        let misses = match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                let unreadable: Vec<EntryId> = candidates
                    .iter()
                    .map(|(entry_id, _)| entry_id.clone())
                    .collect();
                // A failed blocking probe proves nothing about the cache, so
                // every candidate is treated as a miss and gets its link refreshed.
                tokio::task::spawn_blocking(move || {
                    candidates
                        .into_iter()
                        .filter(|(entry_id, modified_key)| {
                            !disk.contains(&account_id, &entry_id.0, modified_key.as_deref())
                        })
                        .map(|(entry_id, _)| entry_id)
                        .collect()
                })
                .await
                .unwrap_or(unreadable)
            }
            None => candidates
                .into_iter()
                .map(|(entry_id, _)| entry_id)
                .collect(),
        };
        if !misses.is_empty()
            && let Err(error) = remote.refresh_thumbnail_links(&account, &misses).await
            && matches!(error, DomainError::SessionChanged | DomainError::AuthDenied)
        {
            return Err(error);
        }
        Ok(account)
    }

    /// Session-fenced variant of `fetch_thumbnail` for desktop protocol handlers.
    pub async fn fetch_thumbnail_for_session(
        &self,
        expected_session_id: &str,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
    ) -> Result<Vec<u8>, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, account| {
                    Ok(AccountScope::from(account))
                })?;
        self.fetch_thumbnail(&account, entry_id, modified_at, external_cancel)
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
        let _fg = self.foreground_gate.enter();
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
        };
        if let Some(hit) = self.mem_cache.lock().unwrap().get(&key) {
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
            let stored: Option<Vec<u8>> = tokio::task::spawn_blocking(move || {
                disk.get(&account_id, &entry, modified.as_deref())
            })
            .await
            .unwrap_or_default();
            if external_cancel.is_some_and(ThumbnailCancelToken::is_cancelled) {
                return Err(DomainError::Cancelled);
            }
            if let Some(bytes) = stored {
                self.mem_cache
                    .lock()
                    .unwrap()
                    .insert(key, Arc::from(bytes.as_slice()));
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

        // Bounded queue: a request cancelled before it obtains a permit never
        // reaches the CDN (perf_l08), so tiles scrolled past off-screen do not
        // start network work.
        let sem = Arc::clone(&self.semaphore);
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::Cancelled),
            acquired = sem.acquire_owned() => {
                acquired.map_err(|_| DomainError::Cancelled)?
            }
        };

        if let Some(hit) = self.mem_cache.lock().unwrap().get(&key) {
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
        let (tx, rx) = oneshot::channel();
        tokio::spawn(async move {
            let result = match remote_owned.thumbnail_bytes(&account, &entry).await {
                Ok(bytes) => {
                    if !bytes.is_empty() {
                        let shared: Arc<[u8]> = Arc::from(bytes.as_slice());
                        mem_cache
                            .lock()
                            .unwrap()
                            .insert(worker_key, Arc::clone(&shared));
                        if let Some(disk) = disk {
                            // THC-B09: disk write is blocking I/O on a worker; the
                            // response never waits for it.
                            let account_id = account.clone();
                            let disk_entry = entry.0.clone();
                            let disk_modified = modified.clone();
                            drop(tokio::task::spawn_blocking(move || {
                                disk.put(
                                    &account_id,
                                    &disk_entry,
                                    disk_modified.as_deref(),
                                    &shared,
                                );
                            }));
                        }
                    }
                    Ok(bytes)
                }
                Err(error) => Err(error),
            };
            drop(permit);
            let _ = tx.send(result);
        });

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
        let mut active = self.active_tokens.lock().unwrap();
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
    /// account's in-flight requests.
    fn clear_account_memory(&self, account_id: &str) {
        self.mem_cache.lock().unwrap().clear_account(account_id);
        {
            let mut active = self.active_tokens.lock().unwrap();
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
    }

    pub fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
        self.clear_account_memory(account_id);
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
        match self.disk_cache.as_ref().map(Arc::clone) {
            Some(disk) => {
                let account_id = account.clone();
                tokio::task::spawn_blocking(move || disk.clear_account(&account_id))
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
                let bytes = tokio::task::spawn_blocking(move || disk.account_bytes(&account_id))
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

    /// THC-B10: registers one in-flight request and returns its unique
    /// registration id, so a finished request removes exactly itself.
    fn register_token(&self, account_id: &str, entry_id: &str, token: ThumbnailCancelToken) -> u64 {
        let registration = self.next_token_registration.fetch_add(1, Ordering::SeqCst);
        self.active_tokens
            .lock()
            .unwrap()
            .entry((account_id.to_owned(), entry_id.to_owned()))
            .or_default()
            .push((registration, token));
        registration
    }

    /// Number of still-registered (in-flight) requests for one cache key.
    #[doc(hidden)]
    pub fn active_token_registrations(&self, account_id: &str, entry_id: &str) -> usize {
        self.active_tokens
            .lock()
            .unwrap()
            .get(&(account_id.to_owned(), entry_id.to_owned()))
            .map_or(0, Vec::len)
    }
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
        let mut active = self.service.active_tokens.lock().unwrap();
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
