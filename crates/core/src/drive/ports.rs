use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage, EntryId,
        FolderCreateOutcome, FolderDisplayMode, FolderDisplayModeUpdate, RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
};

/// THC-B17: per-chunk link-resolution progress sink (ids only, never a URL).
pub type LinkProgress = Arc<dyn Fn(&[EntryId]) + Send + Sync>;

pub const LIST_OPERATION: &str = "drive.list.children";
pub const FACET_OPERATION: &str = "drive.list.facet";
pub const GET_OPERATION: &str = "drive.item.get";
pub const CREATE_FOLDER_OPERATION: &str = "drive.folder.create";
pub const RENAME_OPERATION: &str = "drive.entry.rename";
pub const STAR_OPERATION: &str = "drive.entry.star";
pub const MOVE_OPERATION: &str = "drive.entry.move";
pub const COPY_OPERATION: &str = "drive.entry.copy";

pub type DriveFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, DomainError>> + Send + 'a>>;

/// Privileged thumbnail byte boundary reserved for the thumbnail UI phase.
/// Implementations keep signed links inside the provider and return bytes only.
pub trait ThumbnailContentRemote: Send + Sync {
    fn thumbnail_bytes<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>>;

    /// COL-3g-4: fetch one rendition size. Adapters without a large rendition
    /// keep the grid bytes; implementations must key their link caches by size.
    fn thumbnail_bytes_sized<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
        size: crate::thumbnails::ThumbnailSize,
    ) -> DriveFuture<'a, Vec<u8>> {
        let _ = size;
        self.thumbnail_bytes(account, entry_id)
    }

    /// Batch-refresh missing or expired thumbnail links (e.g. via DRV-05
    /// `files:batchGet`) before concurrent CDN byte fetches.
    fn refresh_thumbnail_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [EntryId],
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    /// COL-3g-4: DRV-05 `files:batchGet` with the requested `thumbnail_size`
    /// (never per-file DRV-04). Size is part of the provider's link-cache key.
    ///
    /// THC-B17: `progress` is invoked once per resolved chunk as it lands, so a
    /// prepare releases each tile when ITS OWN link is ready instead of waiting
    /// for the whole batch. It is a synchronous, non-blocking hint only:
    /// implementations must never hold a lock across an await to call it, and an
    /// id that is never reported is still released when the prepare settles.
    fn refresh_thumbnail_links_sized<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: crate::thumbnails::ThumbnailSize,
        progress: Option<LinkProgress>,
    ) -> DriveFuture<'a, ()> {
        let _ = (size, progress);
        self.refresh_thumbnail_links(account, entry_ids)
    }

    /// THC-B12 (TL-PR-10): drop every harvested/persisted link for the
    /// account (logout, cache clear). Providers with no link memory no-op.
    fn clear_links(&self, _account: &AccountScope) {}

    /// THC-S7: persist the deep-page thumbnail links of one folder ahead of
    /// the user's drag (sequential list pages, each harvested and persisted by
    /// the existing list path; bounded, cancellable between pages).
    /// Adapters without a persisted link store keep the no-op default.
    fn warm_folder_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _parent: &'a EntryId,
        _cancel: &'a crate::thumbnails::ThumbnailCancelToken,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }
}

pub trait DriveRemote: Send + Sync {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage>;
    /// One DRV-01 page used by the authoritative per-open reconciliation.
    /// Providers may select the official 500-row page size here.
    fn list_directory_reconcile<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.list_directory(account, query)
    }
    /// Read-only recent/starred facets (M7-D02); the real adapter stays gated
    /// behind `P01` evidence, so the default refuses.
    fn list_facet<'a>(
        &'a self,
        _account: &'a AccountScope,
        _query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail>;
    fn create_folder<'a>(
        &'a self,
        _account: &'a AccountScope,
        _parent: Option<&'a EntryId>,
        _name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn rename_entry<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
        _new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn set_starred<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn move_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
    fn copy_entries<'a>(
        &'a self,
        _account: &'a AccountScope,
        _ids: &'a [EntryId],
        _target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        Box::pin(async { Err(DomainError::UnsupportedCapability) })
    }
}

pub trait FolderDisplayStore: Send + Sync {
    fn list(&self, account: &str) -> Result<Vec<FolderDisplayMode>, DomainError>;
    fn get(
        &self,
        account: &str,
        folder_key: &str,
    ) -> Result<Option<FolderDisplayMode>, DomainError>;
    fn set(
        &self,
        account: &str,
        update: &FolderDisplayModeUpdate,
    ) -> Result<FolderDisplayMode, DomainError>;
    fn clear_account(&self, account: &str) -> Result<(), DomainError>;
}
