//! CLD-PV (R10): per-(window, grant) single-flight and result cache for the
//! link preview command. Entries die with the grant TTL and are capped at 64,
//! oldest first.

use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use mypikpak_core::cloud::{LinkPreview, ResourceStatus};
use tokio::sync::Mutex as AsyncMutex;

use crate::platform::pickers::CLOUD_GRANT_TTL_MS;

const CACHE_CAP: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LinkPreviewResult {
    pub preview: Option<LinkPreview>,
    pub status: ResourceStatus,
    /// Diag outcome only: `ok` | `unknown` | `failed` | `disabled`.
    pub outcome: &'static str,
}

impl LinkPreviewResult {
    /// PV-CR-5: only a success is pinned — a preview, or a definite CLD-09
    /// verdict. A failed or timed-out leg leaves the next call free to retry.
    fn cacheable(&self) -> bool {
        self.preview.is_some() || self.status != ResourceStatus::Other
    }
}

type Key = (String, String);

#[derive(Default)]
pub(in crate::wiring) struct LinkPreviewCache {
    entries: Mutex<VecDeque<(Key, LinkPreviewResult, u64)>>,
    flights: Mutex<HashMap<Key, Arc<AsyncMutex<Option<LinkPreviewResult>>>>>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

impl LinkPreviewCache {
    /// One fetch per key; concurrent callers wait for the owner's result.
    pub(crate) async fn get_or_fetch<F, Fut>(&self, key: Key, fetch: F) -> LinkPreviewResult
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = LinkPreviewResult>,
    {
        if let Some(hit) = self.lookup(&key) {
            return hit;
        }
        let flight = {
            let mut flights = self.flights.lock().unwrap();
            flights
                .entry(key.clone())
                .or_insert_with(|| Arc::new(AsyncMutex::new(None)))
                .clone()
        };
        let mut slot = flight.lock().await;
        if let Some(result) = slot.clone() {
            return result;
        }
        // The owner may have finished between our lookup and the flight lock.
        if let Some(hit) = self.lookup(&key) {
            return hit;
        }
        let result = fetch().await;
        *slot = Some(result.clone());
        // PV-CR-4: cache before dropping the flight so a caller arriving in
        // this window joins the cache instead of starting a duplicate fetch.
        if result.cacheable() {
            self.insert(key.clone(), result.clone());
        }
        self.flights.lock().unwrap().remove(&key);
        result
    }

    /// PV-CR-9: a session/account change drops the previous account's previews.
    pub(crate) fn clear(&self) {
        self.entries.lock().unwrap().clear();
        self.flights.lock().unwrap().clear();
    }

    fn lookup(&self, key: &Key) -> Option<LinkPreviewResult> {
        let now = now_ms();
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|(_, _, expires_at)| *expires_at > now);
        let index = entries
            .iter()
            .position(|(existing, _, _)| existing == key)?;
        let entry = entries.remove(index)?;
        let result = entry.1.clone();
        entries.push_back(entry);
        Some(result)
    }

    fn insert(&self, key: Key, result: LinkPreviewResult) {
        let now = now_ms();
        let mut entries = self.entries.lock().unwrap();
        entries.retain(|(_, _, expires_at)| *expires_at > now);
        while entries.len() >= CACHE_CAP {
            entries.pop_front();
        }
        entries.push_back((key, result, now + CLOUD_GRANT_TTL_MS));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn key(n: usize) -> Key {
        ("workspace".to_owned(), format!("grant-{n}"))
    }

    fn ok_result(n: usize) -> LinkPreviewResult {
        LinkPreviewResult {
            preview: Some(LinkPreview {
                name: Some(format!("item-{n}")),
                size_bytes: None,
                file_count: None,
                is_folder: false,
                cover: None,
            }),
            status: ResourceStatus::Ok,
            outcome: "ok",
        }
    }

    #[tokio::test]
    async fn cld_pv_cache_concurrent_callers_single_fetch() {
        let cache = Arc::new(LinkPreviewCache::default());
        let calls = Arc::new(AtomicUsize::new(0));
        let (gate, wait) = tokio::sync::oneshot::channel::<()>();
        let owner = {
            let cache = cache.clone();
            let calls = calls.clone();
            tokio::spawn(async move {
                cache
                    .get_or_fetch(key(0), || async move {
                        calls.fetch_add(1, Ordering::Relaxed);
                        let _ = wait.await;
                        ok_result(0)
                    })
                    .await
            })
        };
        // Let the owner enter its fetch and block on the gate.
        while calls.load(Ordering::Relaxed) == 0 {
            tokio::task::yield_now().await;
        }
        let waiter = {
            let cache = cache.clone();
            let calls = calls.clone();
            tokio::spawn(async move {
                cache
                    .get_or_fetch(key(0), || async move {
                        calls.fetch_add(1, Ordering::Relaxed);
                        ok_result(1)
                    })
                    .await
            })
        };
        tokio::task::yield_now().await;
        let _ = gate.send(());
        let (owner, waiter) = tokio::join!(owner, waiter);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            1,
            "concurrent callers share one fetch"
        );
        assert_eq!(owner.unwrap(), ok_result(0));
        assert_eq!(waiter.unwrap(), ok_result(0));
    }

