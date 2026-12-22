mod link_store;
mod mem_cache;
mod original_fallback;
mod service;

pub use link_store::{StoredThumbnailLink, ThumbnailLinkStore};
pub use original_fallback::{THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES, ThumbnailOriginalFallback};
pub use service::{
    DEFAULT_THUMBNAIL_DISK_CAP_BYTES, DEFAULT_THUMBNAIL_MEM_CAP_BYTES, DirectChoice, DirectItem,
    DirectThumbnailUrl, THUMBNAIL_CONCURRENCY, ThumbnailCacheStore, ThumbnailCancelToken,
    ThumbnailService, normalize_modified_at,
};

/// COL-3g-4: the rendition a thumbnail request targets. It is part of every
/// thumbnail cache key (memory LRU, disk cache, URL cache, handle registry).
/// `Grid` is the established grid rendition (`SIZE_MEDIUM` on the wire).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ThumbnailSize {
    #[default]
    Grid,
    Large,
}

impl ThumbnailSize {
    /// Stable tag folded into persistent cache keys.
    pub fn key_tag(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::Large => "large",
        }
    }
}
