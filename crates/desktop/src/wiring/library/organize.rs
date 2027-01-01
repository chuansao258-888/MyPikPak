use std::sync::Arc;

use mypikpak_core::{
    drive::{DriveService, MoveHints, ReconcileOutcome, batch_rate_limit},
    library::organize::{
        OrganizeCloud, OrganizeCloudEntry, OrganizeEntryResult, OrganizeFuture,
        OrganizeMutationOutcome,
    },
    search::ObservedDriveRemote,
    trash::TrashService,
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntryHead, EntryId, EntryKind, FolderCreateOutcome, MutationOutcome,
        MutationReceiptId,
    },
    error::DomainError,
};

pub struct CloudOrganize {
    drive: Arc<DriveService>,
    trash: Arc<TrashService>,
    /// LIB-B68: `None` without a real index; then no folder can be read.
    index: Option<Arc<ObservedDriveRemote>>,
}

impl CloudOrganize {
    pub fn new(
        drive: Arc<DriveService>,
        trash: Arc<TrashService>,
        index: Option<Arc<ObservedDriveRemote>>,
    ) -> Self {
        Self {
            drive,
            trash,
            index,
        }
    }
}

fn batch_outcome(results: Vec<BatchItemResult>) -> OrganizeMutationOutcome {
    match results.as_slice() {
        [item] => match item.outcome {
            MutationOutcome::Succeeded => OrganizeMutationOutcome::Succeeded {
                entry_id: Some(item.entry_id.0.clone()),
                final_name: item.final_name.clone(),
            },
            MutationOutcome::Failed => OrganizeMutationOutcome::Failed,
            MutationOutcome::Unknown => OrganizeMutationOutcome::Unknown,
        },
        _ => OrganizeMutationOutcome::Unknown,
    }
}

fn reconcile_outcome(outcome: ReconcileOutcome) -> OrganizeMutationOutcome {
    match outcome {
        ReconcileOutcome::Resolved { results } | ReconcileOutcome::Unresolved { results } => {
            batch_outcome(results)
        }
    }
}

// reuse-ignore: adapter projection of one drive batch item to the organizer result
fn entry_result(item: BatchItemResult) -> OrganizeEntryResult {
    let outcome = match item.outcome {
        MutationOutcome::Succeeded => OrganizeMutationOutcome::Succeeded {
            entry_id: Some(item.entry_id.0.clone()),
            final_name: item.final_name.clone(),
        },
        MutationOutcome::Failed => OrganizeMutationOutcome::Failed,
        MutationOutcome::Unknown => OrganizeMutationOutcome::Unknown,
    };
    OrganizeEntryResult {
        entry_id: item.entry_id.0,
        outcome,
    }
}

// reuse-ignore: adapter projection of an organizer head to the drive head DTO
fn entry_head(entry: &OrganizeCloudEntry) -> DriveEntryHead {
    DriveEntryHead {
        id: EntryId(entry.entry_id.clone()),
        parent_id: entry.parent_id.clone().map(EntryId),
        name: entry.name.clone(),
        kind: if entry.folder {
            EntryKind::Folder
        } else {
            EntryKind::File
        },
    }
}

impl OrganizeCloud for CloudOrganize {
    fn user_write_version(&self) -> Option<u64> {
        Some(self.drive.user_write_version())
    }