    #[tokio::test]
    async fn cld_pv_cache_evicts_lru_at_64() {
        let cache = LinkPreviewCache::default();
        let calls = AtomicUsize::new(0);
        for n in 0..CACHE_CAP {
            assert_eq!(
                cache
                    .get_or_fetch(key(n), || async {
                        calls.fetch_add(1, Ordering::Relaxed);
                        ok_result(n)
                    })
                    .await,
                ok_result(n)
            );
        }
        assert_eq!(calls.load(Ordering::Relaxed), CACHE_CAP);
        // Touch key 0 so key 1 becomes the least recently used.
        assert_eq!(
            cache
                .get_or_fetch(key(0), || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    ok_result(0)
                })
                .await,
            ok_result(0)
        );
        assert_eq!(calls.load(Ordering::Relaxed), CACHE_CAP);
        // The 65th distinct key evicts key 1, not the refreshed key 0.
        assert_eq!(
            cache
                .get_or_fetch(key(64), || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    ok_result(64)
                })
                .await,
            ok_result(64)
        );
        assert_eq!(
            cache
                .get_or_fetch(key(0), || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    ok_result(0)
                })
                .await,
            ok_result(0)
        );
        assert_eq!(
            calls.load(Ordering::Relaxed),
            CACHE_CAP + 1,
            "the refreshed key 0 stayed cached"
        );
        assert_eq!(
            cache
                .get_or_fetch(key(1), || async {
                    calls.fetch_add(1, Ordering::Relaxed);
                    ok_result(1)
                })
                .await,
            ok_result(1)
        );
        assert_eq!(
            calls.load(Ordering::Relaxed),
            CACHE_CAP + 2,
            "key 1 was the evicted entry"
        );
    }

    #[tokio::test]
    async fn cld_pv_cache_does_not_pin_failures() {
        let cache = LinkPreviewCache::default();
        let calls = AtomicUsize::new(0);
        let failed = || async {
            calls.fetch_add(1, Ordering::Relaxed);
            LinkPreviewResult {
                preview: None,
                status: ResourceStatus::Other,
                outcome: "failed",
            }
        };
        let first = cache.get_or_fetch(key(0), failed).await;
        let second = cache.get_or_fetch(key(0), failed).await;
        assert_eq!(first, second);
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a failed/unknown result is retried, never pinned"
        );
    }

    #[tokio::test]
    async fn cld_pv_cache_cleared_on_session_change() {
        let cache = LinkPreviewCache::default();
        let calls = AtomicUsize::new(0);
        let fetch = || async {
            calls.fetch_add(1, Ordering::Relaxed);
            ok_result(0)
        };
        assert_eq!(cache.get_or_fetch(key(0), fetch).await, ok_result(0));
        assert_eq!(cache.get_or_fetch(key(0), fetch).await, ok_result(0));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        // The session commit loop (wiring/setup) calls `clear` on logout/switch.
        cache.clear();
        assert_eq!(cache.get_or_fetch(key(0), fetch).await, ok_result(0));
        assert_eq!(
            calls.load(Ordering::Relaxed),
            2,
            "a cleared cache refetches"
        );
    }
}
