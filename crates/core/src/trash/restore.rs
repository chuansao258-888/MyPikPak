//! Restore trashed entries and reconcile trashed batches.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, FilterCategory, MutationOutcome,
        MutationReceiptId, SortDirection, SortField,
    },
    error::DomainError,
    trash::RestoreOutcome,
};

use crate::drive::{DriveService, ReconcileOutcome};

use crate::trash::{
    ledger::{Capture, TrashOutcome},
    views::{DISCOVERY_MAX_ITEMS, TRASH_LIST_OPERATION, TRASH_RESTORE_OPERATION},
};

use crate::trash::service::{
    ScopeState, TrashService, batch_digest, capture_from_trash, normalize_ids, trash_id_set,
    unknown_items, validate_request_id, validate_target,
};

impl TrashService {
    pub async fn restore_entries(
        &self,
        expected_session_id: &str,
        request_id: &str,
        entry_ids: Vec<EntryId>,
        target: Option<EntryId>,
    ) -> Result<RestoreOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let remote = self.raw_remote(TRASH_RESTORE_OPERATION)?;
        validate_request_id(request_id)?;
        let ids = normalize_ids(entry_ids)?;
        validate_target(&target)?;
        let digest = batch_digest("restore", &ids, target.as_ref());
        let (epoch, account, replay) =
            self.ledger_replay(expected_session_id, request_id, &digest)?;
        if let Some(TrashOutcome::Restore {
            outcome: Some(outcome),
            timed_out: false,
            ..
        }) = replay
        {
            return Ok(outcome);
        }
        if matches!(
            replay,
            Some(TrashOutcome::Restore {
                timed_out: true,
                ..
            })
        ) {
            return Err(DomainError::MutationUnknown);
        }
        let captures = capture_from_trash(remote, &account, &ids).await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
        let result = remote
            .restore_entries(&account, &ids, target.as_ref())
            .await;
        match result {
            Ok(outcome) => {
                let restored = match &outcome {
                    RestoreOutcome::Restored(results) => Some(results),
                    RestoreOutcome::OriginalParentMissing { .. } => None,
                };
                let succeeded = restored
                    .map(|results| {
                        results
                            .iter()
                            .filter(|item| item.outcome == MutationOutcome::Succeeded)
                            .count() as i64
                    })
                    .unwrap_or(0);
                let uncertain = restored.is_some_and(|results| {
                    results
                        .iter()
                        .any(|item| item.outcome == MutationOutcome::Unknown)
                });
                let settled = self.settle(
                    expected_session_id,
                    epoch,
                    request_id,
                    digest,
                    TrashOutcome::Restore {
                        target: target.clone(),
                        outcome: Some(outcome.clone()),
                        timed_out: false,
                    },
                    captures,
                    move |scope| {
                        if uncertain {
                            scope.bump();
                        } else {
                            scope.apply_delta(-succeeded);
                            if succeeded > 0 {
                                scope.rotate();
                            }
                        }
                    },
                )?;
                match settled {
                    TrashOutcome::Restore {
                        outcome: Some(outcome),
                        ..
                    } => Ok(outcome),
                    _ => unreachable!("restore settlement returns its own outcome"),
                }
            }
            Err(DomainError::MutationUnknown) => {
                let results = unknown_items(&ids, &captures);
                self.settle(
                    expected_session_id,
                    epoch,
                    request_id,
                    digest,
                    TrashOutcome::Restore {
                        target: target.clone(),
                        outcome: Some(RestoreOutcome::Restored(results)),
                        timed_out: true,
                    },
                    captures,
                    ScopeState::bump,
                )?;
                Err(DomainError::MutationUnknown)
            }
            Err(other) => {
                self.session
                    .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
                Err(other)
            }
        }
    }

    pub async fn reconcile(
        &self,
        expected_session_id: &str,
        receipt: &MutationReceiptId,
    ) -> Result<ReconcileOutcome, DomainError> {
        let _write = self.write_gate.lock().await;
        let (session_part, number) = receipt
            .0
            .rsplit_once(':')
            .ok_or(DomainError::InvalidInput)?;
        number
            .parse::<u64>()
            .map_err(|_| DomainError::InvalidInput)?;
        if session_part != expected_session_id || session_part.is_empty() {
            return Err(DomainError::OperationNotFound);
        }
        let (epoch, account, outcome, captures) =
            self.session
                .with_committed_account(expected_session_id, None, |epoch, account| {
                    let mut ledger = crate::shared::sync::lock(&self.ledger);
                    ledger.select_session(expected_session_id);
                    let (outcome, captures) = ledger
                        .reconcile_entry(receipt)
                        .ok_or(DomainError::OperationNotFound)?;
                    Ok((epoch, account.clone(), outcome, captures))
                })?;
        let remote_list = self.raw_remote(TRASH_LIST_OPERATION)?;
        let observed = async {
            let trash_ids = trash_id_set(remote_list, &account).await?;
            let result = reobserve(
                &self.drive,
                expected_session_id,
                &trash_ids,
                &outcome,
                &captures,
            )
            .await?;
            Ok((result, trash_ids))
        }
        .await;
        self.session
            .with_committed_account(expected_session_id, Some(epoch), |_, _| {
                let (reobserved, trash_ids) = observed?;
                let mut ledger = crate::shared::sync::lock(&self.ledger);
                ledger.select_session(expected_session_id);
                if let Some(entry) = ledger.reconcile_entry_mut(receipt) {
                    let updated = match &reobserved {
                        ReconcileOutcome::Resolved { results }
                        | ReconcileOutcome::Unresolved { results } => results,
                    };
                    match &mut entry.outcome {
                        TrashOutcome::Remove { results, .. }
                        | TrashOutcome::Purge { results, .. }
                        | TrashOutcome::Restore {
                            outcome: Some(RestoreOutcome::Restored(results)),
                            ..
                        } => *results = updated.clone(),
                        _ => {}
                    }
                }
                let mut scope = crate::shared::sync::lock(&self.scope);
                scope.select_session(expected_session_id);
                let count = trash_ids.len() as u64;
                if scope.discovered.is_some_and(|previous| previous != count)
                    || scope
                        .discovered_ids
                        .as_deref()
                        .is_some_and(|previous| previous != &trash_ids)
                {
                    scope.bump();
                }
                scope.note_discovered(count);
                scope.discovered_ids = Some(Arc::new(trash_ids));
                Ok(reobserved)
            })
    }

    pub fn pending_receipt(
        &self,
        expected_session_id: &str,
        key: &str,
    ) -> Result<MutationReceiptId, DomainError> {
        if key.trim().is_empty() {
            return Err(DomainError::InvalidInput);
        }
        self.session
            .with_committed_account(expected_session_id, None, |_, _| {
                let mut ledger = crate::shared::sync::lock(&self.ledger);
                ledger.select_session(expected_session_id);
                ledger
                    .receipt_for(key)
                    .cloned()
                    .ok_or(DomainError::OperationNotFound)
            })
    }
}

