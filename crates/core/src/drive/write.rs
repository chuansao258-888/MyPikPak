use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{
        BatchItemResult, DriveEntry, DriveListQuery, EntryId, EntryKind, FilterCategory,
        FolderCreateOutcome, MutationOutcome, MutationReceiptId, RenameOutcome, SortDirection,
        SortField,
    },
    error::DomainError,
    session::AccountScope,
};

use super::{
    COPY_OPERATION, CREATE_FOLDER_OPERATION, DriveRemote, DriveService, GET_OPERATION,
    LIST_OPERATION, MOVE_OPERATION, RENAME_OPERATION, STAR_OPERATION,
    ledger::{BatchKind, LedgerEntry, LedgerOutcome},
};

pub const WRITE_BATCH_MAX: usize = 128;
const RECONCILE_WALK_MAX: usize = 10_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReconcileOutcome {
    Resolved { results: Vec<BatchItemResult> },
    Unresolved { results: Vec<BatchItemResult> },
}

#[derive(Clone, Debug)]
pub(super) struct Capture {
    name: String,
    parent: Option<EntryId>,
    kind: EntryKind,
}

fn validate_request_id(request_id: &str) -> Result<(), DomainError> {
    if request_id.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

fn validate_name(name: &str) -> Result<(), DomainError> {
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

fn validate_target(target: &Option<EntryId>) -> Result<(), DomainError> {
    if target.as_ref().is_some_and(|id| id.0.trim().is_empty()) {
        return Err(DomainError::InvalidInput);
    }
    Ok(())
}

fn normalize_ids(ids: Vec<EntryId>) -> Result<Vec<EntryId>, DomainError> {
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

fn create_digest(parent: &Option<EntryId>, name: &str) -> String {
    format!("create:{:?}", (parent, name))
}

fn rename_digest(id: &EntryId, new_name: &str) -> String {
    format!("rename:{:?}", (id, new_name))
}

fn batch_digest(
    prefix: &str,
    ids: &[EntryId],
    target: Option<&EntryId>,
    starred: Option<bool>,
) -> String {
    let mut sorted: Vec<&str> = ids.iter().map(|id| id.0.as_str()).collect();
    sorted.sort_unstable();
    format!("{prefix}:{:?}", (sorted, target, starred))
}

fn unknown_items(ids: &[EntryId], captures: &HashMap<EntryId, Capture>) -> Vec<BatchItemResult> {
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

fn parent_of(detail: &mypikpak_domain::drive::DriveEntryDetail) -> Option<EntryId> {
    detail
        .location_path
        .last()
        .and_then(|ancestor| ancestor.id.clone())
}

async fn capture_entries(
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

async fn walk_list(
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

fn numbered_candidates(name: &str, kind: EntryKind, max: usize) -> Vec<String> {
    let mut candidates = vec![name.to_owned()];
    for n in 1..=max {
        let candidate = if kind == EntryKind::File {
            match name.rfind('.').filter(|&dot| dot > 0) {
                Some(dot) => format!("{}({}){}", &name[..dot], n, &name[dot..]),
                None => format!("{}({})", name, n),
            }
        } else {
            format!("{}({})", name, n)
        };
        candidates.push(candidate);
    }
    candidates
}

fn list_query(parent: Option<&EntryId>) -> DriveListQuery {
    DriveListQuery {
        parent_id: parent.cloned(),
        cursor: None,
        filter_category: FilterCategory::All,
        sort_field: SortField::Name,
        sort_direction: SortDirection::Asc,
        folders_first: true,
    }
}

pub(super) async fn create_folder(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    parent: Option<EntryId>,
    name: String,
) -> Result<FolderCreateOutcome, DomainError> {
    let remote = service.raw_remote(CREATE_FOLDER_OPERATION)?;
    validate_request_id(request_id)?;
    validate_name(&name)?;
    let name = name.trim().to_owned();
    validate_target(&parent)?;
    let _write = service.write_gate.lock().await;
    let digest = create_digest(&parent, &name);
    let (epoch, account, replay) =
        service
            .session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                let mut ledger = service.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                let replay = match ledger.lookup(request_id) {
                    Some(entry) if entry.digest != digest => {
                        return Err(DomainError::RequestConflict);
                    }
                    Some(entry) => Some(entry.outcome.clone()),
                    None => None,
                };
                Ok((epoch, account.clone(), replay))
            })?;
    if let Some(LedgerOutcome::Create {
        response: Some(response),
        ..
    }) = replay
    {
        return Ok(response);
    }
    if matches!(replay, Some(LedgerOutcome::Create { response: None, .. })) {
        return Err(DomainError::MutationUnknown);
    }
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let response = match remote.create_folder(&account, parent.as_ref(), &name).await {
        Ok(response) => Some(response),
        Err(DomainError::MutationUnknown) => None,
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| {
            let mut ledger = service.ledger.lock().unwrap();
            ledger.select_session(expected_session_id);
            let receipt = ledger.fresh_receipt();
            ledger.record(
                request_id,
                LedgerEntry {
                    digest,
                    receipt,
                    outcome: LedgerOutcome::Create {
                        parent,
                        name,
                        response: response.clone(),
                    },
                    captures: HashMap::new(),
                },
            );
            match response {
                Some(response) => Ok(response),
                None => Err(DomainError::MutationUnknown),
            }
        })
}

pub(super) async fn rename_entry(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    id: EntryId,
    new_name: String,
) -> Result<RenameOutcome, DomainError> {
    let remote = service.raw_remote(RENAME_OPERATION)?;
    validate_request_id(request_id)?;
    validate_name(&new_name)?;
    let new_name = new_name.trim().to_owned();
    if id.0.trim().is_empty() {
        return Err(DomainError::InvalidInput);
    }
    let _write = service.write_gate.lock().await;
    let digest = rename_digest(&id, &new_name);
    let (epoch, account, replay) =
        service
            .session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                let mut ledger = service.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                let replay = match ledger.lookup(request_id) {
                    Some(entry) if entry.digest != digest => {
                        return Err(DomainError::RequestConflict);
                    }
                    Some(entry) => Some(entry.outcome.clone()),
                    None => None,
                };
                Ok((epoch, account.clone(), replay))
            })?;
    if let Some(LedgerOutcome::Rename {
        response: Some(response),
        ..
    }) = replay
    {
        return Ok(response);
    }
    if matches!(replay, Some(LedgerOutcome::Rename { response: None, .. })) {
        return Err(DomainError::MutationUnknown);
    }
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let response = match remote.rename_entry(&account, &id, &new_name).await {
        Ok(response) => Some(response),
        Err(DomainError::MutationUnknown) => None,
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| {
            let mut ledger = service.ledger.lock().unwrap();
            ledger.select_session(expected_session_id);
            let receipt = ledger.fresh_receipt();
            ledger.record(
                request_id,
                LedgerEntry {
                    digest,
                    receipt,
                    outcome: LedgerOutcome::Rename {
                        id,
                        new_name,
                        response: response.clone(),
                    },
                    captures: HashMap::new(),
                },
            );
            match response {
                Some(response) => Ok(response),
                None => Err(DomainError::MutationUnknown),
            }
        })
}

pub(super) async fn set_starred(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    entry_ids: Vec<EntryId>,
    starred: bool,
) -> Result<Vec<BatchItemResult>, DomainError> {
    let remote = service.raw_remote(STAR_OPERATION)?;
    validate_request_id(request_id)?;
    let ids = normalize_ids(entry_ids)?;
    let _write = service.write_gate.lock().await;
    let digest = batch_digest("star", &ids, None, Some(starred));
    let (epoch, account, replay) =
        service
            .session
            .with_committed_account(expected_session_id, None, |epoch, account| {
                let mut ledger = service.ledger.lock().unwrap();
                ledger.select_session(expected_session_id);
                let replay = match ledger.lookup(request_id) {
                    Some(entry) if entry.digest != digest => {
                        return Err(DomainError::RequestConflict);
                    }
                    Some(LedgerEntry {
                        outcome:
                            LedgerOutcome::Batch {
                                results, timed_out, ..
                            },
                        ..
                    }) => Some((results.clone(), *timed_out)),
                    Some(_) => return Err(DomainError::RequestConflict),
                    None => None,
                };
                Ok((epoch, account.clone(), replay))
            })?;
    if let Some((results, timed_out)) = replay {
        return if timed_out {
            Err(DomainError::MutationUnknown)
        } else {
            Ok(results)
        };
    }
    let captures = capture_entries(remote, &account, &ids).await;
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let result = remote.set_starred(&account, &ids, starred).await;
    let (results, timed_out) = match result {
        Ok(results) => (results, false),
        Err(DomainError::MutationUnknown) => (unknown_items(&ids, &captures), true),
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    settle_batch(
        service,
        expected_session_id,
        epoch,
        request_id,
        digest,
        BatchKind::Star { starred },
        captures,
        results,
        timed_out,
    )
}

pub(super) async fn move_entries(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    entry_ids: Vec<EntryId>,
    target: Option<EntryId>,
) -> Result<Vec<BatchItemResult>, DomainError> {
    let remote = service.raw_remote(MOVE_OPERATION)?;
    validate_request_id(request_id)?;
    let ids = normalize_ids(entry_ids)?;
    validate_target(&target)?;
    let _write = service.write_gate.lock().await;
    let digest = batch_digest("move", &ids, target.as_ref(), None);
    let (epoch, account, replay) = batch_replay(service, expected_session_id, request_id, &digest)?;
    if let Some((results, timed_out)) = replay {
        return if timed_out {
            Err(DomainError::MutationUnknown)
        } else {
            Ok(results)
        };
    }
    if let Some(target_id) = &target {
        if ids.iter().any(|id| id == target_id) {
            return Err(DomainError::MoveIntoSubtree);
        }
        let detail = remote.get_entry(&account, target_id).await?;
        let ancestors: HashSet<&str> = detail
            .location_path
            .iter()
            .filter_map(|ancestor| ancestor.id.as_ref())
            .map(|id| id.0.as_str())
            .collect();
        if ids.iter().any(|id| ancestors.contains(id.0.as_str())) {
            return Err(DomainError::MoveIntoSubtree);
        }
    }
    let captures = capture_entries(remote, &account, &ids).await;
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let result = remote.move_entries(&account, &ids, target.as_ref()).await;
    let (results, timed_out) = match result {
        Ok(results) => (results, false),
        Err(DomainError::MutationUnknown) => (unknown_items(&ids, &captures), true),
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    settle_batch(
        service,
        expected_session_id,
        epoch,
        request_id,
        digest,
        BatchKind::Move {
            target: target.clone(),
        },
        captures,
        results,
        timed_out,
    )
}

pub(super) async fn copy_entries(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    entry_ids: Vec<EntryId>,
    target: Option<EntryId>,
) -> Result<Vec<BatchItemResult>, DomainError> {
    let remote = service.raw_remote(COPY_OPERATION)?;
    validate_request_id(request_id)?;
    let ids = normalize_ids(entry_ids)?;
    validate_target(&target)?;
    let _write = service.write_gate.lock().await;
    let digest = batch_digest("copy", &ids, target.as_ref(), None);
    let (epoch, account, replay) = batch_replay(service, expected_session_id, request_id, &digest)?;
    if let Some((results, timed_out)) = replay {
        return if timed_out {
            Err(DomainError::MutationUnknown)
        } else {
            Ok(results)
        };
    }
    let captures = capture_entries(remote, &account, &ids).await;
    let before = walk_list(remote, &account, list_query(target.as_ref()))
        .await
        .ok()
        .map(|entries| entries.into_iter().map(|entry| entry.id).collect());
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let result = remote.copy_entries(&account, &ids, target.as_ref()).await;
    let (results, timed_out) = match result {
        Ok(results) => (results, false),
        Err(DomainError::MutationUnknown) => (unknown_items(&ids, &captures), true),
        Err(other) => {
            service
                .session
                .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
            return Err(other);
        }
    };
    settle_batch(
        service,
        expected_session_id,
        epoch,
        request_id,
        digest,
        BatchKind::Copy { target, before },
        captures,
        results,
        timed_out,
    )
}

#[allow(clippy::too_many_arguments)]
fn settle_batch(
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
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| {
            let mut ledger = service.ledger.lock().unwrap();
            ledger.select_session(expected_session_id);
            let receipt = ledger.fresh_receipt();
            for item in &mut results {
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
        })
}

type BatchReplay = (u64, AccountScope, Option<(Vec<BatchItemResult>, bool)>);

fn batch_replay(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    digest: &str,
) -> Result<BatchReplay, DomainError> {
    service
        .session
        .with_committed_account(expected_session_id, None, |epoch, account| {
            let mut ledger = service.ledger.lock().unwrap();
            ledger.select_session(expected_session_id);
            let replay = match ledger.lookup(request_id) {
                Some(entry) if entry.digest != digest => {
                    return Err(DomainError::RequestConflict);
                }
                Some(LedgerEntry {
                    outcome:
                        LedgerOutcome::Batch {
                            results, timed_out, ..
                        },
                    ..
                }) => Some((results.clone(), *timed_out)),
                Some(_) => return Err(DomainError::RequestConflict),
                None => None,
            };
            Ok((epoch, account.clone(), replay))
        })
}

pub(super) async fn reconcile(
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
                service
                    .ledger
                    .lock()
                    .unwrap()
                    .select_session(expected_session_id);
                let (outcome, captures) = service
                    .ledger
                    .lock()
                    .unwrap()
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
            let mut ledger = service.ledger.lock().unwrap();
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
                None => Ok(ReconcileOutcome::Unresolved {
                    results: Vec::new(),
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
                Ok(_) | Err(_) => Ok(ReconcileOutcome::Unresolved {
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
            for item in &mut updated {
                if item.outcome != MutationOutcome::Unknown {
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
                        if let Ok(detail) = remote_get.get_entry(account, &item.entry_id).await {
                            let current_parent = parent_of(&detail);
                            if current_parent.as_ref() == target.as_ref() {
                                item.outcome = MutationOutcome::Succeeded;
                                if capture.is_some_and(|capture| detail.entry.name != capture.name)
                                {
                                    item.final_name = Some(detail.entry.name);
                                }
                            } else if capture.is_some_and(|capture| {
                                current_parent.as_ref() == capture.parent.as_ref()
                            }) {
                                item.outcome = MutationOutcome::Failed;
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

pub(super) async fn pending_receipt(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
) -> Result<MutationReceiptId, DomainError> {
    validate_request_id(request_id)?;
    service
        .session
        .with_committed_account(expected_session_id, None, |_, _| {
            let mut ledger = service.ledger.lock().unwrap();
            ledger.select_session(expected_session_id);
            ledger
                .receipt_for(request_id)
                .cloned()
                .ok_or(DomainError::OperationNotFound)
        })
}
