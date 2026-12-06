use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use mypikpak_domain::playback::EntryId;

use super::ports::MediaBytes;

/// PERF-R7: Bounded in-memory LRU cache for downloaded image bytes (128 MiB / 64 entries).
pub const IMAGE_BYTE_CACHE_MAX_BYTES: usize = 128 * 1024 * 1024;
pub const IMAGE_BYTE_CACHE_MAX_ENTRIES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ImageCacheKind {
    Original,
    LargeThumbnail,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(super) struct ImageCacheKey {
    pub(super) account: String,
    pub(super) login_epoch: u64,
    pub(super) entry_id: EntryId,
    pub(super) modified_at: Option<String>,
    pub(super) kind: ImageCacheKind,
}

/// Bounded LRU byte cache mirroring `FilmstripThumbnailCache` entry-count + bytes dual bounds.
pub(super) struct ImageByteCache {
    max_entries: usize,
    max_bytes: usize,
    total_bytes: usize,
    entries: HashMap<ImageCacheKey, Arc<MediaBytes>>,
    order: VecDeque<ImageCacheKey>,
}

impl Default for ImageByteCache {
    fn default() -> Self {
        Self::new(IMAGE_BYTE_CACHE_MAX_ENTRIES, IMAGE_BYTE_CACHE_MAX_BYTES)
    }
}

impl ImageByteCache {
    pub(super) fn new(max_entries: usize, max_bytes: usize) -> Self {
        Self {
            max_entries,
            max_bytes,
            total_bytes: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub(super) fn get(&mut self, key: &ImageCacheKey) -> Option<Arc<MediaBytes>> {
        let found = self.entries.get(key)?.clone();
        self.order.retain(|existing| existing != key);
        self.order.push_back(key.clone());
        Some(found)
    }

    pub(super) fn insert(&mut self, key: ImageCacheKey, media: MediaBytes) {
        let byte_len = media.bytes.len();
        if self.max_entries == 0 || byte_len > self.max_bytes {
            return;
        }

        // Invalidate any stale login-epoch entries for this account, or older modified_at
        // versions of the same (account, login_epoch, entry_id, kind), plus exact-key overwrites.
        self.remove_where(|existing| {
            (existing.account == key.account && existing.login_epoch != key.login_epoch)
                || (existing.account == key.account
                    && existing.login_epoch == key.login_epoch
                    && existing.entry_id == key.entry_id
                    && existing.kind == key.kind)
        });

        self.total_bytes += byte_len;
        self.entries.insert(key.clone(), Arc::new(media));
        self.order.push_back(key.clone());

        while self.entries.len() > self.max_entries || self.total_bytes > self.max_bytes {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if oldest == key {
                self.order.push_back(oldest);
                break;
            }
            if let Some(evicted) = self.entries.remove(&oldest) {
                self.total_bytes -= evicted.bytes.len();
            }
        }
    }

    fn remove_where(&mut self, mut predicate: impl FnMut(&ImageCacheKey) -> bool) {
        let mut removed_any = false;
        self.entries.retain(|k, v| {
            if predicate(k) {
                self.total_bytes -= v.bytes.len();
                removed_any = true;
                false
            } else {
                true
            }
        });
        if removed_any {
            self.order.retain(|k| self.entries.contains_key(k));
        }
    }
}
