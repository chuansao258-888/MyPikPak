use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
    error::DomainError,
};

use crate::drive::{
    DriveService, STAR_OPERATION,
    ledger::{BatchKind, LedgerEntry, LedgerOutcome},
};

use super::common::{
    batch_digest, capture_entries, normalize_ids, settle_batch, unknown_items, validate_request_id,
};

pub(in crate::drive) async fn set_starred(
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
                let mut ledger = crate::shared::sync::lock(&service.ledger);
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
