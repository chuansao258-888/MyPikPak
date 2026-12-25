use std::sync::Arc;

use mypikpak_domain::{
    error::DomainError,
    library::{
        OrganizeEntryOutcome, OrganizeJournalEntry, OrganizeProgressEvent, OrganizeRunStatus,
        OrganizeUndoLeft, OrganizeUndoLeftReason, OrganizeUndoResult,
    },
};
use tokio::sync::mpsc::UnboundedSender;

use super::run::{new_request_id, reconcile_request, stops_run_at_once};
use super::{OrganizeCloud, OrganizeMutationOutcome};
use crate::library::{LibraryService, LibraryStore};

async fn save_entry(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    entry: &OrganizeJournalEntry,
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let entry = entry.clone();
    crate::shared::store_call::store_call(move || store.organize_save_entry(&account, &entry)).await
}

// reuse-ignore: undo journal run update; run.rs Runner::save_run drives the active run
async fn save_run(
    store: &Arc<dyn LibraryStore>,
    account: &str,
    run_id: &str,
    status: OrganizeRunStatus,
    error_code: Option<&str>,
    finished_at: Option<i64>,
    updated_at: i64,
) -> Result<(), DomainError> {
    let store = Arc::clone(store);
    let account = account.to_owned();
    let run_id = run_id.to_owned();
    let error_code = error_code.map(str::to_owned);
    crate::shared::store_call::store_call(move || {
        store.organize_save_run(
            &account,
            &run_id,
            status,
            error_code.as_deref(),
            finished_at,
            updated_at,
        )
    })
    .await
}

fn left(entry: &OrganizeJournalEntry, reason: OrganizeUndoLeftReason) -> OrganizeUndoLeft {
    OrganizeUndoLeft {
        entry_id: entry.entry_id.clone(),
        name: entry.name.clone(),
        reason,
    }
}

