use std::collections::HashMap;

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveListQuery, EntryId, FilterCategory, MutationOutcome,
        MutationReceiptId, SortDirection, SortField,
    },
    error::DomainError,
    session::AccountScope,
};

use crate::drive::{
    DriveRemote, DriveService, GET_OPERATION, LIST_OPERATION,
    ledger::{BatchKind, LedgerOutcome},
};

use super::common::{
    Capture, list_query, numbered_candidates, parent_of, validate_request_id, walk_list,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Resolved { results: Vec<BatchItemResult> },
    Unresolved { results: Vec<BatchItemResult> },
}

fn rate_limit_code(error: &DomainError) -> Option<String> {
    match error {
        DomainError::RateLimited => Some("rate_limited".to_owned()),
        DomainError::RateLimitedFor(ms) => Some(format!("rate_limited:{ms}")),
        _ => None,
    }
}

fn is_rate_limit_code(code: &str) -> bool {
    code == "rate_limited" || code.starts_with("rate_limited:")
}

/// Parses a rate-limit marker attached to a batch item by poll or move reconcile.
pub fn batch_rate_limit(results: &[BatchItemResult]) -> Option<DomainError> {
    results
        .iter()
        .filter_map(|item| item.code.as_deref())
        .find(|code| is_rate_limit_code(code))
        .map(|code| {
            code.strip_prefix("rate_limited:")
                .and_then(|ms| ms.parse().ok())
                .map_or(DomainError::RateLimited, DomainError::RateLimitedFor)
        })
}

pub(in crate::drive) async fn reconcile(
    service: &DriveService,
    expected_session_id: &str,
    receipt: &MutationReceiptId,
) -> Result<ReconcileOutcome, DomainError> {
    let _write = service.write_gate.lock().await;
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
        service
            .session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                crate::shared::sync::lock(&service.ledger).select_session(expected_session_id);
                let (outcome, captures) = crate::shared::sync::lock(&service.ledger)
                    .reconcile_entry(receipt)
                    .ok_or(DomainError::OperationNotFound)?;
                Ok((epoch, account.clone(), outcome, captures))
            })?;
    let remote_get = service.raw_remote(GET_OPERATION)?;
    let remote_list = service.raw_remote(LIST_OPERATION)?;
    let reobserved = reobserve(remote_get, remote_list, &account, &outcome, &captures).await;
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| {
            let reobserved = reobserved?;
            let mut ledger = crate::shared::sync::lock(&service.ledger);
            ledger.select_session(expected_session_id);
            if let Some(entry) = ledger.reconcile_entry_mut(receipt)
                && let LedgerOutcome::Batch { results, .. } = &mut entry.outcome
            {
                let updated = match &reobserved {
                    ReconcileOutcome::Resolved { results } => results,
                    ReconcileOutcome::Unresolved { results } => results,
                };
                *results = updated.clone();
            }
            Ok(reobserved)
        })
}

