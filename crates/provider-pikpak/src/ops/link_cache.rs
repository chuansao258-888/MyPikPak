//! THC-S8 (D8a): the bounded in-memory thumbnail link cache.
//!
//! The previous bare `HashMap` evicted `keys().next()`, which under steady
//! insert churn is (measured, not a hashbrown guarantee) almost always the
//! entry inserted most recently, so every freshly seeded batch lost all but
//! one entry before it could be used. This type keeps insertion order with a
//! sequence-tagged deque: eviction pops the front until a live (matching-seq)
//! entry is found — the oldest dies, the newest never does. Overwrites and
//! removes leave stale deque entries that eviction skips; the deque is
//! compacted when it grows past `2 × cap`, so every op is amortized O(1) with
//! an occasional O(cap) compaction under the caller's mutex.

use std::collections::{HashMap, VecDeque};

use mypikpak_core::thumbnails::ThumbnailSize;
use mypikpak_domain::session::AccountScope;

use crate::transport::SecretText;

/// THC-S8: the memory cap stays 2 048.
pub(crate) const LINK_CACHE_CAP: usize = crate::transport::tuning::LINK_CACHE_CAP;

pub(crate) type LinkCacheKey = (AccountScope, String, ThumbnailSize);

pub(crate) struct CachedThumbnailLink {
    pub(crate) url: SecretText,
    pub(crate) expires_at: Option<String>,
}

pub(crate) struct LinkCache {
    map: HashMap<LinkCacheKey, (CachedThumbnailLink, u64)>,
    order: VecDeque<(LinkCacheKey, u64)>,
    cap: usize,
    next_seq: u64,
}

impl LinkCache {
    pub(crate) fn new() -> Self {
        Self::with_cap(LINK_CACHE_CAP)
    }