    // reuse-ignore: OrganizeCloud adapter over DriveService; CloudWritePort::create_folder is the scrape write port
    fn create_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        parent: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .drive
                .create_folder(
                    session,
                    request_id,
                    Some(EntryId(parent.to_owned())),
                    name.to_owned(),
                )
                .await
            {
                Ok(FolderCreateOutcome::Created(entry)) => Ok(OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(entry.id.0),
                    final_name: Some(entry.name),
                }),
                Ok(FolderCreateOutcome::NameConflict { .. }) => Ok(OrganizeMutationOutcome::Failed),
                Err(DomainError::MutationUnknown) => Ok(OrganizeMutationOutcome::Unknown),
                Err(error) => Err(error),
            }
        })
    }

    // reuse-ignore: OrganizeCloud adapter batch move over DriveService::move_entries_with_hints
    fn rename_folder<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        id: &'a str,
        name: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .drive
                .rename_organize_folder(
                    session,
                    request_id,
                    EntryId(id.to_owned()),
                    name.to_owned(),
                )
                .await
            {
                Ok(mypikpak_domain::drive::RenameOutcome::Renamed(entry)) => {
                    Ok(OrganizeMutationOutcome::Succeeded {
                        entry_id: Some(entry.id.0),
                        final_name: Some(entry.name),
                    })
                }
                Ok(mypikpak_domain::drive::RenameOutcome::NameConflict { .. }) => {
                    Ok(OrganizeMutationOutcome::Failed)
                }
                Err(error) => Err(error),
            }
        })
    }

    // reuse-ignore: the organize port over DriveService::move_entries_with_hints; it maps ids and results only
    fn move_entries<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entries: &'a [OrganizeCloudEntry],
        target: &'a str,
        target_head: Option<&'a OrganizeCloudEntry>,
        user_write_version: Option<u64>,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let ids: Vec<EntryId> = entries
                .iter()
                .map(|entry| EntryId(entry.entry_id.clone()))
                .collect();
            let hints = MoveHints {
                user_write_version,
                captures: entries.iter().map(entry_head).collect(),
                target_head: target_head.map(entry_head),
            };
            match self
                .drive
                .move_entries_with_hints(
                    session,
                    request_id,
                    ids,
                    Some(EntryId(target.to_owned())),
                    hints,
                )
                .await
            {
                Ok(results) => {
                    if let Some(error) = batch_rate_limit(&results) {
                        return Err(error);
                    }
                    Ok(results.into_iter().map(entry_result).collect())
                }
                Err(DomainError::MutationUnknown) => Ok(entries
                    .iter()
                    .map(|entry| OrganizeEntryResult {
                        entry_id: entry.entry_id.clone(),
                        outcome: OrganizeMutationOutcome::Unknown,
                    })
                    .collect()),
                Err(error) => Err(error),
            }
        })
    }

    fn trash_entry<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .trash
                .move_to_trash(session, request_id, vec![EntryId(entry_id.to_owned())])
                .await
            {
                Ok(results) => Ok(batch_outcome(results)),
                Err(DomainError::MutationUnknown) => {
                    if let Ok(receipt) = self.trash.pending_receipt(session, request_id)
                        && let Ok(outcome) = self.trash.reconcile(session, &receipt).await
                    {
                        return Ok(reconcile_outcome(outcome));
                    }
                    Ok(OrganizeMutationOutcome::Unknown)
                }
                Err(error) => Err(error),
            }
        })
    }

    fn pending_receipt<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
    ) -> OrganizeFuture<'a, String> {
        Box::pin(async move {
            self.drive
                .pending_receipt(session, request_id)
                .await
                .map(|receipt| receipt.0)
        })
    }

    fn reconcile_mutation<'a>(
        &'a self,
        session: &'a str,
        receipt: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeEntryResult>> {
        Box::pin(async move {
            let outcome = self
                .drive
                .reconcile_mutation(session, &MutationReceiptId(receipt.to_owned()))
                .await?;
            let results = match outcome {
                ReconcileOutcome::Resolved { results }
                | ReconcileOutcome::Unresolved { results } => results,
            };
            if let Some(error) = batch_rate_limit(&results) {
                return Err(error);
            }
            Ok(results.into_iter().map(entry_result).collect())
        })
    }

    fn entry<'a>(
        &'a self,
        session: &'a str,
        entry_id: &'a str,
    ) -> OrganizeFuture<'a, Option<OrganizeCloudEntry>> {
        Box::pin(async move {
            match self
                .drive
                .entry_head(session, &EntryId(entry_id.to_owned()))
                .await
            {
                Ok(head) => Ok(Some(OrganizeCloudEntry {
                    entry_id: head.id.0,
                    parent_id: head.parent_id.map(|id| id.0),
                    name: head.name,
                    folder: head.kind == EntryKind::Folder,
                    created_at: None,
                })),
                Err(DomainError::DriveNotFound) => Ok(None),
                Err(error) => Err(error),
            }
        })
    }

    // reuse-ignore: OrganizeCloud live listing port; CloudWritePort::list is the scrape listing with staging hashes
    fn list_live<'a>(
        &'a self,
        session: &'a str,
        parent_id: &'a str,
    ) -> OrganizeFuture<'a, Vec<OrganizeCloudEntry>> {
        Box::pin(async move {
            let rows = super::whole_folder(&self.drive, session, Some(parent_id)).await?;
            Ok(rows
                .into_iter()
                .map(|item| OrganizeCloudEntry {
                    entry_id: item.id.0,
                    parent_id: Some(parent_id.to_owned()),
                    name: item.name,
                    folder: item.kind == EntryKind::Folder,
                    created_at: item.created_at,
                })
                .collect())
        })
    }

    fn read_folder<'a>(&'a self, session: &'a str, folder_id: &'a str) -> OrganizeFuture<'a, ()> {
        Box::pin(async move {
            let index = self
                .index
                .as_ref()
                .ok_or(DomainError::UnsupportedCapability)?;
            index
                .read_folder(session, &EntryId(folder_id.to_owned()))
                .await
        })
    }
}
