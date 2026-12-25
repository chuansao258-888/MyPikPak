mod files;
mod folder;
use super::OrganizeCloud;
use super::run::Direction;
use crate::library::LibraryService;
use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRunStatus,
        OrganizeUndoLeft, OrganizeUndoResult,
    },
};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
pub(super) fn undo_result(entries: &[OrganizeJournalEntry]) -> OrganizeUndoResult {
    let mut result = OrganizeUndoResult::default();
    for entry in entries {
        if entry.outcome == OrganizeEntryOutcome::Undone {
            if entry.is_folder_create {
                result.trashed_folders = result.trashed_folders.saturating_add(1);
            } else {
                result.restored = result.restored.saturating_add(1);
            }
        }
        if let Some(reason) = entry.undo_left_reason {
            result.left_total = result.left_total.saturating_add(1);
            if result.left.len() < crate::limits::LIBRARY_ORGANIZE_STATUS_ITEMS_MAX {
                result.left.push(OrganizeUndoLeft {
                    entry_id: entry.entry_id.clone(),
                    name: entry.name.clone(),
                    reason,
                });
            }
        }
    }
    result
}

impl LibraryService {
    // reuse-ignore: organizer undo entry; run.rs owns the forward run and progress emit
    pub async fn organize_undo(
        self: &Arc<Self>,
        expected: &str,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<String, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud: Arc<dyn OrganizeCloud> = self.organize_state.cloud()?;
        let _gate = self.organize_state.start_gate().await;
        let Some(run) = self.latest_run(&account)? else {
            return Err(DomainError::OperationNotFound);
        };
        if run.status == OrganizeRunStatus::Undone {
            return Ok(run.run_id);
        }
        let run_id = run.run_id.clone();
        let store_entries = Arc::clone(&self.store);
        let account_entries = account.clone();
        let run_entries = run_id.clone();
        let entries = crate::shared::store_call::store_call(move || {
            store_entries.organize_list_entries(&account_entries, &run_entries)
        })
        .await?;
        if self.organize_state.active_run(expected).is_some() {
            return Err(DomainError::RequestConflict);
        }
        let active = self.organize_state.claim_active(expected, &run_id)?;
        self.save_and_spawn_run(
            expected,
            epoch,
            &account,
            &run_id,
            OrganizeRunStatus::Undoing,
            cloud,
            active,
            events,
            Direction::Undo,
            Some((run, entries)),
        )
        .await
    }
}
