use std::sync::Arc;

use mypikpak_core::{
    playback::ports::MediaBytes,
    search::{IndexedRow, SearchIndexStore},
};
use mypikpak_domain::{
    drive::{EntryCategory, EntryId},
    error::DomainError,
};

pub(super) enum IndexedImageLookup {
    Image(Box<IndexedRow>),
    NotFound,
    NotImage,
}

pub(super) async fn lookup_indexed_image_row(
    store: &Arc<dyn SearchIndexStore>,
    account: &str,
    entry: &EntryId,
) -> Result<IndexedImageLookup, DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let entry_id = entry.0.clone();
    match mypikpak_core::tasks::spawn_blocking(move || store.entry(&account, &entry_id)).await {
        Ok(Ok(Some(row))) if row.category == EntryCategory::Image => {
            Ok(IndexedImageLookup::Image(Box::new(row)))
        }
        Ok(Ok(Some(_))) => Ok(IndexedImageLookup::NotImage),
        Ok(Ok(None)) => Ok(IndexedImageLookup::NotFound),
        Ok(Err(_)) | Err(_) => Err(DomainError::SourceUnreadable),
    }
}

pub(super) async fn indexed_image_row(
    store: &Arc<dyn SearchIndexStore>,
    account: &str,
    entry: &EntryId,
) -> Result<IndexedRow, DomainError> {
    match lookup_indexed_image_row(store, account, entry).await? {
        IndexedImageLookup::Image(row) => Ok(*row),
        IndexedImageLookup::NotFound | IndexedImageLookup::NotImage => {
            Err(DomainError::SourceUnreadable)
        }
    }
}

pub(super) fn ensure_media_fits(media: &MediaBytes, max_bytes: usize) -> Result<(), DomainError> {
    if media.bytes.is_empty() || media.bytes.len() > max_bytes {
        Err(DomainError::SourceUnreadable)
    } else {
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod test_support {
    use std::{
        collections::VecDeque,
        sync::{Arc, Mutex},
    };

    use mypikpak_core::{
        playback::ports::{MediaBytes, MediaContent, PinFuture},
        search::{IndexedEntry, SearchIndexStore},
    };
    use mypikpak_domain::{
        drive::{EntryCategory, EntryId, EntryKind},
        error::DomainError,
        search::SearchCoverage,
    };
    use mypikpak_storage_sqlite::SqliteTransferStore;

    #[derive(Default)]
    pub(crate) struct ScriptedMediaContent {
        pub(crate) original_calls: Mutex<Vec<String>>,
        pub(crate) large_calls: Mutex<Vec<String>>,
        pub(crate) original_replies: Mutex<VecDeque<Result<MediaBytes, DomainError>>>,
        pub(crate) large_replies: Mutex<VecDeque<Result<MediaBytes, DomainError>>>,
        pub(crate) default_original: Mutex<Option<Vec<u8>>>,
    }

    impl ScriptedMediaContent {
        fn pop_or(
            queue: &Mutex<VecDeque<Result<MediaBytes, DomainError>>>,
            default: Option<&Mutex<Option<Vec<u8>>>>,
            fallback: &[u8],
        ) -> Result<MediaBytes, DomainError> {
            queue.lock().unwrap().pop_front().unwrap_or_else(|| {
                let bytes = default
                    .and_then(|value| value.lock().unwrap().clone())
                    .unwrap_or_else(|| fallback.to_vec());
                Ok(MediaBytes {
                    bytes,
                    mime: "image/jpeg".to_owned(),
                })
            })
        }
    }

    impl MediaContent for ScriptedMediaContent {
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
            entry: &'a EntryId,
            _max_bytes: usize,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            let id = entry.0.clone();
            Box::pin(async move {
                self.original_calls.lock().unwrap().push(id);
                Self::pop_or(
                    &self.original_replies,
                    Some(&self.default_original),
                    &[0xFF, 0xD8, 0xFF, 0xE0],
                )
            })
        }

        fn thumbnail<'a>(
            &'a self,
            _account: &'a str,
            _entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            Box::pin(async { Err(DomainError::SourceUnreadable) })
        }

        fn large_thumbnail<'a>(
            &'a self,
            _account: &'a str,
            entry: &'a EntryId,
        ) -> PinFuture<'a, Result<MediaBytes, DomainError>> {
            let id = entry.0.clone();
            Box::pin(async move {
                self.large_calls.lock().unwrap().push(id);
                Self::pop_or(&self.large_replies, None, &[0xFF, 0xD8, 0xFF, 0xE1])
            })
        }
    }

    pub(crate) fn indexed_entry(
        entry_id: &str,
        name: &str,
        category: EntryCategory,
        size_bytes: u64,
    ) -> IndexedEntry {
        IndexedEntry {
            width: None,
            height: None,
            entry_id: entry_id.to_owned(),
            parent_id: None,
            display_name: name.to_owned(),
            folded_name: name.to_ascii_lowercase(),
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

    pub(crate) fn seed_index(
        account: &str,
        db_name: &str,
        entries: &[IndexedEntry],
        finished_at_ms: i64,
    ) -> (tempfile::TempDir, Arc<dyn SearchIndexStore>) {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(SqliteTransferStore::open(&dir.path().join(db_name)).unwrap());
        let generation = store.begin_generation(account, 1).unwrap();
        store.insert_batch(account, generation, entries).unwrap();
        store
            .activate_generation(
                account,
                generation,
                SearchCoverage::NOT_BUILT,
                0,
                entries.len() as u64,
                finished_at_ms,
            )
            .unwrap();
        (dir, store as Arc<dyn SearchIndexStore>)
    }
}
