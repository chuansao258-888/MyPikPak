use mypikpak_domain::{
    drive::{EntryId, FolderCreateOutcome},
    error::DomainError,
};

use crate::drive::{CREATE_FOLDER_OPERATION, DriveService, ledger::LedgerOutcome};

use super::common::{
    fence_epoch, fenced_response, replay_entry, settle_entry, validate_name, validate_request_id,
    validate_target,
};

fn create_digest(parent: &Option<EntryId>, name: &str) -> String {
    format!("create:{:?}", (parent, name))
}

pub(in crate::drive) async fn create_folder(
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
    let (epoch, account, replay) = replay_entry(service, expected_session_id, request_id, &digest)?;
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
    fence_epoch(service, expected_session_id, epoch)?;
    let response = fenced_response(
        service,
        expected_session_id,
        epoch,
        remote.create_folder(&account, parent.as_ref(), &name).await,
    )?;
    let outcome = LedgerOutcome::Create {
        parent,
        name,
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
