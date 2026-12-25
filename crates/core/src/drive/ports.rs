use std::{future::Future, pin::Pin, sync::Arc};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveEntryHead, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryId, FolderCreateOutcome, FolderDisplayMode, FolderDisplayModeUpdate,
        RenameOutcome,
    },
    error::DomainError,
    session::AccountScope,
    settings::SecretText,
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

/// LIB-B44: light heads already read for a batch move, so it captures no
/// entry twice and reads the target once per group.
#[derive(Clone, Debug, Default)]
pub struct MoveHints {
    pub captures: Vec<DriveEntryHead>,
    pub user_write_version: Option<u64>,
    pub target_head: Option<DriveEntryHead>,
}

/// Privileged thumbnail byte boundary. Implementations keep signed links
/// inside the provider and return bytes only — EXCEPT
/// [`ThumbnailContentRemote::known_links`] (THC-S14, PR-5): it hands the grid
/// CDN links the provider ALREADY knows (memory or the persisted store, never
/// a network call) to the host so a grid tile can load them directly in the
/// page. Those links stay redacted (`SecretText`, then the core
/// `DirectThumbnailUrl` newtype) until the handles-DTO edge, and never enter
/// a log, error or export (amended THC-B08).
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

    /// THC-S14 (PR-1/PR-2): the links the provider already knows for these
    /// ids — memory first, then ONE persisted-store load on the read pool.
    /// Never DRV-05, never the writer, never a new network call. Only
    /// non-empty links still valid for ≥ 60 s, `ThumbnailSize::Grid` only
    /// (other renditions get an empty answer). The caller classifies every id
    /// it does not get back as Remote (today's byte path).
    fn known_links<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_ids: &'a [EntryId],
        size: crate::thumbnails::ThumbnailSize,
    ) -> DriveFuture<'a, Vec<(EntryId, SecretText)>>;

    /// THC-S14 (PR-4) as amended by THC-S18 (b): the host reports a previously
    /// issued direct link as dead (the tile's `onerror` retry). The provider
    /// probes the link first and invalidates the memory link + runs the S8b
    /// conditional retire ONLY behind a probe that rejected it (or that was
    /// skipped); a link still answering 2xx is kept. The call returns at once —
    /// the probe and the decision run detached, so the handles IPC never waits
    /// on them. The dead URL is a match key, never logged (THC-B08).
    fn report_dead_link<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
        dead_url: &'a SecretText,
    ) -> DriveFuture<'a, ()>;
}

pub trait DriveRemote: Send + Sync {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage>;
    /// A live provider page including internal staging names, for library writes.
    fn list_directory_live<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.list_directory(account, query)
    }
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
    /// LIB-B44: one light read of an entry (id, parent, name, kind), one
    /// request; the default derives it from `get_entry` for wrappers.
    // reuse-ignore: default light-head adapter derived from get_entry; DriveEntryHead is its DTO
    fn entry_head<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryHead> {
        Box::pin(async move {
            let detail = self.get_entry(account, id).await?;
            Ok(DriveEntryHead {
                id: detail.entry.id,
                parent_id: detail
                    .location_path
                    .last()
                    .and_then(|ancestor| ancestor.id.clone()),
                name: detail.entry.name,
                kind: detail.entry.kind,
            })
        })
    }
    /// LC-6: ids of the folders above `id`, from local data only. `None` means
    /// they are not known locally; an implementation never asks the provider.
    fn local_ancestors<'a>(
        &'a self,
        _account: &'a AccountScope,
        _id: &'a EntryId,
    ) -> DriveFuture<'a, Option<Vec<EntryId>>> {
        Box::pin(async { Ok(None) })
    }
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
