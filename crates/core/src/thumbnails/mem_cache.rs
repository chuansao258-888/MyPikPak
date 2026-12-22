use std::{collections::HashMap, sync::Arc};

use crate::thumbnails::ThumbnailSize;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct CacheKey {
    pub(super) account_id: String,
    pub(super) entry_id: String,
    pub(super) modified_at: Option<String>,
    pub(super) size: ThumbnailSize,
}

struct MemEntry {
    bytes: Arc<[u8]>,
    previous: Option<CacheKey>,
    next: Option<CacheKey>,
}

pub(super) struct MemLruCache {
    entries: HashMap<CacheKey, MemEntry>,
    oldest: Option<CacheKey>,
    newest: Option<CacheKey>,
    total_bytes: usize,
    cap_bytes: usize,
    cap_items: usize,
}

impl MemLruCache {
    pub(super) fn new(cap_bytes: usize, cap_items: usize) -> Self {
        Self {
            entries: HashMap::new(),
            oldest: None,
            newest: None,
            total_bytes: 0,
            cap_bytes,
            cap_items,
        }
    }

    pub(super) fn get(&mut self, key: &CacheKey) -> Option<Arc<[u8]>> {
        let bytes = Arc::clone(&self.entries.get(key)?.bytes);
        if self.newest.as_ref() != Some(key) {
            self.detach(key);
            self.attach_newest(key);
        }
        Some(bytes)
    }

    pub(super) fn insert(&mut self, key: CacheKey, bytes: Arc<[u8]>) {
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

    pub(super) fn clear_account(&mut self, account_id: &str) {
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