pub(in crate::trash) async fn reobserve(
    drive: &DriveService,
    expected_session_id: &str,
    trash_ids: &HashSet<String>,
    outcome: &TrashOutcome,
    captures: &HashMap<EntryId, Capture>,
) -> Result<ReconcileOutcome, DomainError> {
    match outcome {
        TrashOutcome::Remove { results, .. } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Succeeded;
                } else if drive
                    .get_entry(expected_session_id, &item.entry_id)
                    .await
                    .is_ok()
                {
                    item.outcome = MutationOutcome::Failed;
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Restore {
            target,
            outcome: Some(RestoreOutcome::Restored(results)),
            ..
        } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Failed;
                    continue;
                }
                if let Ok(detail) = drive.get_entry(expected_session_id, &item.entry_id).await {
                    item.outcome = MutationOutcome::Succeeded;
                    if let Some(capture) = captures.get(&item.entry_id)
                        && detail.entry.name != capture.name
                    {
                        item.final_name = Some(detail.entry.name);
                    }
                    continue;
                }
                if let Some(target_id) = target {
                    let entries = walk_target(drive, expected_session_id, Some(target_id)).await?;
                    if let Some(found) = entries.iter().find(|entry| entry.id == item.entry_id) {
                        item.outcome = MutationOutcome::Succeeded;
                        item.final_name = (found.name != item.name).then(|| found.name.clone());
                    }
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Restore { .. } => Ok(ReconcileOutcome::Resolved {
            results: Vec::new(),
        }),
        TrashOutcome::Purge { results, .. } => {
            let mut updated = results.clone();
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if trash_ids.contains(item.entry_id.0.as_str()) {
                    item.outcome = MutationOutcome::Failed;
                } else if matches!(
                    drive.get_entry(expected_session_id, &item.entry_id).await,
                    Err(DomainError::DriveNotFound)
                ) {
                    item.outcome = MutationOutcome::Succeeded;
                }
            }
            Ok(finish_batch(updated))
        }
        TrashOutcome::Empty => {
            if trash_ids.is_empty() {
                Ok(ReconcileOutcome::Resolved {
                    results: Vec::new(),
                })
            } else {
                Ok(ReconcileOutcome::Unresolved {
                    results: Vec::new(),
                })
            }
        }
    }
}

pub(in crate::trash) fn finish_batch(mut updated: Vec<BatchItemResult>) -> ReconcileOutcome {
    for item in &mut updated {
        if item.outcome != MutationOutcome::Unknown {
            item.receipt = None;
        }
    }
    let any_unknown = updated
        .iter()
        .any(|item| item.outcome == MutationOutcome::Unknown);
    if any_unknown {
        ReconcileOutcome::Unresolved { results: updated }
    } else {
        ReconcileOutcome::Resolved { results: updated }
    }
}

pub(in crate::trash) async fn walk_target(
    drive: &DriveService,
    expected_session_id: &str,
    target: Option<&EntryId>,
) -> Result<Vec<DriveEntry>, DomainError> {
    let mut query = DriveListQuery {
        parent_id: target.cloned(),
        cursor: None,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
    };
    let mut all = Vec::new();
    let mut seen = HashSet::new();
    loop {
        let page = drive
            .list_directory(expected_session_id, query.clone())
            .await?;
        all.extend(page.items);
        match page.next_cursor {
            Some(cursor) if all.len() < DISCOVERY_MAX_ITEMS && seen.insert(cursor.clone()) => {
                query.cursor = Some(cursor);
            }
            _ => return Ok(all),
        }
    }
}
