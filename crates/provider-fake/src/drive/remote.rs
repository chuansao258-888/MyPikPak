use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveEntryHead, DriveFacetQuery, DriveListQuery,
        DrivePage, EntryId, FolderCreateOutcome, RenameOutcome,
    },
    session::AccountScope,
};

use super::scenarios::{DriveScenario, TimeoutOnce};
use super::state::FakeDrive;

impl DriveRemote for FakeDrive {
    fn list_directory<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveListQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.list(account, query) })
    }

    fn list_facet<'a>(
        &'a self,
        account: &'a AccountScope,
        query: &'a DriveFacetQuery,
    ) -> DriveFuture<'a, DrivePage> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.facet(account, query) })
    }

    fn get_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryDetail> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move { self.detail(account, id) })
    }

    fn entry_head<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
    ) -> DriveFuture<'a, DriveEntryHead> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let entry = self
                .entry(account, id.0.as_str())
                .ok_or(DomainError::DriveNotFound)?;
            self.fail_once(DriveScenario::DetailsFailOnce)?;
            let parent_id = mypikpak_core::sync::lock(&self.tree)
                .get(account)
                .and_then(|nodes| nodes.get(id.0.as_str()))
                .and_then(|node| node.parent.clone())
                .map(EntryId);
            Ok(DriveEntryHead {
                id: entry.id,
                parent_id,
                name: entry.name,
                kind: entry.kind,
            })
        })
    }

    fn create_folder<'a>(
        &'a self,
        account: &'a AccountScope,
        parent: Option<&'a EntryId>,
        name: &'a str,
    ) -> DriveFuture<'a, FolderCreateOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let outcome = self.create_folder(account, parent, name)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(outcome)
        })
    }

    fn rename_entry<'a>(
        &'a self,
        account: &'a AccountScope,
        id: &'a EntryId,
        new_name: &'a str,
    ) -> DriveFuture<'a, RenameOutcome> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let outcome = self.rename_entry(account, id, new_name)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(outcome)
        })
    }

    fn set_starred<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        starred: bool,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.set_starred(account, ids, starred)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }

    fn move_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.move_entries(account, ids, target)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }

    fn copy_entries<'a>(
        &'a self,
        account: &'a AccountScope,
        ids: &'a [EntryId],
        target: Option<&'a EntryId>,
    ) -> DriveFuture<'a, Vec<BatchItemResult>> {
        self.calls.fetch_add(1, Relaxed);
        Box::pin(async move {
            let timeout = self.write_prologue().await?;
            let results = self.copy_entries(account, ids, target)?;
            if timeout == TimeoutOnce::Applied {
                return Err(DomainError::MutationUnknown);
            }
            Ok(results)
        })
    }
}

/// Minimal 1x1 PNG for fake-provider thumbnail requests.
const FAKE_THUMB_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xCF, 0xC0, 0x00,
    0x00, 0x03, 0x01, 0x01, 0x00, 0x18, 0xDD, 0x8D, 0xB0, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

impl mypikpak_core::drive::ThumbnailContentRemote for FakeDrive {
    /// THC-S14 (PR-6): the offline harness has no signed CDN links, so the
    /// direct path stays empty and every tile rides the byte path.
    fn known_links<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_ids: &'a [mypikpak_domain::drive::EntryId],
        _size: mypikpak_core::thumbnails::ThumbnailSize,
    ) -> DriveFuture<
        'a,
        Vec<(
            mypikpak_domain::drive::EntryId,
            mypikpak_domain::settings::SecretText,
        )>,
    > {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn report_dead_link<'a>(
        &'a self,
        _account: &'a AccountScope,
        _entry_id: &'a mypikpak_domain::drive::EntryId,
        _dead_url: &'a mypikpak_domain::settings::SecretText,
    ) -> DriveFuture<'a, ()> {
        Box::pin(async { Ok(()) })
    }

    fn thumbnail_bytes<'a>(
        &'a self,
        account: &'a AccountScope,
        entry_id: &'a EntryId,
    ) -> DriveFuture<'a, Vec<u8>> {
        Box::pin(async move {
            let detail = self.get_entry(account, entry_id).await?;
            if detail.entry.kind == mypikpak_domain::drive::EntryKind::Folder {
                return Err(DomainError::DriveNotFound);
            }
            Ok(FAKE_THUMB_PNG.to_vec())
        })
    }
}
