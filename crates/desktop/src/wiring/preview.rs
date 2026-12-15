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
        self.flights.lock().unwrap().remove(&key);
        self.insert(key, result.clone());
        result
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
