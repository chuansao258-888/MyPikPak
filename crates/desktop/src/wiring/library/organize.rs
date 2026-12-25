use std::sync::Arc;

use mypikpak_core::{
    drive::{DriveService, ReconcileOutcome},
    library::organize::{
        OrganizeCloud, OrganizeCloudEntry, OrganizeFuture, OrganizeMutationOutcome,
    },
    trash::TrashService,
};
use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveListQuery, EntryId, EntryKind, FolderCreateOutcome, MutationOutcome,
        MutationReceiptId,
    },
    error::DomainError,
};

pub struct CloudOrganize {
    drive: Arc<DriveService>,
    trash: Arc<TrashService>,
}

impl CloudOrganize {
    pub fn new(drive: Arc<DriveService>, trash: Arc<TrashService>) -> Self {
        Self { drive, trash }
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

impl OrganizeCloud for CloudOrganize {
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

    fn move_entry<'a>(
        &'a self,
        session: &'a str,
        request_id: &'a str,
        entry_id: &'a str,
        target: &'a str,
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            match self
                .drive
                .move_entries(
                    session,
                    request_id,
                    vec![EntryId(entry_id.to_owned())],
                    Some(EntryId(target.to_owned())),
                )
                .await
            {
                Ok(results) => Ok(batch_outcome(results)),
                Err(DomainError::MutationUnknown) => Ok(OrganizeMutationOutcome::Unknown),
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
    ) -> OrganizeFuture<'a, OrganizeMutationOutcome> {
        Box::pin(async move {
            self.drive
                .reconcile_mutation(session, &MutationReceiptId(receipt.to_owned()))
                .await
                .map(reconcile_outcome)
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
                .get_entry(session, &EntryId(entry_id.to_owned()))
                .await
            {
                Ok(detail) => {
                    let parent_id = detail
                        .location_path
                        .last()
                        .and_then(|ancestor| ancestor.id.as_ref())
                        .map(|id| id.0.clone());
                    Ok(Some(OrganizeCloudEntry {
                        entry_id: detail.entry.id.0,
                        parent_id,
                        name: detail.entry.name,
                        folder: detail.entry.kind == EntryKind::Folder,
                        created_at: detail.created_at.or(detail.entry.created_at),
                    }))
                }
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
            let mut entries = Vec::new();
            let mut cursor = None;
            for _ in 0..crate::limits::ORGANIZE_LIVE_LIST_MAX_PAGES {
                let page = self
                    .drive
                    .list_directory_raw(
                        session,
                        DriveListQuery {
                            parent_id: Some(EntryId(parent_id.to_owned())),
                            cursor,
                            ..Default::default()
                        },
                    )
                    .await?;
                entries.extend(page.items.into_iter().map(|item| OrganizeCloudEntry {
                    entry_id: item.id.0,
                    parent_id: Some(parent_id.to_owned()),
                    name: item.name,
                    folder: item.kind == EntryKind::Folder,
                    created_at: item.created_at,
                }));
                cursor = page.next_cursor;
                if cursor.is_none() {
                    return Ok(entries);
                }
            }
            Err(DomainError::DrivePaginationLimit)
        })
    }
}
