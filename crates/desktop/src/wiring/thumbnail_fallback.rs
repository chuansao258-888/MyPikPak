//! THC-B19: the original-image fallback the core thumbnail service asks for
//! when a Grid or Large rendition comes back unreadable.

use std::sync::Arc;

use mypikpak_core::{
    playback::ports::MediaContent, search::SearchIndexStore, thumbnails::ThumbnailOriginalFallback,
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
    session::AccountScope,
};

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
            // The index lookup is blocking storage work, so it runs off the
            // fetch worker; a failed read or an absent row is a refusal.
            let store = Arc::clone(&self.store);
            let lookup_account = account.clone();
            let lookup_entry = entry.0.clone();
            let indexed = match mypikpak_core::tasks::spawn_blocking(move || {
                store.entry(&lookup_account, &lookup_entry)
            })
            .await
            {
                Ok(Ok(Some(row))) => row,
                _ => return Err(DomainError::SourceUnreadable),
            };
            if indexed.category != EntryCategory::Image {
                return Err(DomainError::SourceUnreadable);
            }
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
            if media.bytes.is_empty() || media.bytes.len() > max_bytes {
                return Err(DomainError::SourceUnreadable);
            }
            Ok(media.bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };

    use mypikpak_core::{
        playback::ports::{MediaBytes, MediaContent, PinFuture},
        search::{IndexedEntry, SearchIndexStore},
        thumbnails::{THUMBNAIL_ORIGINAL_FALLBACK_MAX_BYTES, ThumbnailOriginalFallback},
    };
    use mypikpak_domain::{
        drive::{EntryCategory, EntryId, EntryKind},
        error::DomainError,
        search::SearchCoverage,
        session::AccountScope,
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;

    use super::SearchGatedOriginalFallback;

    const ACCOUNT: &str = "synthetic-b19";
    const MIB: u64 = 1024 * 1024;

    /// Counts the original reads that actually reach the content plane.
    #[derive(Default)]
    struct CountingContent {
        reads: AtomicUsize,
    }

    impl MediaContent for CountingContent {
        fn image<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async { Err(DomainError::SourceUnreadable) })
        }

        fn image_capped<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
            _max_bytes: usize,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async move {
                self.reads.fetch_add(1, Ordering::SeqCst);
                Ok(MediaBytes {
                    bytes: vec![7u8; 2048],
                    mime: "image/jpeg".to_owned(),
                })
            })
        }

        fn thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async { Err(DomainError::SourceUnreadable) })
        }
    }

    fn indexed(entry_id: &str, category: EntryCategory, size_bytes: u64) -> IndexedEntry {
        IndexedEntry {
            width: None,
            height: None,
            entry_id: entry_id.to_owned(),
            parent_id: None,
            display_name: entry_id.to_owned(),
            folded_name: entry_id.to_owned(),
            entry_kind: EntryKind::File,
            category,
            size_bytes: Some(size_bytes),
            content_hash: None,
            modified_at_ms: Some(1_700_000_000_000),
            created_at_ms: Some(1_700_000_000_000),
            starred: false,
            shared: None,
            uploaded: None,
        }
    }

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
        let dir = tempfile::tempdir().unwrap();
        let store =
            Arc::new(SqliteTransferStore::open(&dir.path().join("thc-b19.sqlite")).unwrap());
        let generation = store.begin_generation(ACCOUNT, 1).unwrap();
        store
            .insert_batch(
                ACCOUNT,
                generation,
                &[
                    indexed("small.jpg", EntryCategory::Image, 200_640),
                    indexed("huge.jpg", EntryCategory::Image, 5 * MIB),
                    indexed("clip.mp4", EntryCategory::Video, MIB),
                    indexed("mystery.bin", EntryCategory::Other, MIB),
                ],
            )
            .unwrap();
        store
            .activate_generation(ACCOUNT, generation, SearchCoverage::NOT_BUILT, 0, 4, 2)
            .unwrap();

        let content = Arc::new(CountingContent::default());
        let fallback = SearchGatedOriginalFallback::new(
            store as Arc<dyn SearchIndexStore>,
            content.clone() as Arc<dyn MediaContent>,
        );
        let account = AccountScope::from(ACCOUNT);

        let read = gate_answer(&fallback, &account, "small.jpg").await;
        assert_eq!(read.unwrap(), vec![7u8; 2048]);
        assert_eq!(content.reads.load(Ordering::SeqCst), 1);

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
        assert_eq!(content.reads.load(Ordering::SeqCst), 1);
    }
}
