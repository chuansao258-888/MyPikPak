use std::collections::{HashMap, HashSet};

use mypikpak_domain::{
    drive::{BatchItemResult, EntryId, EntryKind},
    error::DomainError,
    session::AccountScope,
};

use crate::drive::{
    COPY_OPERATION, DriveRemote, DriveService, MOVE_OPERATION, MoveHints, ledger::BatchKind,
};

use super::common::{
    Capture, batch_digest, begin_batch, capture_entries, capture_heads, list_query, normalize_ids,
    settle_batch, unknown_items, validate_request_id, validate_target, walk_list,
};

/// LC-6: a folder never moves or copies into itself or its own subtree. Local
/// data decides, before any provider call; with unknown ancestors the request
/// goes on and the server decides.
async fn refuse_known_subtree(
    remote: &dyn DriveRemote,
    account: &AccountScope,
    ids: &[EntryId],
    target: Option<&EntryId>,
) -> Result<(), DomainError> {
    let Some(target) = target else {
        return Ok(());
    };
    if ids.contains(target) {
        return Err(DomainError::MoveIntoSubtree);
    }
    let ancestors = remote
        .local_ancestors(account, target)
        .await?
        .unwrap_or_default();
    if ancestors.iter().any(|ancestor| ids.contains(ancestor)) {
        return Err(DomainError::MoveIntoSubtree);
    }
    Ok(())
}

pub(in crate::drive) async fn move_entries(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    entry_ids: Vec<EntryId>,
    target: Option<EntryId>,
    hints: Option<MoveHints>,
) -> Result<Vec<BatchItemResult>, DomainError> {
    let remote = service.raw_remote(MOVE_OPERATION)?;
    validate_request_id(request_id)?;
    let ids = normalize_ids(entry_ids)?;
    validate_target(&target)?;
    let _write = service.write_gate.lock().await;
    if hints
        .as_ref()
        .and_then(|hints| hints.user_write_version)
        .is_some_and(|version| version != service.user_write_version())
    {
        return Err(DomainError::ConfirmationInvalidated);
    }
    let digest = batch_digest("move", &ids, target.as_ref(), None);
    let (epoch, account, replay) = begin_batch(service, expected_session_id, request_id, &digest)?;
    if let Some(results) = replay {
        return Ok(results);
    }
    refuse_known_subtree(remote, &account, &ids, target.as_ref()).await?;
    let hints_were_absent = hints.is_none();
    let (captures, hinted_target) = match hints {
        Some(hints) => {
            let mut captures: HashMap<EntryId, Capture> = HashMap::new();
            for head in hints.captures {
                captures.insert(
                    head.id.clone(),
                    Capture {
                        parent: head.parent_id,
                        name: head.name,
                        kind: head.kind,
                    },
                );
            }
            captures.retain(|id, _| ids.iter().any(|wanted| wanted == id));
            for id in &ids {
                if captures.contains_key(id) {
                    continue;
                }
                if let Ok(head) = remote.entry_head(&account, id).await {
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
            (captures, hints.target_head)
        }
        None => (capture_heads(remote, &account, &ids).await, None),
    };
    if let Some(target_id) = &target {
        let all_files = captures.len() == ids.len()
            && captures
                .values()
                .all(|capture| capture.kind == EntryKind::File);
        if all_files {
            // LIB-B44: moving files needs only the light read of the target;
            // a captured parent that is being moved would enter its subtree.
            let head = match hinted_target {
                Some(head) if &head.id == target_id => head,
                _ => remote.entry_head(&account, target_id).await?,
            };
            if let Some(parent) = &head.parent_id
                && ids.iter().any(|id| id == parent)
            {
                return Err(DomainError::MoveIntoSubtree);
            }
        } else {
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
    }
    service
        .session
        .with_committed_account(expected_session_id, Some(epoch), |_, _| Ok(()))?;
    let result = remote.move_entries(&account, &ids, target.as_ref()).await;
    if hints_were_absent {
        service.note_user_write();
    }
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

pub(in crate::drive) async fn copy_entries(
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
    let (epoch, account, replay) = begin_batch(service, expected_session_id, request_id, &digest)?;
    if let Some(results) = replay {
        return Ok(results);
    }
    refuse_known_subtree(remote, &account, &ids, target.as_ref()).await?;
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
