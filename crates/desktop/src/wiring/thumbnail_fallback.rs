//! THC-B19: the original-image fallback the core thumbnail service asks for
//! when a Grid or Large rendition comes back unreadable.

use std::sync::Arc;

use mypikpak_core::{
    playback::ports::MediaContent, search::SearchIndexStore, thumbnails::ThumbnailOriginalFallback,
};
use mypikpak_domain::{drive::EntryId, error::DomainError, session::AccountScope};

use super::indexed_image::{ensure_media_fits, indexed_image_row};

/// Reads the original only for an entry the active search index reports as an
/// image whose indexed size fits the budget. Every refusal is the plain
/// `SourceUnreadable` the worker already holds, so no new error class escapes.
pub(super) struct SearchGatedOriginalFallback {
    store: Arc<dyn SearchIndexStore>,
    content: Arc<dyn MediaContent>,
}

impl SearchGatedOriginalFallback {
    pub(super) fn new(store: Arc<dyn SearchIndexStore>, content: Arc<dyn MediaContent>) -> Self {
        Self { store, content }
    }
}

impl ThumbnailOriginalFallback for SearchGatedOriginalFallback {
    fn original_image<'a>(
        &'a self,
        account: &'a AccountScope,
        entry: &'a EntryId,
        max_bytes: usize,
    ) -> mypikpak_core::drive::DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let indexed = indexed_image_row(&self.store, account, entry).await?;
            // The declared size is refused before a single body byte is pulled;
            // the provider repeats the check against the resolved link.
            if indexed
                .size_bytes
                .is_some_and(|size| size > max_bytes as u64)
            {
                return Err(DomainError::SourceUnreadable);
            }
            let media = self
                .content
                .image_capped(account, entry, max_bytes)
                .await
                .map_err(|_| DomainError::SourceUnreadable)?;
            ensure_media_fits(&media, max_bytes)?;
            Ok(media.bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use mypikpak_core::{
        playback::ports::MediaContent,
        thumbnails::{THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES, ThumbnailOriginalFallback},
    };
    use mypikpak_domain::{
        drive::{EntryCategory, EntryId},
        error::DomainError,
        session::AccountScope,
    };

    use super::{
        super::indexed_image::test_support::{ScriptedMediaContent, indexed_entry, seed_index},
        SearchGatedOriginalFallback,
    };

    const ACCOUNT: &str = "synthetic-b19";
    const MIB: u64 = 1024 * 1024;

    /// THC-B19: every gate answer is bounded, so a stalled fake cannot hang.
    const SETTLE: Duration = Duration::from_secs(10);

    async fn gate_answer(
        fallback: &SearchGatedOriginalFallback,
        account: &AccountScope,
        entry: &str,
    ) -> Result<Vec<u8>, DomainError> {
        let id = EntryId(entry.to_owned());
        tokio::time::timeout(
            SETTLE,
            fallback.original_image(account, &id, THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES),
        )
        .await
        .unwrap_or_else(|_| panic!("the gate never answered {entry}"))
    }

    #[tokio::test]
    async fn thc_b19_adapter_only_reads_images() {
        let (_dir, store) = seed_index(
            ACCOUNT,
            "thc-b19.sqlite",
            &[
                indexed_entry("small.jpg", "small.jpg", EntryCategory::Image, 200_640),
                indexed_entry("huge.jpg", "huge.jpg", EntryCategory::Image, 5 * MIB),
                indexed_entry("clip.mp4", "clip.mp4", EntryCategory::Video, MIB),
                indexed_entry("mystery.bin", "mystery.bin", EntryCategory::Other, MIB),
            ],
            2,
        );

        let content = Arc::new(ScriptedMediaContent::default());
        *content.default_original.lock().unwrap() = Some(vec![7u8; 2048]);
        let fallback =
            SearchGatedOriginalFallback::new(store, content.clone() as Arc<dyn MediaContent>);
        let account = AccountScope::from(ACCOUNT);

        let read = gate_answer(&fallback, &account, "small.jpg").await;
        assert_eq!(read.unwrap(), vec![7u8; 2048]);
        assert_eq!(content.original_calls.lock().unwrap().len(), 1);

        // Never a video, never an unknown category, never an original whose
        // declared size is over budget: none of them reach the content plane.
        for entry in ["clip.mp4", "mystery.bin", "huge.jpg", "absent.jpg"] {
            let refused = gate_answer(&fallback, &account, entry).await;
            assert_eq!(
                refused.unwrap_err(),
                DomainError::SourceUnreadable,
                "{entry} must be refused"
            );
        }
        assert_eq!(content.original_calls.lock().unwrap().len(), 1);
    }
}
