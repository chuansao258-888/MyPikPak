use mypikpak_domain::{
    drive::{BatchItemResult, EntryId},
    error::DomainError,
};

use crate::drive::{DriveService, STAR_OPERATION, ledger::BatchKind};

use super::common::{
    batch_digest, begin_batch, capture_entries, fence_epoch, fenced_response, normalize_ids,
    settle_batch, unknown_items, validate_request_id,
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
    let (epoch, account, replay) = begin_batch(service, expected_session_id, request_id, &digest)?;
    let captures = match replay {
        Some(results) => return Ok(results),
        None => capture_entries(remote, &account, &ids).await,
    };
    fence_epoch(service, expected_session_id, epoch)?;
    let result = remote.set_starred(&account, &ids, starred).await;
    let (results, timed_out) =
        match fenced_response(service, expected_session_id, epoch, result)? {
            Some(results) => (results, false),
            None => (unknown_items(&ids, &captures), true),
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
