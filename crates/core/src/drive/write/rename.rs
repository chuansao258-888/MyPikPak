use mypikpak_domain::{
    drive::{EntryId, RenameOutcome},
    error::DomainError,
};

use crate::drive::{DriveService, RENAME_OPERATION, ledger::LedgerOutcome};

use super::common::{
    fence_epoch, fenced_response, replay_entry, settle_entry, validate_name, validate_request_id,
};

fn rename_digest(id: &EntryId, new_name: &str) -> String {
    format!("rename:{:?}", (id, new_name))
}

pub(in crate::drive) async fn rename_entry(
    service: &DriveService,
    expected_session_id: &str,
    request_id: &str,
    id: EntryId,
    new_name: String,
    user_write: bool,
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
    let (epoch, account, replay) = replay_entry(service, expected_session_id, request_id, &digest)?;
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
    fence_epoch(service, expected_session_id, epoch)?;
    let response = remote.rename_entry(&account, &id, &new_name).await;
    if user_write {
        service.note_user_write();
    }
    let response = fenced_response(service, expected_session_id, epoch, response)?;
    let outcome = LedgerOutcome::Rename {
        id,
        new_name,
        response: response.clone(),
    };
    settle_entry(
        service,
        expected_session_id,
        epoch,
        request_id,
        digest,
        outcome,
        response,
    )
}
