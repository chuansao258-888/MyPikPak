use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, EntryKind, FilterCategory,
        MutationOutcome, SortDirection, SortField, numbered_name,
    },
    error::DomainError,
    session::AccountScope,
};

use crate::drive::{
    DriveRemote, DriveService,
    ledger::{BatchKind, LedgerEntry, LedgerOutcome},
};

use crate::limits::RECONCILE_WALK_MAX;
pub use crate::limits::WRITE_BATCH_MAX;

#[derive(Clone, Debug)]
pub(in crate::drive) struct Capture {
    pub(super) name: String,
    pub(super) parent: Option<EntryId>,
    pub(super) kind: EntryKind,
}

pub(super) fn validate_request_id(request_id: &str) -> Result<(), DomainError> {
    if request_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(super) fn validate_name(name: &str) -> Result<(), DomainError> {
    if name.trim().is_empty()
        || matches!(name.trim(), "." | "..")
        || name
            .chars()
            .any(|c| c.is_control() || c == '/' || c == '\\')
    {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(super) fn validate_target(target: &Option<EntryId>) -> Result<(), DomainError> {
    if target.as_ref().is_some_and(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

pub(super) fn normalize_ids(ids: Vec<EntryId>) -> Result<Vec<EntryId>, DomainError> {
    if ids.iter().any(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    let mut seen = HashSet::new();
    let mut deduped = Vec::with_capacity(ids.len());
    for id in ids {
        if seen.insert(id.0.clone()) {
            deduped.push(id);
        }
    }
    if deduped.is_empty() || deduped.len() > WRITE_BATCH_MAX {
        return Err(DomainError::InvalidInput);
    }
    Ok(deduped)
}

pub(super) fn batch_digest(
    prefix: &str,
    ids: &[EntryId],
    target: Option<&EntryId>,
    starred: Option<bool>,
) -> String {
    let mut sorted: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    sorted.sort_unstable();
    format!("{prefix}:{:?}", (sorted, target, starred))
}

pub(super) fn unknown_items(
    ids: &[EntryId],
    captures: &HashMap<EntryId, Capture>,
) -> Vec<BatchItemResult> {
    ids.iter()
        .map(|id| BatchItemResult {
            entry_id: id.clone(),
            name: captures
                .get(id)
                .map(|capture| capture.name.clone())
                .unwrap_or_default(),
            outcome: MutationOutcome::Unknown,
            final_name: None,
            code: None,
            receipt: None,
        })
        .collect()
}

pub(super) fn parent_of(detail: &mypikpak_domain::drive::DriveEntryDetail) -> Option<EntryId> {
    detail
        .location_path
        .last()
        .and_then(|ancestor| ancestor.id.clone())
}

pub(super) async fn capture_entries(
    remote: &dyn DriveRemote,
    account: &AccountScope,
    ids: &[EntryId],
) -> HashMap<EntryId, Capture> {
    let mut captures = HashMap::new();
    for id in ids {
        if let Ok(detail) = remote.get_entry(account, id).await {
            captures.insert(
                id.clone(),
                Capture {
                    parent: parent_of(&detail),
                    name: detail.entry.name,
                    kind: detail.entry.kind,
                },
            );
        }
    }
    captures
}

/// LIB-B44: the same capture with the light read (one request per entry).
// reuse-ignore: light-read capture loop calling entry_head; DriveEntryHead is its DTO
pub(super) async fn capture_heads(
    remote: &dyn DriveRemote,
    account: &AccountScope,
    ids: &[EntryId],
) -> HashMap<EntryId, Capture> {
    let mut captures = HashMap::new();
    for id in ids {
        if let Ok(head) = remote.entry_head(account, id).await {
            captures.insert(
                id.clone(),
                Capture {
                    parent: head.parent_id,
                    name: head.name,
                    kind: head.kind,
                },
            );
        }
    }
    captures
}

pub(super) async fn walk_list(
    remote: &dyn DriveRemote,
    account: &AccountScope,
    base: DriveListQuery,
) -> Result<Vec<DriveEntry>, DomainError> {
    let mut all = Vec::new();
    let mut query = base;
    let mut seen = HashSet::new();
    loop {
        let page = remote.list_directory(account, &query).await?;
        all.extend(page.items);
        match page.next_cursor {
            Some(cursor) if all.len() < RECONCILE_WALK_MAX => {
                if !seen.insert(cursor.clone()) {
                    return Err(DomainError::DriveInvalidResponse);
                }
                query.cursor = Some(cursor);
            }
            _ => return Ok(all),
        }
    }
}

pub(super) fn numbered_candidates(name: &str, kind: EntryKind, max: usize) -> Vec<String> {
    let numbered = (1..=max as u64).map(|n| numbered_name(name, kind == EntryKind::File, n));
    std::iter::once(name.to_owned()).chain(numbered).collect()
}

pub(super) fn list_query(parent: Option<&EntryId>) -> DriveListQuery {
    DriveListQuery {
        parent_id: parent.cloned(),
        cursor: None,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn settle_batch(
    service: &DriveService,
    expected_session_id: &str,
    epoch: u64,
    request_id: &str,
    digest: String,
    kind: BatchKind,
    captures: HashMap<EntryId, Capture>,
    mut results: Vec<BatchItemResult>,
    timed_out: bool,
) -> Result<Vec<BatchItemResult>, DomainError> {
    crate::shared::write_ledger::settle_in_session(
        &service.session,
        expected_session_id,
        epoch,
        &service.ledger,
        |ledger, receipt| {
            for item in &mut results {
                // PV-18: batch wire responses carry no names; never settle on
                // a blank display name when the pre-write capture has one.
                if item.name.is_empty()
                    && let Some(capture) = captures.get(&item.entry_id)
                {
                    item.name = capture.name.clone();
                }
                if item.outcome == MutationOutcome::Unknown {
                    item.receipt = Some(receipt.clone());
                }
            }
            ledger.record(
                request_id,
                LedgerEntry {
                    digest,
                    receipt,
                    outcome: LedgerOutcome::Batch {
                        kind,
                        results: results.clone(),
                        timed_out,
                    },
                    captures,
                },
            );
            if timed_out {
                Err(DomainError::MutationUnknown)
            } else {
                Ok(results)
            }
        },
    )
}

pub(super) type BatchReplay = (u64, AccountScope, Option<(Vec<BatchItemResult>, bool)>);

// reuse-ignore: drive-side adapter over shared::write_ledger::replay (binds DriveService ledger + batch receipt type)
pub(super) fn replay_entry(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    digest: &str,
) -> Result<(u64, AccountScope, Option<LedgerOutcome>), DomainError> {
    crate::shared::write_ledger::replay(
        &service.session,
        expected_session_id,
        &service.ledger,
        request_id,
        digest,
    )
}

pub(super) fn batch_replay(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    digest: &str,
) -> Result<BatchReplay, DomainError> {
    let (epoch, account, replay) = replay_entry(service, expected_session_id, request_id, digest)?;
    let replay = match replay {
        Some(LedgerOutcome::Batch {
            results, timed_out, ..
        }) => Some((results, timed_out)),
        Some(_) => return Err(DomainError::RequestConflict),
        None => None,
    };
    Ok((epoch, account, replay))
}

pub(super) fn begin_batch(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    digest: &str,
) -> Result<(u64, AccountScope, Option<Vec<BatchItemResult>>), DomainError> {
    let (epoch, account, replay) = batch_replay(service, expected_session_id, request_id, digest)?;
    let replay = match replay {
        Some((_, true)) => return Err(DomainError::MutationUnknown),
        Some((results, false)) => Some(results),
        None => None,
    };
    Ok((epoch, account, replay))
}

pub(super) fn fence_epoch(
    service: &DriveService,
    expected_session_id: &str,
    epoch: u64,
) -> Result<(), DomainError> {
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))
}

pub(super) fn fenced_response<T>(
    service: &DriveService,
    expected_session_id: &str,
    epoch: u64,
    result: Result<T, DomainError>,
) -> Result<Option<T>, DomainError> {
    match result {
        Ok(response) => Ok(Some(response)),
        Err(DomainError::MutationUnknown) => Ok(None),
        Err(other) => {
            fence_epoch(service, expected_session_id, epoch)?;
            Err(other)
        }
    }
}

// reuse-ignore: single-entry settle vs trash ledger replay; different responsibilities and both delegate to shared::write_ledger
#[allow(clippy::too_many_arguments)]
pub(super) fn settle_entry<T>(
    service: &DriveService,
    expected_session_id: &str,
    epoch: u64,
    request_id: &str,
    digest: String,
    outcome: LedgerOutcome,
    response: Option<T>,
) -> Result<T, DomainError> {
    crate::shared::write_ledger::settle_in_session(
        &service.session,
        expected_session_id,
        epoch,
        &service.ledger,
        |ledger, receipt| {
            ledger.record(
                request_id,
                LedgerEntry {
                    digest,
                    receipt,
                    outcome,
                    captures: HashMap::new(),
                },
            );
            response.ok_or(DomainError::MutationUnknown)
        },
    )
}
