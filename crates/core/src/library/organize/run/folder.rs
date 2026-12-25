use mypikpak_domain::{
    error::DomainError,
    library::{OrganizeEntryOutcome, OrganizeJournalEntry},
};

use super::journal::new_request_id;
use super::recovery::MutationResult;
use super::{Runner, is_rate_limited, rate_limit_hint, reconcile_request, stops_run_at_once};
use crate::library::organize::OrganizeMutationOutcome;

pub(in crate::library::organize) enum FolderOutcome {
    Made(String),
    Failed,
    NameTaken,
    Changed,
    DestinationMissing,
    Stopped(DomainError),
    RateLimited(Option<u64>),
}

impl Runner {
    pub(in crate::library::organize) async fn reuse_folder(
        &self,
        name: &str,
    ) -> Result<Option<String>, DomainError> {
        let stage = self.stage_name(name);
        let entries = self
            .cloud
            .list_live(&self.session, &self.run.destination_id)
            .await?;
        let mut matches = entries
            .into_iter()
            .filter(|entry| entry.folder && entry.name == stage);
        let candidate = matches.next().map(|entry| entry.entry_id);
        Ok(candidate.filter(|_| matches.next().is_none()))
    }

    fn stage_name(&self, name: &str) -> String {
        let prefix: String = self
            .run
            .run_id
            .chars()
            .take(crate::limits::LIBRARY_ORGANIZE_FOLDER_ID_PREFIX)
            .collect();
        format!("{name} (整理中 {prefix})")
    }

    // reuse-ignore: renames a journal-owned folder and handles name conflict cleanup
    async fn finish_folder(
        &self,
        entry: &mut OrganizeJournalEntry,
        id: String,
    ) -> Result<FolderOutcome, DomainError> {
        if entry.outcome == OrganizeEntryOutcome::Moved {
            return Ok(FolderOutcome::Made(id));
        }
        let stage = self.stage_name(&entry.name);
        let Some(head) = self.cloud.entry(&self.session, &id).await? else {
            if entry.left_reason.as_deref() == Some("name_taken") {
                return Ok(FolderOutcome::NameTaken);
            }
            return self.missing_folder().await;
        };
        if head.parent_id.as_deref() != Some(self.run.destination_id.as_str()) {
            return Ok(FolderOutcome::Changed);
        }
        if head.name == stage {
            let request_id = new_request_id(&self.run.run_id, entry.seq, self.now());
            match self
                .cloud
                .rename_folder(&self.session, &request_id, &id, &entry.name)
                .await?
            {
                OrganizeMutationOutcome::Succeeded { .. } => {}
                OrganizeMutationOutcome::Unknown => {
                    return Ok(FolderOutcome::Stopped(DomainError::OutcomeUnknown));
                }
                OrganizeMutationOutcome::Failed => {
                    entry.left_reason = Some("name_taken".to_owned());
                    entry.updated_at = self.now();
                    self.save_entry(entry).await?;
                    let empty = match self.cloud.list_live(&self.session, &id).await {
                        Ok(children) => children.is_empty(),
                        Err(DomainError::DriveInvalidResponse) => false,
                        Err(error) => return Err(error),
                    };
                    if empty {
                        let request_id = new_request_id(&self.run.run_id, entry.seq, self.now());
                        match self
                            .cloud
                            .trash_entry(&self.session, &request_id, &id)
                            .await?
                        {
                            OrganizeMutationOutcome::Succeeded { .. } => {}
                            _ => return Ok(FolderOutcome::Stopped(DomainError::OutcomeUnknown)),
                        }
                    }
                    return Ok(FolderOutcome::NameTaken);
                }
            }
        } else if head.name != entry.name {
            return Ok(FolderOutcome::Changed);
        }
        entry.outcome = OrganizeEntryOutcome::Moved;
        entry.updated_at = self.now();
        self.save_entry(entry).await?;
        Ok(FolderOutcome::Made(id))
    }

    pub(super) async fn missing_folder(&self) -> Result<FolderOutcome, DomainError> {
        Ok(
            if self
                .cloud
                .entry(&self.session, &self.run.destination_id)
                .await?
                .is_some()
            {
                FolderOutcome::Changed
            } else {
                FolderOutcome::DestinationMissing
            },
        )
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

    // reuse-ignore: recovers an interrupted forward folder creation; recover_undo_folder settles a pending trash
    pub(in crate::library::organize) async fn recover_created_folder(
        &self,
        entry: &mut OrganizeJournalEntry,
    ) -> Result<(), DomainError> {
        if entry.made_folder.is_some()
            || !matches!(
                entry.outcome,
                OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
            )
        {
            return Ok(());
        }
        let receipt = match &entry.request_id {
            Some(id) => reconcile_request(&self.cloud, &self.session, id).await?,
            None => None,
        };
        let found = match receipt {
            Some(OrganizeMutationOutcome::Succeeded {
                entry_id: Some(id), ..
            }) => Some(id),
            Some(OrganizeMutationOutcome::Failed) => None,
            _ => self.reuse_folder(&entry.name).await?,
        };
        entry.made_folder = found;
        entry.request_id = None;
        entry.outcome = if entry.made_folder.is_some() {
            OrganizeEntryOutcome::Pending
        } else {
            OrganizeEntryOutcome::Planned
        };
        entry.updated_at = self.now();
        self.save_entry(entry).await
    }

    // reuse-ignore: journal-backed folder creation for LIB-B39/B44; undo is a separate reverse pass
    pub(super) async fn ensure_folder(
        &self,
        entry: &mut OrganizeJournalEntry,
    ) -> Result<FolderOutcome, DomainError> {
        if let Some(id) = &entry.made_folder {
            return self.finish_folder(entry, id.clone()).await;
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
                &self.stage_name(&entry.name),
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
                entry.outcome = OrganizeEntryOutcome::Pending;
                entry.updated_at = self.now();
                self.save_entry(entry).await?;
                self.finish_folder(entry, id).await
            }
            OrganizeMutationOutcome::Succeeded { entry_id: None, .. }
            | OrganizeMutationOutcome::Failed => self.folder_create_failure(entry).await,
            OrganizeMutationOutcome::Unknown => {
                match self.reuse_folder(&entry.name).await {
                    Ok(Some(id)) => {
                        entry.made_folder = Some(id.clone());
                        entry.outcome = OrganizeEntryOutcome::Pending;
                        entry.updated_at = self.now();
                        self.save_entry(entry).await?;
                        return self.finish_folder(entry, id).await;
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