async fn reobserve(
    remote_get: &dyn DriveRemote,
    remote_list: &dyn DriveRemote,
    account: &AccountScope,
    outcome: &LedgerOutcome,
    captures: &HashMap<EntryId, Capture>,
) -> Result<ReconcileOutcome, DomainError> {
    match outcome {
        LedgerOutcome::Create { parent, name, .. } => {
            let entries = walk_list(
                remote_list,
                account,
                DriveListQuery {
                    parent_id: parent.clone(),
                    cursor: None,
                    filter_category: FilterCategory::Folder,
                    sort_field: SortField::Name,
                    sort_direction: SortDirection::Asc,
                    folders_first: true,
                },
            )
            .await?;
            match entries.into_iter().find(|entry| &entry.name == name) {
                Some(found) => Ok(ReconcileOutcome::Resolved {
                    results: vec![BatchItemResult {
                        entry_id: found.id,
                        name: name.clone(),
                        outcome: MutationOutcome::Succeeded,
                        final_name: Some(found.name),
                        code: None,
                        receipt: None,
                    }],
                }),
                None => Ok(ReconcileOutcome::Resolved {
                    results: vec![BatchItemResult {
                        entry_id: EntryId(name.clone()),
                        name: name.clone(),
                        outcome: MutationOutcome::Failed,
                        final_name: None,
                        code: None,
                        receipt: None,
                    }],
                }),
            }
        }
        LedgerOutcome::Rename { id, new_name, .. } => {
            match remote_get.get_entry(account, id).await {
                Ok(detail) if &detail.entry.name == new_name => Ok(ReconcileOutcome::Resolved {
                    results: vec![BatchItemResult {
                        entry_id: id.clone(),
                        name: new_name.clone(),
                        outcome: MutationOutcome::Succeeded,
                        final_name: None,
                        code: None,
                        receipt: None,
                    }],
                }),
                Ok(_) => Ok(ReconcileOutcome::Resolved {
                    results: vec![BatchItemResult {
                        entry_id: id.clone(),
                        name: new_name.clone(),
                        outcome: MutationOutcome::Failed,
                        final_name: None,
                        code: None,
                        receipt: None,
                    }],
                }),
                Err(_) => Ok(ReconcileOutcome::Unresolved {
                    results: Vec::new(),
                }),
            }
        }
        LedgerOutcome::Batch { kind, results, .. } => {
            let mut updated = results.clone();
            if let BatchKind::Copy {
                target,
                before: Some(before),
            } = kind
            {
                let entries = walk_list(remote_list, account, list_query(target.as_ref())).await?;
                let entries: Vec<_> = entries
                    .into_iter()
                    .filter(|entry| !before.contains(&entry.id))
                    .collect();
                let mut claims: HashMap<EntryId, usize> = HashMap::new();
                let mut possible = Vec::with_capacity(updated.len());
                for item in &updated {
                    let choices = if item.outcome == MutationOutcome::Unknown
                        && let Some(capture) = captures.get(&item.entry_id)
                        && let Ok(detail) = remote_get.get_entry(account, &item.entry_id).await
                        && parent_of(&detail) == capture.parent
                    {
                        let candidates = numbered_candidates(
                            &capture.name,
                            capture.kind,
                            before.len() + entries.len() + 1,
                        );
                        let matching: Vec<_> = entries
                            .iter()
                            .filter(|entry| {
                                entry.kind == capture.kind && candidates.contains(&entry.name)
                            })
                            .collect();
                        for found in &matching {
                            *claims.entry(found.id.clone()).or_default() += 1;
                        }
                        Some(matching)
                    } else {
                        None
                    };
                    possible.push(choices);
                }
                for (item, matching) in updated.iter_mut().zip(possible) {
                    match matching.as_deref() {
                        Some([]) => item.outcome = MutationOutcome::Failed,
                        Some([found]) if claims[&found.id] == 1 => {
                            item.outcome = MutationOutcome::Succeeded;
                            item.final_name = (found.name != item.name).then(|| found.name.clone());
                        }
                        _ => {}
                    }
                }
            }
            let mut rate_limit: Option<String> = None;
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    continue;
                }
                if let Some(code) = &rate_limit {
                    item.code = Some(code.clone());
                    continue;
                }
                let capture = captures.get(&item.entry_id);
                match kind {
                    BatchKind::Star { starred } => {
                        if let Ok(detail) = remote_get.get_entry(account, &item.entry_id).await {
                            item.outcome = if detail.entry.starred == *starred {
                                MutationOutcome::Succeeded
                            } else {
                                MutationOutcome::Failed
                            };
                        }
                    }
                    BatchKind::Move { target } => {
                        if item.code.as_deref().is_some_and(is_rate_limit_code) {
                            item.code = None;
                        }
                        match remote_get.get_entry(account, &item.entry_id).await {
                            Ok(detail) => {
                                let current_parent = parent_of(&detail);
                                if current_parent.as_ref() == target.as_ref() {
                                    item.outcome = MutationOutcome::Succeeded;
                                    item.code = None;
                                    if capture
                                        .is_some_and(|capture| detail.entry.name != capture.name)
                                    {
                                        item.final_name = Some(detail.entry.name);
                                    }
                                } else if capture.is_some_and(|capture| {
                                    current_parent.as_ref() == capture.parent.as_ref()
                                }) {
                                    item.outcome = MutationOutcome::Failed;
                                    item.code = None;
                                }
                            }
                            Err(error) => {
                                if let Some(code) = rate_limit_code(&error) {
                                    item.code = Some(code.clone());
                                    rate_limit = Some(code);
                                }
                            }
                        }
                    }
                    BatchKind::Copy { .. } => {}
                }
            }
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
                    item.receipt = None;
                }
            }
            let any_unknown = updated
                .iter()
                .any(|item| item.outcome == MutationOutcome::Unknown);
            if any_unknown {
                Ok(ReconcileOutcome::Unresolved { results: updated })
            } else {
                Ok(ReconcileOutcome::Resolved { results: updated })
            }
        }
    }
}

pub(in crate::drive) async fn pending_receipt(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
) -> Result<MutationReceiptId, DomainError> {
    validate_request_id(request_id)?;
    service
        .session
        .with_committed_account(expected_session_id, None, |_, _| {
            let mut ledger = crate::shared::sync::lock(&service.ledger);
            ledger.select_session(expected_session_id);
            ledger
                .receipt_for(request_id)
                .cloned()
                .ok_or(DomainError::OperationNotFound)
        })
}
