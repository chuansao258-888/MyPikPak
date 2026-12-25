use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeRunStatus, OrganizeUndoLeftReason,
    },
};

use super::super::OrganizeMutationOutcome;
use super::super::run::{Progress, Runner, Streak, new_request_id, reconcile_request};

impl Runner {
    // reuse-ignore: recovers an interrupted undo folder trash; recover_moves settles file move batches
    pub(super) async fn recover_undo_folder(
        &self,
        entries: &mut [OrganizeJournalEntry],
        idx: usize,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<(), DomainError> {
        if !entries[idx].undo_request {
            return self.recover_created_folder(&mut entries[idx]).await;
        }
        if !matches!(
            entries[idx].outcome,
            OrganizeEntryOutcome::Pending | OrganizeEntryOutcome::Unknown
        ) {
            return Ok(());
        }
        let Some(folder) = &entries[idx].made_folder else {
            return Err(DomainError::StorageFailed);
        };
        let confirmed = match &entries[idx].request_id {
            Some(id) => matches!(
                reconcile_request(&self.cloud, &self.session, id).await?,
                Some(OrganizeMutationOutcome::Succeeded { .. })
            ),
            None => false,
        };
        let gone = confirmed || self.cloud.entry(&self.session, folder).await?.is_none();
        let (outcome, streak) = if gone {
            (OrganizeEntryOutcome::Undone, Streak::Reset)
        } else {
            (OrganizeEntryOutcome::Moved, Streak::Hold)
        };
        self.settle(
            entries,
            idx,
            outcome,
            None,
            streak,
            OrganizeRunStatus::Undoing,
            progress,
            failures,
        )
        .await
    }

    // reuse-ignore: owns the live emptiness check and trash journal for made folders
    pub(super) async fn undo_folder_entry(
        &self,
        entries: &mut [OrganizeJournalEntry],
        idx: usize,
        progress: &mut Progress,
        failures: &mut u32,
    ) -> Result<(), DomainError> {
        if !matches!(
            entries[idx].outcome,
            OrganizeEntryOutcome::Moved | OrganizeEntryOutcome::Pending
        ) {
            return Ok(());
        }
        let Some(folder) = entries[idx].made_folder.clone() else {
            return Ok(());
        };
        let (outcome, reason, streak) = match self.cloud.list_live(&self.session, &folder).await {
            Err(DomainError::DriveNotFound) => (
                OrganizeEntryOutcome::Moved,
                Some(OrganizeUndoLeftReason::Gone),
                Streak::Hold,
            ),
            Err(DomainError::DriveInvalidResponse) => (
                OrganizeEntryOutcome::Moved,
                Some(OrganizeUndoLeftReason::NotEmpty),
                Streak::Hold,
            ),
            Err(error) => return Err(error),
            Ok(children) if !children.is_empty() => (
                OrganizeEntryOutcome::Moved,
                Some(OrganizeUndoLeftReason::NotEmpty),
                Streak::Hold,
            ),
            Ok(_) => {
                let request_id = new_request_id(&self.run.run_id, entries[idx].seq, self.now());
                entries[idx].request_id = Some(request_id.clone());
                entries[idx].outcome = OrganizeEntryOutcome::Pending;
                entries[idx].undo_request = true;
                entries[idx].updated_at = self.now();
                self.save_entry(&entries[idx]).await?;
                match self
                    .cloud
                    .trash_entry(&self.session, &request_id, &folder)
                    .await
                {
                    Ok(OrganizeMutationOutcome::Succeeded { .. }) => {
                        (OrganizeEntryOutcome::Undone, None, Streak::Reset)
                    }
                    Ok(OrganizeMutationOutcome::Failed) => (
                        OrganizeEntryOutcome::Moved,
                        Some(OrganizeUndoLeftReason::Failed),
                        Streak::Count,
                    ),
                    Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                        self.recover_undo_folder(entries, idx, progress, failures)
                            .await?;
                        if entries[idx].outcome != OrganizeEntryOutcome::Undone {
                            return Err(DomainError::OutcomeUnknown);
                        }
                        return Ok(());
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        self.settle(
            entries,
            idx,
            outcome,
            reason,
            streak,
            OrganizeRunStatus::Undoing,
            progress,
            failures,
        )
        .await
    }
}