impl LibraryService {
    // reuse-ignore: organizer undo entry; run.rs owns the forward run and progress emit
    pub async fn organize_undo(
        &self,
        expected: &str,
        events: Option<UnboundedSender<OrganizeProgressEvent>>,
    ) -> Result<OrganizeUndoResult, DomainError> {
        let (epoch, account) = self.account_epoch(expected)?;
        let cloud: Arc<dyn OrganizeCloud> = self.organize_state.cloud()?;
        let runs = self.store.organize_list_runs(&account)?;
        let chosen = runs
            .into_iter()
            .filter(|run| {
                matches!(
                    run.status,
                    OrganizeRunStatus::Done
                        | OrganizeRunStatus::Undoing
                        | OrganizeRunStatus::Undone
                )
            })
            .max_by(|left, right| {
                left.updated_at
                    .cmp(&right.updated_at)
                    .then_with(|| left.run_id.cmp(&right.run_id))
            });
        let Some(run) = chosen else {
            return Err(DomainError::OperationNotFound);
        };
        if run.status == OrganizeRunStatus::Undone {
            return Ok(OrganizeUndoResult::default());
        }
        let mut result = OrganizeUndoResult::default();
        let run_id = run.run_id.clone();
        let now = self.store.now_ms();
        save_run(
            &self.store,
            &account,
            &run_id,
            OrganizeRunStatus::Undoing,
            None,
            None,
            now,
        )
        .await?;
        self.refence(expected, epoch, &account)?;
        let mut entries = self.store.organize_list_entries(&account, &run_id)?;

        for position in (0..entries.len()).rev() {
            if let Err(error) = self.refence(expected, epoch, &account) {
                let _ = save_run(
                    &self.store,
                    &account,
                    &run_id,
                    OrganizeRunStatus::Stopped,
                    Some(crate::transfers::stable_code(error)),
                    None,
                    self.store.now_ms(),
                )
                .await;
                return Err(error);
            }
            if entries[position].is_folder_create {
                let entry = entries[position].clone();
                if entry.outcome != OrganizeEntryOutcome::Moved {
                    continue;
                }
                let Some(folder_id) = entry.made_folder.clone() else {
                    continue;
                };
                let live = match cloud.list_live(expected, &folder_id).await {
                    Ok(children) => children,
                    Err(DomainError::DriveNotFound) => {
                        entries[position].outcome = OrganizeEntryOutcome::Undone;
                        entries[position].updated_at = self.store.now_ms();
                        let entry = entries[position].clone();
                        save_entry(&self.store, &account, &entry).await?;
                        continue;
                    }
                    Err(_) => {
                        result
                            .left
                            .push(left(&entry, OrganizeUndoLeftReason::Failed));
                        continue;
                    }
                };
                if !live.is_empty() {
                    result
                        .left
                        .push(left(&entry, OrganizeUndoLeftReason::NotEmpty));
                    continue;
                }
                let _write = self.writes.lock().await;
                self.refence(expected, epoch, &account)?;
                let request_id =
                    new_request_id(&run_id, entries[position].seq, self.store.now_ms());
                entries[position].request_id = Some(request_id.clone());
                entries[position].outcome = OrganizeEntryOutcome::Pending;
                entries[position].updated_at = self.store.now_ms();
                let pending = entries[position].clone();
                save_entry(&self.store, &account, &pending).await?;
                let response = cloud.trash_entry(expected, &request_id, &folder_id).await;
                let outcome = match response {
                    Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                        match reconcile_request(&cloud, expected, &request_id).await {
                            Ok(Some(outcome)) => Some(outcome),
                            Ok(None) => None,
                            Err(_) => None,
                        }
                    }
                    Ok(outcome) => Some(outcome),
                    Err(error) => {
                        if stops_run_at_once(&error) {
                            let _ = save_run(
                                &self.store,
                                &account,
                                &run_id,
                                OrganizeRunStatus::Stopped,
                                Some(crate::transfers::stable_code(error)),
                                None,
                                self.store.now_ms(),
                            )
                            .await;
                            return Err(error);
                        }
                        None
                    }
                };
                match outcome {
                    Some(OrganizeMutationOutcome::Succeeded { .. }) => {
                        entries[position].outcome = OrganizeEntryOutcome::Undone;
                        entries[position].updated_at = self.store.now_ms();
                        let entry = entries[position].clone();
                        save_entry(&self.store, &account, &entry).await?;
                        result.trashed_folders = result.trashed_folders.saturating_add(1);
                    }
                    _ => {
                        entries[position].outcome = OrganizeEntryOutcome::Moved;
                        entries[position].updated_at = self.store.now_ms();
                        let entry = entries[position].clone();
                        save_entry(&self.store, &account, &entry).await?;
                        result
                            .left
                            .push(left(&entry, OrganizeUndoLeftReason::Failed));
                    }
                }
                continue;
            }
            if entries[position].outcome != OrganizeEntryOutcome::Moved {
                continue;
            }
            let entry = entries[position].clone();
            let current = match cloud.entry(expected, &entry.entry_id).await {
                Ok(current) => current,
                Err(_) => {
                    result
                        .left
                        .push(left(&entry, OrganizeUndoLeftReason::Failed));
                    continue;
                }
            };
            let Some(current) = current else {
                result.left.push(left(&entry, OrganizeUndoLeftReason::Gone));
                continue;
            };
            if current.parent_id.as_deref() != Some(entry.intended_parent.as_str()) {
                result
                    .left
                    .push(left(&entry, OrganizeUndoLeftReason::MovedAgain));
                continue;
            }
            let _write = self.writes.lock().await;
            self.refence(expected, epoch, &account)?;
            let request_id = new_request_id(&run_id, entries[position].seq, self.store.now_ms());
            entries[position].request_id = Some(request_id.clone());
            entries[position].outcome = OrganizeEntryOutcome::Pending;
            entries[position].updated_at = self.store.now_ms();
            let pending = entries[position].clone();
            save_entry(&self.store, &account, &pending).await?;
            let response = cloud
                .move_entry(expected, &request_id, &entry.entry_id, &entry.parent_before)
                .await;
            let outcome = match response {
                Ok(OrganizeMutationOutcome::Unknown) | Err(DomainError::MutationUnknown) => {
                    match reconcile_request(&cloud, expected, &request_id).await {
                        Ok(Some(outcome)) => Some(outcome),
                        Ok(None) => None,
                        Err(_) => None,
                    }
                }
                Ok(outcome) => Some(outcome),
                Err(error) => {
                    if stops_run_at_once(&error) {
                        let _ = save_run(
                            &self.store,
                            &account,
                            &run_id,
                            OrganizeRunStatus::Stopped,
                            Some(crate::transfers::stable_code(error)),
                            None,
                            self.store.now_ms(),
                        )
                        .await;
                        return Err(error);
                    }
                    None
                }
            };
            match outcome {
                Some(OrganizeMutationOutcome::Succeeded { .. }) => {
                    entries[position].outcome = OrganizeEntryOutcome::Undone;
                    entries[position].updated_at = self.store.now_ms();
                    let entry = entries[position].clone();
                    save_entry(&self.store, &account, &entry).await?;
                    result.restored = result.restored.saturating_add(1);
                }
                _ => {
                    entries[position].outcome = OrganizeEntryOutcome::Moved;
                    entries[position].updated_at = self.store.now_ms();
                    let entry = entries[position].clone();
                    save_entry(&self.store, &account, &entry).await?;
                    result
                        .left
                        .push(left(&entry, OrganizeUndoLeftReason::Failed));
                }
            }
            tokio::task::yield_now().await;
        }

        let now = self.store.now_ms();
        save_run(
            &self.store,
            &account,
            &run_id,
            OrganizeRunStatus::Undone,
            None,
            Some(now),
            now,
        )
        .await?;
        if let Some(tx) = events {
            let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
            let undone = u32::try_from(
                entries
                    .iter()
                    .filter(|entry| entry.outcome == OrganizeEntryOutcome::Undone)
                    .count(),
            )
            .unwrap_or(u32::MAX);
            let _ = tx.send(OrganizeProgressEvent {
                session_id: expected.to_owned(),
                run_id,
                seq: 1,
                status: OrganizeRunStatus::Undone,
                total,
                done: undone,
                moved: 0,
                skipped: 0,
                failed: u32::try_from(result.left.len()).unwrap_or(u32::MAX),
                error_code: None,
            });
        }
        Ok(result)
    }
}
