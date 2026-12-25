use mypikpak_domain::{
    error::DomainError,
    library::{OrganizeEntryOutcome, OrganizeJournalEntry},
};

use super::group::MutationResult;
use super::journal::new_request_id;
use super::{Runner, is_rate_limited, rate_limit_hint, reconcile_request, stops_run_at_once};
use crate::library::organize::{OrganizeCloudEntry, OrganizeMutationOutcome};

pub(in crate::library::organize) enum FolderOutcome {
    Made(String),
    Failed,
    NameTaken,
    DestinationMissing,
    Stopped(DomainError),
    RateLimited(Option<u64>),
}

impl Runner {
    pub(in crate::library::organize) async fn reuse_folder(
        &self,
        folder_name: &str,
    ) -> Result<Option<String>, DomainError> {
        let entries = self
            .cloud
            .list_live(&self.session, &self.run.destination_id)
            .await?;
        let folded = crate::search::fold_name(folder_name);
        let mut folders: Vec<OrganizeCloudEntry> = entries
            .into_iter()
            .filter(|entry| entry.folder && crate::search::fold_name(&entry.name) == folded)
            .collect();
        if folders.len() != 1 {
            return Ok(None);
        }
        let Some(candidate) = folders.pop() else {
            return Ok(None);
        };
        let created_after =
            mypikpak_domain::time::parse_rfc3339_utc_ms(candidate.created_at.as_deref())
                .is_some_and(|at| at >= self.run.started_at);
        if !created_after {
            return Ok(None);
        }
        let children = self
            .cloud
            .list_live(&self.session, &candidate.entry_id)
            .await?;
        if children.is_empty() {
            Ok(Some(candidate.entry_id))
        } else {
            Ok(None)
        }
    }

