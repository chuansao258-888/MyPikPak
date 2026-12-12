use mypikpak_domain::{drive::EntryId, session::AccountScope};

use crate::drive::DriveFuture;

/// THC-B19: the largest original the thumbnail fallback will read. The cap is
/// enforced before any body byte: the adapter refuses an over-budget declared
/// size, and the provider caps the transfer.
pub const THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES: usize = 4 * 1024 * 1024;

/// THC-B19: the narrow original-image read a thumbnail worker may take when a
/// Grid or Large rendition comes back `SourceUnreadable`. Implementations answer
/// `Err` for anything that is not an indexed image within `max_bytes`, so the
/// service never pulls an original for a video, a document or an unknown entry.
pub trait ThumbnailOriginalFallback: Send + Sync {
    fn original_image<'a>(
        &'a self,
        account: &'a AccountScope,
        entry: &'a EntryId,
        max_bytes: usize,
    ) -> DriveFuture<'a, Vec<u8>>;
}