    fn with_cap(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
            cap,
            next_seq: 0,
        }
    }

    pub(crate) fn get(&self, key: &LinkCacheKey) -> Option<&CachedThumbnailLink> {
        self.map.get(key).map(|(link, _)| link)
    }

    /// Live entries for read-only scans (callers hold the lock, PR-4).
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&LinkCacheKey, &CachedThumbnailLink)> {
        self.map.iter().map(|(key, (link, _))| (key, link))
    }

    /// Insert or overwrite as the newest entry (fresh sequence, pushed back).
    pub(crate) fn insert(&mut self, key: LinkCacheKey, link: CachedThumbnailLink) {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        self.order.push_back((key.clone(), seq));
        self.map.insert(key, (link, seq));
        while self.map.len() > self.cap {
            let Some((oldest, oldest_seq)) = self.order.pop_front() else {
                break;
            };
            if self
                .map
                .get(&oldest)
                .is_some_and(|(_, live)| *live == oldest_seq)
            {
                self.map.remove(&oldest);
            }
        }
        if self.order.len() > 2 * self.cap {
            self.compact();
        }
    }

    /// Drop one entry; its deque slot goes stale and is skipped or compacted.
    pub(crate) fn remove(&mut self, key: &LinkCacheKey) -> Option<CachedThumbnailLink> {
        self.map.remove(key).map(|(link, _)| link)
    }

    /// Keep only the entries whose account satisfies `keep` (THC-B12 clear).
    /// Rebuilds the deque so no stale entry survives the compaction test.
    pub(crate) fn retain_account(&mut self, keep: impl Fn(&AccountScope) -> bool) {
        self.map.retain(|(account, _, _), _| keep(account));
        self.compact();
    }

    fn compact(&mut self) {
        let map = &self.map;
        self.order
            .retain(|(key, seq)| map.get(key).is_some_and(|(_, live)| live == seq));
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }

    #[cfg(test)]
    fn deque_len(&self) -> usize {
        self.order.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(url: &str) -> CachedThumbnailLink {
        CachedThumbnailLink {
            url: SecretText::new(url),
            expires_at: None,
        }
    }

    fn key(id: &str) -> LinkCacheKey {
        ("acct".to_owned(), id.to_owned(), ThumbnailSize::Grid)
    }

    #[test]
    fn link_cache_fifo_never_evicts_newest() {
        const CAP: usize = 8;
        let mut cache = LinkCache::with_cap(CAP);
        for i in 0..CAP {
            cache.insert(key(&format!("k{i}")), link("u"));
        }
        assert_eq!(cache.len(), CAP);
        let fresh: Vec<String> = (0..3).map(|i| format!("n{i}")).collect();
        for id in &fresh {
            cache.insert(key(id), link("v"));
        }
        assert_eq!(cache.len(), CAP, "the cap holds under churn");
        for id in &fresh {
            assert!(
                cache.get(&key(id)).is_some(),
                "the newly inserted {id} was evicted"
            );
        }
        for i in 0..3 {
            assert!(
                cache.get(&key(&format!("k{i}"))).is_none(),
                "the oldest k{i} survived instead"
            );
        }
        for i in 3..CAP {
            assert!(cache.get(&key(&format!("k{i}"))).is_some());
        }
    }

    #[test]
    fn link_cache_overwrite_and_remove_skip_stale() {
        const CAP: usize = 8;
        let mut cache = LinkCache::with_cap(CAP);
        for i in 0..CAP {
            cache.insert(key(&format!("k{i}")), link("u"));
        }
        // k3 is overwritten (fresh sequence, newest position; its old deque
        // slot goes stale) and k1 is removed (its slot goes stale too).
        cache.insert(key("k3"), link("w"));
        assert!(cache.remove(&key("k1")).is_some());
        assert_eq!(cache.len(), CAP - 1);
        cache.insert(key("n0"), link("v"));
        assert_eq!(cache.len(), CAP, "the refill evicted nothing");
        for i in 1..5 {
            cache.insert(key(&format!("n{i}")), link("v"));
        }
        assert_eq!(cache.len(), CAP);
        // Live FIFO order was k0 k2 k4 k5 k6 k7 k3 n0..; the churn kills the
        // oldest live entries and skips the stale k1/k3 slots — the live k3
        // (overwritten) must outlive k4/k5, and nothing new dies.
        for dead in ["k0", "k1", "k2", "k4", "k5"] {
            assert!(cache.get(&key(dead)).is_none(), "{dead} should not be live");
        }
        for live in ["k3", "k6", "k7", "n0", "n1", "n2", "n3", "n4"] {
            assert!(
                cache.get(&key(live)).is_some(),
                "live entry {live} was evicted out of order"
            );
        }
        // The deque stays bounded across further churn.
        assert!(
            cache.deque_len() <= 2 * CAP + 1,
            "deque {}",
            cache.deque_len()
        );
        for round in 0..40 {
            cache.insert(key(&format!("x{round}")), link("v"));
            assert!(
                cache.deque_len() <= 2 * CAP + 1,
                "deque {} after churn",
                cache.deque_len()
            );
            assert_eq!(cache.len(), CAP);
            assert!(cache.get(&key(&format!("x{round}"))).is_some());
        }
    }

    #[test]
    fn link_cache_retain_account_rebuilds_deque() {
        let mut cache = LinkCache::with_cap(8);
        for (account, id) in [("a", "x1"), ("a", "x2"), ("b", "y1"), ("b", "y2")] {
            cache.insert(
                (account.to_owned(), id.to_owned(), ThumbnailSize::Grid),
                link("u"),
            );
        }
        // Stale deque debris: an overwrite and a remove.
        cache.insert(
            ("a".to_owned(), "x1".to_owned(), ThumbnailSize::Grid),
            link("w"),
        );
        cache.remove(&("b".to_owned(), "y1".to_owned(), ThumbnailSize::Grid));
        cache.retain_account(|account| account != "a");
        assert_eq!(cache.len(), 1, "account a is gone, b's survivor stays");
        assert!(
            cache
                .get(&("b".to_owned(), "y2".to_owned(), ThumbnailSize::Grid))
                .is_some()
        );
        assert_eq!(cache.deque_len(), 1, "the deque was rebuilt");
    }
}