    // reuse-ignore: permanent folder-create failure classification; ensure_folder is the create flow
    async fn folder_create_failure(
        &self,
        entry: &mut OrganizeJournalEntry,
    ) -> Result<FolderOutcome, DomainError> {
        match self
            .cloud
            .entry(&self.session, &self.run.destination_id)
            .await
        {
            Ok(Some(_)) => Ok(FolderOutcome::NameTaken),
            Ok(None) => Ok(FolderOutcome::DestinationMissing),
            Err(error) if is_rate_limited(&error) => {
                entry.outcome = OrganizeEntryOutcome::Planned;
                entry.request_id = None;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)))
            }
            Err(error) if stops_run_at_once(&error) => {
                entry.outcome = OrganizeEntryOutcome::Unknown;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(FolderOutcome::Stopped(error))
            }
            Err(_) => {
                entry.outcome = OrganizeEntryOutcome::Failed;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(FolderOutcome::Failed)
            }
        }
    }

    // reuse-ignore: journal-backed folder creation for LIB-B39/B44; undo is a separate reverse pass
    pub(super) async fn ensure_folder(
        &self,
        entry: &mut OrganizeJournalEntry,
    ) -> Result<FolderOutcome, DomainError> {
        if let Some(id) = &entry.made_folder {
            return Ok(FolderOutcome::Made(id.clone()));
        }
        if matches!(
            entry.outcome,
            OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
        ) && let Some(request_id) = entry.request_id.clone()
        {
            match reconcile_request(&self.cloud, &self.session, &request_id).await {
                Ok(Some(OrganizeMutationOutcome::Succeeded {
                    entry_id: Some(id), ..
                })) => {
                    entry.made_folder = Some(id.clone());
                    entry.outcome = OrganizeEntryOutcome::Moved;
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    return Ok(FolderOutcome::Made(id));
                }
                Ok(Some(OrganizeMutationOutcome::Failed)) => {
                    return self.folder_create_failure(entry).await;
                }
                Err(error) if is_rate_limited(&error) => {
                    return Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)));
                }
                Err(error) if stops_run_at_once(&error) => {
                    return Ok(FolderOutcome::Stopped(error));
                }
                Ok(_) | Err(_) => {}
            }
        }
        // LIB-B44: the destination is listed only when an earlier request to
        // make the folder has an unknown answer (pending/unknown outcome).
        if matches!(
            entry.outcome,
            OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
        ) {
            match self.reuse_folder(&entry.name).await {
                Ok(Some(id)) => {
                    entry.made_folder = Some(id.clone());
                    entry.outcome = OrganizeEntryOutcome::Moved;
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    return Ok(FolderOutcome::Made(id));
                }
                Ok(None) => {}
                Err(error) if is_rate_limited(&error) => {
                    return Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)));
                }
                Err(error) if stops_run_at_once(&error) => {
                    return Ok(FolderOutcome::Stopped(error));
                }
                Err(_) => {}
            }
        }
        let request_id = new_request_id(&self.run.run_id, entry.seq, self.now());
        entry.request_id = Some(request_id.clone());
        entry.outcome = OrganizeEntryOutcome::Pending;
        entry.made_folder = None;
        entry.undo_left_reason = None;
        entry.updated_at = self.now();
        self.save_entry(entry).await?;
        let result = self
            .cloud
            .create_folder(
                &self.session,
                &request_id,
                &self.run.destination_id,
                &entry.name,
            )
            .await;
        let outcome = match self.resolve_mutation(&request_id, result).await {
            MutationResult::Outcome(Some(outcome)) => outcome,
            MutationResult::Outcome(None) => OrganizeMutationOutcome::Unknown,
            MutationResult::ReconcileError(error) => {
                if is_rate_limited(&error) {
                    return Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)));
                }
                if stops_run_at_once(&error) {
                    return Ok(FolderOutcome::Stopped(error));
                }
                OrganizeMutationOutcome::Unknown
            }
            MutationResult::RequestError(error) if is_rate_limited(&error) => {
                entry.outcome = OrganizeEntryOutcome::Planned;
                entry.request_id = None;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                return Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)));
            }
            MutationResult::RequestError(error)
                if matches!(
                    error,
                    DomainError::DriveNotFound | DomainError::DestinationUnavailable
                ) =>
            {
                return Ok(FolderOutcome::DestinationMissing);
            }
            MutationResult::RequestError(error) if stops_run_at_once(&error) => {
                entry.outcome = OrganizeEntryOutcome::Unknown;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                return Ok(FolderOutcome::Stopped(error));
            }
            MutationResult::RequestError(_) => {
                entry.outcome = OrganizeEntryOutcome::Failed;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                return Ok(FolderOutcome::Failed);
            }
        };
        match outcome {
            OrganizeMutationOutcome::Succeeded {
                entry_id: Some(id), ..
            } => {
                entry.made_folder = Some(id.clone());
                entry.outcome = OrganizeEntryOutcome::Moved;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(FolderOutcome::Made(id))
            }
            OrganizeMutationOutcome::Succeeded { entry_id: None, .. }
            | OrganizeMutationOutcome::Failed => self.folder_create_failure(entry).await,
            OrganizeMutationOutcome::Unknown => {
                match self.reuse_folder(&entry.name).await {
                    Ok(Some(id)) => {
                        entry.made_folder = Some(id.clone());
                        entry.outcome = OrganizeEntryOutcome::Moved;
                        entry.updated_at = self.now();
                        self.save_entry(entry).await?;
                        return Ok(FolderOutcome::Made(id));
                    }
                    Err(error) if is_rate_limited(&error) => {
                        return Ok(FolderOutcome::RateLimited(rate_limit_hint(&error)));
                    }
                    Err(error) if stops_run_at_once(&error) => {
                        return Ok(FolderOutcome::Stopped(error));
                    }
                    Ok(None) | Err(_) => {}
                }
                entry.outcome = OrganizeEntryOutcome::Unknown;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                Ok(FolderOutcome::Stopped(DomainError::OutcomeUnknown))
            }
        }
    }
}
