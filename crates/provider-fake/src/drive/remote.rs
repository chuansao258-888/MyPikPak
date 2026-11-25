use std::sync::atomic::Ordering::Relaxed;

use mypikpak_core::drive::{DriveFuture, DriveRemote};
use mypikpak_domain::error::DomainError;
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryDetail, DriveFacetQuery, DriveListQuery, DrivePage, EntryId,
        FolderCreateOutcome, RenameOutcome,
    },
    session::AccountScope,
};

use super::scenarios::TimeoutOnce;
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
