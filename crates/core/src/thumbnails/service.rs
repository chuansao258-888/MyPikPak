use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use mypikpak_domain::{
    drive::EntryId, error::DomainError, session::AccountScope, time::parse_rfc3339_utc_ms,
};
use tokio::sync::{Notify, Semaphore};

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

pub const THUMBNAIL_CONCURRENCY: usize = 8;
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
    key: CacheKey,
    bytes: Arc<[u8]>,
}

struct MemLruCache {
    entries: VecDeque<MemEntry>,
    total_bytes: usize,
    cap_bytes: usize,
    cap_items: usize,
}

impl MemLruCache {
    fn new(cap_bytes: usize, cap_items: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            total_bytes: 0,
            cap_bytes,
            cap_items,
        }
    }

    fn get(&mut self, key: &CacheKey) -> Option<Arc<[u8]>> {
        let pos = self.entries.iter().position(|item| &item.key == key)?;
        let item = self.entries.remove(pos)?;
        let bytes = Arc::clone(&item.bytes);
        self.entries.push_back(item);
        Some(bytes)
    }

    fn insert(&mut self, key: CacheKey, bytes: Arc<[u8]>) {
        if bytes.is_empty() || bytes.len() > self.cap_bytes || self.cap_items == 0 {
            return;
        }
        if let Some(pos) = self.entries.iter().position(|item| item.key == key)
            && let Some(old) = self.entries.remove(pos)
        {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        while self.entries.len() >= self.cap_items
            || self.total_bytes.saturating_add(bytes.len()) > self.cap_bytes
        {
            let Some(evicted) = self.entries.pop_front() else {
                break;
            };
            self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes.len());
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes.len());
        self.entries.push_back(MemEntry { key, bytes });
    }

    fn clear_account(&mut self, account_id: &str) {
        let mut kept = VecDeque::with_capacity(self.entries.len());
        let mut total = 0usize;
        while let Some(entry) = self.entries.pop_front() {
            if entry.key.account_id != account_id {
                total = total.saturating_add(entry.bytes.len());
                kept.push_back(entry);
            }
        }
        self.entries = kept;
        self.total_bytes = total;
    }
}

pub struct ThumbnailService {
    capability: Arc<CapabilityService>,
    session: Arc<SessionService>,
    remote: Option<Arc<dyn ThumbnailContentRemote>>,
    mem_cache: Mutex<MemLruCache>,
    disk_cache: Option<Arc<dyn ThumbnailCacheStore>>,
    semaphore: Arc<Semaphore>,
    active_tokens: Mutex<HashMap<(String, String), Vec<ThumbnailCancelToken>>>,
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
            capability,
            session,
            remote,
            mem_cache: Mutex::new(MemLruCache::new(
                mem_cap_bytes,
                DEFAULT_THUMBNAIL_MEM_CAP_ITEMS,
            )),
            disk_cache,
            semaphore: Arc::new(Semaphore::new(THUMBNAIL_CONCURRENCY)),
            active_tokens: Mutex::new(HashMap::new()),
        }
    }

    pub fn has_remote(&self) -> bool {
        self.remote.is_some()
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
        let mut misses = Vec::new();
        for (entry_id, modified_at) in items {
            if entry_id.0.trim().is_empty() {
                continue;
            }
            if self.is_cached(&account, &entry_id.0, modified_at.as_deref()) {
                continue;
            }
            misses.push(entry_id.clone());
        }
        if !misses.is_empty() {
            remote.refresh_thumbnail_links(&account, &misses).await?;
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
    /// (bounded to `THUMBNAIL_CONCURRENCY = 8` concurrent fetches).
    pub async fn fetch_thumbnail(
        &self,
        account: &AccountScope,
        entry_id: &EntryId,
        modified_at: Option<&str>,
        external_cancel: Option<&ThumbnailCancelToken>,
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
        };
        if let Some(hit) = self.mem_cache.lock().unwrap().get(&key) {
            return Ok(hit.as_ref().to_vec());
        }
        if let Some(disk) = &self.disk_cache
            && let Some(bytes) = disk.get(account, &entry_id.0, modified_key.as_deref())
        {
            self.mem_cache
                .lock()
                .unwrap()
                .insert(key, Arc::from(bytes.as_slice()));
            return Ok(bytes);
        }
        let remote = self
            .remote
            .as_ref()
            .ok_or(DomainError::UnsupportedCapability)?;

        let cancel = external_cancel.cloned().unwrap_or_default();
        self.register_token(account, &entry_id.0, cancel.clone());
        let _guard = TokenCleanup {
            service: self,
            account_id: account.clone(),
            entry_id: entry_id.0.clone(),
        };

        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::Cancelled),
            acquired = self.semaphore.acquire() => {
                acquired.map_err(|_| DomainError::Cancelled)?
            }
        };

        if let Some(hit) = self.mem_cache.lock().unwrap().get(&key) {
            return Ok(hit.as_ref().to_vec());
        }

        let bytes = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DomainError::Cancelled),
            fetched = remote.thumbnail_bytes(account, entry_id) => fetched?,
        };
        drop(permit);

        if !bytes.is_empty() {
            self.mem_cache
                .lock()
                .unwrap()
                .insert(key, Arc::from(bytes.as_slice()));
            if let Some(disk) = &self.disk_cache {
                disk.put(account, &entry_id.0, modified_key.as_deref(), &bytes);
            }
        }
        Ok(bytes)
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
                for token in tokens {
                    token.cancel();
                }
            }
        }
        Ok(())
    }

    pub fn clear_account(&self, account_id: &str) -> Result<u64, DomainError> {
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
                    for token in tokens {
                        token.cancel();
                    }
                }
            }
        }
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

    pub fn cache_bytes_for_session(&self, expected_session_id: &str) -> Result<u64, DomainError> {
        let account =
            self.session
                .with_committed_account(expected_session_id, None, |_, acct| Ok(acct.to_owned()))?;
        Ok(self.cache_bytes(&account))
    }

    pub fn cache_bytes(&self, account_id: &str) -> u64 {
        self.disk_cache
            .as_ref()
            .map_or(0, |disk| disk.account_bytes(account_id))
    }

    fn is_cached(&self, account_id: &str, entry_id: &str, modified_at: Option<&str>) -> bool {
        let modified_key = normalize_modified_at(modified_at);
        let key = CacheKey {
            account_id: account_id.to_owned(),
            entry_id: entry_id.to_owned(),
            modified_at: modified_key.clone(),
        };
        if self.mem_cache.lock().unwrap().get(&key).is_some() {
            return true;
        }
        self.disk_cache
            .as_ref()
            .is_some_and(|disk| disk.contains(account_id, entry_id, modified_key.as_deref()))
    }

    fn register_token(&self, account_id: &str, entry_id: &str, token: ThumbnailCancelToken) {
        self.active_tokens
            .lock()
            .unwrap()
            .entry((account_id.to_owned(), entry_id.to_owned()))
            .or_default()
            .push(token);
    }
}

struct TokenCleanup<'a> {
    service: &'a ThumbnailService,
    account_id: String,
    entry_id: String,
}

impl Drop for TokenCleanup<'_> {
    fn drop(&mut self) {
        let mut active = self.service.active_tokens.lock().unwrap();
        if let Some(tokens) = active.get_mut(&(self.account_id.clone(), self.entry_id.clone())) {
            tokens.retain(|t| !t.is_cancelled());
            if tokens.is_empty() {
                active.remove(&(self.account_id.clone(), self.entry_id.clone()));
            }
        }
    }
}
